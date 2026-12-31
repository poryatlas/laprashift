<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import {
  ArrowRight, Boxes, ChartNoAxesCombined, ChevronRight, Compass, Network,
  PanelsTopLeft, RefreshCw, Sparkles, Stethoscope,
} from '@lucide/vue'
import { point, requestSample, sampleSaved, type Reading } from './liveMonitor'
import LaunchControls from './LaunchControls.vue'
import { useLaunchState } from './launchState'
import type { Page } from './navigation'
import { routeName, type Preferences, type Saved } from './preferences'
import type { QualityHint } from './quality'
import { codexName, explain, savedName, savedPath } from './session'
import { category, eventNames, eventValue } from './trafficEvents'
import { historyDate, size, type TrafficEvent } from './trafficReport'

const props = defineProps<{
  settings?: Preferences
  visible: boolean
  alerts?: TrafficEvent[]
  welcome: boolean
  unavailable: (key: Page) => boolean
  background: string
}>()
const emit = defineEmits<{ navigate: [key: Page], skip: [], reselect: [], open: [entry: Saved], diagnose: [hint: QualityHint] }>()
const choose = ref<HTMLButtonElement>()
async function skipGuide() {
  emit('skip')
  await nextTick()
  choose.value?.focus()
}
const shortcuts = [
  { key: 'chrome', label: 'Chrome 管理', hint: '独立环境、代理入口、资源监控', icon: PanelsTopLeft },
  { key: 'traffic', label: '流量与历史', hint: '查看应用用量、节点和记录', icon: ChartNoAxesCombined },
  { key: 'quality', label: '质量诊断', hint: '检测入口可用性、延迟和失败原因', icon: Stethoscope },
  { key: 'ai', label: 'AI 服务', hint: '选择模型、测试连接和能力', icon: Sparkles },
] as const

const readings = shallowRef<Map<string, Reading & { cpu: number | null }>>()
const reading = ref(false)
const issue = ref('')
const entries = computed(() => props.settings?.entries ?? [])
const launch = useLaunchState()
const rows = computed(() => entries.value.map(entry => {
  const result = readings.value?.get(entry.key)
  const name = savedName(entry.path, entry.skydive)
  return {
    entry, name, route: launch.route(entry.key, entry), shared: entry.skydive || name === codexName,
    sample: result?.error ? null : result?.sample, error: result?.error, cpu: result?.cpu,
  }
}))
const summary = computed(() => {
  const samples = rows.value.flatMap(row => row.sample ?? [])
  const running = samples.filter(sample => sample.processes > 0).length
  return {
    at: samples[0]?.at, running, stopped: samples.length - running,
    unknown: rows.value.length - samples.length,
  }
})
// Only a recorder with multiple samples can identify sustained resource changes.
const resources = computed(() => (props.alerts ?? [])
  .filter(event => ['memory_growth', 'cpu_high', 'process_growth'].includes(event.kind))
  .map(event => {
    const row = rows.value.find(row => row.entry.key === event.app)
    const name = row?.shared ? row.name + '（共享宿主）' : row?.name
    return { event, name: name ?? '未匹配应用', value: eventValue(event.kind, event.value) }
  }))

let generation = 0
function reset() {
  generation++
  reading.value = false
  readings.value = undefined
  issue.value = ''
}
// One passive snapshot per visit. Never poll the dashboard or probe a port.
watch([() => props.visible, entries], () => {
  reset()
  refresh()
}, { immediate: true, flush: 'post' })
onBeforeUnmount(reset)

async function afterAction() {
  reset()
  await nextTick()
  refresh()
}

function refresh() {
  if (!props.visible || !entries.value.length || reading.value) return
  // Only a manual refresh has a previous snapshot from the same visit.
  const previous = readings.value
  reset()
  const current = generation
  reading.value = true
  // Another view may still have a native snapshot in flight. Discard queued
  // work as well as late replies on navigation, tray hide or settings changes.
  requestSample(async () => {
    if (current !== generation) return
    try {
      const results = await sampleSaved()
      if (current !== generation) return
      if (!results) {
        issue.value = '快照已过期，请手动刷新。'
        return
      }
      readings.value = new Map(results.map(row => {
        const before = previous?.get(row.key)
        const cpu = row.sample && !row.error && before?.sample && !before.error
          ? point(row.sample, before.sample, row.sample.at - before.sample.at).cpu : null
        return [row.key, { ...row, cpu }]
      }))
    } catch (reason) {
      if (current === generation) issue.value = reason === 'hidden' ? '窗口已收起，请恢复后手动刷新。' : explain(reason)
    } finally {
      if (current === generation) reading.value = false
    }
  })
}
</script>

<template>
  <section class="dashboard" aria-label="工作区概览">
    <div class="horizon">
      <svg class="scene" viewBox="0 0 400 170" aria-hidden="true">
        <circle cx="281" cy="80" r="41" fill="#ee895a" />
        <path fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="2"
          d="M198 41q9 -2 14 7q3 -7 14 -8m-64 23q6 -1 9 5q2 -5 8 -5m156 -42q6 -1 10 5q4 -5 10 -5"/>
        <path fill="#79a2b3" d="M0 152Q120 78 229 107T400 71V170H0Z" />
        <path fill="#426d88" d="M56 170C192 53 289 159 400 92V170Z" />
        <path fill="#203f5b" d="M0 170C126 92 214 195 400 103V170Z"/>
        <path stroke="#fcf4df" opacity=".7" fill="none" d="M227 118h56m-40 6h72m-54 6h25m-78 -20h34" />
      </svg>
      <div>
        <h2>{{ welcome ? '配置你的启动台' : '应用启动台' }}</h2>
        <p>{{ welcome ? '查看本机应用和代理入口，按需迁移旧配置。' : background }}</p>
        <div class="links">
          <button v-if="welcome" id="start-guide" class="primary" :disabled="unavailable('setup')" @click="$emit('navigate', 'setup')">
            <Compass :size="16" aria-hidden="true" />开始引导
          </button>
          <button v-else ref="choose" class="primary" :disabled="unavailable('launch')" @click="$emit('navigate', 'launch')">
            选择应用<ArrowRight :size="16" aria-hidden="true" />
          </button>
          <button v-if="welcome" id="skip-guide" :disabled="unavailable('home')" @click="skipGuide">跳过</button>
        </div>
      </div>
    </div>
    <div class="meters">
      <button :disabled="unavailable('overview')" @click="$emit('navigate', 'overview')">
        <Boxes :size="19" aria-hidden="true" />常用应用<strong>{{ settings?.entries.length ?? '—' }}</strong>
      </button>
      <button :disabled="unavailable('overview')" @click="$emit('navigate', 'overview')">
        <PanelsTopLeft :size="19" aria-hidden="true" />启动组合<strong>{{ settings ? settings.groups?.length ?? 0 : '—' }}</strong>
      </button>
      <button :disabled="unavailable('endpoints')" @click="$emit('navigate', 'endpoints')">
        <Network :size="19" aria-hidden="true" />代理入口<strong>{{ settings ? settings.endpoints?.length ?? 0 : '—' }}</strong>
      </button>
    </div>
    <div class="panel">
      <div class="panel-title">
        <h2>常用应用</h2>
        <button v-if="entries.length" id="home-refresh" type="button"
          :disabled="!visible || reading || unavailable('home')" @click="refresh">
          <RefreshCw :size="14" aria-hidden="true" />{{ reading ? '读取中…' : '刷新状态' }}
        </button>
        <button id="home-launch" :disabled="unavailable('launch')" @click="$emit('navigate', 'launch')">启动与检查<ArrowRight :size="15" aria-hidden="true" /></button>
      </div>
      <div v-if="resources.length" class="resources">
        <button id="home-resources" type="button" :disabled="!visible || unavailable('traffic')" @click="emit('navigate', 'traffic')">
          流量记录 · {{ resources.length }} 项资源告警<ArrowRight :size="14" aria-hidden="true" />
        </button>
        <ul>
          <li v-for="{ event, name, value } in resources" :key="event.app + '/' + event.kind">
            <bdi>{{ name }}</bdi> · {{ eventNames[category(event.kind)] }}
            <template v-if="value">· {{ value }}</template>
            <time>{{ historyDate.format(event.at) }}</time>
          </li>
        </ul>
      </div>
      <p v-if="!settings">尚未读取应用偏好。</p>
      <p v-else-if="!entries.length">在「启动与检查」选择应用并点「加入常用」，即可在这里直接启动。</p>
      <template v-else>
        <p v-if="issue" role="alert" class="error">状态读取失败。{{ issue }}</p>
        <p v-else role="status" class="summary">
          <template v-if="reading">正在读取本机进程和连接…</template>
          <template v-else-if="readings && summary.at != null">
            <time>快照 {{ historyDate.format(summary.at) }} · </time>
            运行中 {{ summary.running }} · 未发现进程 {{ summary.stopped }} · 状态未知 {{ summary.unknown }}
          </template>
          <template v-else-if="readings">状态未知 {{ summary.unknown }} · 未取得有效快照，请核对下方原因。</template>
          <template v-else>尚未读取。刷新只查看本机进程、工作集和 TCP 连接。</template>
        </p>
        <div class="home-list" :class="{ sampled: readings }">
          <div v-for="{ entry, name, shared, sample, error, route, cpu } in rows" :key="entry.key" class="home-row">
            <button class="quick" type="button" :title="savedPath(entry.path)" :disabled="!visible || reading || unavailable('launch')"
              @click="error === 'saved_changed' ? emit('reselect') : emit('open', entry)">
              <span>
                <bdi>{{ name }}</bdi>
                <small>默认 · {{ routeName(entry.port, entry.endpoint, settings.endpoints) }}</small>
                <small v-if="error === 'saved_changed'" class="unknown">重新选择应用</small>
              </span>
              <ChevronRight :size="15" aria-hidden="true" />
            </button>
            <template v-if="readings">
              <p v-if="!sample" class="unknown">状态未知 · {{ error ? explain(error) : '未取得该应用的快照，请刷新复查。' }}</p>
              <p v-else-if="!sample.processes">{{ shared ? '未发现共享宿主进程' : '未发现运行进程' }}</p>
              <template v-else>
                <div>
                  <strong class="running">{{ shared ? '共享宿主运行中' : '运行中' }}</strong> · {{ sample.processes }} 个进程
                  <small>工作集 {{ sample.workingSet == null ? '未知' : size(sample.workingSet) }}
                    <template v-if="cpu != null"> · 平均 CPU {{ cpu.toFixed(1) }}%</template>
                  </small>
                </div>
                <div>
                  <div class="connections">
                    当前连接 · 本机 TCP {{ sample.tcpConnections == null ? '未知' : sample.tcpConnections + ' 条' }}
                    <template v-if="sample.tcpConnections != null && sample.ports.length">· {{ sample.ports.slice(0, 4).join('、') }}{{ sample.ports.length > 4 ? '…' : '' }}</template>
                  </div>
                  <small v-if="sample.tcpConnections != null && route?.port" class="port-match">
                    {{ sample.ports.includes(route.port) ? '观察到' : '未观察到' }}所选端口 {{ route.port }}
                  </small>
                </div>
                <button v-if="route?.port" type="button" class="home-diagnose" :aria-label="'质量诊断 · ' + name"
                  :disabled="!visible || unavailable('quality')" @click="emit('diagnose', { key: entry.key, port: route.port, endpoint: route.endpoint })">
                  质量诊断
                </button>
              </template>
            </template>
            <div class="controls">
              <LaunchControls :entry="entry" :running="sample ? !!sample.processes : undefined"
                :disabled="!visible || reading || unavailable('launch')" @refresh="afterAction" />
            </div>
          </div>
        </div>
        <p v-if="readings">工作集含共享内存。刷新后可查看同组进程两次快照间的平均 CPU。回环 TCP 快照可能漏掉短连接，同号端口不能证明业务请求经过代理。</p>
        <p v-if="!resources.length">
          {{ alerts ? '本次流量记录暂无资源告警，仅统计勾选采集的应用。' : '持续资源告警来自「流量与历史」中勾选采集的应用。' }}
        </p>
      </template>
    </div>
    <div class="grid">
      <button v-for="item in shortcuts" :key="item.key" :disabled="unavailable(item.key)" @click="$emit('navigate', item.key)">
        <component :is="item.icon" :size="21" aria-hidden="true" />
        <span>{{ item.label }}<small>{{ item.hint }}</small></span>
        <ChevronRight :size="16" aria-hidden="true" />
      </button>
    </div>
  </section>
</template>

<style scoped>
.dashboard { display: grid; grid-template-columns: minmax(0, 1fr); gap: 15px; }
.horizon, .panel { border: 1px solid var(--border); border-radius: 14px; overflow: hidden; }
.horizon { position: relative; isolation: isolate; background: linear-gradient(105deg, var(--paper), var(--foam)); padding: 22px 24px; }
.scene { position: absolute; height: 100%; right: 0; bottom: 0; z-index: -1; mask-image: linear-gradient(90deg, transparent, black 45%); }
.horizon h2 { font-size: 23px; letter-spacing: .02em; margin-bottom: 3px; }
.links, .panel-title { display: flex; align-items: center; gap: 8px; }
.links { margin-top: 14px; }
.panel { background: var(--paper); padding: 14px 18px 17px; }
.panel-title { flex-wrap: wrap; margin-bottom: 9px; }
.panel-title h2 { margin-right: auto; }
.panel button { min-height: 30px; font-size: 13px; padding-inline: 9px; }
.resources { border-left: 3px solid var(--accent); background: var(--wash); border-radius: 6px;
  padding: 8px 12px; margin-bottom: 10px; font-size: 13px; overflow-wrap: anywhere; }
.resources button, .unknown { color: var(--accent); }
.resources ul { margin: 6px 0 0; padding-left: 18px; max-height: 105px; overflow: auto; }
.summary time { margin: 0; }
.home-list { padding: 6px; margin: 4px -6px; max-height: max(24rem, 55vh); overflow: auto; }
.controls { grid-column: 1 / -1; min-width: 0; }
.home-row { display: grid; grid-template-columns: minmax(0, 1fr); align-items: center; gap: 8px 12px;
  font-size: 13px; font-variant-numeric: tabular-nums; overflow-wrap: anywhere; }
.sampled .home-row { grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr) minmax(0, 1.25fr) 78px; }
.sampled .home-row + .home-row { padding-top: 9px; border-top: 1px solid var(--border); }
.home-row p { grid-column: 2 / -1; }
.running { display: inline-block; background: var(--selected); border-radius: 5px; padding: 1px 5px; }
.home-row .quick { background: var(--wash); padding: 8px 11px; text-align: start; font-size: 14px; }
.meters, .grid, .home-list { display: grid; gap: 10px; grid-template-columns: repeat(3, minmax(0, 1fr)); }
.grid { grid-template-columns: repeat(2, minmax(0, 1fr)); }
.home-list { grid-template-columns: minmax(0, 1fr); }
.meters button, .grid button { justify-content: start; text-align: start; padding: 15px 17px; border-radius: 12px; gap: 12px; }
.meters strong { margin-left: auto; font-size: 21px; font-variant-numeric: tabular-nums; }
.grid span, .quick span { flex: 1; min-width: 0; overflow-wrap: anywhere; }
.grid small { margin-top: 3px; }
.grid button > svg:first-child, .meters svg { color: var(--accent); }
@media (max-width: 820px) {
  .scene { right: -95px; }
  .meters button { padding: 10px; gap: 5px; }
  .meters svg { display: none; }
}
@media (max-width: 620px) {
  .scene { display: none; }
  .grid, .home-list { grid-template-columns: minmax(0, 1fr); }
  .sampled .home-row { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .home-row .quick, .home-row p { grid-column: 1 / -1; }
  .home-diagnose { justify-self: start; }
  .meters button { font-size: 13px; flex-direction: column; }
  .meters strong { margin: 0; }
}
</style>
