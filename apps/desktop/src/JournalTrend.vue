<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { qualityTrend, type Stats } from './journal'
import { destinations } from './quality'
import { formatMs } from './qualityReport'
import { historyDate } from './trafficReport'

const props = defineProps<{ row: Stats, hours: number, at: number }>()
defineEmits<{ close: [] }>()
const chart = computed(() => qualityTrend(props.row.trend, props.at, props.hours))
const label = computed(() => '入口 ' + props.row.port + ' · ' + destinations[props.row.target] + ' 耗时趋势')
const cursor = ref<number>()
const index = computed(() => cursor.value ?? chart.value.latest)
const detail = computed(() => chart.value.bars[index.value].detail)
const slider = ref<HTMLElement>()
onMounted(() => slider.value?.focus())
</script>

<template>
  <section id="journal-trend" class="trend" :aria-label="label" @keydown.esc.prevent="$emit('close')">
    <div class="line">
      <strong>{{ label }}</strong>
      <small>每 {{ chart.minutes }} 分钟一段 · 左右键查看</small>
      <button type="button" @click="$emit('close')">收起趋势</button>
    </div>
    <div class="line legend">
      <span><i class="median" />P50</span><span><i class="high" />P95</span>
      <span><i class="failure" />含失败</span><span><i class="missing" />含缺测</span>
      <span><i class="empty" />无记录</span>
      <small v-if="chart.peak">最高 P95 {{ formatMs(chart.peak) }}</small>
    </div>
    <div ref="slider" class="plot" role="slider" tabindex="0" :aria-label="label" aria-valuemin="0"
      :aria-valuemax="chart.bars.length - 1" :aria-valuenow="index" :aria-valuetext="detail"
      @keydown.left.down.prevent="cursor = Math.max(0, index - 1)"
      @keydown.right.up.prevent="cursor = Math.min(chart.bars.length - 1, index + 1)"
      @keydown.home.prevent="cursor = 0" @keydown.end.prevent="cursor = chart.bars.length - 1">
      <span v-for="(bar, i) in chart.bars" :key="i" :class="{ active: index === i }"
        @pointerenter="cursor = i" @click="cursor = i">
        <i v-if="bar.empty" class="empty" />
        <i v-if="bar.p95 != null" class="high" :style="{ height: bar.p95 / (chart.peak || 1) * 100 + '%' }" />
        <i v-if="bar.p50 != null" class="median" :style="{ height: bar.p50 / (chart.peak || 1) * 100 + '%' }" />
        <i v-if="bar.failed" class="failure" />
        <i v-if="bar.missing" class="missing" />
      </span>
    </div>
    <div class="line axis"><time>{{ historyDate.format(chart.start) }}</time><time>{{ historyDate.format(at) }}</time></div>
    <p>{{ detail }}</p>
  </section>
</template>

<style scoped>
.trend { background: var(--wash); border-radius: 9px; padding: 10px 13px; }
.line, .legend span { display: flex; flex-wrap: wrap; gap: 4px 10px; align-items: center; }
button { margin-left: auto; padding-inline: 8px; font-size: 13px; min-height: 28px; }
.legend { color: var(--muted); margin-top: 5px; }
.legend span { gap: 5px; }
.plot { display: flex; height: 66px; margin: 9px 0 24px; cursor: crosshair; border-bottom: 1px solid var(--border); }
.plot span { position: relative; flex: 1; }
.active { background: var(--border); outline: 1px solid var(--muted); }
i { width: 10px; height: 10px; background: var(--sea); }
.high { background: #8cb2c9; }
.empty { height: 1px; background: var(--muted); }
.missing { height: 3px; background: var(--ink); }
.failure { width: 7px; height: 7px; border-radius: 50%; background: var(--accent); }
.plot i { position: absolute; width: 74%; left: 50%; transform: translateX(-50%); bottom: 0; min-height: 2px; }
.plot .empty { min-height: 1px; bottom: -1px; }
.plot .failure { bottom: -10px; max-width: 7px; }
.plot .missing { bottom: -17px; }
.axis { justify-content: space-between; }
time { margin: 0; font-size: 12px; }
p { margin-top: 4px; color: var(--ink); }
@media (prefers-color-scheme: dark) {
  .high { background: #49738e; }
  .median { background: #a5d2ee; }
}
</style>
