<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ClipboardCopy, FileText } from '@lucide/vue'
import { category, eventNames, eventValue, summary, type Category } from './trafficEvents'
import { historyDate, nodeName, type TrafficQuery, type TrafficReportData } from './trafficReport'

const props = defineProps<{
  report: TrafficReportData, query: TrafficQuery, appName: (key: string) => string
}>()

const filter = ref<'all' | Category>('all')
const events = computed(() => (props.report.events ?? [])
  .map(event => ({ ...event, kind: category(event.kind) }))
  .filter(event => filter.value === 'all' || event.kind === filter.value))
const text = computed(() => summary(props.query.hours, props.report, events.value.map(event => event.kind)))
const preview = ref<{ text: string, message: string, copying: boolean }>()

// A background refresh with unchanged filters must not replace reviewed text.
watch([filter, () => props.query.hours, () => props.query.app, () => props.query.port, () => props.query.node],
  () => { preview.value = undefined })

function showPreview() {
  preview.value = { text: text.value, message: '', copying: false }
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
  <section class="events" aria-label="流量事件">
    <div class="bar">
      <h2>事件记录 <small>最新在前</small></h2>
      <select id="traffic-event-kind" v-model="filter" aria-label="筛选流量事件">
        <option value="all">全部事件</option>
        <option v-for="(label, kind) in eventNames" :key="kind" :value="kind">{{ label }}</option>
      </select>
      <button type="button" :aria-expanded="!!preview" @click="togglePreview">
        <FileText :size="15" aria-hidden="true" />{{ preview ? '收起摘要' : '预览脱敏摘要' }}
      </button>
    </div>
    <section v-if="preview" class="snapshot" aria-label="流量脱敏摘要">
      <p>只含时段、汇总统计和当前筛选的事件分类计数。预览不会自动更新。</p>
      <pre>{{ preview.text }}</pre>
      <div class="bar">
        <button type="button" :disabled="preview.copying" @click="copyPreview">
          <ClipboardCopy :size="15" aria-hidden="true" />复制摘要
        </button>
        <button v-if="preview.text !== text" type="button" :disabled="preview.copying" @click="showPreview">更新预览</button>
        <p role="status">{{ preview.message }}</p>
      </div>
    </section>
    <p v-if="report.eventOverflow" class="closed">部分记录已省略。事件列表最多读取最近 120 条，类别筛选和计数只覆盖已读取的记录。</p>
    <ol v-if="events.length" tabindex="0" aria-label="事件时间线">
      <li v-for="(event, i) in events" :key="i">
        <time>{{ historyDate.format(event.at) }}</time>
        <strong :class="{
          closed: ['drift', 'delay', 'source_lost', 'exited', 'memory_growth', 'cpu_high', 'process_growth'].includes(event.kind),
          open: ['aligned', 'normal', 'source_restored', 'resumed', 'memory_stable', 'cpu_normal', 'process_normal'].includes(event.kind),
        }">{{ eventNames[event.kind] }}</strong>
        <span v-if="eventValue(event.kind, event.value)">{{ eventValue(event.kind, event.value) }}</span>
        <span>入口 {{ event.port }}</span>
        <bdi v-if="event.app !== null">{{ appName(event.app) }}</bdi>
        <span v-if="event.node !== null">
          <template v-if="event.kind === 'watch'">预期 </template>
          <template v-else-if="event.kind === 'drift'">观察到 </template>
          <bdi>{{ nodeName(event.node) }}</bdi>
        </span>
      </li>
    </ol>
    <div v-else class="bar">
      <p>{{ filter === 'all' ? '当前范围暂无事件记录。' : '没有匹配的事件。' }}</p>
      <button v-if="filter !== 'all'" type="button" @click="filter = 'all'">清除事件筛选</button>
    </div>
    <details v-if="report.events?.length">
      <summary>如何解读事件</summary>
      <p>事件时间取采样时刻。指定应用连续三次采样中，参与核对的已知节点都不符合预期，记为节点偏离。连续三次未发现原本运行的应用进程，记为疑似应用退出。</p>
      <p>同一节点连续三次独立测量达到阈值，记为参考延迟告警。新的测量值低于阈值时记为恢复。测量来自内核已有记录，不代表应用往返延迟。</p>
    </details>
  </section>
</template>

<style scoped>
.events { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
.bar, li { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 12px; }
h2 { margin-right: auto; }
button, select { font-size: 13px; padding-inline: 10px; min-height: 32px; }
select {
  font-family: inherit;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--paper);
  color: var(--ink);
  max-width: 100%;
}
.snapshot { padding: 10px 12px; background: var(--wash); border-radius: 8px; }
pre { white-space: pre-wrap; user-select: text; font: inherit; }
ol { margin: 0; padding: 0; max-height: 210px; overflow: auto; border: 1px solid var(--border); border-radius: 8px; }
li { padding: 7px 10px; font-size: 13px; }
li + li { border-top: 1px solid var(--border); }
time { margin: 0; }
li span { color: var(--muted); }
summary { font-size: 13px; font-weight: 600; }
details p { margin-top: 4px; }
@container (max-width: 460px) {
  h2 { width: 100%; }
  .bar, li { gap: 4px 8px; }
  button, select { padding-inline: 6px; }
}
</style>
