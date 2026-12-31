import { invoke } from '@tauri-apps/api/core'
import { ref, shallowRef, watch } from 'vue'
import { point, requestSample, sampleDeadline, type Sample } from './liveMonitor'

const interval = 5_000
const minute = 60_000
export type ChromeSample = Pick<Sample, 'at' | 'processes' | 'identity' | 'logicalCpus' | 'cpuTicks'> & {
  privateWorkingSet: number | null
  unverified: number
  session: string
}
type Reading = ReturnType<typeof point> & { tabs: number | null, since: number, unverified: number }

function asSample(sample: ChromeSample): Sample {
  return { ...sample, workingSet: sample.privateWorkingSet, tcpConnections: null, ports: [], portCounts: [] }
}

export function record(history: Reading[], sample: ChromeSample, previous: ChromeSample | null, tabs: number | null) {
  const next = point(asSample(sample), previous && asSample(previous), interval)
  // CPU needs a stable process set. Spawning a renderer should still count
  // towards memory growth, provided we have continuous, complete observations.
  const last = history.at(-1)
  next.gap = !last || !previous || !sample.session || previous.session !== sample.session
    || !!sample.unverified || !!previous.unverified
    || next.at <= last.at || next.at - last.at >= 2 * interval
  const since = last && !next.gap && next.workingSet !== null && last.workingSet !== null
    ? last.since : next.at
  const retained = last && last.at >= next.at ? []
    : history.slice(-180).filter(item => item.at >= next.at - 15 * minute)
  return [...retained, { ...next, tabs, since, unverified: sample.unverified }]
}

export function growth(history: Reading[], minutes = 15) {
  const last = history.at(-1)
  if (!last || last.gap || last.workingSet === null) return null
  const cutoff = last.at - minutes * minute
  const first = history.find(item => item.at >= Math.max(last.since, cutoff))
  if (!first || first === last || first.workingSet === null) return null
  const start = history.find(item => item.at >= first.at && item.tabs !== null)
  return {
    bytes: last.workingSet - first.workingSet,
    elapsed: last.at - first.at,
    full: last.since <= cutoff,
    tabs: !start || start === last || start.tabs === null || last.tabs === null ? null : last.tabs - start.tabs,
    tabElapsed: start ? last.at - start.at : 0,
  }
}

type Reminder = { active: boolean, since?: number }
export function reminder(state: Reminder, at: number, above: boolean | null, hold: number): Reminder {
  if (above === null) return { active: false }
  if (above === state.active) return { active: state.active }
  const since = state.since ?? at
  return at - since >= hold ? { active: above } : { active: state.active, since }
}

export function useChromeMemory(props: { visible: boolean, windowCount: number, tabCount: number, tabScope: string }) {
  const running = ref(false)
  const error = ref(false)
  const latest = shallowRef<ChromeSample | null>(null)
  const history = shallowRef<Reading[]>([])
  const enabled = ref(false)
  const minutes = ref(15)
  const threshold = ref(1024)
  const hold = ref(2)
  const alert = shallowRef<Reminder>({ active: false })

  // Removing one authorized profile can change totals even with other profiles
  // still connected. Only the extension counts depend on that authorization.
  const scope = () => props.windowCount > 0 && props.tabCount >= 0 ? props.tabScope : ''
  watch(scope, () => {
    history.value = history.value.map(item => ({ ...item, tabs: null }))
  }, { flush: 'sync' })
  watch([enabled, minutes, threshold, hold], () => { alert.value = { active: false } })
  watch([running, () => props.visible], ([active, visible], _, onCleanup) => {
    alert.value = { active: false }
    if (!visible) running.value = false
    if (!active || !visible) return
    let stale = false
    let timer: number | undefined
    let previous: ChromeSample | null = null
    latest.value = null
    error.value = false

    async function read() {
      if (stale) return
      try {
        const expired = sampleDeadline(2 * interval)
        const sample = await invoke<ChromeSample>('chrome_memory')
        if (stale) return
        if (expired()) {
          latest.value = previous = null
          alert.value = { active: false }
          error.value = false
          return
        }
        const tabs = scope() ? props.tabCount : null
        history.value = record(history.value, sample, previous, tabs)
        latest.value = previous = sample
        error.value = false
        if (enabled.value) {
          const change = growth(history.value, minutes.value)
          const above = change?.full ? change.bytes >= threshold.value * 1048576 : null
          alert.value = reminder(alert.value, sample.at, above, hold.value * minute)
        }
      } catch (reason) {
        if (stale) return
        if (reason === 'hidden') {
          running.value = false
          return
        }
        error.value = true
        latest.value = previous = null
        alert.value = { active: false }
      } finally {
        if (!stale) timer = window.setTimeout(() => requestSample(read), interval)
      }
    }

    onCleanup(() => {
      stale = true
      window.clearTimeout(timer)
    })
    requestSample(read)
  }, { flush: 'sync' })

  return { running, error, latest, history, enabled, minutes, threshold, hold, alert }
}
