import { onBeforeUnmount, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { explain } from './session'

export interface Endpoint {
  id: number
  name: string
  port: number
}
export interface Group {
  id: number
  name: string
  keys: string[]
}
export interface Saved {
  supportsProxy?: boolean
  canStop?: boolean
  skydive?: boolean
  key: string
  path: string
  port: number | null
  endpoint?: number | null
}
export interface Preferences {
  version: number
  entries: Saved[]
  groups?: Group[]
  endpoints?: Endpoint[]
  resident: boolean
  trayAvailable: boolean
  warning: string | null
}

export function routeName(port: number | null, endpointId?: number | null, endpoints?: Endpoint[]) {
  if (port === null) return '沿用原设置'
  const endpoint = endpoints?.find(item => item.id === endpointId && item.port === port)
  return (endpoint?.name ?? '本机') + ' ' + port
}

export function parsePort(input: string) {
  const value = Number(input)
  return /^[0-9]{1,5}$/.test(input) && value > 0 && value < 65536 ? value : null
}

export function usePreferences(windows: boolean) {
  const settings = ref<Preferences>()
  const saving = ref(false)
  const visible = ref(true)
  const issue = ref('')
  let stop: UnlistenFn | undefined
  let stopQuick: UnlistenFn | undefined
  let disposed = false
  let shown = true
  function updateVisibility() {
    visible.value = shown && !document.hidden
  }
  async function change(command: string, args: Record<string, unknown>) {
    if (saving.value) return false
    saving.value = true
    issue.value = ''
    try {
      settings.value = await invoke<Preferences>(command, args)
      return true
    } catch (error) {
      issue.value = explain(error)
      return false
    } finally {
      saving.value = false
    }
  }
  async function hide() {
    issue.value = ''
    try {
      await invoke('hide_to_tray')
    } catch (error) {
      issue.value = explain(error)
    }
  }
  onMounted(() => {
    if (!windows) return
    // Read a small local settings file only. Never open saved targets on startup.
    void invoke<Preferences>('read_preferences').then(value => {
      settings.value = value
    }).catch(() => { issue.value = explain('settings_unavailable') })
    void listen<string>('quick-result', event => { issue.value = event.payload }, { target: 'main' })
      .then(unlisten => { if (disposed) unlisten(); else stopQuick = unlisten })
      .catch(() => { issue.value = '无法接收托盘提示，请在事件中心检查启动结果。' })
    document.addEventListener('visibilitychange', updateVisibility)
    updateVisibility()
    void listen<boolean>('launcher-visibility', event => {
      shown = event.payload
      updateVisibility()
    }, { target: 'main' }).then(unlisten => {
      if (disposed) unlisten()
      else stop = unlisten
    }).catch(() => { issue.value = '无法接收托盘状态，窗口不可见时将停止采样。' })
  })
  onBeforeUnmount(() => {
    disposed = true
    document.removeEventListener('visibilitychange', updateVisibility)
    stop?.()
    stopQuick?.()
  })
  return { settings, saving, visible, issue, change, hide }
}
