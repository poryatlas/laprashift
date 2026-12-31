<script setup lang="ts">
import { computed, ref } from 'vue'
import { Activity, CircleAlert, Pause, Play } from '@lucide/vue'
import AiAnalysis from './AiAnalysis.vue'
import { trend, useLiveMonitor, type Metric } from './liveMonitor'
import { time, type Target } from './session'

const props = defineProps<{ target: Target, visible: boolean, savedPort?: number | null }>()
const emit = defineEmits<{ ai: [] }>()
const { seconds, paused, latest, points, error } = useLiveMonitor(props)
const metrics = {
  cpu: 'CPU', workingSet: '内存工作集', tcpConnections: '本机 TCP', processes: '进程数',
}
const selected = ref<Metric>('cpu')
const last = computed(() => points.value.at(-1))
const chart = computed(() => trend(points.value, selected.value))
const status = computed(() => {
  if (paused.value) return '已暂停'
  if (error.value) return '采样失败'
  if (!latest.value) return '正在采样…'
  return latest.value.processes ? '采样中' : '未发现运行实例'
})
const connection = computed(() => {
  const sample = latest.value
  if (!sample) return '无数据'
  if (!sample.processes) return '未发现运行实例'
  if (sample.tcpConnections === null) return '无法读取本机 TCP 连接'
  if (!sample.tcpConnections) return '未观察到本机 TCP 连接'
  const port = props.savedPort
  const ports = sample.portCounts.map(([port, count]) => `${port}（${count} 条）`).join('、')
  if (!port) return ports
  return ports + (sample.ports.includes(port) ? ' · 观察到下次启动端口' : ' · 未观察到下次启动端口')
})

function format(key: Metric, value: number | null | undefined) {
  if (value == null) return '无数据'
  if (key === 'cpu') return value > 0 && value < .1 ? '<0.1%' : value.toFixed(1) + '%'
  if (key === 'workingSet') {
    const mib = value / 1048576
    if (mib >= 1024) return (mib / 1024).toFixed(2) + ' GiB'
    return mib > 0 && mib < .1 ? '<0.1 MiB' : mib.toFixed(1) + ' MiB'
  }
  return String(value)
}
</script>

<template>
  <section class="monitor" aria-label="实时监控">
    <div class="monitor-bar">
      <h2><Activity :size="17" aria-hidden="true" />实时监控</h2>
      <p>
        <span role="status">{{ status }}</span>
        <time v-if="last" :datetime="new Date(last.at).toISOString()">末次 {{ time(last.at) }}</time>
      </p>
      <div class="monitor-tools">
        <select v-model.number="seconds" aria-label="采样间隔">
          <option v-for="delay in [2, 5, 10]" :key="delay" :value="delay">每 {{ delay }} 秒</option>
        </select>
        <button type="button" :disabled="!visible" @click="paused = !paused">
          <component :is="paused ? Play : Pause" :size="14" aria-hidden="true" />
          {{ paused ? '继续' : '暂停' }}
        </button>
      </div>
    </div>
    <p v-if="error" role="alert" class="error">
      <CircleAlert :size="16" aria-hidden="true" />{{ error }}{{ paused ? '' : '将自动重试。' }}
    </p>
    <div class="metrics" role="group" aria-label="选择趋势指标">
      <button v-for="(name, key) in metrics" :key="key" type="button"
        :aria-pressed="key === selected" @click="selected = key">
        <small>{{ name }}</small>
        <strong>{{ format(key, latest ? last?.[key] : null) }}</strong>
      </button>
    </div>
    <div class="trend">
      <p>
        <span>{{ metrics[selected] }} 趋势 · 最多 15 分钟</span>
        <span v-if="chart">峰值 {{ format(selected, chart.peak) }}</span>
      </p>
      <svg v-if="chart" viewBox="0 0 500 72" preserveAspectRatio="none" aria-hidden="true">
        <path d="M0 2H500M0 36H500M0 70H500" stroke="var(--border)" stroke-width="1" stroke-dasharray="4 4" />
        <path :d="chart.area" fill="currentColor" opacity=".1" />
        <path :d="chart.line" stroke="currentColor" stroke-width="2" fill="none"
          vector-effect="non-scaling-stroke" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
      <small v-else>
        {{ !paused && latest?.cpuTicks && selected === 'cpu' ? '等待下一次采样计算 CPU 占用' : '暂无趋势数据' }}
      </small>
      <p v-if="chart && last">
        <span>{{ points.length > 1 ? time(points[0].at) : '' }}</span>
        <span>{{ time(last.at) }}</span>
      </p>
    </div>
    <div class="monitor-ports">
      <small>下次启动</small>
      <span>{{ savedPort === undefined ? '未保存' : savedPort === null ? '沿用原设置' : '本机端口 ' + savedPort }}</span>
      <small>{{ paused ? '末次连接' : '当前连接' }}</small>
      <span>{{ connection }}</span>
    </div>
    <p>来自 Windows 进程和 TCP 表，仅统计所选路径的进程。CPU 按整机计算，工作集含共享内存。回环 TCP 连接可能漏掉短连接，端口不能证明代理生效。</p>
    <AiAnalysis v-if="visible" :key="target.id + '/' + seconds + '/' + paused" source="live"
      :application="target.name" :points="points" @ai="emit('ai')" />
  </section>
</template>

<style scoped>
.monitor {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 10px;
  font-variant-numeric: tabular-nums;
  container-type: inline-size;
}
.monitor-bar, .monitor-tools, .trend p {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.monitor-bar { gap: 6px 12px; }
.monitor-bar h2 svg { color: var(--accent); }
.monitor-tools { margin-left: auto; }
.monitor-tools button, select { min-height: 32px; padding: 0 10px; font-size: 13px; }
select {
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--paper);
  color: var(--ink);
  font-family: inherit;
  cursor: pointer;
}
.metrics { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 8px; }
.metrics button { display: block; padding: 7px 4px; overflow-wrap: anywhere; }
.metrics strong { font-size: 16px; font-weight: 600; }
.trend {
  border-radius: 8px;
  background: var(--wash);
  padding: 8px 12px;
}
.trend p { justify-content: space-between; }
.trend svg, .trend small { display: block; width: 100%; height: 72px; margin-block: 5px; }
.trend svg { overflow: visible; color: var(--sea); }
.trend small { display: grid; place-items: center; height: 92px; }
.monitor-ports {
  display: grid;
  grid-template-columns: max-content minmax(0, 1fr);
  gap: 4px 12px;
  font-size: 13px;
  overflow-wrap: anywhere;
}
.monitor-ports span { max-height: 6em; overflow: auto; }
@container (max-width: 460px) {
  .monitor-tools { margin-left: 0; }
  .metrics { grid-template-columns: repeat(2, minmax(0, 1fr)); }
}
</style>
