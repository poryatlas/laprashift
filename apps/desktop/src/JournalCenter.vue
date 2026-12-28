<script setup lang="ts">
import { ChartNoAxesCombined, ClipboardCopy, Download, FileText, ListClock, RefreshCw, Trash2 } from '@lucide/vue'
import { invoke } from '@tauri-apps/api/core'
import { computed, ref, shallowRef, watch } from 'vue'
import { journalMessage, levels, sources, successRate, timeline, type Entry, type JournalHistory, type Stats } from './journal'
import JournalTrend from './JournalTrend.vue'
import type { Saved } from './preferences'
import { destinations } from './quality'
import { formatMs } from './qualityReport'
import { historyDate } from './trafficReport'

const props = defineProps<{ visible: boolean, entries: Saved[] }>()
const hours = ref(24)
const history = shallowRef<JournalHistory>()
const selected = ref<string>()
const group = (row: Stats) => row.port + ':' + row.target
const trend = computed(() => history.value?.quality.find(row => group(row) === selected.value && row.trend?.length))
watch(history, () => { if (!trend.value) selected.value = undefined })
function closeTrend() {
  document.getElementById('trend-' + selected.value)?.focus()
  selected.value = undefined
}
const loading = ref(false)
const readError = ref('')
const source = ref<'all' | Entry['source']>('all')
const level = ref<'all' | Entry['level']>('all')
const port = ref<number | null>(null)
const search = ref('')
const rows = computed(() => timeline(history.value?.events ?? [], props.entries))
const ports = computed(() => [...new Set(rows.value.flatMap(row => row.port === null ? [] : [row.port]))]
  .sort((a, b) => a - b))
const filtered = computed(() => source.value !== 'all' || level.value !== 'all' || port.value !== null || !!search.value)
const matches = computed(() => {
  const terms = search.value.normalize('NFKC').trim().toLowerCase().split(/\s+/)
  return rows.value.filter(row =>
    (source.value === 'all' || row.source === source.value) &&
    (level.value === 'all' || row.level === level.value) &&
    (port.value === null || row.port === port.value) &&
    terms.every(term => row.search.includes(term)))
})
function resetFilters() {
  source.value = level.value = 'all'
  port.value = null
  search.value = ''
}

const preview = ref<{ token: number, report: string, at: number, message: string, error: string }>()
const sharing = ref(false)
const removing = ref<number>()
const clearing = ref(false)
const clearMessage = ref('')
const clearError = ref('')
const busy = computed(() => sharing.value || clearing.value)
const canClear = computed(() => props.visible && !!history.value && !loading.value && !readError.value && !busy.value)

// A new time range or visibility change invalidates outstanding reads, including on unmount.
let session: symbol | undefined
watch([() => props.visible, hours], ([shown], _, onCleanup) => {
  history.value = preview.value = undefined
  removing.value = undefined
  loading.value = false
  readError.value = clearMessage.value = clearError.value = ''
  if (!shown) return
  session = Symbol()
  void read()
  const timer = window.setInterval(read, 60_000)
  onCleanup(() => {
    session = undefined
    window.clearInterval(timer)
  })
}, { immediate: true })

async function read() {
  if (!session || !props.visible || loading.value || clearing.value) return
  const current = session
  loading.value = true
  try {
    const result = await invoke<JournalHistory>('journal_history', { hours: hours.value })
    if (session !== current) return
    if (removing.value !== undefined && removing.value !== result.revision) {
      removing.value = undefined
      clearError.value = '记录已变化，请重新核对清空范围。'
    }
    history.value = result
    readError.value = ''
  } catch (error) {
    if (session === current) readError.value = journalMessage(error)
  } finally {
    if (session === current) loading.value = false
  }
}

function showPreview() {
  if (!history.value) return
  const { token, report, at } = history.value
  preview.value = { token, report, at, message: '', error: '' }
}

async function share(action: 'copy' | 'export') {
  const snapshot = preview.value
  if (!snapshot || !props.visible || busy.value) return
  sharing.value = true
  snapshot.message = snapshot.error = ''
  try {
    if (action === 'copy') {
      await navigator.clipboard.writeText(snapshot.report)
      snapshot.message = '已复制预览内容。'
    } else {
      const path = await invoke<string>('journal_export', { token: snapshot.token })
      snapshot.message = '已导出到 ' + path
    }
  } catch (error) {
    if (action === 'copy') snapshot.error = '无法写入剪贴板，请选中预览文字手动复制。'
    else if (error === 'journal_cancelled') snapshot.message = journalMessage(error)
    else snapshot.error = journalMessage(error)
  } finally {
    sharing.value = false
  }
}

async function clear() {
  if (!canClear.value || removing.value === undefined) return
  const revision = removing.value
  const current = session
  removing.value = undefined
  clearing.value = true
  try {
    await invoke('journal_clear', { revision })
    if (current !== session) return
    history.value = preview.value = undefined
    clearMessage.value = '已清空本机保存的质量历史和本次启动事件。'
  } catch (error) {
    if (current !== session) return
    if (error === 'journal_cancelled') clearMessage.value = journalMessage(error)
    else clearError.value = journalMessage(error)
  } finally {
    clearing.value = false
    if (props.visible && !history.value) void read()
  }
}
</script>

<template>
  <section class="journal" aria-label="事件中心">
    <div class="bar">
      <h2><ListClock :size="18" aria-hidden="true" />事件中心</h2>
      <small class="spacer" role="status">
        <template v-if="loading">正在读取…</template>
        <template v-else-if="history">{{ historyDate.format(history.at) }} 更新 · 每分钟刷新</template>
      </small>
      <select id="journal-hours" v-model="hours" aria-label="查看时段" :disabled="busy || !visible">
        <option v-for="n in [1, 6, 24, 168]" :key="n" :value="n">{{ n === 168 ? '近 7 天' : '近 ' + n + ' 小时' }}</option>
      </select>
      <button id="refresh-journal" type="button" :disabled="!visible || loading || clearing" @click="read">
        <RefreshCw :size="14" aria-hidden="true" />刷新
      </button>
      <button id="preview-journal" type="button" :disabled="!history || !visible || busy"
        :aria-expanded="!!preview" @click="preview ? preview = undefined : showPreview()">
        <FileText :size="15" aria-hidden="true" />{{ preview ? '收起报告' : '预览脱敏报告' }}
      </button>
    </div>
    <p v-if="readError" class="error" role="alert">读取失败，{{ readError }}{{ history ? ' 保留上次读取的结果。' : '' }}</p>
    <p v-for="(issue, i) in history?.issues" :key="i" class="error" role="alert">{{ issue }}</p>
    <section v-if="preview" class="snapshot box" aria-label="脱敏报告预览">
      <h3>脱敏报告 <time>{{ historyDate.format(preview.at) }}</time></h3>
      <p>预览不会自动更新。核对后可复制，或导出到本机数据目录下的 Reports 文件夹。</p>
      <pre tabindex="0">{{ preview.report }}</pre>
      <div class="bar">
        <button id="copy-journal" type="button" :disabled="busy" @click="share('copy')">
          <ClipboardCopy :size="15" aria-hidden="true" />复制报告
        </button>
        <button id="export-journal" type="button" :disabled="busy" @click="share('export')">
          <Download :size="15" aria-hidden="true" />导出报告
        </button>
        <button v-if="history?.token !== preview.token" id="update-journal" type="button"
          :disabled="busy" @click="showPreview">更新预览</button>
      </div>
      <p v-if="preview.message" role="status">{{ preview.message }}</p>
      <p v-if="preview.error" class="error" role="alert">{{ preview.error }}</p>
    </section>
    <template v-if="history">
      <section class="box" aria-label="异常研判">
        <div class="bar">
          <h3>异常研判</h3>
          <small>研判和报告按所选时段内可用的记录生成。筛选与搜索只影响事件列表。</small>
        </div>
        <p v-for="(item, i) in history.advice.slice(0, 2)" :key="i">{{ item }}</p>
        <details v-if="history.advice.length > 2">
          <summary>其余 {{ history.advice.length - 2 }} 条建议</summary>
          <p v-for="(item, i) in history.advice.slice(2)" :key="i">{{ item }}</p>
        </details>
        <p v-if="!history.advice.length">当前记录暂无研判建议。</p>
      </section>
      <div class="filters">
        <select id="journal-source" v-model="source" aria-label="事件来源">
          <option value="all">全部来源</option>
          <option v-for="(name, key) in sources" :key="key" :value="key">{{ name }}</option>
        </select>
        <select id="journal-level" v-model="level" aria-label="事件级别">
          <option value="all">全部级别</option>
          <option v-for="(name, key) in levels" :key="key" :value="key">{{ name }}</option>
        </select>
        <select id="journal-port" v-model="port" aria-label="事件入口">
          <option :value="null">全部入口</option>
          <option v-if="port !== null && !ports.includes(port)" :value="port">{{ port }} · 无记录</option>
          <option v-for="n in ports" :key="n" :value="n">{{ n }}</option>
        </select>
        <input id="journal-search" v-model="search" type="search" maxlength="128" autocomplete="off" spellcheck="false"
          aria-label="本机搜索事件" placeholder="本机搜索应用、节点或事件" />
        <button type="button" :disabled="!filtered" @click="resetFilters">清除筛选</button>
      </div>
      <div class="bar">
        <h3>事件时间线</h3>
        <small role="status">{{ matches.length }} / {{ rows.length }} 条 · 最新在前</small>
        <small v-if="history.truncated" class="closed">部分记录或分组已省略。筛选与搜索仅覆盖已读取的最多 300 条事件，质量汇总最多显示 128 组。</small>
      </div>
      <ol v-if="matches.length" class="records" tabindex="0" aria-label="事件时间线">
        <li v-for="(row, i) in matches" :key="i">
          <time>{{ row.time }}</time>
          <span class="tag">{{ sources[row.source] }}</span>
          <span :class="{ closed: row.level === 'warning', open: row.level === 'recovery' }">{{ levels[row.level] }}</span>
          <div class="bar">
            <strong>{{ row.label }}</strong>
            <bdi v-if="row.application">{{ row.application }}</bdi>
            <span v-if="row.endpoint">{{ row.endpoint }}</span>
            <bdi v-if="row.route">{{ row.route }}</bdi>
            <span v-if="row.detail">{{ row.detail }}</span>
          </div>
        </li>
      </ol>
      <p v-else>{{ filtered ? '没有匹配的事件，请调整筛选或搜索条件。' : '所选时段暂无事件。' }}</p>
      <h3>质量历史 <small>按入口与检测目标汇总，选择目标查看趋势</small></h3>
      <p v-if="history.coverage">{{ history.coverage }}</p>
      <section v-if="history.quality.length" class="records" tabindex="0" aria-label="质量历史">
        <table>
          <thead><tr>
            <th>入口</th><th>目标</th><th>成功 / 已测</th><th>缺测</th><th>成功率</th>
            <th>P50</th><th>P95</th><th>告警 / 恢复</th><th>最近采样</th>
          </tr></thead>
          <tbody>
            <tr v-for="row in history.quality" :key="group(row)">
              <td>{{ row.port }}</td>
              <td>
                <button v-if="row.trend?.length" :id="'trend-' + group(row)" type="button"
                  :aria-label="'查看入口 ' + row.port + ' ' + destinations[row.target] + ' 趋势'"
                  :aria-expanded="trend === row" :aria-controls="trend === row ? 'journal-trend' : undefined"
                  @click="selected = trend === row ? undefined : group(row)">
                  <ChartNoAxesCombined :size="14" aria-hidden="true" />{{ destinations[row.target] }}
                </button>
                <template v-else>{{ destinations[row.target] }}</template>
              </td>
              <td>{{ row.success }} / {{ row.count - row.missing }}</td><td>{{ row.missing }}</td>
              <td><strong>{{ successRate(row) }}</strong></td>
              <td>{{ formatMs(row.p50) }}</td><td>{{ formatMs(row.p95) }}</td>
              <td>{{ row.alerts }} / {{ row.recoveries }}</td><td>{{ historyDate.format(row.last) }}</td>
            </tr>
          </tbody>
        </table>
      </section>
      <p v-else>所选时段未读取到质量样本。可在「诊断中心」发起检测。</p>
      <JournalTrend v-if="trend" :key="group(trend)" :row="trend" :at="history.at" :hours="hours" @close="closeTrend" />
      <p v-if="history.quality.length">已测次数和成功率均排除缺测。P50、P95 仅统计成功耗时。本机 TCP 只测端口连接，Microsoft 和 Cloudflare 测经代理的 HTTPS 响应。</p>
    </template>
    <div class="bar retention">
      <p class="spacer">启动事件仅限本次运行，流量和资源沿用「流量历史」。质量记录默认只保留本次检测最近 120 次。在「诊断中心」勾选「保存质量历史到本机」后，和流量一样最多回看 7 天。</p>
      <button id="clear-journal" type="button" :disabled="!canClear" :aria-expanded="removing !== undefined"
        @click="removing = removing === undefined ? history?.revision : undefined; clearMessage = clearError = ''">
        <Trash2 :size="14" aria-hidden="true" />清空质量历史与启动事件
      </button>
    </div>
    <div v-if="removing !== undefined" class="box">
      <h3>清空所有时段的本机质量历史和本次启动事件？</h3>
      <p>此操作无法撤销。保留流量和资源历史、已导出的文件和诊断中心的内存样本。当前检测结果可能继续显示。</p>
      <div class="bar end">
        <button type="button" @click="removing = undefined">取消</button>
        <button id="confirm-clear-journal" class="primary" type="button" :disabled="!canClear" @click="clear">在 Windows 中确认清空</button>
      </div>
    </div>
    <p v-if="clearMessage" role="status">{{ clearMessage }}</p>
    <p v-if="clearError" class="error" role="alert">{{ clearError }}</p>
  </section>
</template>

<style scoped>
.journal {
  background: var(--paper);
  border: 1px solid var(--border);
  border-radius: 13px;
  padding: 18px;
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  overflow-wrap: anywhere;
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 11px;
  container-type: inline-size;
}
.bar, h3 { display: flex; align-items: center; flex-wrap: wrap; gap: 6px 10px; }
h2 { font-size: 16px; }
h3 { font-size: 14px; margin: 0; }
.spacer { flex: 1 1 auto; }
.end { justify-content: end; }
button, input, select { min-height: 32px; padding-inline: 10px; font-size: 13px; }
input, select {
  font: inherit;
  min-width: 0;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--paper);
  color: var(--ink);
}
select { cursor: pointer; }
.box { background: var(--wash); border-radius: 9px; padding: 11px 13px; }
.box > * + *, details p { margin-top: 6px; }
pre { font: inherit; white-space: pre-wrap; user-select: text; max-height: 235px; overflow: auto; }
.filters { display: grid; grid-template-columns: repeat(3, 1fr) 2.6fr auto; gap: 8px; }
.records { margin: 0; padding: 0; max-height: 240px; overflow: auto; border: 1px solid var(--border); border-radius: 8px; }
li { display: grid; grid-template-columns: auto auto auto 1fr; align-items: baseline; gap: 5px 10px; color: var(--muted); }
li .bar { row-gap: 1px; }
strong, .tag { color: var(--ink); }
.tag { background: var(--selected); font-size: 12px; padding: 1px 6px; border-radius: 5px; }
li, th, td { padding: 7px 9px; }
li + li, td, .retention { border-top: 1px solid var(--border); }
time { margin: 0; }
table { width: 100%; border-collapse: collapse; text-align: left; white-space: nowrap; }
th { position: sticky; top: 0; background: var(--wash); }
td button { padding-inline: 6px; min-height: 27px; gap: 5px; }
td button[aria-expanded="true"] { background: var(--selected); border-color: var(--sea); }
.retention { padding-top: 11px; }
.retention p { flex-basis: 290px; font-size: 12px; }
@container (max-width: 670px) {
  .filters { grid-template-columns: repeat(3, minmax(0, 1fr)); }
  input { grid-column: span 2; }
  li { grid-template-columns: auto auto 1fr; }
  li .bar { grid-column: 1 / -1; }
  .spacer { flex-basis: 55%; }
}
@container (max-width: 400px) {
  button, input, select, li, th, td { padding-inline: 5px; }
  .filters, .bar { column-gap: 5px; }
}
</style>
