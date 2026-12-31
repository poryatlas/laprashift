<script setup lang="ts">
import { computed } from 'vue'
import { History, RefreshCw } from '@lucide/vue'
import AiAnalysis from './AiAnalysis.vue'
import { analyzeHistory, ranges, useChromeHistory } from './chromeHistory'
import { duration, historyDate, size } from './trafficReport'

const props = defineProps<{ visible: boolean }>()
const emit = defineEmits<{ ai: [] }>()
const { hours, data, busy, error, notice, refresh } = useChromeHistory(props)
const report = computed(() => data.value && analyzeHistory(data.value.points, hours.value, data.value.at))
const inRange = computed(() => {
  const range = report.value
  return range && data.value ? data.value.points.filter(p => p.at >= range.start && p.at <= range.end) : []
})
const latest = computed(() => report.value?.latest)
const trend = computed(() => latest.value?.trend)
const status = computed(() => {
  if (!props.visible) return '窗口已收起'
  if (!data.value) return busy.value ? '读取中…' : '状态未知'
  if (data.value.failed) return '记录异常停止'
  return data.value.running ? '记录中' : '记录已关闭'
})

function signed(bytes: number) {
  return (bytes > 0 ? '+' : bytes < 0 ? '−' : '') + size(Math.abs(bytes))
}
</script>

<template>
  <section class="history" aria-label="Chrome 长期内存分析">
    <div class="bar">
      <h2><History :size="17" aria-hidden="true" />长期内存分析</h2>
      <small role="status" :class="{ open: data?.running }">{{ status }}</small>
      <div class="bar record-controls">
        <button v-if="data" type="button" class="toggle" :disabled="busy || !visible"
          @click="refresh(data.running ? 'stop' : 'start')">
          {{ data.running ? '停止记录' : '开始长期记录' }}
        </button>
        <button v-else-if="error" type="button" :disabled="busy || !visible" @click="refresh('stop')">
          尝试停止记录
        </button>
        <button type="button" class="clear" :disabled="busy || !visible || !data || data.running"
          :title="data?.running ? '停止长期记录后可清空' : undefined"
          @click="refresh('clear')">清空全部记录</button>
      </div>
    </div>
    <p>默认关闭。确认后每分钟在本机记录 Chrome 专用工作集总量和进程数，不保存网页标题或地址。启动桌面端、查看或写入历史时清理 7 天前的记录。收起到托盘后继续记录，退出桌面端后停止，下次启动不会自动恢复。</p>
    <p v-if="data?.failed" class="error" role="alert">长期记录意外停止，请检查本机存储空间和目录权限后重新开始。</p>
    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <p v-if="notice" role="status">{{ notice }}</p>
    <div class="bar">
      <div class="bar ranges" role="group" aria-label="查看最近的长期记录">
        <button v-for="range in ranges" :key="range" type="button" :disabled="busy || !visible"
          :aria-pressed="range === hours" @click="hours = range">
          {{ range === 168 ? '7 天' : range + ' 小时' }}
        </button>
      </div>
      <button class="refresh" type="button" :disabled="busy || !visible" @click="refresh()">
        <RefreshCw :size="14" aria-hidden="true" />刷新
      </button>
    </div>
    <template v-if="report">
      <div v-if="report.chart && report.peak" class="graph">
        <p class="bar">
          <strong>峰值 {{ size(report.peak.bytes) }}</strong>
          <span>{{ historyDate.format(report.peak.at) }}</span>
          <span class="right">有效覆盖 {{ duration(report.covered) }}</span>
        </p>
        <svg viewBox="0 0 600 98" preserveAspectRatio="none" aria-hidden="true">
          <path d="M0 4H600M0 49H600M0 94H600" stroke="var(--border)" stroke-dasharray="4 4" />
          <path :d="report.chart.breaks" stroke="var(--accent)" stroke-dasharray="3 4" />
          <path :d="report.chart.line" stroke="currentColor" fill="none" stroke-linecap="round"
            stroke-linejoin="round" vector-effect="non-scaling-stroke" />
          <circle :cx="report.chart.peakX" :cy="report.chart.peakY" r="3" fill="var(--accent)" />
        </svg>
        <p class="bar ends">
          <span>{{ historyDate.format(report.start) }}</span>
          <span>{{ historyDate.format(report.end) }}</span>
        </p>
        <p>纵轴从 0 到峰值 · {{ report.count }} 个有效点 · 缺测 {{ report.missing }} 次 · {{ report.segments }} 段连续记录
          <template v-if="report.segments > 1"> · 竖虚线标记中断后恢复</template>
        </p>
      </div>
      <p v-else-if="report.missing">所选时段缺测 {{ report.missing }} 次，无法计算趋势。请确认 Chrome 正在运行且进程数据可读。</p>
      <p v-else>{{ data?.running ? '所选时段还没有记录，请等待下一次采样。' : '所选时段没有记录。可扩大查看范围或开始长期记录。' }}</p>

      <template v-if="latest">
        <p class="period">最近连续段 · {{ historyDate.format(latest.first.at) }} – {{ historyDate.format(latest.last.at) }}
          · {{ duration(latest.elapsed) }}</p>
        <div class="stats">
          <div><small>末次读数</small><strong>{{ size(latest.last.bytes) }}</strong></div>
          <div><small>首尾读数净变化</small><strong>{{ latest.elapsed ? signed(latest.change) : '—' }}</strong></div>
          <div><small>估算每小时变化</small><strong>{{ trend ? signed(trend.hourly) : '—' }}</strong></div>
        </div>
        <p v-if="trend" class="verdict" :class="{ growing: trend.sustained }">
          <strong>{{ trend.sustained ? '观察到持续增长' : '未达到持续增长条件' }}</strong>
          · 首尾时段中位数 {{ size(trend.first) }} → {{ size(trend.last) }}（{{ signed(trend.last - trend.first) }}），5 次相邻比较中有 {{ trend.rises }} 次上升。
        </p>
        <p v-else>连续数据不足。至少需要连续记录 30 分钟，且 6 个等长时段各有 3 个以上有效点，才能估算增长趋势。</p>
        <p v-if="latest.minProcesses !== latest.maxProcesses">
          此段进程数在 {{ latest.minProcesses }} 至 {{ latest.maxProcesses }} 之间变化。打开标签或新增渲染进程也会影响总量，建议保持标签和操作稳定后再比较。
        </p>
        <p v-else>此段进程数保持在 {{ latest.last.processes }} 个。进程数相同仍可能有进程更替。</p>
        <p>内存增长不能单独证明存在泄漏。可在 Chrome 中按 Shift + Esc，按内存占用排序，排查渲染进程和扩展。</p>
      </template>
      <p v-else-if="report.count">末次采样缺测，连续记录已中断。恢复后重新计算增量。</p>
      <AiAnalysis v-if="visible && inRange.length" :key="hours + '/' + data?.running" source="history"
        :points="inRange" @ai="emit('ai')" />
      <details v-if="report.chart">
        <summary>如何判断持续增长</summary>
        <p>覆盖时长只累计连续有效点之间的时间。暂停、重启、缺测或间隔过长时断开。图中每 {{ report.chart.minutes }} 分钟保留首尾和极值，分析使用最近连续段的原始读数。</p>
        <p>连续记录至少 30 分钟后，分成 6 个等长时段，比较各段中位数。取两两时段之间变化速率的中位数，降低短时尖峰的影响。估算速率为正、首尾时段中位数增加至少 64 MiB，且 5 次相邻比较至少 4 次上升，才提示持续增长。</p>
      </details>
    </template>
  </section>
</template>

<style scoped>
.history { display: grid; gap: 9px; border-top: 1px solid var(--border); padding-top: 14px; container-type: inline-size; }
.bar { display: flex; align-items: center; flex-wrap: wrap; gap: 6px 10px; }
.record-controls, .refresh, .right { margin-left: auto; }
.ranges { gap: 4px; }
button { font-size: 13px; min-height: 32px; padding-inline: 10px; }
h2 svg, .clear:enabled, .growing strong { color: var(--accent); }
.graph { background: var(--wash); border-radius: 9px; padding: 9px 12px; }
.graph svg { display: block; width: 100%; height: 112px; color: var(--sea); margin-block: 6px; overflow: visible; }
.ends { justify-content: space-between; font-size: 12px; margin-bottom: 5px; }
.period, .verdict { color: var(--ink); }
.stats { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; }
.stats strong { font-size: 17px; font-weight: 600; }
details { font-size: 13px; }
details p { margin-top: 5px; }
@container (max-width: 420px) {
  .record-controls, .right { margin-left: 0; }
  button { padding-inline: 7px; }
  .stats strong { font-size: 14px; }
}
</style>
