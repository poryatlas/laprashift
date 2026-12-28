import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch, type Ref } from 'vue'
import { explain } from './session'

export interface QualityConfig {
  archive?: boolean
  port: number
  target: 'local' | 'microsoft' | 'cloudflare'
  interval: number
}
export interface QualityReading {
  at: number
  tcpMs: number | null
  elapsedMs: number | null
  status: number | null
  error: string | null
}
export interface QualityEvent {
  at: number
  kind: 'started' | 'failed' | 'recovered' | 'gap' | 'stopped'
  error: string | null
}
export interface QualityState extends QualityConfig {
  archiveError?: boolean
  readingsTrimmed?: boolean
  id: number
  startedAt: number
  running: boolean
  probing: boolean
  alert: boolean
  readings: QualityReading[]
  events: QualityEvent[]
}
export interface QualityView { revision: number, current: QualityState | null }
export interface QualityHint { port?: number | null, endpoint?: number | null, key?: string }

export const destinations = {
  local: '仅本机 TCP',
  microsoft: 'Microsoft',
  cloudflare: 'Cloudflare',
}
export const cadence = (seconds: number) => seconds === 0 ? '仅一次'
  : seconds === 30 ? '每 30 秒' : '每 ' + seconds / 60 + ' 分钟'

// Revisions span session changes, including clears. A response to an older
// status read must never revive a run that was stopped from the tray.
export function useQuality(enabled: boolean, visible: Ref<boolean>, open: () => void) {
  const state = shallowRef<QualityState | null>(null)
  const busy = ref(false)
  const ready = ref(false)
  const error = ref('')
  const syncError = ref('')
  const eventError = ref('')
  const cleanup: UnlistenFn[] = []
  let revision = -1
  let disposed = false
  let reads = 0

  function apply(view: QualityView) {
    if (disposed || view.revision < revision) return
    revision = view.revision
    state.value = view.current
    syncError.value = ''
    ready.value = true
  }

  async function sync() {
    if (!enabled || disposed) return
    const token = ++reads
    const initial = revision
    try {
      const view = await invoke<QualityView>('quality_status')
      if (token === reads || view.revision > revision) apply(view)
    } catch {
      if (token === reads && !disposed && initial === revision) {
        syncError.value = '暂时无法读取检测状态，请刷新后重试。'
      }
    }
  }

  async function mutate(command: string, args: Record<string, unknown>) {
    if (busy.value || !ready.value || disposed || (syncError.value && command !== 'quality_stop')) return false
    error.value = ''
    busy.value = true
    try {
      apply(await invoke<QualityView>(command, args))
      return true
    } catch (reason) {
      error.value = reason === 'check_failed' || typeof reason !== 'string'
        ? '未收到确认。请核对最新检测状态，避免重复提交。' : explain(reason)
      await sync()
      return false
    } finally {
      busy.value = false
    }
  }

  function attach(task: Promise<UnlistenFn>) {
    return task.then(stop => {
      if (disposed) stop()
      else cleanup.push(stop)
    }).catch(() => { eventError.value = '未能连接实时状态，请手动刷新检测结果。' })
  }
  onMounted(async () => {
    if (!enabled) return
    await Promise.all([
      attach(listen<QualityView>('quality-change', event => apply(event.payload), { target: 'main' })),
      attach(listen('open-diagnosis', open, { target: 'main' })),
    ])
    await sync()
  })
  watch(visible, shown => { if (shown) void sync() })
  onBeforeUnmount(() => {
    disposed = true
    cleanup.forEach(stop => stop())
  })
  return reactive({
    state, ready, busy, error, syncError, eventError, sync,
    occupied: computed(() => !!(state.value?.running || state.value?.probing)),
    start: (config: QualityConfig, previous: number | null) => mutate('quality_start', { config, previous }),
    stop: (id: number) => mutate('quality_stop', { id }),
    clear: (id: number) => mutate('quality_clear', { id }),
  })
}
export type QualityController = ReturnType<typeof useQuality>
