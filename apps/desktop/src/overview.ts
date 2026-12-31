import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { point, requestSample, sampleSaved, type Reading, type Sample } from './liveMonitor'
import { explain, failedReport, savedName } from './session'
import type { Group, Preferences } from './preferences'

export type GroupView = 'list' | 'edit' | 'remove'
export type Change = (command: string, args: Record<string, unknown>) => Promise<boolean>
type Action = 'start' | 'stop'
type Status = 'ready' | 'skipped' | 'failed' | 'submitted' | 'closed' | 'unconfirmed'
export interface Outcome {
  key: string
  path?: string | null
  error: string | null
  pids: number[]
  adapter: 'inherit' | 'discord' | 't3' | 'codex'
  skydive?: boolean
  port: number | null
  status: Status
}
export interface Preview { plan: number, rows: Outcome[] }
interface RelinkPreview { path: string, binding: string }
interface Props { settings: Preferences, visible: boolean, saving: boolean, change: Change }

export const label: Record<Status, string> = {
  ready: '可执行', skipped: '已跳过', failed: '启动失败', submitted: '已提交启动',
  closed: '已退出', unconfirmed: '已请求退出，未能确认',
}

export function useOverview(props: Props, notify: (busy: boolean) => void, applied: () => void) {
  const selected = ref<string[]>([])
  const entries = computed(() => props.settings.entries)
  const all = computed({
    get: () => selected.value.length === entries.value.length,
    set: value => { selected.value = value ? entries.value.map(entry => entry.key) : [] },
  })
  const live = ref(false)
  const seconds = ref(5)
  const revision = ref(0)
  const readings = shallowRef(new Map<string, Reading & { cpu: number | null }>())
  const sampling = ref(false)
  const sampleError = ref('')
  const lastAt = ref(0)

  const work = ref<'prepare' | 'submit' | null>(null)
  const action = ref<Action>('start')
  const groupName = ref('')
  const plan = ref<number | null>(null)
  const outcomes = shallowRef<Outcome[]>([])
  const issue = ref('')
  const relinking = ref('')
  const relinkBusy = ref(false)
  const candidate = shallowRef<RelinkPreview>()
  const relinkNotice = ref('')
  const relinkGroups = computed(() => props.settings.groups?.filter(g => g.keys.includes(relinking.value)).map(g => g.name))
  const locked = computed(() => !!work.value || relinkBusy.value || props.saving || !props.visible)
  const reviewing = computed(() => plan.value !== null || !!relinking.value)
  const ready = computed(() => outcomes.value.filter(row => row.status === 'ready').length)
  const rows = computed(() => entries.value.map(entry => ({
    entry,
    name: savedName(entry.path, entry.skydive),
    reading: readings.value.get(entry.key),
  })))
  const running = computed(() => rows.value.filter(row => row.reading?.sample?.processes).length)
  const report = computed(() => outcomes.value.map(result => {
    const entry = entries.value.find(entry => entry.key === result.key)
    // The shared host may later be saved with a different entry point.
    return { ...result, entry, skydive: result.skydive ?? entry?.skydive }
  }))

  function refresh() { revision.value++ }

  // A single passive snapshot on entry. Repeating samples require an explicit
  // click, and pause for preflight, confirmation, visibility changes and exit.
  watch([() => props.visible, live, seconds, revision, work, reviewing, entries, () => props.saving] as const,
    ([visible, repeat, delay, rev, current, confirming, apps, saving], prior, cleanup) => {
      sampling.value = false
      if (!visible || current || confirming || saving || !apps.length) return
      if (!repeat && prior[0] && prior[3] === rev && prior[6] === apps && !prior[7]) return
      let stale = false
      let timer: number | undefined
      let previous = new Map<string, Sample>()
      async function read() {
        if (stale) return
        sampling.value = true
        try {
          const data = await sampleSaved(repeat ? { limitMs: 2 * delay * 1000 } : {})
          if (stale) return
          if (!data) {
            lastAt.value = 0
            readings.value = new Map()
            previous.clear()
            sampleError.value = repeat ? '采样中断，等待下一次采样。' : '快照已过期，请手动刷新。'
            return
          }
          const baseline = new Map<string, Sample>()
          const next = new Map<string, Reading & { cpu: number | null }>()
          let at = 0
          for (const item of data) {
            const { sample, key } = item
            const cpu = sample ? point(sample, previous.get(key) ?? null, delay * 1000).cpu : null
            if (sample) {
              at = Math.max(at, sample.at)
              baseline.set(key, sample)
            }
            next.set(key, { ...item, cpu })
          }
          previous = baseline
          readings.value = next
          lastAt.value = at
          sampleError.value = ''
        } catch (reason) {
          if (stale) return
          lastAt.value = 0
          readings.value = new Map()
          previous.clear()
          sampleError.value = explain(reason)
          if (reason === 'hidden') live.value = false
        } finally {
          if (!stale) {
            sampling.value = false
            if (repeat) timer = window.setTimeout(() => requestSample(read), delay * 1000)
          }
        }
      }
      cleanup(() => {
        stale = true
        window.clearTimeout(timer)
      })
      requestSample(read)
    }, { immediate: true })

  let generation = 0
  let expiry: number | undefined
  function discard(id: number) {
    void invoke('cancel_batch', { plan: id }).catch(() => {})
  }
  function clear() {
    generation++
    window.clearTimeout(expiry)
    if (plan.value !== null) discard(plan.value)
    plan.value = null
    outcomes.value = []
    groupName.value = ''
    issue.value = ''
    relinking.value = ''
    candidate.value = undefined
    relinkNotice.value = ''
  }
  watch(() => props.settings, () => {
    // The saved route or group list shown during review may have changed.
    if (reviewing.value || work.value === 'prepare') clear()
    else relinkNotice.value = ''
  }, { flush: 'sync' })
  watch(() => props.visible, visible => {
    if (!visible) {
      live.value = false
      if (reviewing.value || work.value === 'prepare') clear()
    }
  }, { flush: 'sync' })
  onBeforeUnmount(clear)

  async function previewRelink(key: string, manual = false) {
    if (locked.value || (reviewing.value && relinking.value !== key)) return
    clear()
    const current = generation
    relinking.value = key
    relinkBusy.value = true
    notify(true)
    try {
      const result = await invoke<RelinkPreview | null>('preview_relink', manual ? { key, manual } : { key })
      if (current !== generation) return
      if (result) {
        candidate.value = result
        expiry = window.setTimeout(() => {
          candidate.value = undefined
          issue.value = explain('relink_expired')
        }, 120_000)
      } else relinkNotice.value = '已取消选择，启动偏好未变。'
    } catch (error) {
      if (current === generation) issue.value = explain(error)
    } finally {
      relinkBusy.value = false
      notify(false)
    }
  }

  async function applyRelink() {
    if (locked.value || !relinking.value || !candidate.value) return
    // Send only the reviewed native identity. Never send an executable path.
    const key = relinking.value
    const { binding } = candidate.value
    window.clearTimeout(expiry)
    candidate.value = undefined
    relinkBusy.value = true
    notify(true)
    try {
      if (await props.change('apply_relink', { key, binding })) {
        // The updated preferences trigger a fresh sample through the entries watcher.
        clear()
        applied()
        relinkNotice.value = '已重新关联，原启动偏好和组合已保留。'
      } else if (relinking.value) {
        issue.value = '未能重新关联，请检查提示并重新检测。'
      }
    } finally {
      relinkBusy.value = false
      notify(false)
    }
  }

  async function prepare(kind: Action, group?: Group) {
    if (locked.value || reviewing.value) return
    if (group) selected.value = [...group.keys]
    if (!selected.value.length) return
    clear()
    const current = generation
    groupName.value = group?.name ?? ''
    work.value = 'prepare'
    notify(true)
    action.value = kind
    try {
      const preview = await invoke<Preview>('prepare_batch', { keys: [...selected.value], action: kind })
      if (generation !== current || !props.visible) {
        discard(preview.plan)
        return
      }
      plan.value = preview.plan
      outcomes.value = preview.rows
      expiry = window.setTimeout(() => {
        clear()
        issue.value = explain('stale_plan')
      }, 120_000)
    } catch (error) {
      if (generation === current) issue.value = explain(error)
    } finally {
      work.value = null
      notify(false)
    }
  }

  async function submit() {
    if (locked.value || !ready.value || plan.value === null) return
    const id = plan.value
    window.clearTimeout(expiry)
    work.value = 'submit'
    notify(true)
    plan.value = null
    let invalidate = true
    try {
      outcomes.value = await invoke<Outcome[]>('submit_batch', { plan: id })
      selected.value = []
    } catch (error) {
      if (error === 'stop_cancelled' || error === 'stale_plan') invalidate = false
      outcomes.value = []
      const reason = failedReport(error, true).error
      issue.value = explain(action.value === 'stop' && reason === 'unknown_result' ? 'stop_unknown' : reason)
    } finally {
      // Once submitted, any single-launch plan may also be stale.
      if (invalidate) applied()
      work.value = null
      notify(false)
      refresh()
    }
  }

  return {
    all, rows, running, lastAt, selected, live, seconds, refresh, sampling, sampleError,
    action, groupName, work, locked, reviewing, ready, report, issue, clear, prepare, submit,
    relinking, relinkBusy, candidate, relinkGroups, relinkNotice, previewRelink, applyRelink,
  }
}
