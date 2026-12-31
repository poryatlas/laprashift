<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { ChartNoAxesCombined, CircleStop, RefreshCw, Trash2 } from '@lucide/vue'
import { parsePort, type Preferences } from './preferences'
import { savedName, time } from './session'
import { trafficMessage, type RecorderConfig, type TrafficController } from './traffic'
import { duration, rate, type TrafficQuery, type TrafficReportData } from './trafficReport'
import TrafficReport from './TrafficReport.vue'
import TrafficHealth from './TrafficHealth.vue'

const props = defineProps<{ settings?: Preferences, traffic: TrafficController, visible: boolean }>()
const state = computed(() => props.traffic.state)
const entries = computed(() => props.settings?.entries ?? [])
const unavailable = computed(() => state.value?.unavailableApps?.map(key => {
  const entry = entries.value.find(item => item.key === key)
  return entry ? savedName(entry.path, entry.skydive) : '已移除应用'
}))
const endpoints = computed(() => props.settings?.endpoints ?? [])
const include = ref(true)
const endpoint = ref(0)
const manual = ref(String(state.value?.port || 10808))
const port = computed(() => endpoint.value ? endpoints.value.find(row => row.id === endpoint.value)?.port ?? null : parsePort(manual.value))
const interval = ref(state.value?.interval || 10)
const limit = ref(state.value?.running ? state.value.health?.limit ?? 500 : 500)
const disabled = computed(() => !state.value || props.traffic.busy || props.traffic.stale || !props.visible)
const draft = ref<{ config: RecorderConfig, revision: number }>()
const removing = ref<number>()
const query = ref<TrafficQuery>({ hours: 1, port: null, app: null, node: null })
const report = shallowRef<TrafficReportData>()
const readIssue = ref('')
const loading = ref(false)
const label = computed(() => {
  const s = state.value
  if (props.traffic.stale) return '状态未知'
  if (!s) return '正在读取'
  if (s.stopping) return '正在停止'
  if (!s.running) return s.startedAt ? '已停止' : '记录未开启'
  if (s.error) return '流量缺测'
  return s.coreRate ? '记录中' : '正在建立基线'
})
const live = computed(() => {
  const details = new Map(state.value?.health?.details.map(d => [d.app + ':' + d.node, d]))
  return (state.value?.routes ?? []).map(row => {
    const app = entries.value.find(item => item.key === row.app)
    let name = row.app === '~' ? '未匹配应用' : app ? savedName(app.path) : '已移除应用'
    if (row.app !== '~' && (!app || entries.value.some(item => item.key !== row.app && savedName(item.path) === name))) {
      name += ' · ' + row.app.slice(0, 6)
    }
    const total = row.bytes.up + row.bytes.down
    return { ...row, total, detail: details.get(row.app + ':' + row.node), title: (row.node || '未知节点') + ' · ' + name }
  }).sort((a, b) => b.total - a.total || b.connections - a.connections)
})

let request = 0
let refreshAgain = false
function reset() {
  draft.value = undefined
  removing.value = undefined
}
function cancelReads() {
  request++
  refreshAgain = false
  loading.value = false
}
watch([port, endpoint, interval, limit, include, entries, () => props.traffic.stale, () => state.value?.revision], reset)
watch(() => props.visible, shown => {
  reset()
  if (!shown) cancelReads()
  else void read()
})
onBeforeUnmount(cancelReads)
onMounted(() => {
  void props.traffic.sync()
  void read()
})
watch(() => state.value?.revision, () => {
  const s = state.value
  if (!s || !props.visible || (props.traffic.busy && !s.startedAt)) return
  if (s.running && !s.at) return
  // Keep the live counters responsive without rescanning a week of history on every tick.
  if (s.running && report.value?.count && s.at >= report.value.at &&
      s.at - report.value.at < (query.value.hours > 6 ? 60_000 : 15_000)) return
  void read()
})

async function read(filter = query.value) {
  if (!props.visible) return
  if (loading.value) {
    refreshAgain = true
    return
  }
  loading.value = true
  readIssue.value = ''
  const token = ++request
  try {
    const result = await invoke<TrafficReportData>('traffic_history', { query: filter })
    if (token !== request) return
    query.value = filter
    report.value = result
  } catch (error) {
    if (token === request) readIssue.value = trafficMessage(error)
  } finally {
    if (token === request) {
      loading.value = false
      if (refreshAgain) {
        refreshAgain = false
        void read()
      }
    }
  }
}
function prepare() {
  if (disabled.value || !state.value || props.traffic.active || !port.value) return
  props.traffic.error = ''
  removing.value = undefined
  draft.value = {
    config: { port: port.value, interval: interval.value, limit: limit.value, keys: include.value ? entries.value.map(e => e.key) : [] },
    revision: state.value.revision,
  }
}
async function start() {
  if (!draft.value || disabled.value || props.traffic.active) return
  const { config, revision } = draft.value
  reset()
  await props.traffic.start(config, revision)
}
async function clear() {
  if (removing.value === undefined || disabled.value || props.traffic.active) return
  const revision = removing.value
  reset()
  if (await props.traffic.clear(revision)) {
    cancelReads()
    report.value = undefined
    await read({ hours: 1, port: null, app: null, node: null })
  }
}
</script>

<template>
  <section class="traffic" aria-label="流量历史">
    <div class="row">
      <h2><ChartNoAxesCombined :size="18" aria-hidden="true" />流量历史</h2>
      <span class="tag" :class="{ on: traffic.active, error: traffic.stale || state?.error }" role="status">{{ label }}</span>
      <span class="spacer" />
      <button id="refresh-history" type="button" :disabled="loading || traffic.busy" @click="traffic.sync(); read()">
        <RefreshCw :size="14" aria-hidden="true" />刷新
      </button>
      <button v-if="state?.running" id="stop-traffic" type="button" :disabled="traffic.busy" @click="traffic.stop(state.id)">
        <CircleStop :size="15" aria-hidden="true" />停止记录
      </button>
      <button v-else-if="state && !traffic.active && removing === undefined" id="clear-traffic" type="button"
        :disabled="disabled || loading" @click="draft = undefined; removing = state.revision">
        <Trash2 :size="14" aria-hidden="true" />清空历史
      </button>
    </div>
    <p v-if="traffic.stale" class="error" role="alert">记录状态未知，以下为上次读取的结果，请刷新。</p>
    <p v-if="traffic.eventsFailed" class="error" role="alert">无法接收实时更新，请手动刷新。</p>
    <p v-if="traffic.error || state?.error" class="error" role="alert">
      {{ traffic.error || trafficMessage(state?.error) }}
      <template v-if="state?.running && state.error">将按原间隔重试，缺测不补算。</template>
    </p>
    <div v-if="state && traffic.active" class="box">
      <div class="row">
        <strong>127.0.0.1:{{ state.port }}</strong>
        <span>每 {{ state.interval }} 秒 · {{ state.apps }} 个应用 · {{ time(state.startedAt) }} 开始</span>
      </div>
      <p v-if="state.stopping">正在结束本次读取，不再写入新样本。</p>
      <template v-else>
        <p v-if="unavailable?.length" class="error" role="alert">
          以下应用在开始时未通过核验，本次不采集其数据：{{ unavailable.join('、') }}。请核对安装和启动偏好，停止后重新开始记录。
        </p>
        <div class="rates row">
          <div>内核下载<strong>{{ rate(state.coreRate?.down) }}</strong></div>
          <div>内核上传<strong>{{ rate(state.coreRate?.up) }}</strong></div>
          <div>最近采样<strong>{{ state.at ? time(state.at) : '等待中' }}</strong></div>
        </div>
        <div v-if="live.length" class="routes">
          <h3>当前入口的活动连接　<small>选择一项筛选历史</small></h3>
          <ul><li v-for="row in live" :key="row.app + ':' + row.node">
            <button class="route" type="button" :disabled="loading || disabled"
              @click="read({ hours: query.hours, port: state.port, node: row.node, app: row.app })">
              <bdi>{{ row.title }}</bdi> <b>{{ row.connections }} 条 · {{ rate(row.total, state.elapsed) }}</b>
              <small v-if="row.detail?.latency">参考 {{ row.detail.latency.ms }} ms · {{ time(row.detail.latency.at) }} 测量</small>
              <small v-else-if="row.node && row.node !== 'DIRECT'">暂无参考延迟</small>
              <small v-if="row.detail?.oldestMs != null">最长 {{ duration(row.detail.oldestMs) }}</small>
            </button>
          </li></ul>
        </div>
        <p v-else-if="state.at && !state.error">本次没有观察到该入口的有效回环连接。</p>
        <TrafficHealth v-if="state.health" :key="state.id" :health="state.health" :entries="entries" :disabled="disabled"
          :at="state.at" @watch-node="(key, node, direct) => traffic.watchNode(state!.id, key, node, direct)" />
        <p v-if="state.partial">部分应用或连接未能完整统计，新增应用需停止并重新开启后才会纳入。</p>
        <p>切页或收起到托盘后继续。内核速率包括所有入口，活动连接只显示本次所选端口。</p>
      </template>
    </div>
    <div v-else-if="removing !== undefined" class="box">
      <h3>清空所有应用和入口的历史？</h3>
      <p>包括当前筛选范围外的流量、资源和诊断事件，无法撤销。已保存偏好与质量检测不受影响。</p>
      <div class="row end">
        <button type="button" @click="reset">取消</button>
        <button id="confirm-clear-traffic" type="button" class="primary" :disabled="disabled" @click="clear">在 Windows 中确认清空</button>
      </div>
    </div>
    <div v-else-if="draft" class="box">
      <h3>核对流量记录范围</h3>
      <p>每 {{ draft.config.interval }} 秒读取 Clash Verge 内核总量和 127.0.0.1:{{ draft.config.port }} 的回环 TCP 连接。</p>
      <p v-if="draft.config.keys.length">同时对照 {{ draft.config.keys.length }} 个已保存应用的连接、CPU 和内存工作集。</p>
      <p v-else>不采集应用进程与资源，连接显示为未匹配应用。</p>
      <p>读取内核已有测速结果，不主动测速。{{ draft.config.limit ? '连续 3 次独立测量达到 ' + draft.config.limit + ' ms 时告警。' : '延迟告警已关闭。' }}</p>
      <p>在本机按分钟保存统计、节点标签、参考延迟和事件，最长可回看 7 天。收起到托盘后继续，退出后停止。</p>
      <div class="row end">
        <button type="button" @click="reset">返回修改</button>
        <button id="confirm-traffic" type="button" class="primary" :disabled="disabled" @click="start">在 Windows 中确认开启</button>
      </div>
    </div>
    <div v-else class="setup">
      <div class="row fields">
        <label>本机入口
          <select id="record-endpoint" v-model="endpoint" :disabled="disabled">
            <option :value="0">手动输入端口</option>
            <option v-for="item in endpoints" :key="item.id" :value="item.id">{{ item.name }} · {{ item.port }}</option>
          </select>
        </label>
        <label>127.0.0.1
          <input v-if="!endpoint" id="record-port" v-model="manual" inputmode="numeric" autocomplete="off" :disabled="disabled" :aria-invalid="!port" />
          <output v-else>{{ port ?? '已移除' }}</output>
        </label>
        <label>采样间隔
          <select id="record-interval" v-model="interval" :disabled="disabled">
            <option v-for="n in [5, 10, 30]" :key="n" :value="n">{{ n }} 秒</option>
          </select>
        </label>
        <label>延迟告警
          <select id="record-limit" v-model="limit" :disabled="disabled">
            <option v-for="n in [300, 500, 1000, 0]" :key="n" :value="n">{{ n ? n + ' ms' : '关闭' }}</option>
          </select>
        </label>
        <button id="review-traffic" type="button" class="primary" :disabled="disabled || !port" @click="prepare">核对记录范围</button>
      </div>
      <p v-if="!port" class="error" role="alert">请输入 1 到 65535 之间的端口号。</p>
      <label v-if="entries.length" class="row include"><input id="include-traffic" v-model="include" type="checkbox" :disabled="disabled" />
        对照 {{ entries.length }} 个已保存应用的连接、CPU 和内存
      </label>
      <p v-else>保存应用启动偏好后，可按应用查看流量、CPU 和内存。未匹配的连接仍可按节点查看。</p>
      <p>仅支持 Clash Verge Rev 的本机管道。开启后只读采样，不切换节点或修改代理。</p>
    </div>
    <p v-if="readIssue" class="error" role="alert">{{ readIssue }}{{ report ? ' 保留上次读取的结果。' : '' }}</p>
    <TrafficReport v-if="report" :query="query" :report="report" :entries="entries" :loading="loading" @filter="read" />
    <p v-else-if="loading" role="status">正在读取历史…</p>
    <p class="privacy">只在本机保留分钟汇总。最多回看 7 天，读取或记录时清理过期汇总，容量不足时提前清理旧记录。不会保存访问地址、请求正文或程序路径。</p>
  </section>
</template>

<style scoped>
.traffic { background: var(--paper); border: 1px solid var(--border); border-radius: 13px; padding: 18px; display: grid; gap: 14px; overflow-wrap: anywhere; }
.traffic > * { min-width: 0; }
.row { display: flex; align-items: center; flex-wrap: wrap; gap: 8px 12px; }
.spacer { flex: 1 1 auto; }
h2 { font-size: 16px; }
h3 { font-size: 14px; margin: 0; }
.tag { color: var(--muted); font-size: 12px; background: var(--wash); padding: 3px 8px; border-radius: 6px; }
.on { color: var(--ink); background: var(--selected); }
.error { color: var(--accent); }
button, .fields input, select, output { font: inherit; font-size: 13px; min-height: 34px; padding-inline: 10px; }
.fields { align-items: end; }
.fields label { display: grid; gap: 5px; min-width: 0; flex: 1 1 98px; }
.fields label:first-child { flex: 2 1 174px; }
.fields input, select, output { color: var(--ink); min-width: 0; width: 100%; background: var(--paper); border: 1px solid var(--border); border-radius: 8px; }
output { padding: 6px; }
.box, .setup { color: var(--muted); font-size: 13px; display: grid; gap: 9px; min-width: 0; }
.box { background: var(--wash); border-radius: 9px; padding: 13px; }
.include { width: fit-content; gap: 6px; cursor: pointer; }
.include input { accent-color: var(--sea); }
.end { justify-content: flex-end; }
.rates { gap: 12px 24px; font-variant-numeric: tabular-nums; }
.rates div { flex: 1 1 110px; }
strong, h3 { color: var(--ink); }
.rates strong { display: block; font-size: 17px; margin-top: 3px; }
.routes ul { display: flex; flex-wrap: wrap; gap: 6px; list-style: none; padding: 0; margin: 6px 0 0; max-height: 105px; overflow: auto; }
.routes li { max-width: 100%; }
.route { background: var(--paper); padding: 4px 8px; border-radius: 6px; font-size: 12px; min-height: 30px; flex-wrap: wrap; justify-content: start; white-space: normal; }
.routes b { margin-left: 5px; color: var(--ink); }
.privacy { font-size: 12px; }
</style>
