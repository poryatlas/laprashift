<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import type { Saved } from './preferences'
import { savedName } from './session'
import TrafficEvents from './TrafficEvents.vue'
import {
  duration, historyDate as date, nodeName, rate, size, total, trend,
  type Metric, type TrafficQuery, type TrafficReportData,
} from './trafficReport'

const props = defineProps<{ report: TrafficReportData, query: TrafficQuery, entries: Saved[], loading: boolean }>()
const emit = defineEmits<{ filter: [query: TrafficQuery] }>()

function filter<K extends keyof TrafficQuery>(key: K) {
  return computed({
    get: () => props.query[key],
    set: (value: TrafficQuery[K]) => emit('filter', { ...props.query, [key]: value }),
  })
}

const hours = filter('hours')
const port = filter('port')
const app = filter('app')
const node = filter('node')
// Empty string is the unknown node. Vue select also loosely equates null and "null".
const allNodes = Symbol('all nodes')
const chosenNode = computed({
  get: () => node.value ?? allNodes,
  set: (value: string | symbol) => { node.value = typeof value === 'string' ? value : null },
})
const filtered = computed(() => port.value !== null || app.value !== null || node.value !== null)
const single = computed(() => app.value !== null && app.value !== '~')
const names = computed(() => {
  const labels = props.entries.map(entry => ({ key: entry.key, name: savedName(entry.path) }))
  return new Map(labels.map(({ key, name }) => {
    const duplicate = labels.some(other => other.key !== key && other.name === name)
    return [key, name && duplicate ? name + ' · ' + key.slice(0, 6) : name]
  }))
})

function appName(key: string) {
  if (key === '~') return '未匹配应用'
  return names.value.get(key) || '已移除 · ' + key.slice(0, 6)
}

const groups = computed(() => [
  { name: '应用', rows: props.report.apps.map(row => ({ ...row, id: row.key, name: appName(row.key) })) },
  { name: '节点', rows: props.report.nodes.map(row => ({ ...row, id: row.node, name: nodeName(row.node) })) },
])
const overview = { core: '内核总量', attributed: '已归属应用', direct: '其中 DIRECT', unassigned: '归属不明 · 估算' }
const metrics = { selected: '连接速率', core: '内核速率', cpu: 'CPU', memory: '内存工作集' }
const metric = ref<Metric>('selected')
const resource = computed(() => metric.value === 'cpu' || metric.value === 'memory')
const chart = computed(() => trend(props.report.points, metric.value))
const cursor = ref<number>()
const index = computed(() => Math.min(cursor.value ?? Infinity, chart.value.bars.length - 1))
const current = computed(() => chart.value.bars[index.value])
const detail = computed(() => {
  const item = current.value
  return item ? date.format(item.at) + ' · ' + item.text + (item.gap ? ' · 含缺测' : '') : ''
})
watch(single, allowed => {
  if (!allowed && resource.value) metric.value = 'selected'
})
watch([metric, hours, app, port, node], () => { cursor.value = undefined })
</script>

<template>
  <section class="traffic-report" aria-label="流量历史报告" :aria-busy="loading">
    <div class="filters">
      <label>时段
        <select id="traffic-hours" v-model="hours" :disabled="loading">
          <option v-for="n in [1, 6, 24, 168]" :key="n" :value="n">{{ n === 168 ? '近 7 天' : '近 ' + n + ' 小时' }}</option>
        </select>
      </label>
      <label>实际入口
        <select id="traffic-port" v-model="port" :disabled="loading">
          <option :value="null">全部入口</option>
          <option v-if="port !== null && !report.options.ports.includes(port)" :value="port">{{ port }} · 无记录</option>
          <option v-for="n in report.options.ports" :key="n" :value="n">{{ n }}</option>
        </select>
      </label>
      <label>应用
        <select id="traffic-app" v-model="app" :disabled="loading">
          <option :value="null">全部应用</option>
          <option v-if="app !== null && !report.options.apps.includes(app)" :value="app">{{ appName(app) }} · 无记录</option>
          <option v-for="key in report.options.apps" :key="key" :value="key">{{ appName(key) }}</option>
        </select>
      </label>
      <label>节点
        <select id="traffic-node" v-model="chosenNode" :disabled="loading">
          <option :value="allNodes">全部节点</option>
          <option v-if="node !== null && !report.options.nodes.includes(node)" :value="node">{{ nodeName(node) }} · 无记录</option>
          <option v-for="name in report.options.nodes" :key="name" :value="name">{{ nodeName(name) }}</option>
        </select>
      </label>
      <button type="button" :disabled="loading || !filtered"
        @click="emit('filter', { hours, port: null, app: null, node: null })">清除筛选</button>
    </div>
    <p v-if="!report.count && !report.events?.length" role="status">{{ loading ? '正在读取流量历史…' : '所选时段没有记录。可切换时段或在开启记录后查看。' }}</p>
    <p v-else-if="!report.count">所选时段仅有事件记录，暂无流量采样。</p>
    <template v-else>
      <div class="metrics">
        <div>
          <small>连接估算</small>
          <strong>{{ size(total(report.selected)) }}</strong>
          <small>平均 {{ rate(total(report.selected), report.selectedMs) }}</small>
        </div>
        <div>
          <small>↓ 下载</small>
          <strong>{{ size(report.selected?.down) }}</strong>
          <small>平均 {{ rate(report.selected?.down, report.selectedMs) }}</small>
        </div>
        <div>
          <small>↑ 上传</small>
          <strong>{{ size(report.selected?.up) }}</strong>
          <small>平均 {{ rate(report.selected?.up, report.selectedMs) }}</small>
        </div>
      </div>
      <p v-if="!report.selected">当前范围暂无连接估算。需要连续采样才能计算流量。</p>
      <div class="trend">
        <div class="bar">
          <div class="switches" role="group" aria-label="趋势指标">
            <template v-for="(label, key) in metrics" :key="key">
              <button v-if="single || key === 'core' || key === 'selected'" type="button"
                :aria-pressed="metric === key" @click="metric = key">{{ label }}</button>
            </template>
          </div>
          <small v-if="chart.peak">{{ resource ? '峰值' : '上下行合计峰值' }} {{ chart.peak }}</small>
        </div>
        <template v-if="chart.peak">
          <div class="plot" role="slider" tabindex="0" :aria-label="metrics[metric] + '趋势，左右键查看各时段'"
            aria-valuemin="0" :aria-valuemax="chart.bars.length - 1" :aria-valuenow="index" :aria-valuetext="detail"
            @focus="cursor = index" @blur="cursor = undefined" @pointerleave="cursor = undefined"
            @keydown.left.down.prevent="cursor = Math.max(0, index - 1)"
            @keydown.right.up.prevent="cursor = Math.min(chart.bars.length - 1, index + 1)"
            @keydown.home.prevent="cursor = 0" @keydown.end.prevent="cursor = chart.bars.length - 1">
            <span v-for="(bar, i) in chart.bars" :key="i" :class="{ gap: bar.gap, active: cursor === i }"
              @pointerenter="cursor = i">
              <i v-if="bar.value !== null && bar.value > 0" :style="{ height: bar.value / chart.scale * 100 + '%' }">
                <i v-if="bar.upload" :style="{ height: bar.upload + '%' }" />
              </i>
            </span>
          </div>
          <div class="bar axis">
            <time>{{ date.format(chart.bars[0].at) }}</time>
            <small v-if="cursor !== undefined">{{ detail }}</small>
            <small v-else class="legend">
              <template v-if="!resource"><i />下载<i class="upload" />上传</template>
              <i class="missing" />含缺测
            </small>
            <time>{{ date.format(report.at) }}</time>
          </div>
        </template>
        <p v-else class="empty">暂无{{ metrics[metric] }}趋势</p>
        <p v-if="resource">资源只按应用和时段统计。CPU 按整机计算，工作集含共享内存。</p>
        <p v-else-if="metric === 'core'">内核统计不受入口、应用或节点筛选影响。</p>
        <p v-else-if="!single">选择单个应用可查看 CPU 和内存趋势。未匹配应用包含未保存的应用。</p>
      </div>
      <div>
        <p>采样 {{ report.count }} 次
          <template v-if="report.first !== null && report.last !== null">
            · {{ date.format(report.first) }} 至 {{ date.format(report.last) }}
          </template>
        </p>
        <p>有效区间　内核 {{ report.valid }} 次（{{ duration(report.elapsed) }}）
          · 所选入口和应用 {{ report.matched }} 次（{{ duration(report.selectedMs) }}，不限节点）
          <template v-if="single"> · 应用资源 {{ report.resources }} 个采样点</template>
        </p>
      </div>
      <div>
        <h2>时段总览 <small>仅按时间统计，“—”表示数据不足</small></h2>
        <div class="overview">
          <div v-for="(label, key) in overview" :key="key">
            <small>{{ label }}</small>
            <strong>{{ size(total(report[key])) }}</strong>
            <small>↓ {{ size(report[key]?.down) }}　↑ {{ size(report[key]?.up) }}</small>
          </div>
        </div>
        <p>内核平均速率　↓ {{ rate(report.core?.down, report.elapsed) }}　↑ {{ rate(report.core?.up, report.elapsed) }}</p>
        <p>内核总量与连接估算不能相加。已归属仅统计匹配到已保存应用的连接，含 DIRECT。归属不明按内核总量减去已归属量估算，可能包含其他应用或漏计的短连接。</p>
      </div>
      <div class="bar">
        <h2>连接用量排行</h2>
        <small>按当前筛选统计，名称下方为最近观察到活跃连接的时间</small>
      </div>
      <div v-if="report.nodes.length || report.apps.length" class="groups">
        <section v-for="group in groups" :key="group.name">
          <h2>{{ group.name }}</h2>
          <ol v-if="group.rows.length" tabindex="0" :aria-label="group.name + '用量排行'">
            <li v-for="row in group.rows" :key="row.id">
              <bdi>{{ row.name }}</bdi>
              <strong>{{ size(total(row)) }}</strong>
              <time>{{ date.format(row.last) }}</time>
              <small>↓ {{ size(row.down) }}　↑ {{ size(row.up) }}</small>
              <div v-if="'node' in row" class="connection">
                <small>最长连接 {{ row.oldestMs == null ? '—' : duration(row.oldestMs) }}</small>
                <small>整组替换 {{ row.replacements == null ? '—' : row.replacements + ' 批' }}</small>
                <small v-if="row.latency">参考延迟 {{ row.latency.ms }} ms · 测量于 {{ date.format(row.latency.at) }}</small>
                <small v-else>暂无参考延迟</small>
              </div>
            </li>
          </ol>
          <p v-else>暂无记录</p>
        </section>
      </div>
      <p v-else>当前范围未观察到活跃连接。</p>
      <p v-if="report.nodes.length">参考延迟取自内核已有的最近一次有效测量，不代表应用往返延迟。最长连接取采样时观察到的最长持续时间。整组替换表示同应用、同节点的上一批连接已全部换新，仅凭替换无法确认断线或重连。</p>
    </template>
    <p v-if="report.truncated" class="closed">已达记录上限，部分历史或分组可能未显示。</p>
    <template v-if="report.count || report.events?.length || report.eventOverflow">
      <TrafficEvents :report="report" :query="query" :app-name="appName" />
      <p>报告包含本机应用名、端口和节点名。分享截图前请遮挡敏感信息。</p>
    </template>
  </section>
</template>

<style scoped>
.traffic-report {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 12px;
  padding-top: 14px;
  border-top: 1px solid var(--border);
  font-variant-numeric: tabular-nums;
  container-type: inline-size;
  overflow-wrap: anywhere;
}
.bar, .legend, .switches, h2 { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 10px; }
.bar { justify-content: space-between; }
.filters, .metrics, .overview, .groups { display: grid; gap: 12px; }
.filters { grid-template-columns: 1fr 1fr 1.5fr 1.5fr auto; align-items: end; }
label { font-size: 13px; color: var(--muted); min-width: 0; }
button, select { padding-inline: 10px; min-height: 32px; font-size: 13px; }
select {
  display: block;
  width: 100%;
  margin-top: 4px;
  font-family: inherit;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--paper);
  color: var(--ink);
}
.metrics { grid-template-columns: repeat(3, minmax(0, 1fr)); }
.metrics div + div { border-left: 1px solid var(--border); padding-left: 12px; }
.metrics strong { font-size: 20px; font-weight: 600; }
.trend { padding: 10px 12px; background: var(--wash); border-radius: 9px; }
.switches, .legend { gap: 5px; }
.switches button { min-height: 28px; padding-inline: 8px; }
.plot { display: flex; height: 86px; margin-block: 10px; border-bottom: 1px solid var(--border); cursor: crosshair; }
.plot span { display: flex; flex: 1; position: relative; align-items: end; justify-content: center; }
.active { background: var(--border); }
.gap::after { content: ''; position: absolute; top: calc(100% + 3px); width: 80%; height: 2px; background: var(--muted); }
i { display: block; background: var(--sea); }
.plot span > i { width: 80%; max-width: 32px; min-height: 2px; }
.plot i i, .upload { background: #22816f; }
.legend i { width: 10px; height: 10px; }
.legend .missing { height: 2px; background: var(--muted); }
.empty { text-align: center; padding: 24px 0; }
.trend p:not(.empty), .groups ol { margin-top: 6px; }
time { margin: 0; }
.overview { grid-template-columns: repeat(4, minmax(0, 1fr)); margin-block: 8px; }
.overview strong { font-size: 16px; }
.groups { grid-template-columns: repeat(2, minmax(0, 1fr)); }
ol { margin: 0; padding: 0; max-height: 235px; overflow: auto; border: 1px solid var(--border); border-radius: 8px; }
li { display: grid; grid-template-columns: 1fr auto; align-items: center; column-gap: 5px; padding: 7px 10px; }
li strong, li > small { text-align: right; }
.connection { grid-column: 1 / -1; display: flex; flex-wrap: wrap; gap: 0 12px; margin-top: 3px; }
li + li { border-top: 1px solid var(--border); }
@container (max-width: 680px) {
  .overview, .filters { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .filters { gap: 8px; }
  .filters button { grid-column: 1 / -1; }
  .groups { grid-template-columns: minmax(0, 1fr); }
  .axis small { order: 1; width: 100%; text-align: center; justify-content: center; }
}
@container (max-width: 460px) {
  .metrics { gap: 6px; }
  .metrics div + div { padding-left: 6px; }
  .metrics strong { font-size: 16px; }
  .metrics small, .axis time { font-size: 12px; }
  li { grid-template-columns: 1fr 1fr; }
}
@media (prefers-color-scheme: dark) {
  .plot i i, .upload { background: #85d2b3; }
}
</style>
