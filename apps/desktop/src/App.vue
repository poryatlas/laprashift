<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import {
  Activity, Bookmark, ChartNoAxesCombined, CircleAlert, CodeXml, FlaskConical, FolderOpen, MessagesSquare, MousePointerClick,
  LayoutGrid, Network, PanelBottomClose, Power, Stethoscope, Trash2, ListChecks, PanelsTopLeft,
  ArchiveRestore, Plane, ScanSearch, Send, ShieldCheck, SquareTerminal, Sparkles,
} from '@lucide/vue'
import mark from '../src-tauri/icon.svg'
import LaunchForm from './LaunchForm.vue'
import Diagnostics from './Diagnostics.vue'
import LiveMonitor from './LiveMonitor.vue'
import NextLaunch from './NextLaunch.vue'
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
  codexEdition, codexName, discordEdition, exitHint, explain, failedReport, savedName, t3Edition,
  type Attempt, type Kind, type Plan, type Report, type Target,
} from './session'

const desktop = isTauri()
const windows = desktop && navigator.userAgent.includes('Windows')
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
const busy = computed(() => selecting.value || submitting.value || saving.value || batchBusy.value)
const page = ref<'launch' | 'overview' | 'endpoints' | 'quality' | 'traffic' | 'journal' | 'transfer' | 'chrome' | 'ai'>('launch')
function showAi() {
  if (!busy.value && !quality.busy && !traffic.busy) page.value = 'ai'
}
const qualityHint = ref<QualityHint>()
const quality = useQuality(windows, visible, () => showQuality())
const traffic = useTraffic(windows, visible, () => showTraffic())
const background = computed(() => {
  if (quality.syncError || traffic.stale) return '后台状态未知'
  return [quality.occupied && '质量检测中', traffic.active && '流量记录中'].filter(Boolean).join(' · ') || '无后台采集'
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
const form = ref<InstanceType<typeof LaunchForm>>()
const saved = computed(() => settings.value?.entries.find(entry => entry.key === target.value?.binding))
const selectedKey = ref('')
const removing = ref('')
const formRevision = ref(0)
const writable = computed(() => settings.value && (!settings.value.warning || settings.value.warning === 'settings_damaged'))
const selectionError = ref('')
const attempt = ref<Attempt | null>(null)
const observation = ref<Report | null>(null)
const retryPort = ref<number | null>(null)
const blocked = ref('')
const inspectOnly = computed(() => !!blocked.value || target.value?.running || target.value?.readOnly)
const identity = ref<HTMLElement>()

function changeSelection(selected: Target | null = null, source: Kind | null = null) {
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
  retryPort.value = selected?.supportsProxy ? saved.value?.port ?? null : null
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

function openEntry(entry: Saved) {
  page.value = 'launch'
  void select('file', entry)
}

watch(saved, (current, previous) => {
  if (page.value === 'endpoints' && current?.endpoint && current.key === previous?.key && current.port !== previous.port) {
    retryPort.value = current.port
    formRevision.value++
  }
})

async function saveNext(port: number | null, endpointId?: number) {
  if (!target.value?.binding || busy.value) return
  if (await change('save_preference', { id: target.value.id, port, ...(endpointId == null ? {} : { endpointId }) })) {
    retryPort.value = port
    formRevision.value++
  }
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
  else if (target.value?.binding === key) {
    retryPort.value = null
    formRevision.value++
  }
}

async function inspect() {
  const current = target.value
  if (!current || busy.value || inspecting.value || kind.value === 'demo') return
  inspecting.value = true
  try {
    const result = await invoke<Report>('inspect_target', { id: current.id })
    if (current === target.value) observation.value = result
  } catch (error) {
    if (current === target.value) observation.value = failedReport(error, false)
  } finally {
    if (current === target.value) inspecting.value = false
  }
}

async function launch({ plan, ...preview }: Plan, port: number | null) {
  if (!target.value || busy.value || inspectOnly.value || attempt.value) return
  submitting.value = true
  try {
    const report = await invoke<Report>('submit_launch', { plan })
    attempt.value = { report, ...preview, port }
  } catch (error) {
    attempt.value = { report: failedReport(error, true), ...preview, port }
  } finally {
    submitting.value = false
  }
}

async function edit() {
  if (!target.value || target.value.readOnly || busy.value || inspecting.value) return
  if (target.value.codexProxy && inspectOnly.value) return
  retryPort.value = attempt.value ? attempt.value.port : saved.value?.port ?? null
  target.value.running = false
  blocked.value = ''
  observation.value = null
  attempt.value = null
  await nextTick()
  identity.value?.focus()
}
</script>

<template>
  <header>
    <img :src="mark" alt="" width="36" height="36" />
    <strong>LapraShift</strong>
    <span>{{ windows ? 'Windows · 0.3 预览版' : desktop ? '开发预览' : '浏览器预览' }}</span>
    <svg class="sea" viewBox="0 0 360 60" aria-hidden="true">
      <circle cx="269" cy="32" r="22" fill="#cb5b34" />
      <path d="M0 60C65 54 66 32 125 41S199 21 241 31S308 26 360 11V60Z" fill="var(--foam)" />
      <g fill="none" stroke="currentColor">
        <path d="M202 14q6 -1 9 4q2 -4 8 -5M179 23q4 0 6 3q2 -3 6 -3M313 8q4 0 6 3q2 -3 6 -4"/>
        <path opacity=".4" d="M62 52C126 27 123 68 196 41S245 67 360 17M58 57C126 31 125 72 196 45S246 71 360 21"/>
      </g>
      <path d="M69 60C125 37 133 76 199 49S254 72 360 25V60Z" fill="var(--sea)" />
    </svg>
  </header>

  <main>
    <div class="heading">
      <h1>{{ windows || !desktop ? '应用启动台' : '代理工具' }}</h1>
      <div v-if="settings?.trayAvailable" class="tray">
        <label title="手动启动后生效，不注册开机启动">
          <input id="resident" type="checkbox" :checked="settings.resident" :disabled="busy || !writable"
            @change="toggleResident" />
          关闭时留在托盘
        </label>
        <button id="hide" type="button" :disabled="batchBusy" @click="hide">
          <PanelBottomClose aria-hidden="true" :size="16" />收起到托盘
        </button>
        <button id="quit" type="button" :disabled="busy" @click="exitLauncher">
          <Power aria-hidden="true" :size="15" />退出
        </button>
      </div>
      <span v-else-if="settings">托盘不可用，关闭窗口将退出</span>
      <span v-else><ShieldCheck aria-hidden="true" :size="16" />系统代理保持不变</span>
    </div>
    <p v-if="issue || settings?.warning" class="error settings-error" role="alert">
      {{ issue || explain(settings?.warning) }}
    </p>
    <nav v-if="windows" class="pages" aria-label="启动台功能">
      <button type="button" id="launch-page" :aria-pressed="page === 'launch'" :disabled="busy" @click="page = 'launch'">
        <MousePointerClick :size="16" aria-hidden="true" />启动与检查
      </button>
      <button v-if="settings && writable" type="button" id="overview" :aria-pressed="page === 'overview'" :disabled="busy" @click="page = 'overview'">
        <LayoutGrid :size="16" aria-hidden="true" />应用总览<small v-if="settings.entries.length">{{ settings.entries.length }}</small>
      </button>
      <button v-if="settings && writable" type="button" id="endpoint-page" :aria-pressed="page === 'endpoints'" :disabled="busy" @click="page = 'endpoints'">
        <Network :size="16" aria-hidden="true" />本机代理入口
      </button>
      <button type="button" id="quality-page" :aria-pressed="page === 'quality'" :disabled="busy || quality.busy" @click="showQuality()">
        <Stethoscope :size="16" aria-hidden="true" />诊断中心
      </button>
      <button type="button" id="traffic-page" :aria-pressed="page === 'traffic'" :disabled="busy || traffic.busy || quality.busy" @click="showTraffic">
        <ChartNoAxesCombined :size="16" aria-hidden="true" />流量历史
      </button>
      <button type="button" id="journal-page" :aria-pressed="page === 'journal'" :disabled="busy || traffic.busy || quality.busy" @click="page = 'journal'">
        <ListChecks :size="16" aria-hidden="true" />事件中心
      </button>
      <button type="button" id="chrome-page" :aria-pressed="page === 'chrome'" :disabled="busy || traffic.busy || quality.busy" @click="page = 'chrome'">
        <PanelsTopLeft :size="16" aria-hidden="true" />Chrome 管理
      </button>
      <button type="button" id="ai-page" :aria-pressed="page === 'ai'" :disabled="busy || traffic.busy || quality.busy" @click="showAi">
        <Sparkles :size="16" aria-hidden="true" />AI 服务
      </button>
      <button v-if="settings" type="button" id="transfer-page" :aria-pressed="page === 'transfer'" :disabled="busy || traffic.busy || quality.busy" @click="page = 'transfer'">
        <ArchiveRestore :size="16" aria-hidden="true" />迁移与备份
      </button>
    </nav>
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
    <ChromeCenter v-if="page === 'chrome'" :visible="visible" :endpoints="settings?.endpoints ?? []" @busy="batchBusy = $event" @ai="showAi" />
    <TransferCenter v-if="page === 'transfer' && settings" :settings="settings" :visible="visible"
      :saving="saving" :change="change" @applied="changeSelection()" />
    <AppOverview :change="change" v-if="page === 'overview' && settings" :settings="settings" :visible="visible" :saving="saving"
      @busy="batchBusy = $event" @open="openEntry" @applied="changeSelection()" @add="page = 'launch'" />
    <EndpointManager v-if="page === 'endpoints'" :settings="settings" :busy="busy" :change="change"
      @diagnose="showQuality({ endpoint: $event.id, port: $event.port })" />
    <article v-show="page === 'launch'">
      <section v-if="windows || !desktop" class="selection" aria-labelledby="choose-app">
        <div class="favorites" v-if="settings?.entries.length">
          <h2><Bookmark :size="15" aria-hidden="true" />已保存</h2>
          <div v-for="entry in settings.entries" :key="entry.key" class="favorite">
            <button :title="entry.path" type="button" :aria-pressed="entry.key === selectedKey"
              :disabled="busy" @click="select('file', entry)">
              <span>{{ savedName(entry.path, entry.skydive) }}
                <small>下次 · {{ routeName(entry.port, entry.endpoint, settings.endpoints) }}</small>
              </span>
            </button>
            <button type="button" :disabled="busy" aria-label="移除启动偏好" title="移除启动偏好"
              @click="removing = removing === entry.key ? '' : entry.key">
              <Trash2 :size="14" aria-hidden="true" />
            </button>
            <div v-if="removing === entry.key" class="confirm">
              <p>只移除本机偏好，保留应用和进程。</p>
              <p v-if="settings.groups?.some(g => g.keys.includes(entry.key))">此应用也会从组合移除。空组合将自动删除。</p>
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
            <bdi class="path" dir="ltr">{{ target.path }}</bdi>
          </div>
          <button type="button" id="clear" :disabled="busy" @click="clear">取消选择</button>
          <p v-if="target.codexProxy">
            {{ codexEdition }} · 实验性代理。设置影响 ChatGPT / Codex 和 Skydive 的共享宿主，不含独立 CLI。
          </p>
          <p v-else-if="kind === 'codex' || kind === 'skydive'">共享宿主未经验证，仅可检查当前实例，不含独立 CLI。</p>
          <p v-else-if="target.t3Proxy">
            {{ t3Edition }} · 实验性代理。分流沿用代理工具的规则。本机测试中正常重启后，桌面重新连上转发服务和指定代理。模型请求的实际路径仍待验证。
          </p>
          <p v-else-if="target.discordProxy">
            {{ discordEdition }} · 实验性代理。本机测试中正常重启后，主进程和网络服务连上指定代理，网关就绪。消息同步、更新和语音通话仍待验证。
          </p>
          <p v-else-if="kind === 'demo'">无窗口，仅核对收到的启动参数，不产生业务流量。</p>
          <p v-else-if="target.readOnly">此入口仅支持检查当前实例。版本或安装位置未经验证，无法指定代理。</p>
          <p v-else-if="target.telegram">仅沿用原设置，保留 Telegram Desktop 的内置代理。使用便携版时，请通过「选择 .exe」选中 Telegram.exe。</p>
          <p v-else>此版本的代理兼容性未知，仅可沿用原设置。请核对完整路径。</p>
        </div>
        <div v-else-if="windows" class="intro">
          <MousePointerClick aria-hidden="true" :size="23" />
          <div>
            <h2>选择应用后核对路径</h2>
            <p>保存下次启动偏好，或查看运行中应用的资源和本机连接。</p>
          </div>
        </div>
        <p v-else-if="!desktop">选择、启动和检查应用需要 Windows 桌面版。</p>
        <p v-else>可在此预览参数和检测端口。选择与启动应用暂仅支持 Windows。</p>

        <div v-if="target && kind !== 'demo'" v-show="!selecting" class="tools">
          <NextLaunch v-if="target.binding && writable" :key="target.id + ':' + formRevision"
            :target="target" :saved="saved" :busy="busy" :draft="form?.port" :endpoints="settings?.endpoints" @save="saveNext" />
          <button id="monitor" type="button" :disabled="busy || inspecting" :aria-pressed="monitoring"
            @click="monitoring = !monitoring">
            <Activity aria-hidden="true" :size="16" />{{ monitoring ? '返回启动与检查' : '实时监控' }}
          </button>
          <button id="diagnose" type="button" :disabled="busy || inspecting || quality.busy"
            @click="showQuality({ key: saved?.key, port: attempt?.port ?? form?.port ?? saved?.port, endpoint: saved?.endpoint })">
            <Stethoscope aria-hidden="true" :size="16" />连接诊断
          </button>
        </div>
        <LiveMonitor v-if="target && monitoring" :key="target.id" :target="target"
          :visible="visible && page === 'launch'" :saved-port="saved?.port" @ai="showAi" />
        <div v-show="!monitoring && !selecting" class="launch-area">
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
        <LaunchForm v-else ref="form" :key="String(target?.id) + ':' + formRevision" :target="target" :busy="busy" :submitting="submitting"
          :initial-port="retryPort" @launch="launch" @running="target && (target.running = true)" @blocked="blocked = $event"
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
