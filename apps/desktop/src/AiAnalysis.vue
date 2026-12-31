<script setup lang="ts">
import { ref, shallowRef } from 'vue'
import { Sparkles } from '@lucide/vue'
import AiTask from './AiTask.vue'
import { analyzeAi, type AiStatus, type AiMetrics, type AiAnalysis } from './ai'
import type { HistoryPoint } from './chromeHistory'
import type { point } from './liveMonitor'

type Reading = HistoryPoint | (ReturnType<typeof point> & { unverified?: number })
const props = defineProps<{
  source: 'history' | 'memory' | 'live'
  application?: string
  points: Reading[]
}>()
const emit = defineEmits<{ ai: [] }>()
const frozen = shallowRef<{ start: number, end: number, metrics: AiMetrics }>()
const answer = ref<AiAnalysis>()
const labels = { observations: '观察', uncertainties: '尚不能确定', suggestions: '建议核对项' }
const titles = { history: '长期内存', memory: '实时资源', live: '应用监控' }
const date = new Intl.DateTimeFormat('zh-CN', { month: '2-digit', day: '2-digit',
  hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false })

function bytes(reading: Reading) {
  return 'bytes' in reading ? reading.bytes : reading.workingSet
}
function partial(reading?: Reading) {
  return !!reading && 'unverified' in reading && !!reading.unverified
}
function rounded(value: number | null, unit = 1) {
  return value === null ? null : Number((value / unit).toFixed(2))
}
function preview() {
  const points = props.points
  const last = points.at(-1)
  if (!last || partial(last)) return
  // Compare only the most recent uninterrupted run. A missing final sample
  // remains missing, even when an earlier sample has usable measurements.
  let index = points.length - 1
  while (index > 0) {
    const current = points[index]
    const previous = points[index - 1]
    if (current.gap || partial(previous) || current.at <= previous.at || current.at - previous.at > 90_000 ||
      (bytes(previous) === null && bytes(current) !== null)) break
    index--
  }
  const first = points[index]
  const segment = points.slice(index)
  const memory = segment.map(bytes).filter(value => value !== null)
  const snapshot = segment.length === 1
  const metrics: AiMetrics = {
    scope: props.source === 'live' ? 'application' : 'chrome',
    minutes: snapshot ? null : rounded(last.at - first.at, 60_000),
    startMiB: snapshot ? null : rounded(bytes(first), 1048576),
    endMiB: rounded(bytes(last), 1048576),
    peakMiB: !snapshot && memory.length ? rounded(Math.max(...memory), 1048576) : null,
    // History records zero processes both for a failed observation and an
    // empty process set. Do not infer a measured zero from that placeholder.
    processes: 'bytes' in last && last.bytes === null && last.processes === 0 ? null : last.processes,
    // CPU is a delta and also needs a complete preceding observation.
    cpuPercent: 'cpu' in last && !partial(points.at(-2)) ? rounded(last.cpu) : null,
    samples: segment.length,
    missing: segment.length - memory.length,
  }
  frozen.value = { start: first.at, end: last.at, metrics }
}
function analyze(status: AiStatus) {
  return analyzeAi(status, frozen.value!.metrics)
}
function close() {
  frozen.value = undefined
  answer.value = undefined
}
function show(value: number | null, unit: string) {
  return value === null ? '缺测（null）' : value + unit
}
</script>

<template>
  <template v-if="!frozen">
    <button type="button" class="ai-analysis" :disabled="!points.length || partial(points.at(-1))" @click="preview">
      <Sparkles :size="14" aria-hidden="true" />AI 分析{{ titles[source] }}
    </button>
    <small v-if="partial(points.at(-1))">末次采样有未核实的进程，请等待完整采样后再分析。</small>
  </template>
  <AiTask v-else :title="'AI 分析' + titles[source]" confirm="仅本次允许并分析" :submit="analyze"
    @answer="answer = $event" @cancel="close" @ai="emit('ai')">
    <strong><bdi>{{ source === 'live' ? application : 'Chrome' }}</bdi> · {{ frozen.start === frozen.end ? '单次快照' : '最近连续段' }}</strong>
    <p>本机采样时间 {{ date.format(frozen.start) }}<template v-if="frozen.start !== frozen.end"> – {{ date.format(frozen.end) }}</template>。本次摘要已固定。</p>
    <dl>
      <div><dt>范围</dt><dd>{{ frozen.metrics.scope === 'chrome' ? 'Chrome 整体' : '单个应用' }}</dd></div>
      <div><dt>时长</dt><dd>{{ show(frozen.metrics.minutes, ' 分钟') }}</dd></div>
      <div><dt>采样次数</dt><dd>{{ frozen.metrics.samples }}</dd></div>
      <div><dt>起始内存</dt><dd>{{ show(frozen.metrics.startMiB, ' MiB') }}</dd></div>
      <div><dt>末次内存</dt><dd>{{ show(frozen.metrics.endMiB, ' MiB') }}</dd></div>
      <div><dt>峰值内存</dt><dd>{{ show(frozen.metrics.peakMiB, ' MiB') }}</dd></div>
      <div><dt>末次进程数</dt><dd>{{ show(frozen.metrics.processes, '') }}</dd></div>
      <div><dt>末次 CPU</dt><dd>{{ show(frozen.metrics.cpuPercent, '%') }}</dd></div>
      <div><dt>内存缺测次数</dt><dd>{{ frozen.metrics.missing }}</dd></div>
    </dl>
    <p>监控摘要只包含表中范围及数值。应用名称和采样时间仅供本机核对，不发送网址、标题、应用路径、进程号、端口、命令行或原始日志。</p>
    <details>
      <summary>采样说明（仅本机）</summary>
      <p>{{ source === 'live' ? '工作集包含共享内存。' : '跨个人资料汇总专用工作集，无法分摊至单个标签。' }}
        {{ source === 'history' ? '长期记录没有 CPU 样本。' : 'CPU 按整机计算，进程集合变化时可能缺测。' }}缺测不计为零。</p>
    </details>
    <div v-if="answer" class="ai-result" role="status">
      <section v-for="(title, key) in labels" :key="key">
        <strong>{{ title }}</strong>
        <ul><li v-for="(line, i) in answer[key]" :key="i"><bdi>{{ line }}</bdi></li></ul>
      </section>
      <small>请对照上方摘要核实。建议不会自动执行。</small>
    </div>
  </AiTask>
</template>

<style scoped>
.ai-analysis { justify-self: start; min-height: 32px; padding-inline: 10px; font-size: 13px; }
.ai-analysis svg { color: var(--accent); }
dl { display: grid; gap: 6px; grid-template-columns: repeat(auto-fit, minmax(min(134px, 100%), 1fr)); }
dl div { padding: 7px 9px; border-radius: 7px; background: var(--wash); }
dt { color: var(--muted); }
dd { font-weight: 600; }
.ai-result { display: grid; gap: 8px; border-top: 1px solid var(--border); padding-top: 10px; }
ul { margin: 3px 0 0; padding-left: 18px; }
</style>
