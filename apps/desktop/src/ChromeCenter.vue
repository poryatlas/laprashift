<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import {
  Activity, AppWindow, ArrowUpRight, CircleAlert, Clock3, Copy, FolderOpen, FolderPlus, Layers, Link2, PanelsTopLeft,
  Plus, RefreshCw, Search, Unplug,
} from '@lucide/vue'
import { invoke } from '@tauri-apps/api/core'
import ChromeEnvironments from './ChromeEnvironments.vue'
import ChromeMemory from './ChromeMemory.vue'
import ChromeOrganizer from './ChromeOrganizer.vue'
import ChromeRecords from './ChromeRecords.vue'
import ChromeSchedule from './ChromeSchedule.vue'
import AiTabs from './AiTabs.vue'
import {
  completed, groupable, proxyName, tabState, useChrome, validGroup,
  type ChromeAction, type ChromeCommand, type ChromeTab, type ChromeWindow, type OrganizerCommand, type Profile,
  type ProtectionRule, type ProxyChoice, type RecordCommand, type ScheduleAction, type ScheduleChange,
} from './chrome'
import { canProtect, entryKinds, entryResults, recentHistory, recordTime, ruleLimit, ruleMatches } from './chromeOrganizer'
import { parsePort, type Endpoint } from './preferences'

const props = defineProps<{ visible: boolean, endpoints: Endpoint[], scheduleActive?: boolean }>()
const emit = defineEmits<{ busy: [value: boolean], ai: [], schedule: [token: number | null] }>()
const sections = [
  { key: 'environments', title: '独立环境', icon: PanelsTopLeft },
  { key: 'memory', title: '资源监控', icon: Activity },
  { key: 'windows', title: '窗口与代理', icon: AppWindow },
  { key: 'tabs', title: '分类与标签', icon: Layers },
  { key: 'schedule', title: '定时整理', icon: Clock3 },
  { key: 'connect', title: '连接与权限', icon: Link2 },
] as const
const page = ref<typeof sections[number]['key']>('environments')
const enhanced = computed(() => page.value !== 'environments' && page.value !== 'memory')
// An existing schedule must remain stoppable. Otherwise basic use needs no profile snapshots.
const usingExtension = ref(false)
watch(page, view => {
  usingExtension.value = enhanced.value || (view === 'memory' && profiles.value.length > 0)
})
const { status, busy: extensionBusy, readError, error, notice, run } = useChrome(
  () => props.visible && (usingExtension.value || !!props.scheduleActive), value => emit('busy', value))
const environmentBusy = ref(false)
function setEnvironmentBusy(value: boolean) {
  environmentBusy.value = value
  emit('busy', value)
}
const busy = computed(() => extensionBusy.value || environmentBusy.value)
const profiles = computed(() => status.value?.profiles ?? [])
const showGuide = computed(() => page.value === 'connect' || (enhanced.value && !profiles.value.length))
const canStart = computed(() => status.value?.registered && !status.value.damaged)
const installing = ref(false)
const extensionPath = ref('')
const pathResult = ref('')
const pathBusy = ref(false)
let pathVisit = 0
watch([showGuide, installing, () => props.visible], () => {
  pathVisit++
  extensionPath.value = pathResult.value = ''
})
onBeforeUnmount(() => { pathVisit++ })
async function locateExtension(open: boolean) {
  if (!props.visible || !installing.value || !showGuide.value || pathBusy.value) return
  const visit = pathVisit
  pathBusy.value = true
  extensionPath.value = pathResult.value = ''
  try {
    const path = await invoke<string>('chrome_extension_path', { open })
    if (visit !== pathVisit) return
    if (open) pathResult.value = '已打开扩展文件夹。'
    else {
      try {
        await navigator.clipboard.writeText(path)
        if (visit === pathVisit) pathResult.value = '已复制目录路径。'
      } catch {
        if (visit !== pathVisit) return
        extensionPath.value = path
        pathResult.value = '无法自动复制，请选中下方目录路径后复制。'
      }
    }
  } catch (failure) {
    if (visit !== pathVisit) return
    pathResult.value = failure === 'extension_open_failed'
      ? '无法打开扩展文件夹，请复制目录路径。'
      : '未找到与本版本匹配的扩展。请完整解压同一版本的发布包后重试。'
  } finally {
    pathBusy.value = false
  }
}
function toggleLink() {
  if (!status.value || (!status.value.listening && !canStart.value)) return
  const enabled = !status.value.listening
  void run('chrome_link', { enabled }, enabled ? '请在 Chrome 扩展中连接。' : '已停止接收。')
}
const session = ref<number>()
const profile = computed(() => profiles.value.find(item => item.session === session.value))
const windowId = ref<number>()
const current = computed(() => profile.value?.windows.find(win => win.id === windowId.value))
const schedule = computed(() => status.value?.schedule)
const owner = computed(() => profiles.value.find(item => item.session === schedule.value?.options.session))
const inScope = computed(() => !!schedule.value && session.value === schedule.value.options.session
  && windowId.value === schedule.value.options.windowId)
function showSchedule() {
  if (!schedule.value || !owner.value || busy.value) return
  session.value = owner.value.session
  windowId.value = schedule.value.options.windowId
  page.value = 'schedule'
}
function changeSchedule(change: ScheduleChange) {
  if (busy.value || !props.visible) return
  resetSelection()
  const messages = {
    start: '已开启本次连接的定时整理。',
    review: '已根据最新快照重新核对清单，未执行任何标签操作。',
    stop: '已停止定时整理。已发出的操作仍可能完成。',
  }
  void run('chrome_schedule', { change }, messages[change.kind])
}
interface ScheduleProof { token: number, lastAt: number | null, reviewAt: number }
function canSubmitScheduled(command: ChromeAction | ScheduleAction, proof: ScheduleProof) {
  const plan = schedule.value
  if (!inScope.value || !plan || plan.running || !plan.nextAt || plan.token !== proof.token
    || plan.lastAt !== proof.lastAt || plan.reviewAt !== proof.reviewAt || page.value !== 'schedule'
    || !profile.value?.tabsEnabled || command.revision !== profile.value.revision
    || (command.kind !== 'discardIdle' && command.kind !== 'closeDuplicates')) return false
  return command.tabIds.length > 0 && plan.review.some(item => item.windowId === command.windowId
    && item.revision === command.revision && command.tabIds.every(id => item.tabIds.includes(id))
    && ((item.kind === 'closeDuplicates' && command.kind === item.kind && item.keepTabId === command.keepTabId)
      || (item.kind === 'discardIdle' && command.kind === item.kind && item.idleMinutes === command.idleMinutes)))
}
function reviewScheduled(command: ScheduleAction) {
  if (!schedule.value?.reviewAt || command.kind === 'classifyTabs') return
  const { token, lastAt, reviewAt } = schedule.value
  const proof = { token, lastAt, reviewAt }
  if (!canSubmitScheduled(command, proof)) return
  const { tabIds, windowId } = command
  if (command.kind === 'closeDuplicates') {
    review({ kind: command.kind, windowId, tabIds, keepTabId: command.keepTabId },
      '确认关闭重复页', '关闭选中的 ' + tabIds.length + ' 个重复页？', Infinity, proof)
  } else {
    review({ kind: command.kind, windowId, tabIds, idleMinutes: command.idleMinutes },
      '确认休眠', '休眠 ' + tabIds.length + ' 个闲置至少 ' + command.idleMinutes + ' 分钟的标签页？', Infinity, proof)
  }
}
const attempts = ref<{ session: number, id: string }[]>([])
const attempted = computed(() => new Set(attempts.value.filter(item => item.session === session.value).map(item => item.id)))
const allWindows = computed(() => profiles.value.flatMap(item => item.windows))
const authorized = computed(() => profiles.value.filter(item => item.tabsEnabled))
const tabScope = computed(() => authorized.value.map(item => item.session).sort((a, b) => a - b).join(','))
const allTabs = computed(() => authorized.value.length
  ? authorized.value.flatMap(item => item.windows.flatMap(win => win.tabs)) : undefined)

function normalize(text: string) {
  return text.normalize('NFKC').trim().toLowerCase()
}
const profileSearch = ref('')
const visibleProfiles = computed(() => {
  const query = normalize(profileSearch.value)
  return profiles.value.filter(item => normalize(item.alias).includes(query))
})
function profileCounts(item: Profile) {
  const pages = item.tabsEnabled ? item.windows.reduce((sum, win) => sum + win.tabs.length, 0) + ' 页' : '未授权标签管理'
  return item.windows.length + ' 窗 · ' + pages
}
const windowNames = computed(() => new Map(profile.value?.windows.map((win, index) => [win.id, '窗口 ' + (index + 1)])))
function windowName(win: ChromeWindow) {
  return windowNames.value.get(win.id)
}
function windowTitle(win: ChromeWindow) {
  return profile.value?.tabsEnabled ? win.tabs.find(tab => tab.active)?.title || '' : ''
}
// Only remember a window while its original connection and the panel are live.
const lastWindow = new Map<number, number>()
function chooseProfile(item: Profile) {
  profileSearch.value = ''
  session.value = item.session
  windowId.value = lastWindow.get(item.session) ?? (item.windows.find(win => win.focused) ?? item.windows[0])?.id
}
watch(status, next => {
  if (next) emit('schedule', next.schedule?.token ?? null)
  if (next?.profiles.length && !showGuide.value) installing.value = false
  for (const [id, win] of lastWindow) {
    if (!next?.profiles.find(item => item.session === id)?.windows.some(item => item.id === win)) lastWindow.delete(id)
  }
  if (!profile.value || profiles.value.length < 2) profileSearch.value = ''
  // A timed-out restoration may have succeeded even if the latest snapshot is stale.
  if (next && attempts.value.length) {
    attempts.value = attempts.value.filter(attempt => next.profiles.find(item => item.session === attempt.session)
      ?.organizer?.history.some(entry => entry.id === attempt.id && entry.expiresAt))
  }
  // Default only on the first selection. A missing snapshot must never redirect
  // the next action to the first profile in a refreshed list.
  if (session.value === undefined && next?.profiles.length) {
    chooseProfile(next.profiles[0])
  } else if (!profile.value) {
    windowId.value = undefined
    portText.value = ''
    mode.value = 'local'
  } else if (!current.value) {
    chooseProfile(profile.value)
  }
})
watch(schedule, () => {
  const draft = pending.value
  if (draft?.proof && !canSubmitScheduled(draft.action, draft.proof)) expireReview()
  if (inScope.value && schedule.value?.options.group) organizing.value = false
})

const control = {
  ours: '由 LapraShift 控制', available: '扩展尚未接管',
  other: '由其他扩展控制。为防止停用它后旧设置重新生效，可在 LapraShift 扩展弹窗清除本扩展的旧设置。',
  policy: '由组织策略控制，无法切换。',
}
const canSwitch = computed(() => ['ours', 'available'].includes(profile.value?.proxy.control ?? ''))
const editing = ref(false)
const mode = ref<ProxyChoice>('local')
const portText = ref('')
const port = computed(() => parsePort(portText.value))
const unchanged = computed(() => {
  const proxy = profile.value?.proxy
  return proxy?.control === 'ours' && mode.value === proxy.mode && (mode.value !== 'local' || port.value === proxy.port)
})
const targetProxy = computed(() => ({
  local: '本机代理 · 127.0.0.1:' + port.value, direct: 'Chrome 直连', release: '交还控制',
})[mode.value])
const portField = ref<HTMLInputElement>()
function editProxy() {
  if (!canSwitch.value || busy.value) return
  mode.value = 'local'
  portText.value = String(profile.value?.proxy.port ?? props.endpoints[0]?.port ?? 10808)
  editing.value = true
  void nextTick(() => portField.value?.focus())
}
function previewProxy() {
  if (!canSwitch.value || !editing.value || unchanged.value || (mode.value === 'local' && !port.value)) return
  if (mode.value === 'release' && profile.value?.proxy.control !== 'ours') return
  review({ kind: 'setProxy', mode: mode.value, ...(mode.value === 'local' ? { port: port.value! } : {}) },
    '确认切换', proxyName(profile.value!.proxy) + ' → ' + targetProxy.value)
}

const search = ref('')
const windowSearch = ref('')
const filter = ref('all')
const organizing = ref(false)
const smart = ref(false)
const selected = ref<number[]>([])
const selectedIds = computed(() => new Set(selected.value))
const expanded = ref<number>()
const moveTo = ref<number>()
const groupName = ref('')
function includesTerms(tab: ChromeTab, terms: string[]) {
  const text = normalize(tab.title + ' ' + tab.host)
  return terms.every(term => text.includes(term))
}
const windows = computed(() => {
  const query = profile.value?.tabsEnabled && normalize(windowSearch.value)
  const terms = query ? query.split(/\s+/) : []
  return profile.value?.windows.flatMap(win => {
    const hits = terms.length ? win.tabs.filter(tab => includesTerms(tab, terms)) : undefined
    return hits?.length === 0 ? [] : [{ win, hits }]
  }) ?? []
})
function viewTabs(win: ChromeWindow) {
  if (busy.value || pending.value || page.value !== 'windows' || !profile.value?.tabsEnabled || !profile.value.windows.includes(win)) return
  windowId.value = win.id
  page.value = 'tabs'
  search.value = windowSearch.value
}
function clearFilters() {
  search.value = ''
  filter.value = 'all'
}
const matches = computed(() => {
  const query = normalize(search.value)
  if (!query && filter.value === 'all') return current.value?.tabs ?? []
  const terms = query.split(/\s+/)
  return current.value?.tabs.filter(tab => {
    if (filter.value === 'eligible' && !groupable(tab)) return false
    if (filter.value === 'protected' && !tab.protection) return false
    if (filter.value === 'grouped' && !tab.grouped) return false
    if (filter.value === 'discarded' && !tab.discarded) return false
    if (filter.value === 'pinned' && !tab.pinned) return false
    if (filter.value === 'audible' && !tab.audible) return false
    if (filter.value === 'active' && !tab.active) return false
    return !query || includesTerms(tab, terms)
  }) ?? []
})
const eligible = computed(() => matches.value.filter(groupable))
const pageSize = 50
const tabPage = ref(0)
const pageCount = computed(() => Math.ceil(matches.value.length / pageSize))
const displayedTabs = computed(() => matches.value.slice(tabPage.value * pageSize, (tabPage.value + 1) * pageSize))
const destinations = computed(() => profile.value?.windows.filter(win => win.id !== windowId.value) ?? [])
function expand(id: number) {
  expanded.value = expanded.value === id ? undefined : id
  moveTo.value = destinations.value[0]?.id
}
function previewMove(tabId: number) {
  const target = destinations.value.find(win => win.id === moveTo.value)
  if (!current.value || !target) return
  review({ kind: 'moveTab', windowId: current.value.id, tabIds: [tabId], targetWindowId: target.id },
    '确认移动', '移到同资料的' + windowName(target) + '？')
}
function reviewGroup(tabs: ChromeTab[], name: string) {
  if (!current.value || !profile.value?.tabsEnabled || !props.visible || busy.value || pending.value) return
  groupName.value = name
  review({ kind: 'groupTabs', windowId: current.value.id, tabIds: tabs.map(tab => tab.id), name: '' },
    '确认分组', '给 ' + tabs.length + ' 个标签新建分组')
}
function group() {
  const tabs = eligible.value.filter(tab => selectedIds.value.has(tab.id))
  if (tabs.length < 2 || tabs.length > 50 || tabs.length !== selected.value.length) return
  const host = tabs[0].host
  reviewGroup(tabs, tabs.every(tab => tab.host === host) && validGroup(host) ? host : '')
}

function reviewAiGroup(name: string, tabIds: number[]) {
  if (!smart.value || tabIds.length < 2 || tabIds.length > 30 || !validGroup(name)) return
  const ids = new Set(tabIds)
  const tabs = eligible.value.filter(tab => !tab.active && ids.has(tab.id))
  if (tabs.length !== tabIds.length) return
  reviewGroup(tabs, name)
}

function previewProtection(tab: ChromeTab, scope: ProtectionRule['scope']) {
  if (!current.value || !profile.value?.tabsEnabled || !canProtect(tab, scope, profile.value.organizer)) return
  const page = scope === 'page'
  review({ kind: page ? 'protectPage' : 'protectSite', windowId: current.value.id, tabIds: [tab.id] },
    '确认保护', page ? '保护与此页完整网址相同的页面？' : '保护主机名完全相同的所有页面？')
}

function reviewRecord(command: RecordCommand) {
  const data = profile.value?.organizer
  if (!profile.value?.tabsEnabled || !data) return
  if (command.kind === 'removeRule') {
    if (data.rules.some(rule => rule.id === command.entryId)) review(command, '确认解除', '解除这条保护规则？')
    return
  }
  const history = recentHistory(data.history, Date.now())
  if (command.kind === 'clearHistory') {
    if (history.length) review(command, '确认清空', '清空本资料的全部整理历史？')
    return
  }
  const entry = history.find(item => item.id === command.entryId)
  if (!entry?.expiresAt || entry.expiresAt <= Date.now() || attempted.value.has(entry.id)) {
    notice.value = '本次恢复已失效或已提交，请在 Chrome 中核对结果。'
    return
  }
  review(command, '确认恢复', '尝试恢复「' + entryKinds[entry.kind] + '」处理的页面？', entry.expiresAt)
}

function reviewSuggestion(command: OrganizerCommand) {
  if (!organizing.value || command.windowId !== current.value?.id || !profile.value?.tabsEnabled) return
  const count = command.tabIds.length
  if (command.kind === 'classifyTabs') {
    review(command, '确认分组', '将 ' + count + ' 页加入新组「' + command.name + '」？')
  } else if (command.kind === 'closeDuplicates') {
    review(command, '确认关闭重复页', '关闭选中的 ' + count + ' 个重复页？')
  } else {
    review(command, '确认休眠', '休眠 ' + count + ' 个闲置至少 ' + command.idleMinutes + ' 分钟的标签页？')
  }
}
const pending = shallowRef<{ action: ChromeAction, button: string, summary: string, until: number, proof?: ScheduleProof }>()
const moveTarget = computed(() => {
  const action = pending.value?.action
  if (action?.kind === 'moveTab') return destinations.value.find(win => win.id === action.targetWindowId)
})
const pendingRule = computed(() => {
  const action = pending.value?.action
  if (action?.kind === 'removeRule') return profile.value?.organizer?.rules.find(rule => rule.id === action.entryId)
})
const pendingEntry = computed(() => {
  const action = pending.value?.action
  if (action?.kind === 'restore') return profile.value?.organizer?.history.find(entry => entry.id === action.entryId)
})
const pendingTabs = computed(() => {
  const action = pending.value?.action
  if (!action || !('tabIds' in action)) return []
  const ids = new Set(action.tabIds)
  const rows: { tab: ChromeTab, position: number }[] = []
  current.value?.tabs.forEach((tab, index) => {
    if (ids.has(tab.id)) rows.push({ tab, position: index + 1 })
  })
  return rows
})
const keeper = computed(() => {
  const action = pending.value?.action
  if (action?.kind === 'closeDuplicates') return current.value?.tabs.find(tab => tab.id === action.keepTabId)
})
const reviewHeading = ref<HTMLElement>()
const reviewButton = ref<HTMLButtonElement>()
let returnTo: HTMLElement | null
let expiry: number | undefined
function cancelReview(restore = true) {
  window.clearTimeout(expiry)
  pending.value = undefined
  groupName.value = ''
  const previous = returnTo
  returnTo = null
  if (restore) void nextTick(() => previous?.focus())
}
onBeforeUnmount(() => window.clearTimeout(expiry))

function resetSelection() {
  smart.value = false
  selected.value = []
  expanded.value = moveTo.value = undefined
  cancelReview(false)
}
watch([search, filter, organizing], () => {
  tabPage.value = 0
  resetSelection()
}, { flush: 'sync' })
watch([page, session, windowId, () => profile.value?.revision], ([view, id, win], [oldView, oldId, oldWin]) => {
  if (id !== undefined && win !== undefined && current.value) lastWindow.set(id, win)
  const sameScope = !!profile.value && view === oldView && id === oldId && win === oldWin
  const invalidated = !!pending.value || selected.value.length > 0 || organizing.value || smart.value
  organizing.value = false
  tabPage.value = 0
  resetSelection()
  if (!sameScope || !canSwitch.value || (mode.value === 'release' && profile.value?.proxy.control !== 'ours')) {
    editing.value = false
  }
  if (!sameScope) {
    // A window result can carry its query into the same profile's tab list.
    if (id !== oldId || oldView !== 'windows' || view !== 'tabs') clearFilters()
    windowSearch.value = ''
    profileSearch.value = ''
    if (!busy.value) error.value = notice.value = ''
  }
  if (!busy.value && invalidated && props.visible && status.value && view === oldView) {
    notice.value = '范围或资料状态已变化，原选择和确认已取消。'
  }
})

function review(command: ChromeCommand, button: string, summary: string, deadline = Infinity, proof?: ScheduleProof) {
  if (busy.value || !profile.value || pending.value) return
  smart.value = false
  const { session, revision } = profile.value
  const now = Date.now()
  const until = Math.min(now + 60_000, deadline)
  pending.value = { action: { ...command, session, revision }, button, summary, until, proof }
  error.value = notice.value = ''
  returnTo = document.activeElement as HTMLElement | null
  void nextTick(() => reviewHeading.value?.focus())
  expiry = window.setTimeout(expireReview, until - now)
}
function expireReview() {
  cancelReview()
  notice.value = '确认已过期，请重新核对。'
}
function confirmReview(event: MouseEvent) {
  const draft = pending.value
  if (!draft || busy.value || event.currentTarget !== reviewButton.value) return
  const action = draft.action
  if (Date.now() >= draft.until || profile.value?.session !== action.session
    || profile.value.revision !== action.revision) return expireReview()
  if ('windowId' in action && action.windowId !== current.value?.id) return expireReview()
  if (action.kind === 'moveTab' && !moveTarget.value) return expireReview()
  if (action.kind === 'groupTabs') {
    if (!validGroup(groupName.value)) return
    action.name = groupName.value.trim()
  }
  if (action.kind === 'restore' && (!pendingEntry.value?.expiresAt || attempted.value.has(action.entryId))) {
    return expireReview()
  }
  if (draft.proof) {
    if (!canSubmitScheduled(action, draft.proof)) return expireReview()
    resetSelection()
    void run('chrome_schedule', { change: { kind: 'submit', proof: draft.proof, action } }, completed[action.kind])
    return
  }
  submit(action)
}
async function submit(command: ChromeCommand) {
  if (!profile.value || busy.value || !props.visible) return
  const { session, revision } = profile.value
  const action: ChromeAction = { ...command, session, revision }
  if (action.kind === 'restore') attempts.value.push({ session, id: action.entryId })
  resetSelection()
  organizing.value = false
  editing.value = false
  const result = await run('chrome_action', { action }, completed[action.kind])
  if (action.kind !== 'restore') return
  // A stale revision can be rejected before restoration or during its checks.
  // The refreshed entry alone determines if the extension still offers recovery.
  if (['busy', 'stale', 'hidden', 'cancelled', 'blocked', 'invalid'].includes(result)) {
    attempts.value = attempts.value.filter(item => item.session !== session || item.id !== action.entryId)
    if (result === 'stale' && profile.value?.session === session
      && !profile.value.organizer?.history.some(entry => entry.id === action.entryId && entry.expiresAt)) {
      error.value = '资料、窗口或标签已变化，本次恢复已失效。请核对 Chrome 和整理历史。'
    }
  }
}
</script>

<template>
  <section class="chrome" aria-label="Chrome 管理" @keydown.esc="pending ? cancelReview() : editing = false">
    <nav class="sections line" aria-label="Chrome 管理功能">
      <button v-for="item in sections" :key="item.key" :id="'chrome-' + item.key" type="button"
        :aria-pressed="page === item.key" :disabled="busy" @click="page = item.key">
        <component :is="item.icon" :size="15" aria-hidden="true" />{{ item.title }}
      </button>
      <small v-if="enhanced && status" class="connection" :class="{ open: profiles.length }">
        {{ profiles.length ? profiles.length + ' 份资料已连接' : '未连接' }}
      </small>
    </nav>
    <div v-if="schedule && (page !== 'schedule' || !inScope)" class="line schedule-summary">
      <Clock3 :size="16" aria-hidden="true" />
      <p class="grow"><bdi>{{ owner?.alias }}</bdi> · 定时整理{{ schedule.nextAt ? '已开启' : '已暂停' }}
        <template v-if="schedule.review.length"> · {{ schedule.review.length }} 批待核对</template>
      </p>
      <button type="button" :disabled="busy" @click="showSchedule">查看计划</button>
      <button type="button" :disabled="busy" @click="changeSchedule({kind: 'stop', token: schedule.token})">停止计划</button>
    </div>
    <div v-if="enhanced && status?.damaged" class="line repair" role="alert">
      <CircleAlert :size="16" aria-hidden="true" />
      <p class="grow">本目录的连接器已注册，但文件缺失或损坏。{{ status.listening ? '请先停止接收。' : '' }}可移除注册，完整解压发布包后重新注册。</p>
      <button v-if="!showGuide" type="button" :disabled="busy" @click="page = 'connect'">管理连接器</button>
    </div>
    <p v-if="(enhanced && readError) || error" class="error" role="alert">
      <CircleAlert :size="16" aria-hidden="true" />{{ readError || error }}
    </p>
    <p v-else-if="extensionBusy || notice" role="status" class="notice">{{ extensionBusy ? '正在处理，请稍候…' : notice }}</p>

    <ChromeEnvironments v-if="page === 'environments'" :visible="visible" :endpoints="endpoints"
      :disabled="extensionBusy" @busy="setEnvironmentBusy" @connect="page = 'windows'" @memory="page = 'memory'" />
    <ChromeMemory v-else-if="page === 'memory'" :visible="visible && page === 'memory'"
      :window-count="allWindows.length" :tab-scope="tabScope" :tab-count="allTabs?.length ?? -1"
      :discarded-count="allTabs?.filter(tab => tab.discarded).length ?? -1" @ai="emit('ai')" />
    <p v-else-if="!status && !readError" role="status">{{ visible ? '正在检查本机连接…' : '窗口已收起' }}</p>
    <section v-else-if="status && showGuide" class="card guide">
      <div class="line">
        <h2 class="grow">{{ profiles.length ? '连接与权限' : '连接现有 Chrome 资料' }}</h2>
        <button v-if="profiles.length" type="button" :disabled="busy" @click="page = 'windows'">查看窗口</button>
        <button v-else type="button" :disabled="busy" @click="page = 'memory'">
          <Activity :size="15" aria-hidden="true" />仅查看整体资源
        </button>
      </div>
      <ul v-if="profiles.length" class="connected" aria-label="已连接资料及授权范围">
        <li v-for="item in profiles" :key="item.session">
          <bdi>{{ item.alias }}</bdi> · {{ item.tabsEnabled ? '窗口、代理、标签页与分组' : '仅窗口与代理' }}
        </li>
      </ul>
      <p>只在需要动态切换代理、管理窗口或整理标签时连接。每份资料只需安装一次，同一资料的多个窗口共用扩展。</p>
      <div class="line guide-choice">
        <button type="button" :aria-pressed="!installing" @click="installing = false">连接已有扩展</button>
        <button type="button" :aria-pressed="installing" @click="installing = true">安装扩展</button>
      </div>
      <p v-if="!profiles.length && !status.damaged" class="next-step">
        <template v-if="!status.registered && status.listening">本机注册已失效。请先停止接收，再重新注册连接器。</template>
        <template v-else-if="!status.registered">先注册本机连接器，再允许连接。注册不会安装扩展。</template>
        <template v-else-if="!status.listening">本机连接器已注册。点击「允许连接」后，在 Chrome 扩展中连接个人资料。</template>
        <template v-else>桌面端已就绪。在目标资料中打开 LapraShift 扩展，填写别名，按需勾选「管理标签页与分组」，再点击「连接桌面端」。</template>
      </p>
      <ol>
        <li class="line">
          <div class="grow">
            <strong>{{ status.damaged ? '修复本机连接器' : status.registered ? '本机连接器已注册' : '注册本机连接器' }}</strong>
            <p>完整解压发布包后，在当前位置运行桌面端。注册仅对当前 Windows 用户生效。</p>
          </div>
          <button type="button" id="chrome-register" :class="{ primary: !status.registered && !status.listening }"
            :disabled="busy || status.listening"
            @click="run('chrome_registration', { install: !status.registered }, status.registered ? '已移除注册。' : '连接器已注册。')">
            {{ status.registered ? '移除注册' : '注册连接器' }}
          </button>
        </li>
        <li class="line">
          <div class="grow">
            <strong>允许本次连接</strong>
            <p>退出桌面端后停止接收。停止接收将断开所有资料，之后可移除注册。</p>
          </div>
          <button type="button" id="chrome-link" :class="{ primary: canStart && !status.listening }"
            :disabled="busy || (!status.listening && !canStart)" @click="toggleLink">
            {{ status.listening ? '停止接收' : '允许连接' }}
          </button>
        </li>
        <li v-if="installing" class="line">
          <div class="grow">
            <strong>在 Chrome 中加载扩展</strong>
            <p>切换到目标资料，打开 <code>chrome://extensions</code>，开启开发者模式，选择「加载已解压的扩展程序」，指定发布包内的
              <code>chrome-extension</code> 文件夹。</p>
            <div class="line guide-choice">
              <button type="button" :disabled="busy || pathBusy" @click="locateExtension(true)">
                <FolderOpen :size="15" aria-hidden="true" />打开扩展文件夹
              </button>
              <button type="button" :disabled="busy || pathBusy" @click="locateExtension(false)">
                <Copy :size="15" aria-hidden="true" />复制目录路径
              </button>
            </div>
            <p v-if="pathResult" role="status">{{ pathResult }}</p>
            <input v-if="extensionPath" class="directory" readonly :value="extensionPath" aria-label="扩展目录路径"
              @focus="($event.target as HTMLInputElement).select()" />
          </div>
        </li>
        <li class="line">
          <div class="grow">
            <strong>逐份连接个人资料</strong>
            <p>打开扩展，为每份资料填写不同的别名，点击「连接桌面端」。只管理窗口和代理时无需勾选。管理标签页时请在连接前勾选并授权，桌面端才会收到标题和主机名。拒绝授权后仍可连接窗口。更改选择前请先断开。</p>
          </div>
        </li>
      </ol>
      <p class="notice">安装后默认不接管代理。断开连接或退出桌面端不会撤销代理设置，可随时在扩展中交还控制。</p>
    </section>

    <div v-else-if="status" class="columns">
      <aside>
        <h2>个人资料 · {{ profiles.length }}</h2>
        <label v-if="profiles.length > 1" class="search">
          <Search :size="15" aria-hidden="true" />
          <input id="chrome-profile-search" v-model="profileSearch" type="text" :disabled="busy"
            aria-label="筛选个人资料" placeholder="筛选资料别名" autocomplete="off" />
        </label>
        <div v-if="profileSearch" class="line profile-count">
          <small class="grow" role="status">{{ visibleProfiles.length ? '匹配 ' + visibleProfiles.length + ' 份' : '无匹配资料' }}</small>
          <button type="button" :disabled="busy" @click="profileSearch = ''">清除</button>
        </div>
        <div class="profiles">
          <button v-for="item in visibleProfiles" :key="item.session" type="button"
            :aria-pressed="session === item.session" :disabled="busy" @click="chooseProfile(item)">
            <span class="avatar" aria-hidden="true">{{ Array.from(item.alias)[0] }}</span>
            <span><bdi>{{ item.alias }}</bdi>
              <small>{{ profileCounts(item) }}</small>
              <small>{{ proxyName(item.proxy) }}</small>
            </span>
          </button>
        </div>
      </aside>
      <p v-if="!profile" role="status" class="notice">所选资料已断开，请在列表中重新选择。</p>
      <div v-else :key="profile.session" class="stack">
        <div class="line identity-line">
          <h2 class="grow"><bdi>{{ profile.alias }}</bdi></h2>
          <button type="button" :disabled="busy || !!pending" @click="submit({ kind: 'refresh' })">
            <RefreshCw :size="14" aria-hidden="true" />刷新
          </button>
          <button type="button" :disabled="busy || !!pending" @click="review({ kind: 'disconnect' }, '确认断开', '断开这份资料？')">
            <Unplug :size="14" aria-hidden="true" />断开
          </button>
        </div>
        <section v-if="pending" class="card stack review" aria-label="核对 Chrome 操作">
          <h2 ref="reviewHeading" tabindex="-1">{{ pending.summary }}</h2>
          <template v-if="pending.action.kind === 'setProxy'">
            <p>将更改「<bdi>{{ profile.alias }}</bdi>」的全部 {{ profile.windows.length }} 个普通窗口，今后新开的普通窗口也会沿用。不含无痕窗口。</p>
            <p v-if="pending.action.mode === 'local'">先检查本机端口。请使用 HTTP 或 mixed 入口，站点分流由代理服务决定。</p>
            <p v-if="pending.action.mode === 'direct'">Chrome 不使用显式代理，VPN 或 TUN 仍可能改变实际路径。</p>
            <p v-if="pending.action.mode === 'release'">仅清除本扩展设置，系统或其他来源仍可能指定代理。</p>
            <p class="notice">退出桌面端后设置仍可能保留。需要恢复时，可在扩展中交还控制。</p>
          </template>
          <template v-else-if="pending.action.kind === 'disconnect'">
            <p>将清除此资料的桌面列表。保留浏览器窗口、标签和代理设置，可在扩展中重新连接或交还控制。</p>
            <p v-if="schedule?.options.session === profile.session">此资料的定时整理将停止，重连后需重新开启。</p>
            <p v-if="profile.organizer" class="notice">扩展会保留保护规则和整理历史。断开后，本次连接的恢复信息会失效。</p>
          </template>
          <template v-else-if="pendingRule">
            <p><bdi>{{ profile.alias }}</bdi> · {{ pendingRule.scope === 'page' ? '页面' : '站点' }}保护 · <bdi>{{ pendingRule.host }}</bdi></p>
            <p>{{ recordTime.format(pendingRule.at) }} 添加 · #{{ pendingRule.id.slice(0, 8) }} · {{ ruleMatches(pendingRule, profile.windows) }}</p>
            <p class="notice">本资料所有普通窗口都会解除这条规则。仍匹配其他规则的页面将继续受保护。</p>
          </template>
          <template v-else-if="pending.action.kind === 'clearHistory'">
            <p>「<bdi>{{ profile.alias }}</bdi>」所有普通窗口的整理记录和恢复信息都将删除，无法撤销。</p>
            <p>清空历史不会改变现有的标签页、分组或保护规则。</p>
          </template>
          <template v-else-if="pendingEntry">
            <p><bdi>{{ profile.alias }}</bdi> · {{ recordTime.format(pendingEntry.at) }} · {{ entryResults[pendingEntry.status] }}
              · 整理完成 {{ pendingEntry.completed }} / {{ pendingEntry.requested }} 页 · #{{ pendingEntry.id.slice(0, 8) }}</p>
            <p v-if="pendingEntry.kind === 'closeTab' || pendingEntry.kind === 'closeDuplicates'">在原窗口后台重新打开已关闭的页面，会再次访问原地址。</p>
            <p v-else-if="pendingEntry.kind === 'discardTab' || pendingEntry.kind === 'discardIdle'">重新加载已休眠的页面，会再次访问原地址。</p>
            <p v-else>核对本次新建的分组，成员未变化时将标签页移出该组。</p>
            <p class="notice">无法恢复表单草稿和原页面状态。仅能尝试一次，失败或部分恢复后也无法重试。</p>
          </template>
          <template v-else-if="current">
            <p><bdi>{{ profile.alias }}</bdi> · {{ windowName(current) }} · 将处理 {{ pendingTabs.length }} 个标签页</p>
            <p v-if="moveTarget">移入{{ windowName(moveTarget) }} · 现有 {{ moveTarget.tabs.length }} 页
              <bdi v-if="windowTitle(moveTarget)"> · {{ windowTitle(moveTarget) }}</bdi>
            </p>
            <template v-if="keeper">
              <p>保留第 {{ current.tabs.indexOf(keeper) + 1 }} 页 · <bdi>{{ keeper.title || '无标题' }}</bdi> · <bdi>{{ keeper.host }}</bdi></p>
              <strong>以下页面将被关闭</strong>
            </template>
            <ul>
              <li v-for="{ tab, position } in pendingTabs" :key="tab.id" class="line">
                <bdi class="grow">{{ position }}. {{ tab.title || '无标题' }}</bdi><small><bdi>{{ tab.host }}</bdi></small>
              </li>
            </ul>
            <template v-if="pending.action.kind === 'groupTabs'">
              <label class="line">新组名称
                <input v-model="groupName" class="grow" autocomplete="off" placeholder="填写 1 至 24 个字符"
                  :aria-invalid="!!groupName && !validGroup(groupName)" />
              </label>
              <p v-if="groupName && !validGroup(groupName)" class="error">名称需为 1 至 24 个字符，不能含控制字符。</p>
            </template>
            <template v-if="pending.action.kind === 'protectPage' || pending.action.kind === 'protectSite'">
              <p v-if="pending.action.kind === 'protectPage'">扩展按完整网址精确匹配。地址摘要仅保留在此资料的本机扩展中。</p>
              <p v-else>保护 <bdi>{{ pendingTabs[0]?.tab.host }}</bdi> 下的所有页面，不含其他子域名。</p>
              <p class="notice">持续应用于本资料所有普通窗口。手动和自动整理时，LapraShift 都不会关闭、休眠或分组这些页面。仍可前往、固定或移动。</p>
            </template>
            <p v-if="pending.action.kind === 'closeTab'" class="notice">关闭后可能丢失未保存的内容。请先检查草稿、通话和下载。</p>
            <p v-if="pending.action.kind === 'closeDuplicates'" class="notice">完整网址相同，页面内容和草稿仍可能不同。请先保存草稿并核对通话和下载。</p>
            <p v-if="profile.organizer && (pending.action.kind === 'closeTab' || pending.action.kind === 'closeDuplicates')">
              误关后请在「整理历史」查看能否重开。扩展在本次连接内最多暂存原地址 10 分钟，无法恢复未保存的内容。
            </p>
            <p v-if="pending.action.kind === 'discardTab' || pending.action.kind === 'discardIdle'" class="notice">再次打开会重新加载，未保存的页面状态或草稿可能丢失。</p>
          </template>
          <div class="line">
            <button ref="reviewButton" type="button" id="confirm-chrome"
              :class="['closeTab', 'closeDuplicates', 'removeRule', 'clearHistory'].includes(pending.action.kind) ? 'danger' : 'primary'"
              :disabled="busy || (pending.action.kind === 'groupTabs' && !validGroup(groupName))"
              @click="confirmReview">{{ pending.button }}</button>
            <button type="button" @click="cancelReview()">取消</button>
            <small v-if="pendingEntry">请在 {{ recordTime.format(pending.until) }} 前确认，最长 60 秒</small>
            <small v-else>本次确认 60 秒内有效</small>
          </div>
        </section>
        <div v-show="!pending" class="stack">
          <template v-if="page === 'tabs' && profile.tabsEnabled">
            <ChromeRecords v-if="profile.organizer" :key="profile.session" :data="profile.organizer"
              :windows="profile.windows" :busy="busy" :attempted="attempted" @review="reviewRecord" />
            <small v-else>保护规则与整理历史暂不可用，请升级 Chrome 扩展后重新连接。</small>
          </template>
          <template v-if="page === 'windows'">
            <section class="card stack">
              <div class="line">
                <div class="grow">
                  <strong class="route">{{ proxyName(profile.proxy) }}</strong>
                  <p :class="{ error: !canSwitch }">
                    <template v-if="profile.proxy.mode === 'local'">127.0.0.1:{{ profile.proxy.port }} · </template>{{ control[profile.proxy.control] }}
                  </p>
                </div>
                <button v-if="!editing" type="button" id="change-proxy" class="primary" :disabled="!canSwitch || busy"
                  @click="editProxy">切换代理</button>
              </div>
              <form v-if="editing" class="stack proxy-form" @submit.prevent="previewProxy">
                <small v-if="profile.proxy.control === 'available'">切换前请先暂停其他代理扩展。Chrome 可能未显示优先级较低的扩展。</small>
                <div class="line">
                  <label><input v-model="mode" type="radio" name="mode" value="local" />本机代理</label>
                  <label><input v-model="mode" type="radio" name="mode" value="direct" />Chrome 直连</label>
                  <label v-if="profile.proxy.control === 'ours'">
                    <input v-model="mode" type="radio" name="mode" value="release" />交还控制
                  </label>
                </div>
                <template v-if="mode === 'local'">
                  <div class="line">
                    <label><code>127.0.0.1</code>
                      <input ref="portField" v-model="portText" class="port" aria-label="本机代理端口"
                        inputmode="numeric" autocomplete="off" :aria-invalid="!port" />
                    </label>
                    <select v-if="endpoints.length" aria-label="已保存的入口"
                      :value="endpoints.some(item => item.port === port) ? port : ''"
                      @change="portText = ($event.target as HTMLSelectElement).value">
                      <option value="" disabled>选择已保存的入口</option>
                      <option v-for="item in endpoints" :key="item.id" :value="item.port">{{ item.name }} · {{ item.port }}</option>
                    </select>
                  </div>
                  <p v-if="!port" class="error" role="alert">请输入 1 至 65535 之间的整数端口。</p>
                </template>
                <div class="line">
                  <button class="primary" :disabled="busy || unchanged || (mode === 'local' && !port)">核对影响范围</button>
                  <button type="button" @click="editing = false">取消</button>
                  <small v-if="unchanged">与当前设置相同</small>
                </div>
              </form>
            </section>
            <section class="card listing">
              <div class="line list-head">
                <h2 class="grow" aria-live="polite">普通窗口 · {{ windowSearch ? windows.length + ' / ' : '' }}{{ profile.windows.length }}</h2>
                <button type="button" :disabled="busy" @click="submit({ kind: 'newWindow' })">
                  <Plus :size="15" aria-hidden="true" />新建窗口
                </button>
              </div>
              <div v-if="profile.tabsEnabled && profile.windows.length" class="line row">
                <label class="grow search">
                  <Search :size="15" aria-hidden="true" />
                  <input id="chrome-window-search" v-model="windowSearch" type="search" :disabled="busy" aria-label="搜索本资料所有窗口的标签"
                    placeholder="在本资料所有窗口搜索标题或主机名" autocomplete="off" />
                </label>
                <button v-if="windowSearch" type="button" :disabled="busy" @click="windowSearch = ''">清除搜索</button>
              </div>
              <p v-if="!profile.windows.length" class="row">当前资料没有普通窗口。</p>
              <p v-else-if="!windows.length" class="row" role="status">此资料的普通窗口中没有匹配的标签页。</p>
              <div v-for="{ win, hits } in windows" :key="win.id" class="line row window-row">
                <AppWindow :size="20" aria-hidden="true" />
                <div class="grow">
                  <strong>{{ windowName(win) }}</strong>
                  <span v-if="win.focused" class="badge">当前</span>
                  <small v-if="hits" class="clip" :title="hits[0].title">
                    匹配 {{ hits.length }} / {{ win.tabs.length }} 页 · <bdi>{{ hits[0].title || hits[0].host || '无标题' }}</bdi>
                  </small>
                  <small v-else class="clip" :title="windowTitle(win)">
                    {{ profile.tabsEnabled ? win.tabs.length + ' 个标签页' : '未授权标签管理' }}
                    <bdi v-if="profile.tabsEnabled && windowTitle(win)"> · {{ windowTitle(win) }}</bdi>
                  </small>
                </div>
                <button type="button" :disabled="busy" :aria-label="'前往' + windowName(win)"
                  @click="submit({ kind: 'focusWindow', windowId: win.id })">
                  前往窗口<ArrowUpRight :size="14" aria-hidden="true" />
                </button>
                <button type="button" v-if="profile.tabsEnabled" :disabled="busy" :aria-label="'查看' + windowName(win) + '的标签'"
                  @click="viewTabs(win)">{{ hits ? '查看匹配' : '查看标签' }}</button>
              </div>
            </section>
            <p class="notice">同一份资料的普通窗口共用代理。需要不同入口时，可新建独立环境，或单独连接其他资料。</p>
          </template>

          <div v-else-if="!profile.tabsEnabled" class="line card">
            <p class="grow">当前资料未授权标签管理。请在扩展中断开，勾选「管理标签页与分组」后重新连接。</p>
            <button type="button" :disabled="busy" @click="page = 'connect'">查看连接步骤</button>
          </div>
          <div v-else-if="!current" class="line card">
            <p class="grow">当前资料暂无普通窗口。</p>
            <button type="button" :disabled="busy" @click="submit({ kind: 'newWindow' })">新建窗口</button>
          </div>
          <template v-else>
            <div class="line filters">
              <select v-model="windowId" aria-label="选择普通窗口" :disabled="busy">
                <option v-for="win in profile.windows" :key="win.id" :value="win.id">
                  {{ windowName(win) }} · {{ win.tabs.length }} 页{{ win.focused ? ' · 当前' : '' }}
                </option>
              </select>
              <template v-if="page === 'tabs'">
                <select v-if="!organizing" v-model="filter" aria-label="标签状态" :disabled="busy">
                  <option value="all">全部标签</option><option value="eligible">可分组</option>
                  <option value="grouped">已分组</option><option value="discarded">已休眠</option>
                  <option value="active">当前页</option><option value="pinned">已固定</option>
                  <option value="audible">播放声音</option>
                  <option v-if="profile.organizer" value="protected">规则保护中</option>
                </select>
                <label v-if="!organizing" class="grow search"><Search :size="15" aria-hidden="true" />
                  <input v-model="search" type="search" :disabled="busy" aria-label="搜索标签" placeholder="在本窗口搜索标题或主机名" autocomplete="off" />
                </label>
                <button v-if="!organizing && (search || filter !== 'all')" type="button" id="clear-tab-filters"
                  :disabled="busy" @click="clearFilters">清空筛选</button>
                <button v-if="!organizing" type="button" id="ai-tabs" :aria-pressed="smart" :disabled="busy"
                  @click="smart = !smart">{{ smart ? '返回手动管理' : 'AI 智能分类' }}</button>
                <button v-if="!smart" type="button" id="auto-organize" :aria-pressed="organizing"
                  :disabled="busy || (inScope && !!schedule?.options.group)"
                  @click="organizing = !organizing">{{ organizing ? '返回手动管理' : '自动整理' }}</button>
              </template>
            </div>
            <p v-if="page === 'tabs' && inScope && schedule?.options.group" class="notice">
              此窗口已设置定时分组。若要使用「自动整理」的本轮保护，请先停止计划。页面和站点保护仍然有效。
            </p>
            <template v-if="page === 'schedule'">
              <p v-if="!profile.organizer" class="notice">需使用支持保护规则与整理历史的扩展，请升级后重新连接。</p>
              <p v-else-if="schedule && !inScope" class="notice">同时只能开启一个计划。请先停止现有计划，再选择其他窗口。</p>
              <ChromeSchedule v-else-if="!pending && visible" :key="profile.session + '-' + current.id"
                :profile="profile" :current="current" :window-name="windowName(current) ?? '普通窗口'" :busy="busy"
                :active="schedule" @change="changeSchedule" @review="reviewScheduled" />
            </template>
            <ChromeOrganizer v-else-if="organizing" :current="current" :busy="busy" @review="reviewSuggestion" />
            <AiTabs v-else-if="smart && visible && !pending && !busy" :tabs="eligible" :initial="selected"
              @review="reviewAiGroup" @cancel="smart = false" @ai="emit('ai')" />
            <section v-else class="card listing">
              <div class="line list-head">
                <strong class="grow" aria-live="polite">{{ matches.length }} / {{ current.tabs.length }} 页 · 可分组 {{ eligible.length }} · 已选 {{ selected.length }}</strong>
                <button type="button" :disabled="busy || (!selected.length && (!eligible.length || eligible.length > 50))"
                  @click="selected = selected.length ? [] : eligible.map(tab => tab.id)">
                  {{ selected.length ? '清空选择' : '全选可分组页' }}
                </button>
                <button type="button" class="primary" id="group-tabs" :disabled="busy || selected.length < 2" @click="group">
                  <FolderPlus :size="15" aria-hidden="true" />新建分组
                </button>
              </div>
              <p class="hint">本窗口内勾选 2 至 50 页。更改筛选会清空选择。{{ eligible.length > 50 ? '请先缩小范围再全选。' : '' }}</p>
              <nav v-if="pageCount > 1" class="line row" aria-label="标签分页">
                <small class="grow" role="status">第 {{ tabPage + 1 }} / {{ pageCount }} 页 · 翻页保留勾选</small>
                <button type="button" :disabled="busy || !tabPage" @click="tabPage--">上一页</button>
                <button type="button" :disabled="busy || tabPage + 1 >= pageCount" @click="tabPage++">下一页</button>
              </nav>
              <p v-if="!matches.length" class="row">{{ current.tabs.length ? '没有匹配的标签页，请调整筛选。' : '此窗口暂无标签页。' }}</p>
              <div v-for="tab in displayedTabs" :key="tab.id" class="row tab" :class="{ checked: selectedIds.has(tab.id) }">
                <div class="line">
                  <label class="grow">
                    <input v-model="selected" type="checkbox" :value="tab.id" :aria-label="'选择' + (tab.title || '无标题')"
                      :disabled="busy || !groupable(tab) || (selected.length >= 50 && !selectedIds.has(tab.id))" />
                    <span class="grow">
                      <bdi class="clip" :title="tab.title">{{ tab.title || '无标题' }}</bdi>
                      <small>第 {{ current.tabs.indexOf(tab) + 1 }} 页 · <bdi>{{ tab.host || '非普通网页' }}</bdi>
                        <span v-if="tabState(tab)" class="badge">{{ tabState(tab) }}</span>
                      </small>
                    </span>
                  </label>
                  <button type="button" :disabled="busy" :aria-label="'前往' + (tab.title || '无标题')"
                    @click="submit({ kind: 'activateTab', windowId: current.id, tabIds: [tab.id] })">前往</button>
                  <button v-if="tab.host" type="button" :disabled="busy" :aria-expanded="expanded === tab.id"
                    :aria-label="'管理' + (tab.title || '无标题')" @click="expand(tab.id)">
                    {{ expanded === tab.id ? '收起' : '管理' }}
                  </button>
                </div>
                <div v-if="expanded === tab.id" class="stack manage">
                  <div class="line">
                    <button type="button" :disabled="busy || tab.grouped"
                      @click="submit({ kind: tab.pinned ? 'unpinTab' : 'pinTab', windowId: current.id, tabIds: [tab.id] })">
                      {{ tab.pinned ? '取消固定' : '固定' }}
                    </button>
                    <button type="button" :disabled="busy || !!tab.protection || !tab.canDiscard"
                      @click="review({ kind: 'discardTab', windowId: current.id, tabIds: [tab.id] }, '确认休眠', '休眠这个标签页？')">休眠</button>
                    <button type="button" class="danger" :disabled="busy || !!tab.protection || !tab.canClose || current.tabs.length <= 1"
                      @click="review({ kind: 'closeTab', windowId: current.id, tabIds: [tab.id] }, '确认关闭', '关闭这个标签页？')">关闭标签</button>
                    <template v-if="destinations.length && !tab.pinned && !tab.grouped && current.tabs.length > 1">
                      <select v-model="moveTo" aria-label="移到同资料窗口" :disabled="busy">
                        <option v-for="win in destinations" :key="win.id" :value="win.id" :title="windowTitle(win)">
                          {{ windowName(win) }} · {{ win.tabs.length }} 页{{ win.focused ? ' · 当前' : '' }}
                        </option>
                      </select>
                      <button type="button" :disabled="busy || moveTo === undefined" @click="previewMove(tab.id)">
                        移动到此窗口
                      </button>
                    </template>
                  </div>
                  <div v-if="profile.organizer" class="line">
                    <button type="button" class="protect-page" :disabled="busy || !canProtect(tab, 'page', profile.organizer)"
                      @click="previewProtection(tab, 'page')">保护此页</button>
                    <button type="button" class="protect-site" :disabled="busy || !canProtect(tab, 'site', profile.organizer)"
                      @click="previewProtection(tab, 'site')">保护站点</button>
                    <small v-if="profile.organizer.rules.length >= ruleLimit">规则已达 {{ ruleLimit }} 条上限，请先解除部分规则。</small>
                    <small v-else-if="tab.loading || tab.discarded">请在页面加载完成后添加保护。</small>
                    <small v-else>适用于本资料所有普通窗口</small>
                  </div>
                  <p v-if="tab.protection">规则保护中，不能关闭、休眠或分组。可在「保护规则」中解除。</p>
                  <p v-else-if="!tab.canClose || !tab.canDiscard">当前、固定、发声、加载中或已休眠等受保护的页面不可关闭或休眠。</p>
                </div>
              </div>
            </section>
          </template>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.chrome, .stack { display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; align-content: start; }
.chrome { overflow-wrap: anywhere; font-variant-numeric: tabular-nums; }
.line, label { display: flex; align-items: center; gap: 8px; }
.line { flex-wrap: wrap; }
.grow { flex: 1 1 150px; min-width: 0; }
button, select, input:not([type="radio"], [type="checkbox"]) { font-size: 13px; min-height: 32px; padding-inline: 10px; }
select, input:not([type="radio"], [type="checkbox"]) {
  color: var(--ink); background: var(--paper); border: 1px solid var(--border);
  border-radius: 7px; font-family: inherit; max-width: 100%;
}
select, label:has(input:enabled) { cursor: pointer; }
input:is([type="radio"], [type="checkbox"]) { width: 16px; height: 16px; flex-shrink: 0; accent-color: var(--ink); margin: 0; }
.sections { gap: 2px 8px; border-bottom: 1px solid var(--border); }
.sections button {
  background: transparent; color: var(--muted); min-height: 38px; padding-inline: 6px; gap: 6px;
  border: 0; border-bottom: 3px solid transparent; border-radius: 0; box-shadow: none;
}
.sections button[aria-pressed="true"] { color: var(--ink); border-bottom-color: var(--ink); }
#chrome-windows { margin-left: 8px; }
#chrome-windows::before { content: '扩展'; font-size: 11px; background: var(--wash); border-radius: 4px; padding: 1px 4px; }
.connection { margin-left: auto; padding-block: 4px; }
.connection::before { content: ''; display: inline-block; margin: 0 7px 2px 0; width: 7px; height: 7px; border-radius: 50%; background: currentColor; }
.repair { color: var(--accent); border: 1px solid var(--accent); border-radius: 8px; padding: 9px 12px; }
.repair p { color: inherit; }
.schedule-summary { padding: 8px 12px; background: var(--selected); border-radius: 8px; }
.card { border: 1px solid var(--border); background: var(--paper); border-radius: 12px; padding: 14px; }
.guide h2, aside h2, .identity-line h2, .review h2 { font-size: 16px; }
.guide ol { list-style: none; counter-reset: step; padding: 0; margin: 10px 0; }
.guide .connected { margin-block: 10px; padding: 10px 12px; background: var(--wash); list-style: none; border-radius: 8px; }
.guide ol li { border-top: 1px solid var(--border); padding: 12px 0; column-gap: 12px; }
.guide ol li::before {
  content: counter(step); counter-increment: step; display: grid; place-items: center;
  color: var(--ink); background: var(--selected); width: 28px; height: 28px; border-radius: 50%; font-weight: 600;
}
.guide p { margin-top: 3px; }
.guide-choice { margin-block: 9px; }
.directory { width: 100%; margin-top: 6px; }
.columns { display: grid; grid-template-columns: 205px minmax(0, 1fr); gap: 16px; align-items: start; }
aside h2 { min-height: 32px; }
.profile-count { margin-top: 6px; }
.profile-count .grow { flex-basis: 90px; }
.profiles {
  display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px;
  margin-top: 10px; max-height: 65vh; overflow: auto;
}
.profiles button { justify-content: start; text-align: left; padding: 8px 10px; gap: 10px; font-size: 14px; }
.profiles button:focus-visible { outline-offset: -4px; }
.profiles button span, .identity-line bdi { min-width: 0; }
.avatar {
  flex-shrink: 0; border-radius: 50%; display: grid; place-items: center; background: #244563; color: white;
  width: 32px; height: 32px; font-size: 15px; font-weight: 600;
}
.profiles button:nth-child(3n + 2) .avatar { background: #176c60; }
.profiles button:nth-child(3n) .avatar { background: #a9432d; }
.identity-line button { background: transparent; border-color: transparent; color: var(--muted); }
.route { font-size: 20px; }
.proxy-form { padding-top: 12px; border-top: 1px solid var(--border); }
.proxy-form .line { gap: 8px 16px; }
.port { width: 80px; font-variant-numeric: tabular-nums; }
.listing { padding: 0; }
.list-head { background: var(--wash); padding: 8px 13px; border-radius: 12px 12px 0 0; }
.row { padding: 11px 13px; border-top: 1px solid var(--border); }
.row svg, .search svg { color: var(--muted); }
.badge { color: var(--muted); margin-left: 8px; font-size: 12px; }
.clip { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.search { position: relative; }
.search svg { position: absolute; left: 10px; }
.search input:is([type="search"], [type="text"]) { width: 100%; min-width: 0; padding-left: 32px; }
.filters .search { flex-basis: 212px; }
.hint { background: var(--wash); padding: 0 13px 8px; }
.checked { background: var(--selected); }
.tab:last-child { border-radius: 0 0 12px 12px; }
.tab label { gap: 10px; }
.tab button { min-height: 30px; padding-inline: 9px; }
.tab small { margin-top: 2px; }
.manage { margin-top: 10px; padding-left: 26px; gap: 6px; }
.danger { color: var(--accent); }
.review ul { list-style: none; margin: 0; padding: 0; max-height: 32vh; overflow: auto; }
.review li { border-top: 1px solid var(--border); padding: 7px 0; }
@media (max-width: 790px) {
  .columns { grid-template-columns: minmax(0, 1fr); gap: 10px; }
  aside h2 { font-size: 14px; min-height: auto; }
  .profiles { grid-template-columns: repeat(auto-fit, minmax(min(182px, 100%), 1fr)); max-height: 180px; }
  .profiles button { padding-block: 5px; }
}
@media (max-width: 580px) {
  .sections { gap: 2px; }
  .sections button { padding-inline: 4px; }
  .sections button svg { display: none; }
  .connection { width: 100%; }
  .row, .list-head { padding-inline: 9px; }
  .list-head .grow, .row > .grow { flex-basis: 90px; }
  .filters .search, .window-row > .grow { flex-basis: calc(100% - 30px); }
  .window-row { justify-content: end; }
  .manage { padding-left: 0; }
}
</style>
