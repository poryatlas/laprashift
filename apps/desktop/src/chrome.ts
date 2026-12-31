import { ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { parsePort, type Endpoint } from './preferences'

export interface ChromeEnvironment {
  id: string
  name: string
  port: number | null
  endpoint: number | null
  endpointChanged: boolean
  status: 'stopped' | 'running' | 'unverified'
  at: number
  startedPort: number | null
  processes: number | null
  privateWorkingSet: number | null
  cpuPercent: number | null
  observed: boolean | null
  endToken: string | null
}

export type EnvironmentChoice =
  | { mode: 'inherit' | 'changed' }
  | { mode: 'named', entry: Endpoint }
  | { mode: 'manual', text: string }

export function environmentChoice(row: ChromeEnvironment, endpoints: Endpoint[]): EnvironmentChoice {
  if (row.endpointChanged) return { mode: 'changed' }
  if (row.endpoint != null) {
    const entry = endpoints.find(item => item.id === row.endpoint && item.port === row.port)
    return entry ? { mode: 'named', entry: { ...entry } } : { mode: 'changed' }
  }
  return row.port == null ? { mode: 'inherit' } : { mode: 'manual', text: String(row.port) }
}

// Keep a snapshot even in a one-off draft. A removed/reassigned ID needs an explicit new choice.
export function environmentRoute(choice: EnvironmentChoice, endpoints: Endpoint[]) {
  if (choice.mode === 'inherit') return { port: null, endpoint: null }
  if (choice.mode === 'manual') {
    const port = parsePort(choice.text)
    return port ? { port, endpoint: null } : null
  }
  if (choice.mode === 'named') {
    const { id, port, name } = choice.entry
    if (endpoints.some(item => item.id === id && item.port === port && item.name === name)) {
      return { port, endpoint: id }
    }
  }
  return null
}

export function validEnvironmentName(value: string) {
  const name = value.trim()
  return Array.from(name).length <= 32 && /[\p{L}\p{N}]/u.test(name) && /^[\p{L}\p{N} ._·()（）-]+$/u.test(name)
}

export interface ChromeTab {
  id: number
  title: string
  host: string
  active: boolean
  pinned: boolean
  audible: boolean
  discarded: boolean
  loading: boolean
  grouped: boolean
  canDiscard: boolean
  canClose: boolean
  lastAccessed?: number | null
  duplicateOf?: number | null
  protection?: 'site' | 'page' | 'both' | null
  pageRuleId?: string | null
}

export interface ChromeWindow {
  id: number
  focused: boolean
  tabs: ChromeTab[]
}

export interface ProtectionRule {
  id: string
  scope: 'page' | 'site'
  host: string
  at: number
}

export interface OrganizerEntry {
  id: string
  at: number
  kind: 'groupTabs' | 'classifyTabs' | 'closeTab' | 'closeDuplicates' | 'discardTab' | 'discardIdle'
  requested: number
  completed: number
  status: 'done' | 'partial' | 'failed' | 'unknown' | 'restored' | 'restorePartial' | 'restoreFailed'
  expiresAt: number | null
}

export interface OrganizerData {
  rules: ProtectionRule[]
  history: OrganizerEntry[]
}

export interface Profile {
  id: string
  session: number
  revision: number
  alias: string
  tabsEnabled: boolean
  proxy: {
    mode: 'local' | 'direct' | 'external' | 'system'
    port: number | null
    control: 'available' | 'ours' | 'other' | 'policy'
  }
  windows: ChromeWindow[]
  organizer?: OrganizerData | null
}

export interface ChromeStatus {
  registered: boolean
  damaged: boolean
  listening: boolean
  profiles: Profile[]
  schedule?: ChromeSchedule | null
}

export type ProxyChoice = 'local' | 'direct' | 'release'
export type OrganizerCommand =
  | { kind: 'classifyTabs', windowId: number, tabIds: number[], name: string }
  | { kind: 'closeDuplicates', windowId: number, tabIds: number[], keepTabId: number }
  | { kind: 'discardIdle', windowId: number, tabIds: number[], idleMinutes: number }
export interface ScheduleOptions {
  session: number
  windowId: number
  intervalMinutes: number
  group: boolean
  duplicates: boolean
  idleMinutes: number | null
}
export type ScheduleAction = OrganizerCommand & { revision: number }
export interface ChromeSchedule {
  token: number
  options: ScheduleOptions
  running: boolean
  nextAt: number | null
  lastAt: number | null
  result: string | null
  count: number
  reviewAt: number | null
  review: ScheduleAction[]
}
export type ScheduleChange =
  | { kind: 'start', token: number, allowGroup: boolean }
  | { kind: 'review', token: number, revision: number }
  | { kind: 'stop', token: number }
export type RecordCommand =
  | { kind: 'restore' | 'removeRule', entryId: string }
  | { kind: 'clearHistory' }
export type ChromeCommand =
  | OrganizerCommand
  | RecordCommand
  | { kind: 'protectPage' | 'protectSite', windowId: number, tabIds: number[] }
  | { kind: 'refresh' | 'disconnect' | 'newWindow' }
  | { kind: 'setProxy', mode: ProxyChoice, port?: number }
  | { kind: 'focusWindow', windowId: number }
  | { kind: 'pinTab' | 'unpinTab' | 'activateTab' | 'closeTab' | 'discardTab', windowId: number, tabIds: number[] }
  | { kind: 'moveTab', windowId: number, tabIds: number[], targetWindowId: number }
  | { kind: 'groupTabs', windowId: number, tabIds: number[], name: string }
export type ChromeAction = Pick<Profile, 'session' | 'revision'> & ChromeCommand

export function proxyName(proxy: Profile['proxy']) {
  return { local: '本机代理 · ' + proxy.port, direct: 'Chrome 直连', external: '其他代理设置', system: '跟随系统' }[proxy.mode]
}

export function groupable(tab: ChromeTab) {
  return !!tab.host && !tab.protection && !tab.grouped && !tab.loading && !tab.pinned && !tab.audible && !tab.discarded
}

const protectionLabels = { page: '页面保护', site: '站点保护', both: '页面和站点保护' }

export function tabState(tab: ChromeTab) {
  return [tab.active && '当前页', tab.pinned && '已固定', tab.grouped && '已分组', tab.audible && '播放声音',
    tab.discarded && '已休眠', tab.loading && '加载中', tab.protection && protectionLabels[tab.protection]].filter(Boolean).join(' · ')
}

export function validGroup(name: string) {
  const length = Array.from(name.trim()).length
  return length > 0 && length <= 24 && !/[\p{Cc}\p{Bidi_Control}]/u.test(name)
}

const errors = {
  stale: '资料、窗口或标签已变化，请重新选择并确认。',
  blocked: 'Chrome 拒绝更改。请检查扩展权限、其他代理扩展或组织策略。',
  protected: '该页受保护或状态已变化，请在 Chrome 中核对。',
  unavailable: '此操作暂不可用。请检查扩展权限与连接。',
  invalid: '操作参数无效，请重新选择并核对输入。',
  failed: 'Chrome 未能完成操作。请刷新资料后核对结果。',
  verify: '未能核实更改结果，请在 Chrome 中核对后再操作。',
  partial: '只有部分操作完成，请先核对 Chrome 和整理历史，避免重复操作。',
  expired: '本次恢复已失效或已使用，请在 Chrome 中核对结果。',
  storage: '扩展无法读写本机记录。操作可能已生效，请先核对 Chrome 和整理历史，避免重复操作。',
  full: '保护规则已达 100 条上限，请先解除不再需要的规则。',
  offline: '扩展已断开，请在目标资料中重新连接。',
  busy: '上次操作尚未结束，请稍后再试。',
  timeout: '扩展响应超时。结果未知，请先核对 Chrome，避免重复操作。',
  port_closed: '无法连接本机端口，请检查代理服务和端口。未自动切换到直连。',
  hidden: '窗口已收起，请重新核对当前资料。',
  conflict: '发现已有连接或注册冲突，请核对本机连接器与扩展。',
  cancelled: '已取消操作。',
  host_missing: '找不到本机连接器。请完整解压发布包，再从原目录注册。',
}

function knownError(error: unknown): error is keyof typeof errors {
  return typeof error === 'string' && Object.hasOwn(errors, error)
}

export function message(error: unknown) {
  return knownError(error) ? errors[error] : '操作结果未知，请在 Chrome 中核对。'
}

export const completed: Record<ChromeAction['kind'], string> = {
  setProxy: '设置已更新，连接待验证。请用新请求核对，已有连接可能继续沿用原路径。',
  refresh: '已刷新资料。', disconnect: '已断开资料，Chrome 代理设置保持不变。',
  newWindow: '已在当前资料中新建普通窗口。', focusWindow: '已前往窗口。', activateTab: '已前往标签页。',
  moveTab: '已移动标签页。', pinTab: '已固定标签页。', unpinTab: '已取消固定。',
  discardTab: '标签页已休眠。', closeTab: '已关闭标签页。', groupTabs: '已在当前窗口新建标签组。',
  classifyTabs: '已按站点新建标签组。请核对组名和成员。',
  closeDuplicates: '已关闭选中的重复页。请在 Chrome 中核对保留页。',
  discardIdle: '所选闲置页已休眠。再次访问时会重新加载。',
  protectPage: '已添加页面保护，可在「保护规则」中管理。',
  protectSite: '已添加站点保护，可在「保护规则」中管理。',
  removeRule: '已解除这条保护规则。',
  clearHistory: '已清空本资料的整理历史。',
  restore: '已执行恢复，请在 Chrome 中核对结果。',
}

// Reads are scoped to one visible visit. An older read cannot supersede a command's result.
export function useChrome(visible: () => boolean, onBusy: (value: boolean) => void) {
  const status = shallowRef<ChromeStatus>()
  const busy = ref(false)
  const readError = ref('')
  const error = ref('')
  const notice = ref('')
  let generation = 0
  let timer: number | undefined

  async function read(token: number) {
    try {
      const next = await invoke<ChromeStatus>('chrome_status')
      if (generation !== token) return
      const prior = status.value
      if (next.damaged && !prior?.damaged) notice.value = ''
      // The scheduler can report a skipped or empty round with no change to Chrome.
      if (!prior || prior.registered !== next.registered || prior.damaged !== next.damaged || prior.listening !== next.listening
        || prior.schedule?.token !== next.schedule?.token || prior.schedule?.running !== next.schedule?.running
        || prior.schedule?.lastAt !== next.schedule?.lastAt || prior.schedule?.reviewAt !== next.schedule?.reviewAt
        || prior.schedule?.nextAt !== next.schedule?.nextAt || prior.schedule?.review.length !== next.schedule?.review.length
        || prior.profiles.length !== next.profiles.length || next.profiles.some((item, index) =>
          prior.profiles[index].session !== item.session || prior.profiles[index].revision !== item.revision)) {
        status.value = next
      }
      readError.value = ''
    } catch (failure) {
      if (generation !== token) return
      status.value = undefined
      notice.value = ''
      if (failure === 'hidden') {
        generation++
        readError.value = message(failure)
      } else readError.value = '暂时无法读取连接状态，正在重试。'
    } finally {
      if (generation === token) timer = window.setTimeout(() => read(token), 1500)
    }
  }

  watch(visible, (shown, _, cleanup) => {
    if (!shown) return
    void read(++generation)
    cleanup(() => {
      generation++
      window.clearTimeout(timer)
      status.value = undefined
      readError.value = error.value = notice.value = ''
    })
  }, { immediate: true })

  async function run(command: 'chrome_registration' | 'chrome_link' | 'chrome_action' | 'chrome_schedule',
    args: Record<string, unknown>, success: string): Promise<'done' | 'unknown' | keyof typeof errors> {
    if (!visible() || !status.value || busy.value) return 'cancelled'
    const token = ++generation
    window.clearTimeout(timer)
    busy.value = true
    onBusy(true)
    error.value = notice.value = ''
    try {
      await invoke(command, args)
      if (generation === token) notice.value = success
      return 'done'
    } catch (failure) {
      if (generation === token) error.value = message(failure)
      return knownError(failure) ? failure : 'unknown'
    } finally {
      if (generation === token) await read(token)
      busy.value = false
      onBusy(false)
    }
  }
  return { status, busy, readError, error, notice, run }
}
