<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { BellRing, ScanLine } from '@lucide/vue'
import { savedName, time } from './session'
import type { Saved } from './preferences'
import type { TrafficHealth } from './traffic'
import { nodeName } from './trafficReport'
import { eventNames, category, eventValue } from './trafficEvents'

const props = defineProps<{ health: TrafficHealth, entries: Saved[], disabled: boolean, at: number }>()
const emit = defineEmits<{ watchNode: [key: string, node: string | null, direct: boolean] }>()
const app = ref('')
const node = ref('')
const direct = ref(false)
const choices = computed(() => props.entries.filter(item => props.health.apps.includes(item.key)))
const rules = computed(() => Object.entries(props.health.rules))
const canApply = computed(() => !props.disabled && props.health.nodes.includes(node.value) &&
  choices.value.some(item => item.key === app.value) && (props.health.rules[app.value]?.node !== node.value ||
    props.health.rules[app.value]?.direct !== (direct.value || node.value === 'DIRECT')))
const name = (key: string) => {
  const item = choices.value.find(item => item.key === key)
  if (!item) return '已移除 · ' + key.slice(0, 6)
  const text = savedName(item.path)
  return choices.value.some(e => e.key !== key && savedName(e.path) === text)
    ? text + ' · ' + key.slice(0, 6) : text
}
watch(app, key => {
  const existing = props.health.rules[key]
  direct.value = existing?.node !== 'DIRECT' && !!existing?.direct
  node.value = existing?.node ?? ''
})
const includeDirect = computed({
  get: () => node.value === 'DIRECT' || direct.value,
  set: (value: boolean) => { direct.value = value },
})
const status: Record<string, string> = {
  waiting: '等待可核对的连接', aligned: '与预期一致', mixed: '同时出现其他节点', different: '偏离预期',
}
</script>

<template>
  <section class="health" aria-label="实时诊断">
    <div v-if="health.alerts.length" class="alerts" role="alert">
      <h3><BellRing :size="15" aria-hidden="true" /> {{ health.alerts.length }} 项告警待恢复</h3>
      <ul>
        <li v-for="event in health.alerts" :key="JSON.stringify([event.kind, event.app, event.node, event.at])">
          <time>{{ time(event.at) }}</time> · {{ eventNames[category(event.kind)] }}
          <template v-if="event.app"> · {{ name(event.app) }}</template>
          <template v-if="event.node"> · {{ nodeName(event.node) }}</template>
          <template v-if="eventValue(event.kind, event.value)"> · {{ eventValue(event.kind, event.value) }}</template>
        </li>
      </ul>
    </div>
    <h3><ScanLine aria-hidden="true" :size="16" />节点核对</h3>
    <div v-if="choices.length" class="config">
      <select id="watch-app" v-model="app" aria-label="核对应用" :disabled="disabled">
        <option value="">选择应用</option>
        <option v-for="item in choices" :key="item.key" :value="item.key">{{ name(item.key) }}</option>
      </select>
      <select id="watch-node" v-model="node" aria-label="预期节点" :disabled="disabled || !app">
        <option value="">{{ health.nodes.length ? '选择预期节点' : '等待本次观察到节点' }}</option>
        <option v-for="item in health.nodes" :key="item" :value="item">{{ nodeName(item) }}</option>
      </select>
      <label><input v-model="includeDirect" type="checkbox" :disabled="disabled || node === 'DIRECT'" />核对直连</label>
      <button id="apply-watch" type="button" :disabled="!canApply" @click="emit('watchNode', app, node, includeDirect)">
        {{ health.rules[app] ? '更新核对' : '开始核对' }}
      </button>
    </div>
    <div v-for="[key, rule] of rules" :key="key" class="rule">
      <span><strong>{{ name(key) }}</strong> · 预期 {{ nodeName(rule.node) }} · {{ rule.direct ? '含直连' : '忽略直连' }}</span>
      <b :class="{ issue: rule.streak === 3 }">{{ status[rule.status] }}
        <template v-if="rule.streak">（{{ rule.streak }}/3）</template>
      </b>
      <button type="button" class="unwatch" :disabled="disabled" @click="emit('watchNode', key, null, false)">取消核对</button>
    </div>
    <p v-if="choices.length">仅核对本次记录中观察到的节点。连续 3 次全部偏离才告警，混合分流和缺测不累计。停止记录后核对结束，不会自动改路由。</p>
    <p v-else>如需按应用核对预期节点，请先保存应用，并在开启流量记录时勾选应用采集。</p>
    <details v-if="choices.length"><summary>应用资源告警条件</summary>
      <p>工作集持续 5 分钟增长至少 256 MiB 且增幅不低于 25%，前后半段各增至少 64 MiB。增长可能来自正常负载。</p>
      <p>单个应用占全机 CPU 至少 80% 持续 2 分钟，或进程数较稳定基线增加至少 5 个且增幅不低于 50% 持续 2 分钟。</p>
    </details>
    <p v-if="health.delayError" class="issue" role="status">
      {{ health.delayError === 'traffic_identity' ? '无法复核内核身份，已跳过参考延迟。' : '暂时无法读取节点测速记录，流量采样继续。' }}
    </p>
    <p>参考延迟取自内核最近 10 分钟的测速记录，与应用请求耗时分开计算。
      {{ health.limit ? '连续 3 个新测量值达到 ' + health.limit + ' ms 时告警。' : '延迟告警已关闭。' }}
    </p>
    <small v-if="at">上次采样 {{ health.samplingMs }} ms · 写入 {{ health.writingMs }} ms · 无记录或超过时限的测速显示为缺测</small>
  </section>
</template>

<style scoped>
.health { border-top: 1px solid var(--border); padding-top: 10px; display: grid; gap: 8px; }
.config, h3, label, .rule { display: flex; align-items: center; flex-wrap: wrap; gap: 6px 9px; }
h3, b, strong { color: var(--ink); font-size: 13px; margin: 0; }
.config select { flex: 1 1 130px; min-width: 0; border-radius: 8px; background: var(--paper); color: var(--ink); border: 1px solid var(--border); }
select, button { font: inherit; min-height: 32px; padding-inline: 9px; }
label { cursor: pointer; }
input { accent-color: var(--sea); }
.rule span { flex: 1 1 160px; }
.issue, .alerts h3 { color: var(--accent); }
.alerts { background: var(--paper); border-left: 3px solid var(--accent); padding: 9px 12px; border-radius: 6px; }
ul { margin: 6px 0 0; padding: 0; list-style: none; line-height: 1.7; max-height: 105px; overflow: auto; }
small { font-size: 12px; }
</style>
