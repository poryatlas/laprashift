<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, provide, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import {
  Activity, Bookmark, CircleAlert, CodeXml, FlaskConical, FolderOpen, MessagesSquare,
  MousePointerClick, PanelBottomClose, Power, Stethoscope, Trash2,
  Plane, ScanSearch, Send, ShieldCheck, SquareTerminal,
} from '@lucide/vue'
import { version } from '../package.json'
import { buildInfo } from './buildInfo'
import { pages, type Page } from './navigation'
import { useScheduleNotice } from './scheduleNotice'
import SetupGuide from './SetupGuide.vue'
import Dashboard from './Dashboard.vue'
import mark from '../src-tauri/icon.svg'
import LaunchForm from './LaunchForm.vue'
import Diagnostics from './Diagnostics.vue'
import LiveMonitor from './LiveMonitor.vue'
import NextLaunch from './NextLaunch.vue'
import EndAction from './EndAction.vue'
import { createLaunchState, launchKey, launchStateKey } from './launchState'
import AppOverview from './AppOverview.vue'
import EndpointManager from './EndpointManager.vue'
import QualityCenter from './QualityCenter.vue'
import TrafficHistory from './TrafficHistory.vue'
import TransferCenter from './TransferCenter.vue'
import JournalCenter from './JournalCenter.vue'
import ChromeCenter from './ChromeCenter.vue'
import AiSettings from './AiSettings.vue'
import { useTraffic } from './traffic'
import { useQuality, type QualityHint } from './quality'
import { routeName, usePreferences, type Saved } from './preferences'
import {
  codexEdition, codexName, discordEdition, exitHint, explain, failedReport, savedName, savedPath, selectionExpired, submitAttempt, t3Edition,
  type Attempt, type Kind, type Plan, type Report, type Target,
} from './session'

const desktop = isTauri()
const windows = desktop && navigator.userAgent.includes('Windows')
const build = buildInfo(version, import.meta.env.LAPRASHIFT_BUILT_UTC, import.meta.env.DEV)
const { settings, saving, visible, issue, change, hide } = usePreferences(windows)
const choices = [
  { kind: 't3', label: 'T3 Code (Beta)', hint: '实验性代理', icon: CodeXml },
  { kind: 'discord', label: 'Discord', hint: 'Stable · 实验性代理', icon: MessagesSquare },
  { kind: 'telegram', label: 'Telegram Desktop', hint: '沿用原设置', icon: Send },
  { kind: 'codex', label: codexName, hint: '共享宿主 · 实验性代理', icon: SquareTerminal },
  { kind: 'skydive', label: 'Skydive', hint: '与 Codex 共用宿主', icon: Plane },
  { kind: 'file', label: '选择 .exe', hint: '本机应用', icon: FolderOpen },
  { kind: 'demo', label: '内置验证程序', hint: '核对启动参数', icon: FlaskConical },
] as const

const target = ref<Target | null>(null)
const kind = ref<Kind | null>(null)
const selecting = ref(false)
const submitting = ref(false)
const inspecting = ref(false)
const batchBusy = ref(false)
const acting = ref(false)
const busy = computed(() => selecting.value || submitting.value || saving.value || batchBusy.value || acting.value)
const launches = createLaunchState(settings, change, busy, visible, acting, changeSelection)
provide(launchStateKey, launches)
const page = ref<Page>(windows ? 'home' : 'launch')
const title = computed(() => pages.find(item => item.key === page.value)?.label)
const { schedule, uncertain, stopping, updateSchedule, stopSchedule } = useScheduleNotice(windows, visible, page)
const guideFlag = 'laprashift.guide.v1'
const guideOpen = ref(false)
const welcome = ref(windows)
if (windows) {
  try { welcome.value = localStorage.getItem(guideFlag) !== 'done' } catch { /* Storage is optional. */ }
}
function finishGuide() {
  guideOpen.value = false
  welcome.value = false
  page.value = 'home'
  try { localStorage.setItem(guideFlag, 'done') } catch { /* Dismiss for this session. */ }
}
function unavailable(key: Page) {
  if (busy.value || (['overview', 'endpoints'].includes(key) && !writable.value)) return true
  if (key === 'transfer' && !settings.value) return true
  return !['home', 'launch', 'overview', 'endpoints', 'settings', 'setup'].includes(key)
    && (quality.busy || traffic.busy)
}
function navigate(key: Page) {
  if (unavailable(key)) return
  if (key === 'quality') return showQuality()
  if (key === 'setup') guideOpen.value = true
  page.value = key
}
watch(page, () => document.getElementById('page-title')?.focus(), { flush: 'post' })
let stopNavigation: UnlistenFn | undefined
let disposed = false
const trayBlocked = ref(false)
onMounted(async () => {
  if (!windows) return
  try {
    const stop = await listen<unknown>('tray-navigate', ({ payload }) => {
      if (disposed || (payload !== 'home' && payload !== 'chrome' && payload !== 'journal')) return
      trayNavigate(payload)
    }, { target: 'main' })
    if (disposed) stop()
    else stopNavigation = stop
  } catch {
    if (!disposed) issue.value = '无法接收托盘导航，请在窗口中选择页面。'
  }
})
onBeforeUnmount(() => {
  disposed = true
  stopNavigation?.()
})
function showAi() {
  if (!busy.value && !quality.busy && !traffic.busy) page.value = 'ai'
}
const qualityHint = ref<QualityHint>()
function trayNavigate(key: Page) {
  trayBlocked.value = unavailable(key)
  if (!trayBlocked.value) navigate(key)
}
const quality = useQuality(windows, visible, () => trayNavigate('quality'))
const traffic = useTraffic(windows, visible, () => trayNavigate('traffic'))
watch(() => busy.value || quality.busy || traffic.busy, value => {
  if (!value) trayBlocked.value = false
})
const background = computed(() => {
  if (quality.syncError || traffic.stale) return '后台状态未知'
  return [quality.occupied && '质量检测中', traffic.active && '流量记录中'].filter(Boolean).join(' · ') || '流量与质量采集未开启'
})
function showTraffic() {
  if (!busy.value && !traffic.busy && !quality.busy) page.value = 'traffic'
}
function showQuality(hint?: QualityHint) {
  if (busy.value || quality.busy) return
  qualityHint.value = hint
  page.value = 'quality'
}
const monitoring = ref(false)
const saved = computed(() => settings.value?.entries.find(entry => entry.key === target.value?.binding))
const choiceKey = computed(() => target.value ? launchKey(target.value) : '')
const route = computed(() => launches.route(choiceKey.value, saved.value))
const pending = computed(() => launches.pending(choiceKey.value, saved.value))
const selectedKey = ref('')
const removing = ref('')
const affectedGroups = computed(() => settings.value?.groups?.filter(g => g.keys.includes(removing.value)).map(g => g.name))
const writable = launches.writable
const selectionError = ref('')
const attempt = ref<Attempt | null>(null)
const observation = ref<Report | null>(null)
const demoPort = ref<number | null>(null)
const endMessage = ref('')
let awaitingExitCheck: Target | null = null
const blocked = ref('')
const inspectOnly = computed(() => !!blocked.value || target.value?.running || target.value?.readOnly)
const identity = ref<HTMLElement>()
const diagnosticRoute = computed(() => attempt.value ?? route.value)
const desktopLaunch = computed(() => (target.value?.discordProxy || target.value?.t3Proxy)
  && attempt.value?.report.request === 'submitted' && !selectionExpired(attempt.value.report.error))
// Electron often has only its main process when submission returns. Take one
// delayed snapshot on the visible detail page. An explicit inspection wins.
watch(attempt, (submitted, _, onCleanup) => {
  const port = submitted?.port
  if (!desktopLaunch.value || !port || !submitted
    || submitted.report.snapshot?.processes.some(p => p.ports.includes(port))) return
  const timer = setTimeout(() => {
    if (visible.value && page.value === 'launch' && !monitoring.value && !observation.value
      && submitted === attempt.value) void inspect()
  }, 4000)
  onCleanup(() => clearTimeout(timer))
})
const canEnd = computed(() => {
  const current = target.value
  if (!current || current.readOnly || !(current.t3Proxy || current.discordProxy)
    || selectionExpired(attempt.value?.report.error)) return false
  const latest = observation.value ?? attempt.value?.report
  return latest ? !!latest.snapshot?.processes.length : current.running
})

function changeSelection(selected: Target | null = null, source: Kind | null = null) {
  awaitingExitCheck = null
  if (desktopLaunch.value && !saved.value && route.value && attempt.value
    && route.value.port === attempt.value.port && route.value.endpoint === attempt.value.endpoint) {
    launches.clear(choiceKey.value)
  }
  target.value = selected && ((source === 'codex' || source === 'skydive') && !selected.codexProxy
    ? { ...selected, readOnly: true, binding: null }
    : { ...selected })
  kind.value = source
  blocked.value = ''
  selectionError.value = ''
  inspecting.value = false
  observation.value = null
  attempt.value = null
  selectedKey.value = ''
  removing.value = ''
  monitoring.value = false
  demoPort.value = null
  endMessage.value = ''
}

async function clear() {
  const previous = kind.value
  changeSelection()
  await nextTick()
  if (previous) document.getElementById(previous)?.focus()
}

function selectionFailed(error: unknown) {
  changeSelection()
  selectionError.value = explain(error)
}

async function select(source: Kind, entry?: Saved) {
  if (!windows || busy.value) return
  page.value = 'launch'
  selecting.value = true
  selectionError.value = ''
  let selected: Target | null = null
  try {
    selected = entry
      ? await invoke<Target>('select_saved', { key: entry.key })
      : await invoke<Target | null>('select_target', { kind: source })
    if (selected) {
      changeSelection(selected, source)
      selectedKey.value = entry?.key ?? ''
    }
  } catch (error) {
    selectionFailed(error)
  } finally {
    selecting.value = false
    await nextTick()
    if (selected) identity.value?.focus()
    else document.getElementById(source)?.focus()
  }
}

function reselectEntry() {
  if (busy.value) return
  selectionFailed('saved_changed')
  page.value = 'launch'
}

function openEntry(entry: Saved) {
  if (busy.value) return
  changeSelection()
  void select('file', entry)
}

function diagnose() {
  if (!diagnosticRoute.value) return
  const { port, endpoint } = diagnosticRoute.value
  showQuality({ key: saved.value?.key, port, endpoint })
}

async function toggleResident(event: Event) {
  const checkbox = event.currentTarget as HTMLInputElement
  const enabled = checkbox.checked
  checkbox.checked = settings.value?.resident ?? true
  await change('set_resident', { enabled })
}

async function exitLauncher() {
  try {
    await invoke('exit_launcher')
  } catch {
    issue.value = '无法打开退出确认，请重试或从托盘菜单退出。'
  }
}

async function removeSaved(key: string) {
  if (busy.value || !await change('remove_preference', { key })) return
  removing.value = ''
  if (selectedKey.value === key) changeSelection()
}

async function inspect() {
  const current = target.value
  if (!current || busy.value || inspecting.value || kind.value === 'demo') return
  inspecting.value = true
  try {
    const result = await invoke<Report>('inspect_target', { id: current.id })
    if (current !== target.value) return
    observation.value = result
    // A failed post-exit read can be retried manually. An observed replacement
    // ends that recovery path even if the TCP counters were unavailable.
    if (awaitingExitCheck === current && result.snapshot) {
      if (result.snapshot.processes.length) {
        endMessage.value = '原实例已退出，发现新的运行实例。'
        awaitingExitCheck = null
      } else if (!result.error) {
        awaitingExitCheck = null
        current.running = false
        observation.value = null
      }
    }
  } catch (error) {
    if (current === target.value) observation.value = failedReport(error, false)
  } finally {
    if (current === target.value) inspecting.value = false
  }
}

async function afterEnd(message: string, closed: boolean) {
  endMessage.value = message
  if (closed && target.value) {
    awaitingExitCheck = target.value
    // Retire the old request immediately. Keep starting blocked until the
    // selected path has been checked, including after a transient error.
    target.value.running = true
    attempt.value = null
    observation.value = null
  }
  await inspect()
}

async function launch(plan: Plan, port: number | null) {
  if (!target.value || busy.value || inspectOnly.value || attempt.value) return
  const selected = kind.value === 'demo' ? { port, endpoint: null } : route.value
  if (!selected || port !== selected.port || pending.value) return
  endMessage.value = ''
  submitting.value = true
  try {
    attempt.value = await submitAttempt(plan, selected, launches.label(selected))
    // Keep the unsaved desktop form available while reviewing the result.
    // Only a saved app has a default to restore after a one-off override.
    if (!desktopLaunch.value || saved.value) launches.submitted(choiceKey.value, attempt.value)
  } finally {
    submitting.value = false
  }
}

async function edit() {
  if (!target.value || target.value.readOnly || busy.value || inspecting.value) return
  if (target.value.codexProxy && inspectOnly.value) return
  if (attempt.value) {
    if (kind.value === 'demo') demoPort.value = attempt.value.port
    else launches.retry(choiceKey.value, saved.value, attempt.value)
  }
  endMessage.value = ''
  target.value.running = false
  blocked.value = ''
  observation.value = null
  attempt.value = null
  await nextTick()
  identity.value?.focus()
}
</script>

<template>
  <aside v-if="windows" class="rail">
    <div class="brand"><img :src="mark" alt="" width="34" height="34" /><strong>LapraShift</strong></div>
    <nav class="pages" aria-label="启动台功能">
      <template v-for="item in pages" :key="item.key">
        <span class="nav-section" v-if="'group' in item">{{ item.group }}</span>
        <button type="button" :id="item.id" :aria-pressed="page === item.key" :title="item.label"
          :disabled="unavailable(item.key)" @click="navigate(item.key)">
          <component :is="item.icon" :size="17" aria-hidden="true" />
          {{ item.label }}
          <small v-if="item.key === 'overview' && settings?.entries.length">{{ settings.entries.length }}</small>
          <i v-if="(item.key === 'chrome' && schedule != null) || (item.key === 'traffic' && traffic.active)
            || (item.key === 'quality' && quality.occupied)" aria-label="任务进行中"></i>
        </button>
      </template>
    </nav>
    <small class="build-label" :title="build.details">{{ build.label }}</small>
  </aside>
  <main>
    <div class="heading">
      <h1 id="page-title" tabindex="-1">{{ windows ? title : desktop ? '代理工具' : '应用启动台 · 浏览器预览' }}</h1>
      <div v-if="settings?.trayAvailable" class="tray">
        <label title="手动启动后生效，不注册开机启动">
          <input id="resident" type="checkbox" :checked="settings.resident" :disabled="busy || !writable"
            @change="toggleResident" />
          关闭时留在托盘
        </label>
        <button id="hide" type="button" :disabled="batchBusy || acting" @click="hide">
          <PanelBottomClose aria-hidden="true" :size="16" />收起到托盘
        </button>
        <button id="quit" type="button" :disabled="busy" @click="exitLauncher">
          <Power aria-hidden="true" :size="15" />退出
        </button>
      </div>
      <span v-else-if="settings">托盘不可用，关闭窗口将退出</span>
      <span v-else><ShieldCheck aria-hidden="true" :size="16" />系统代理保持不变</span>
    </div>
    <p v-if="trayBlocked" role="status">操作进行中，请在完成后重新选择托盘菜单。</p>
    <p v-if="issue || settings?.warning" class="error settings-error" role="alert">
      {{ issue || explain(settings?.warning) }}
    </p>
    <div v-if="page !== 'chrome' && (schedule != null || uncertain)" class="quality-notice">
      <span v-if="uncertain" role="status">定时整理状态未知，请到 Chrome 管理复核。</span>
      <span v-else role="status">Chrome 有定时整理计划 · 休眠和关闭需要确认</span>
      <button type="button" :disabled="unavailable('chrome')" @click="navigate('chrome')">查看整理</button>
      <button v-if="schedule != null" id="stop-schedule-background" type="button" :disabled="stopping" @click="stopSchedule">停止定时整理</button>
    </div>
    <div v-if="guideOpen && page !== 'setup'" class="quality-notice">
      <span>使用引导已暂停，完成当前操作后可继续。</span>
      <button id="resume-guide" type="button" :disabled="busy" @click="navigate('setup')">返回引导</button>
      <button type="button" @click="guideOpen = false">收起</button>
    </div>
    <SetupGuide v-if="guideOpen" v-show="page === 'setup'" :settings="settings"
      :visible="visible && page === 'setup'" @navigate="navigate" @finish="finishGuide" />
    <Dashboard v-if="page === 'home'" :settings="settings" :welcome="welcome && !guideOpen"
      :visible="visible" :alerts="!traffic.stale && traffic.active ? traffic.state?.health?.alerts : undefined" @diagnose="showQuality"
      :unavailable="unavailable" :background="background" @navigate="navigate" @skip="finishGuide" @open="openEntry" @reselect="reselectEntry" />
    <section v-if="page === 'settings'" class="settings-panel">
      <h2>启动与关闭</h2>
      <p>仅手动启动，不注册开机启动项。托盘常驻时，可从托盘图标唤出主窗口或完全退出。</p>
      <label v-if="settings?.trayAvailable">
        <input id="settings-resident" type="checkbox" :checked="settings.resident" :disabled="busy || !writable" @change="toggleResident" />
        关闭窗口时保留托盘和已开启的后台任务
      </label>
      <p v-else>托盘不可用，关闭窗口将退出。</p>
      <h2>本机配置</h2>
      <p>每个应用可单独选择启动入口。代理规则由现有代理工具管理。AI 服务由你手动配置，所有任务共用一个默认模型。</p>
      <div class="settings-links">
        <button type="button" id="reopen-guide" :disabled="busy" @click="navigate('setup')">打开使用引导</button>
        <button type="button" :disabled="unavailable('transfer')" @click="navigate('transfer')">迁移与备份</button>
        <button type="button" :disabled="unavailable('ai')" @click="navigate('ai')">管理 AI 服务</button>
      </div>
      <small>LapraShift · Windows · {{ build.details }}</small>
    </section>
    <div v-if="page !== 'traffic' && (traffic.stale || traffic.active || traffic.state?.error)" class="quality-notice traffic-notice">
      <span v-if="traffic.stale" class="error" role="alert">流量记录状态未知，请刷新。</span>
      <span v-else-if="traffic.state" role="status" :class="{ error: traffic.state.error || traffic.state.health?.alerts.length }">
        {{ traffic.state.stopping ? '流量记录收尾中' : !traffic.state.running ? '流量记录已中断' : traffic.state.error ? '流量缺测，等待重试' : '流量记录中' }} ·
        端口 {{ traffic.state.port }} · 每 {{ traffic.state.interval }} 秒
        <template v-if="traffic.state.health?.alerts.length"> · {{ traffic.state.health.alerts.length }} 项告警</template>
      </span>
      <button type="button" :disabled="busy || traffic.busy" @click="showTraffic">查看历史</button>
      <button v-if="traffic.state?.running" id="stop-traffic-background" type="button" :disabled="traffic.busy"
        @click="traffic.stop(traffic.state.id)">停止记录</button>
    </div>
    <div v-if="page !== 'quality' && (quality.syncError || quality.occupied)" class="quality-notice">
      <span v-if="quality.syncError" class="error" role="alert">检测状态未知，请到诊断中心刷新。</span>
      <span v-else-if="quality.state" role="status" :class="{ error: quality.state.alert }">
        {{ !quality.state.running ? '检测收尾中' : quality.state.alert ? '质量检测连续失败' : '正在检测' }} ·
        {{ quality.state.target === 'local' ? '本机 TCP' : '代理 HTTPS' }} · {{ quality.state.port }}
      </span>
      <button type="button" :disabled="busy || quality.busy" @click="showQuality()">查看结果</button>
      <button v-if="quality.state?.running" id="stop-background" type="button" :disabled="quality.busy"
        @click="quality.stop(quality.state.id)">停止检测</button>
    </div>
    <QualityCenter v-if="page === 'quality'" :quality="quality" :settings="settings"
      :visible="visible" :hint="qualityHint" />
    <TrafficHistory v-if="page === 'traffic'" :traffic="traffic" :settings="settings" :visible="visible" />
    <JournalCenter v-if="page === 'journal'" :visible="visible" :entries="settings?.entries ?? []" />
    <AiSettings v-if="page === 'ai'" :visible="visible" @busy="batchBusy = $event" />
    <ChromeCenter @schedule="updateSchedule" v-if="page === 'chrome'" :schedule-active="schedule != null" :visible="visible" :endpoints="settings?.endpoints ?? []" @busy="batchBusy = $event" @ai="showAi" />
    <TransferCenter v-if="page === 'transfer' && settings" :settings="settings" :visible="visible"
      :saving="saving" :change="change" @applied="launches.reset(); changeSelection()" />
    <AppOverview :change="change" v-if="page === 'overview' && settings" :settings="settings" :visible="visible" :saving="saving || acting"
      @busy="batchBusy = $event" @open="openEntry" @applied="changeSelection()" @add="page = 'launch'" />
    <EndpointManager v-if="page === 'endpoints'" :settings="settings" :busy="busy" :change="change"
      @diagnose="showQuality({ endpoint: $event.id, port: $event.port })" />
    <article v-show="page === 'launch'">
      <section v-if="windows || !desktop" class="selection" aria-labelledby="choose-app">
        <div class="favorites" v-if="settings?.entries.length">
          <h2><Bookmark :size="15" aria-hidden="true" />已保存</h2>
          <div v-for="entry in settings.entries" :key="entry.key" class="favorite">
            <button :title="savedPath(entry.path)" type="button" :aria-pressed="entry.key === selectedKey"
              :disabled="busy" @click="select('file', entry)">
              <span>{{ savedName(entry.path, entry.skydive) }}
                <small>默认 · {{ routeName(entry.port, entry.endpoint, settings.endpoints) }}</small>
              </span>
            </button>
            <button type="button" :disabled="busy" aria-label="移除启动偏好" title="移除启动偏好"
              @click="removing = removing === entry.key ? '' : entry.key">
              <Trash2 :size="14" aria-hidden="true" />
            </button>
            <div v-if="removing === entry.key" class="confirm">
              <bdi dir="ltr" class="path">{{ savedPath(entry.path) }}</bdi>
              <p>只移除本机偏好，保留应用和进程。</p>
              <p v-if="affectedGroups?.length">此应用也会从「{{ affectedGroups.join('」「') }}」移除。空组合将自动删除。</p>
              <button type="button" :disabled="busy" @click="removeSaved(entry.key)">确认移除</button>
              <button type="button" :disabled="busy" @click="removing = ''">取消</button>
            </div>
          </div>
        </div>
        <h2 id="choose-app">选择应用</h2>
        <div class="choices">
          <button v-for="item in choices" :id="item.kind" :key="item.kind" type="button"
            :aria-pressed="!selectedKey && kind === item.kind" :disabled="!windows || busy" @click="select(item.kind)">
            <component :is="item.icon" aria-hidden="true" :size="21" />
            <span>{{ item.label }}<small>{{ item.hint }}</small></span>
          </button>
        </div>
      </section>
      <div class="workspace">
        <p v-if="selecting" role="status">正在核对应用身份…</p>
        <p v-else-if="selectionError" role="alert" class="error">
          <CircleAlert aria-hidden="true" :size="16" />{{ selectionError }}
        </p>
        <div v-else-if="target" class="identity">
          <div>
            <h2 ref="identity" tabindex="-1">{{ target.skydive ? 'Skydive' : target.codexProxy ? codexName : target.name }}</h2>
            <details :open="target.readOnly || !!selectionError || !!attempt?.report.error || !!observation?.error">
              <summary>程序路径</summary>
              <bdi class="path" dir="ltr">{{ target.path }}</bdi>
            </details>
          </div>
          <button type="button" id="clear" :disabled="busy" @click="clear">取消选择</button>
          <p v-if="target.codexProxy">
            {{ codexEdition }} · 实验性代理。设置影响 ChatGPT / Codex 和 Skydive 的共享宿主，不含独立 CLI。
          </p>
          <p v-else-if="kind === 'codex' || kind === 'skydive'">共享宿主未经验证，仅可检查当前实例，不含独立 CLI。</p>
          <p v-else-if="target.t3Proxy">
            {{ t3Edition }} · 实验性代理。分流沿用代理工具的规则。模型请求的实际路径仍待验证。
          </p>
          <p v-else-if="target.discordProxy">
            {{ discordEdition }} · 实验性代理。消息同步、更新和语音通话仍待验证。
          </p>
          <p v-else-if="kind === 'demo'">无窗口，仅核对收到的启动参数，不产生业务流量。</p>
          <p v-else-if="target.readOnly">此入口仅支持检查当前实例。版本或安装位置未经验证，无法指定代理。</p>
          <p v-else-if="target.telegram">仅沿用原设置，保留 Telegram Desktop 的内置代理。使用便携版时，请通过「选择 .exe」选中 Telegram.exe。</p>
          <p v-else>此版本的代理兼容性未知，仅可沿用原设置。请核对完整路径。</p>
          <p v-if="target.codexProxy || target.t3Proxy || target.discordProxy">
            应用升级后，启动台会在启动前复核身份。核验通过后自动沿用启动偏好和组合。
          </p>
        </div>
        <div v-else-if="windows" class="intro">
          <MousePointerClick aria-hidden="true" :size="23" />
          <div>
            <h2>选择应用和启动入口</h2>
            <p>可以直接启动、加入常用，或检查运行中应用的资源和本机连接。</p>
          </div>
        </div>
        <p v-else-if="!desktop">选择、启动和检查应用需要 Windows 桌面版。</p>
        <p v-else>可在此预览参数和检测端口。选择与启动应用暂仅支持 Windows。</p>

        <div v-if="target && kind !== 'demo'" v-show="!selecting" class="tools">
          <button id="monitor" type="button" :disabled="busy || inspecting" :aria-pressed="monitoring"
            @click="monitoring = !monitoring">
            <Activity aria-hidden="true" :size="16" />{{ monitoring ? '返回启动与检查' : '实时监控' }}
          </button>
          <button id="diagnose" type="button" :disabled="busy || inspecting || quality.busy || !diagnosticRoute?.port"
            :title="diagnosticRoute?.port ? undefined : '选择有效的本机代理端口后可诊断连接'"
            @click="diagnose">
            <Stethoscope aria-hidden="true" :size="16" />连接诊断
          </button>
        </div>
        <LiveMonitor v-if="target && monitoring" :key="target.id" :target="target"
          :visible="visible && page === 'launch'" :saved-port="saved?.port" @ai="showAi" />
        <div v-if="!target || page === 'launch'" v-show="!monitoring && !selecting" class="launch-area">
        <NextLaunch v-if="target && !target.readOnly && kind !== 'demo'"
          :target="target" :entry="saved" :disabled="busy" :attempt="desktopLaunch ? null : attempt"
          :submitted="desktopLaunch ? attempt : null" />
        <div v-if="target && (canEnd || endMessage)" class="actions">
          <p v-if="endMessage" role="status">{{ endMessage }}</p>
          <EndAction v-if="canEnd" :target="target" :disabled="busy || inspecting" @refresh="afterEnd" />
        </div>
        <Diagnostics v-if="target && (observation || attempt)" :key="target.id"
          :target="target" :demo="kind === 'demo'" :attempt="attempt" :observation="observation"
          :busy="busy || inspecting" :inspecting="inspecting" :blocked="blocked" @inspect="inspect" @edit="edit" />
        <div v-else-if="target && inspectOnly" class="actions">
          <p v-if="blocked" role="status">{{ explain(blocked) }}</p>
          <p v-else>
            <template v-if="target.running">已有实例在运行。</template>
            {{ (target.running && exitHint(target)) || '只读取一次快照，不唤起应用或探测端口。' }}
          </p>
          <button type="button" id="inspect" class="primary" :disabled="busy || inspecting" @click="inspect">
            <ScanSearch aria-hidden="true" :size="17" />{{ inspecting ? '检查中…' : '仅检查当前实例' }}
          </button>
        </div>
        <LaunchForm v-else :key="target?.id" :target="target" :busy="busy || !visible" :submitting="submitting" :defer="!!endMessage"
          :tool="!target || kind === 'demo'" :initial-port="demoPort" :route="route" :pending="pending"
          @launch="launch" @running="target && (target.running = true)" @blocked="blocked = $event"
          @reselect="selectionFailed" />
        </div>
      </div>
    </article>
    <div class="footnote">
      <span><ShieldCheck :size="15" aria-hidden="true" />系统代理保持不变</span>
      <span>{{ settings?.trayAvailable && settings.resident ? '托盘菜单可完全退出 · ' : '' }}不随系统启动 · {{ background }}</span>
    </div>
  </main>
</template>
