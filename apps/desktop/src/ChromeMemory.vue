<script setup lang="ts">
import { computed, ref } from 'vue'
import { Activity, Pause, Play } from '@lucide/vue'
import ChromeHistory from './ChromeHistory.vue'
import AiAnalysis from './AiAnalysis.vue'
import { growth, useChromeMemory } from './chromeMemory'
import { trend } from './liveMonitor'
import { time } from './session'

const props = defineProps<{
  visible: boolean
  windowCount: number
  tabCount: number
  tabScope: string
  discardedCount: number
}>()
const emit = defineEmits<{ ai: [] }>()
const { running, error, latest, history, enabled, minutes, threshold, hold, alert } = useChromeMemory(props)
const metrics = { workingSet: '专用工作集', cpu: 'CPU', processes: '进程数' }
type Metric = keyof typeof metrics
const selected = ref<Metric>('workingSet')
const last = computed(() => history.value.at(-1))
const chart = computed(() => trend(history.value, selected.value))
const change = computed(() => latest.value && growth(history.value))
const status = computed(() => {
  if (!running.value) return last.value ? '已暂停' : '尚未采样'
  if (error.value) return '采样失败'
  if (!latest.value) return '正在采样…'
  if (!latest.value.processes) return latest.value.unverified ? '未核实到 Chrome 进程' : '未发现 Chrome'
  return '每 5 秒采样'
})

function format(key: Metric, value?: number | null) {
  if (value == null) return '—'
  if (key === 'cpu') return value > 0 && value < .1 ? '<0.1%' : value.toFixed(1) + '%'
  if (key === 'processes') return String(value)
  const mib = value / 1048576
  if (mib >= 1024) return (mib / 1024).toFixed(2) + ' GiB'
  return mib > 0 && mib < .1 ? '<0.1 MiB' : mib.toFixed(1) + ' MiB'
}

function duration(ms: number) {
  const seconds = Math.round(ms / 1000)
  if (seconds < 60) return seconds + ' 秒'
  return Math.floor(seconds / 60) + ' 分' + (seconds % 60 ? ' ' + seconds % 60 + ' 秒' : '钟')
}
</script>

<template>
  <section class="memory" aria-label="Chrome 资源监控">
    <div class="row">
      <h2><Activity :size="17" aria-hidden="true" />Chrome 整体资源</h2>
      <p>
        <span role="status">{{ status }}</span>
        <time v-if="last" :datetime="new Date(last.at).toISOString()">末次 {{ time(last.at) }}</time>
      </p>
      <button id="chrome-live-toggle" type="button" :disabled="!visible" @click="running = !running">
        <component :is="running ? Pause : Play" :size="14" aria-hidden="true" />
        {{ running ? '暂停采样' : last ? '继续采样' : '开始采样' }}
      </button>
    </div>
    <p v-if="error" role="alert" class="error">暂时无法读取进程数据。{{ running ? '5 秒后重试。' : '' }}</p>
    <div class="metrics" role="group" aria-label="选择 Chrome 趋势指标">
      <button v-for="(label, key) in metrics" :key="key" type="button"
        :aria-pressed="selected === key" @click="selected = key">
        <small>{{ label }}</small>
        <strong>{{ format(key, latest ? last?.[key] : null) }}</strong>
      </button>
    </div>
    <p v-if="latest?.unverified">仅统计已核实的进程。另有 {{ latest.unverified }} 个同名进程无法核实，未计入合计和增长提醒。</p>
    <p v-if="latest?.processes && latest.privateWorkingSet === null">Windows 未能提供完整的专用工作集，内存暂时缺测。</p>
    <div class="plot">
      <p class="row">
        <span>{{ metrics[selected] }}趋势 · 最多 15 分钟</span>
        <span v-if="chart">峰值 {{ format(selected, chart.peak) }}</span>
      </p>
      <svg v-if="chart" viewBox="0 0 500 72" preserveAspectRatio="none" aria-hidden="true">
        <path d="M0 2H500M0 36H500M0 70H500" stroke="var(--border)" stroke-dasharray="4 4" />
        <path :d="chart.area" fill="currentColor" opacity=".12" />
        <path :d="chart.line" fill="none" stroke="currentColor" vector-effect="non-scaling-stroke"
          stroke-linecap="round" stroke-linejoin="round" />
      </svg>
      <small v-else-if="selected === 'cpu' && latest?.cpuTicks">等待进程集合稳定后计算 CPU 占用</small>
      <small v-else>{{ running || last ? '暂无可用数据' : '点击「开始采样」查看趋势，无需连接扩展。' }}</small>
      <p v-if="chart && last" class="row">
        <span>{{ history.length > 1 ? time(history[0].at) : '' }}</span>
        <span>{{ time(last.at) }}</span>
      </p>
    </div>
    <p v-if="change" class="delta">
      {{ duration(change.elapsed) }}内，内存{{ change.bytes > 0 ? '增加' : change.bytes < 0 ? '减少' : '未变' }}
      <strong v-if="change.bytes">{{ format('workingSet', Math.abs(change.bytes)) }}</strong>
      <span v-if="windowCount && tabCount >= 0 && change.tabs !== null">
        · <template v-if="change.tabElapsed !== change.elapsed">{{ duration(change.tabElapsed) }}内，</template>已授权标签数{{ change.tabs ? (change.tabs > 0 ? '增加 ' : '减少 ') + Math.abs(change.tabs) : '未变' }}
      </span>
    </p>
    <p v-if="windowCount">扩展已授权范围 · {{ windowCount }} 个窗口
      <template v-if="tabCount >= 0"> · {{ tabCount }} 个标签 · {{ discardedCount }} 个休眠</template>
      <template v-else> · 标签数据未授权</template>
    </p>
    <p v-else>当前没有来自扩展的窗口和标签数据。</p>
    <p>按 Windows 标准安装路径识别 Chrome，跨个人资料汇总。CPU 按整机计算，内存按进程去重，无法分摊到单个标签。暂停或缺测后重新计算增量。</p>
    <AiAnalysis v-if="visible" :key="tabScope + '/' + running" source="memory" :points="history" @ai="emit('ai')" />
    <div class="reminders">
      <label><input v-model="enabled" type="checkbox" />持续增长提醒</label>
      <div v-if="enabled" class="row">
        近
        <select v-model.number="minutes" aria-label="观察时长">
          <option v-for="n in [5, 10, 15]" :key="n" :value="n">{{ n }} 分钟</option>
        </select>
        增长至少
        <select v-model.number="threshold" aria-label="内存增量">
          <option v-for="n in [256, 512, 1024, 2048]" :key="n" :value="n">{{ n }} MiB</option>
        </select>
        并持续
        <select v-model.number="hold" aria-label="持续时长">
          <option v-for="n in [1, 2, 5]" :key="n" :value="n">{{ n }} 分钟</option>
        </select>
      </div>
      <p v-if="enabled">仅在此页采样时提醒。低于阈值满 {{ hold }} 分钟后可再次提醒，不会自动关闭标签。</p>
      <p v-if="alert.active" role="alert" class="notice">内存增量已持续达到阈值。可在 Chrome 任务管理器核查渲染进程、扩展和 GPU 占用。</p>
    </div>
  </section>
  <ChromeHistory :visible="visible" @ai="emit('ai')" />
</template>

<style scoped>
.memory { display: grid; gap: 10px; font-variant-numeric: tabular-nums; container-type: inline-size; }
.row, label { display: flex; gap: 6px 10px; align-items: center; flex-wrap: wrap; }
.row button { margin-left: auto; font-size: 13px; min-height: 32px; }
h2 svg { color: var(--accent); }
.metrics { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; }
.metrics button { display: block; padding: 8px 3px; overflow-wrap: anywhere; }
.metrics strong { font-size: 18px; font-weight: 600; }
.plot { background: var(--wash); border-radius: 9px; padding: 9px 12px; }
.plot p { justify-content: space-between; }
.plot svg, .plot small { display: block; width: 100%; height: 96px; margin-block: 5px; }
.plot svg { color: var(--sea); overflow: visible; }
.plot small { display: grid; place-items: center; text-align: center; }
.delta { color: var(--ink); font-size: 14px; }
.reminders { display: grid; gap: 8px; border-top: 1px solid var(--border); padding-top: 10px; font-size: 13px; }
label { width: fit-content; cursor: pointer; font-weight: 600; }
input { width: 15px; height: 15px; margin: 0; accent-color: var(--ink); }
select { min-height: 30px; border: 1px solid var(--border); border-radius: 7px; background: var(--paper); color: inherit; font: inherit; }
@container (max-width: 420px) {
  .row button { margin-left: 0; }
  .metrics strong { font-size: 15px; }
}
</style>
