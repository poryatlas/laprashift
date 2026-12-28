<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ClipboardCopy, FileText } from '@lucide/vue'
import { destinations, type QualityState } from './quality'
import { advice, coverage, duration, formatMs, isGap, resultLabel, statistics, summary } from './qualityReport'
import { time } from './session'

const props = defineProps<{ state: QualityState }>()
const eventNames = {
  started: '开始检测', failed: '连续失败', recovered: '检测恢复', gap: '缺测', stopped: '停止检测',
}
const remote = computed(() => props.state.target !== 'local')
const last = computed(() => props.state.readings.at(-1))
const stats = computed(() => statistics(props.state))
const hint = computed(() => advice(props.state))
const recent = computed(() => [...props.state.readings].reverse())
const filter = ref('all')
const events = computed(() => props.state.events
  .filter(e => filter.value === 'all' || filter.value === e.kind).reverse())

const bars = computed(() => {
  const max = stats.value.peak || 1
  return props.state.readings.map(r => {
    const ms = duration(r, props.state.target)
    if (isGap(r.error)) return { kind: 'gap', title: '缺测' }
    if (r.error !== null) return { kind: 'failure', title: resultLabel(r.error) }
    if (ms === null) return { kind: 'gap', title: '无耗时数据' }
    return { kind: 'success', title: formatMs(ms), height: ms * 100 / max + '%' }
  })
})

const reportText = computed(() => summary(props.state))
const preview = ref<{ text: string, message: string, copying: boolean }>()
watch(() => props.state.id, () => {
  filter.value = 'all'
  preview.value = undefined
})

function showPreview() {
  preview.value = { text: reportText.value, message: '', copying: false }
}

function togglePreview() {
  if (preview.value) preview.value = undefined
  else showPreview()
}

async function copyPreview() {
  const snapshot = preview.value
  if (!snapshot || snapshot.copying) return
  snapshot.copying = true
  try {
    await navigator.clipboard.writeText(snapshot.text)
    snapshot.message = '已复制预览内容'
  } catch {
    snapshot.message = '无法写入剪贴板，请选中预览文字手动复制。'
  } finally {
    snapshot.copying = false
  }
}
</script>

<template>
  <section class="quality-report" aria-label="检测结果">
    <div class="report-bar">
      <h2>{{ destinations[state.target] }}{{ remote ? ' · 代理 HTTPS' : '' }} · 端口 {{ state.port }}</h2>
      <button v-if="last" type="button" :aria-expanded="!!preview" @click="togglePreview">
        <FileText :size="15" aria-hidden="true" />{{ preview ? '收起摘要' : '预览脱敏摘要' }}
      </button>
    </div>
    <p v-if="state.readingsTrimmed" class="closed">{{ coverage(state) }}</p>
    <section v-if="preview" class="snapshot" aria-label="脱敏摘要">
      <p>仅包含检测类型、统计和异常分类。预览内容不会自动更新。</p>
      <pre>{{ preview.text }}</pre>
      <div class="report-bar">
        <button type="button" :disabled="preview.copying" @click="copyPreview">
          <ClipboardCopy :size="15" aria-hidden="true" />复制摘要
        </button>
        <button v-if="reportText !== preview.text" type="button" @click="showPreview">更新预览</button>
        <p role="status">{{ preview.message }}</p>
      </div>
    </section>
    <template v-if="last">
      <div class="metrics">
        <div>
          <small>成功率</small>
          <strong>{{ stats.rate }}</strong>
          <small>成功 {{ stats.successful }} 次</small>
        </div>
        <div>
          <small>成功耗时中位数</small>
          <strong>{{ formatMs(stats.median) }}</strong>
          <small>P95 {{ formatMs(stats.p95) }}</small>
        </div>
        <div>
          <small>已完成</small>
          <strong>{{ stats.completed }} 次</strong>
          <small>缺测 {{ stats.missing }} 次</small>
        </div>
      </div>
      <div v-if="recent.length > 1" class="trend">
        <p class="report-bar">
          <span>{{ remote ? 'HTTPS 响应' : 'TCP 连接' }}耗时 · 最近 {{ recent.length }} 次</span>
          <span v-if="stats.peak !== null">成功峰值 {{ formatMs(stats.peak) }}</span>
        </p>
        <div class="bars" aria-hidden="true">
          <span v-for="(bar, i) in bars" :key="i" :title="time(state.readings[i].at) + ' · ' + bar.title">
            <i :class="bar.kind" :style="{ height: bar.height }" />
          </span>
        </div>
        <p class="report-bar">
          <time>{{ time(state.readings[0].at) }}</time>
          <span class="legend"><i class="success" />成功<i class="failure" />失败<i class="gap" />缺测</span>
          <time>{{ time(last.at) }}</time>
        </p>
      </div>
      <div class="latest">
        <div class="report-bar">
          <h2>最近一次 <time>{{ time(last.at) }}</time></h2>
          <strong :class="{ open: last.error === null, closed: last.error && !isGap(last.error) }">
            {{ resultLabel(last.error) }}
          </strong>
        </div>
        <p>
          本机 TCP {{ formatMs(last.tcpMs) }}
          <template v-if="remote"> · 代理 HTTPS {{ formatMs(last.elapsedMs) }}</template>
          <template v-if="remote && last.status !== null"> · HTTP {{ last.status }}</template>
        </p>
        <p>{{ hint }}检测成功不能证明应用请求经过代理。</p>
      </div>
      <details v-if="recent.length > 1">
        <summary>查看最近 {{ recent.length }} 次检查</summary>
        <section class="records" tabindex="0" aria-label="检查明细，最新在前">
          <table>
            <thead>
              <tr>
                <th>时间</th><th>结果</th><th>本机 TCP</th>
                <template v-if="remote"><th>HTTPS</th><th>状态码</th></template>
              </tr>
            </thead>
            <tbody>
              <tr v-for="(row, i) in recent" :key="i">
                <td>{{ time(row.at) }}</td>
                <td>{{ resultLabel(row.error) }}</td>
                <td>{{ formatMs(row.tcpMs) }}</td>
                <template v-if="remote"><td>{{ formatMs(row.elapsedMs) }}</td><td>{{ row.status ?? '—' }}</td></template>
              </tr>
            </tbody>
          </table>
        </section>
      </details>
      <p>最多统计最近 120 次检查。缺测不计入成功率，耗时只统计成功样本。</p>
    </template>
    <p v-else>{{ state.running ? '等待首次检测结果…' : '没有检测结果。' }}</p>
    <div class="report-bar">
      <h2>事件记录 <small>最新在前</small></h2>
      <select v-model="filter" aria-label="筛选事件">
        <option value="all">全部事件</option>
        <option v-for="(name, kind) in eventNames" :key="kind" :value="kind">{{ name }}</option>
      </select>
    </div>
    <ol v-if="events.length" class="records" tabindex="0" aria-label="检测事件">
      <li v-for="(event, i) in events" :key="i">
        <time>{{ time(event.at) }}</time>
        <strong :class="{ closed: event.kind === 'failed', open: event.kind === 'recovered' }">
          {{ eventNames[event.kind] }}
        </strong>
        <span v-if="event.error">{{ resultLabel(event.error) }}</span>
      </li>
    </ol>
    <div v-else class="report-bar">
      <p>{{ filter === 'all' ? '暂无事件' : '没有匹配的事件' }}</p>
      <button v-if="filter !== 'all'" type="button" @click="filter = 'all'">清除筛选</button>
    </div>
  </section>
</template>

<style scoped>
.quality-report {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 12px;
  padding-top: 14px;
  border-top: 1px solid var(--border);
  font-variant-numeric: tabular-nums;
  container-type: inline-size;
}
.report-bar, li, .legend { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 12px; }
.report-bar { justify-content: space-between; }
button, select { padding: 0 10px; min-height: 32px; font-size: 13px; }
select {
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--paper);
  color: inherit;
  font-family: inherit;
  cursor: pointer;
}
.metrics { display: grid; grid-template-columns: 1fr 1.15fr 1fr; }
.metrics div + div { border-left: 1px solid var(--border); padding-left: 14px; }
.metrics strong { font-size: 20px; font-weight: 600; }
.trend, .snapshot { background: var(--wash); padding: 10px 12px; border-radius: 8px; }
.bars { display: flex; margin: 8px 0; height: 60px; border-bottom: 1px solid var(--border); }
.bars span { display: flex; align-items: end; justify-content: center; flex: 1; }
i { width: 78%; max-width: 16px; min-height: 2px; background: var(--sea); }
i.failure { height: 9px; background: var(--accent); border-radius: 50%; max-width: 9px; }
i.gap { height: 5px; border-top: 2px solid var(--muted); background: none; }
.legend { gap: 4px; }
.legend i { width: 9px; margin-left: 4px; }
.legend .success { height: 10px; }
.latest p { margin-top: 3px; }
time { margin: 0; }
summary { font-size: 13px; font-weight: 600; }
.records {
  margin: 0;
  padding: 0;
  max-height: 174px;
  overflow: auto;
  font-size: 13px;
  border: 1px solid var(--border);
  border-radius: 8px;
}
details .records { margin-top: 8px; }
li, th, td { padding: 7px 10px; }
li + li, td { border-top: 1px solid var(--border); }
li span { color: var(--muted); }
table { width: 100%; border-collapse: collapse; text-align: left; white-space: nowrap; }
th { background: var(--wash); position: sticky; top: 0; }
.snapshot pre { white-space: pre-wrap; user-select: text; font: inherit; }
.snapshot .report-bar { justify-content: start; }
@container (max-width: 460px) {
  .metrics div + div { padding-left: 8px; }
  .metrics strong { font-size: 16px; }
  .metrics small { font-size: 12px; }
  .report-bar { column-gap: 6px; }
  .legend { order: 1; width: 100%; justify-content: center; }
  li, th, td { padding-inline: 5px; }
  table { white-space: normal; }
  td:first-child { white-space: nowrap; }
}
</style>
