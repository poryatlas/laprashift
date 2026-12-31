import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch, type Ref } from 'vue'
import { explain } from './session'
import type { Bytes, TrafficEvent } from './trafficReport'

export interface TrafficHealth {
  apps: string[]
  nodes: string[]
  limit: number
  alerts: TrafficEvent[]
  rules: Record<string, { node: string, direct: boolean, status: string, streak: number }>
  details: { app: string, node: string, oldestMs: number | null, replacements: number,
    latency: { at: number, ms: number } | null }[]
  delayError: string | null
  samplingMs: number
  writingMs: number
}

export interface TrafficState {
  revision: number
  id: number
  running: boolean
  stopping: boolean
  port: number
  interval: number
  apps: number
  unavailableApps?: string[]
  startedAt: number
  at: number
  error: string | null
  partial: boolean
  elapsed: number
  coreRate: Bytes | null
  routes: { app: string, node: string, bytes: Bytes, last: number, connections: number }[]
  health?: TrafficHealth
}
export interface RecorderConfig { port: number, interval: number, keys: string[], limit: number }

export const trafficMessage = (code: unknown) => {
  switch (code) {
    case 'traffic_filter': return '请核对端口、采样频率和应用范围。'
    case 'traffic_config': return '未找到支持的 Clash Verge Rev 本机管道配置，请确认已安装并运行。'
    case 'traffic_pipe': return '无法连接 Clash Verge Rev 本机管道，请检查代理内核是否正在运行。'
    case 'traffic_owner': return '无法确认该端口由当前代理内核监听，请核对实际入口。'
    case 'traffic_payload': return '代理内核返回的连接数据不完整或格式不受支持。'
    case 'traffic_timeout': return '读取代理内核超时，本次流量记为缺测。'
    case 'traffic_storage': return '无法读写本机流量历史，请检查用户目录权限和可用空间。'
    case 'traffic_damaged': return '流量历史格式异常或版本不兼容，无法继续读写。'
    case 'traffic_cancelled': return '已取消操作。'
    case 'traffic_unavailable': return '暂时无法创建采样任务，请稍后重试。'
    case 'traffic_busy': return '流量记录正在处理其他操作，请稍后刷新。'
    case 'traffic_changed': return '应用列表或记录状态已变化，请刷新后重新核对。'
    default: return explain(typeof code === 'string' ? code : 'check_failed')
  }
}

export function useTraffic(enabled: boolean, visible: Ref<boolean>, open: () => void) {
  const state = shallowRef<TrafficState>()
  const busy = ref(false)
  const stale = ref(false)
  const error = ref('')
  const eventsFailed = ref(false)
  const subscriptions: UnlistenFn[] = []
  let reads = 0
  let closed = false

  function apply(view: TrafficState) {
    if (closed || view.revision < (state.value?.revision ?? -1)) return
    state.value = view
    stale.value = false
  }
  async function sync() {
    if (!enabled || closed) return
    const token = ++reads
    const initial = state.value?.revision
    try {
      const response = await invoke<TrafficState>('traffic_status')
      if (token === reads || response.revision > (state.value?.revision ?? -1)) apply(response)
    } catch {
      if (!closed && token === reads && state.value?.revision === initial) stale.value = true
    }
  }
  async function change(command: string, args: Record<string, unknown>) {
    if (closed || busy.value || !state.value || (stale.value && command !== 'traffic_stop')) return false
    busy.value = true
    error.value = ''
    try {
      apply(await invoke<TrafficState>(command, args))
      return true
    } catch (reason) {
      error.value = trafficMessage(reason)
      await sync()
      return false
    } finally {
      busy.value = false
    }
  }
  async function attach(task: Promise<UnlistenFn>) {
    try {
      const remove = await task
      if (closed) remove()
      else subscriptions.push(remove)
    } catch { eventsFailed.value = true }
  }
  onMounted(async () => {
    if (!enabled) return
    await Promise.all([
      attach(listen<TrafficState>('traffic-change', event => apply(event.payload), { target: 'main' })),
      attach(listen('open-traffic', open, { target: 'main' })),
    ])
    await sync()
  })
  watch(visible, shown => { if (shown) void sync() })
  onBeforeUnmount(() => {
    closed = true
    subscriptions.forEach(remove => remove())
  })
  return reactive({
    state, busy, stale, error, eventsFailed, sync,
    active: computed(() => !!(state.value?.running || state.value?.stopping)),
    start: (config: RecorderConfig, revision: number) => change('traffic_start', { config, revision }),
    stop: (id: number) => change('traffic_stop', { id }),
    watchNode: (id: number, key: string, node: string | null, direct: boolean) =>
      change('traffic_watch', { id, key, node, direct }),
    clear: (revision: number) => change('traffic_clear', { revision }),
  })
}

export type TrafficController = ReturnType<typeof useTraffic>
