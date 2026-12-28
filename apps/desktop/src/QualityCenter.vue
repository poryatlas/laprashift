<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { Activity, CircleStop, RefreshCw, ScanSearch, Trash2 } from '@lucide/vue'
import { parsePort, type Preferences } from './preferences'
import { cadence, destinations, type QualityConfig, type QualityController, type QualityHint } from './quality'
import { time } from './session'
import QualityReport from './QualityReport.vue'
import QualityConnection from './QualityConnection.vue'

const props = defineProps<{
  settings?: Preferences, visible: boolean, hint?: QualityHint, quality: QualityController
}>()
const session = computed(() => props.quality.state)
const fixed = computed(() => props.quality.occupied)
const disabled = computed(() => props.quality.busy || !props.quality.ready || !!props.quality.syncError || !props.visible)
const endpoints = computed(() => props.settings?.endpoints ?? [])
const endpointId = ref(props.hint?.endpoint && endpoints.value.some(item =>
  item.id === props.hint?.endpoint && item.port === props.hint.port) ? props.hint.endpoint : 0)
const manual = ref(String(props.hint?.port ?? session.value?.port ?? 10808))
const endpoint = computed(() => endpoints.value.find(item => item.id === endpointId.value))
const port = computed(() => endpointId.value ? endpoint.value?.port ?? null : parsePort(manual.value))
const target = ref<QualityConfig['target']>('local')
const interval = ref(0)
const archive = ref(false)
const review = ref<{ config: QualityConfig, previous: number | null }>()
const removing = ref<number>()
const urls = {
  local: '', microsoft: 'https://www.microsoft.com/robots.txt', cloudflare: 'https://www.cloudflare.com/robots.txt',
}
const label = computed(() => {
  if (props.quality.syncError) return '状态未知'
  if (!props.quality.ready) return '正在读取'
  const state = session.value
  if (!state) return '未开启'
  if (!state.running) return state.probing ? '正在结束' : state.interval ? '已停止' : '本次已结束'
  if (state.alert) return '连续失败'
  return state.probing ? '正在检测' : '监控中'
})
onMounted(() => { void props.quality.sync() })
watch([target, interval, archive, port, endpointId, () => props.visible, () => session.value?.id, () => props.quality.syncError], () => {
  review.value = undefined
  removing.value = undefined
})

function prepare() {
  if (disabled.value || fixed.value || !port.value) return
  removing.value = undefined
  props.quality.error = ''
  review.value = {
    config: { target: target.value, port: port.value, interval: interval.value, ...(archive.value && { archive: true }) },
    previous: session.value?.id ?? null,
  }
}

async function start() {
  if (!review.value || disabled.value || fixed.value) return
  const { config, previous } = review.value
  review.value = undefined
  await props.quality.start(config, previous)
}

async function clear() {
  if (!removing.value || disabled.value || fixed.value) return
  const id = removing.value
  removing.value = undefined
  await props.quality.clear(id)
}
</script>

<template>
  <section class="center" aria-label="诊断中心">
    <div class="bar heading-row">
      <h2><Activity :size="18" aria-hidden="true" />连接质量</h2>
      <span class="status" :class="{ warning: session?.alert, active: session?.running }" role="status">{{ label }}</span>
      <span class="spacer"></span>
      <button type="button" id="sync-quality" :disabled="quality.busy" @click="quality.sync">
        <RefreshCw aria-hidden="true" :size="14" />刷新状态
      </button>
      <button v-if="session?.running" type="button" id="stop-quality" :disabled="quality.busy" @click="quality.stop(session.id)">
        <CircleStop aria-hidden="true" :size="15" />停止检测
      </button>
      <button v-else-if="session && !fixed && !removing" id="clear-quality" type="button" :disabled="disabled"
        @click="review = undefined; removing = session.id"><Trash2 :size="14" aria-hidden="true" />清空本次</button>
    </div>
    <p v-if="quality.error || quality.eventError" role="alert" class="error">{{ quality.error || quality.eventError }}</p>
    <p v-if="quality.syncError" role="alert" class="error">{{ quality.syncError }}{{ session ? ' 下方仅显示上次读取的结果。' : '' }}</p>
    <div v-if="session && fixed" class="running">
      <p><strong>{{ destinations[session.target] }} · 127.0.0.1:{{ session.port }}</strong>
        · {{ cadence(session.interval) }} · {{ time(session.startedAt) }} 开始</p>
      <p v-if="quality.syncError">可通过托盘菜单检查或停止检测。</p>
      <p v-else-if="!session.running">已停止安排新检测。当前请求结束后会释放资源，结果不计入统计。</p>
      <p v-else-if="session.interval">收起到托盘后仍会继续。检测端口保持不变，修改入口后请停止并重新开启。</p>
      <p v-if="!quality.syncError && session.running && session.alert" role="alert">连续三次检测失败，已记录异常。下次成功时会记录恢复。</p>
    </div>
    <div v-else-if="removing" class="bar review">
      <p class="spacer">确定清空本次检测和事件记录？已保存的本机历史保留，可在事件中心单独清除。</p>
      <button type="button" @click="removing = undefined">取消</button>
      <button type="button" class="primary" id="confirm-clear-quality" :disabled="disabled" @click="clear">确认清空</button>
    </div>
    <div v-else-if="review" class="review">
      <h2>核对检测范围</h2>
      <p><strong>127.0.0.1:{{ review.config.port }} · {{ destinations[review.config.target] }} · {{ cadence(review.config.interval) }}</strong></p>
      <p v-if="review.config.target === 'local'">仅连接本机端口，随即断开。不会发送 HTTP 请求。</p>
      <p v-else>先测试本机端口，再通过此代理发送 HTTPS HEAD 到 <code>{{ urls[review.config.target] }}</code>。
        仅将 2xx 视为成功，不跟随重定向。代理和目标可能记录请求。</p>
      <p v-if="review.config.interval">切换页面或收起到托盘后继续。可在诊断中心或托盘停止，退出启动台即结束。</p>
      <p>{{ review.config.archive ? '本机保存入口端口、目标类型、检测时间、耗时和结果，最多回看 7 天。读写时清理过期记录，可在事件中心清除。' : '本次检测仅保存在内存中。' }}</p>
      <p v-if="session">确认启动后将替换本次检测和事件记录。</p>
      <div class="bar end">
        <button type="button" id="cancel-quality" @click="review = undefined">返回修改</button>
        <button type="button" class="primary" id="confirm-quality" :disabled="disabled" @click="start">
          {{ review.config.target === 'local' ? '确认开始' : '在 Windows 中确认' }}
        </button>
      </div>
    </div>
    <template v-else>
      <div class="fields">
        <label>本机入口
          <select id="quality-endpoint" v-model="endpointId" :disabled="disabled">
            <option :value="0">手动输入端口</option>
            <option v-for="item in endpoints" :key="item.id" :value="item.id">{{ item.name }} · {{ item.port }}</option>
          </select>
        </label>
        <label>127.0.0.1
          <input v-if="!endpointId" id="quality-port" v-model="manual" inputmode="numeric" autocomplete="off"
            :aria-invalid="!port" :disabled="disabled" aria-label="检测端口" />
          <output v-else>{{ port ?? '已移除' }}</output>
        </label>
        <label>检测目标
          <select id="quality-target" v-model="target" :disabled="disabled">
            <option value="local">仅本机 TCP</option>
            <option value="microsoft">Microsoft · HTTPS</option>
            <option value="cloudflare">Cloudflare · HTTPS</option>
          </select>
        </label>
        <label>频率
          <select id="quality-interval" v-model="interval" :disabled="disabled">
            <option v-for="n in [0, 30, 60, 300]" :key="n" :value="n">{{ cadence(n) }}</option>
          </select>
        </label>
        <button id="review-quality" type="button" class="primary" :disabled="disabled || !port" @click="prepare">
          <ScanSearch aria-hidden="true" :size="16" />{{ interval ? '核对监控' : '核对检测' }}
        </button>
      </div>
      <label class="archive"><input id="quality-archive" v-model="archive" type="checkbox" :disabled="disabled" />
        保存质量历史到本机 · 在事件中心最多回看 7 天</label>
      <p v-if="!port" class="error" role="alert">请重新选择入口，或填写 1 到 65535 之间的整数端口。</p>
      <p v-else-if="target === 'local'">检查本机端口能否接受连接。选择 HTTPS 目标可进一步检查代理链路。</p>
      <p v-else>通过本机 HTTP 或 mixed 入口请求 <code>{{ urls[target] }}</code>。仅在确认后发送。</p>
    </template>
    <QualityConnection v-if="settings?.entries.length" :entries="settings.entries" :visible="visible"
      :initial-key="hint?.key" :port="session?.port ?? port" :session-id="session?.id" />
    <QualityReport v-if="session" :state="session" />
    <div v-else class="guide">
      <h2>如何判断连接问题</h2>
      <div>
        <p><strong>01　检查本机入口</strong>无法连接时，先核对代理工具的监听端口。</p>
        <p><strong>02　检查代理链路</strong>端口可达后，检查 HTTPS 响应状态和耗时。</p>
        <p><strong>03　对照应用连接</strong>从已保存应用读取连接，核对实际出现的端口。</p>
      </div>
    </div>
    <p v-if="session?.archiveError" role="alert" class="error">部分检测结果未能写入本机历史，请查看磁盘空间和目录权限。检测仍可继续。</p>
    <p class="privacy">{{ session?.archive ? '本次已选择保存质量历史。' : '默认仅在内存中记录。' }}此页显示最近 120 个样本和 60 条事件。重开后不会自动检测。</p>
  </section>
</template>

<style scoped>
.center { background: var(--paper); border: 1px solid var(--border); border-radius: 13px; padding: 18px; display: grid; gap: 13px; overflow-wrap: anywhere; }
.center > * { min-width: 0; }
.bar, .fields { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
.spacer { flex: 1 1 auto; }
.heading-row h2 { font-size: 16px; }
button, input, select, output { font: inherit; font-size: 13px; min-height: 34px; padding-inline: 10px; }
input, select, output { display: block; min-width: 0; color: var(--ink); background: var(--paper); border: 1px solid var(--border); border-radius: 8px; width: 100%; }
input[aria-invalid="true"] { border-color: var(--accent); }
output { padding: 6px; background: var(--wash); }
.fields { align-items: end; gap: 10px; }
.fields label { flex: 1 1 115px; font-size: 13px; color: var(--muted); display: grid; gap: 5px; min-width: 0; }
.fields label:first-child, .fields label:nth-child(3) { flex: 1.6 1 165px; }
.fields label:nth-child(2) { flex: .7 1 82px; }
.fields button { font-weight: 600; }
.status { color: var(--muted); font-size: 12px; background: var(--wash); border-radius: 6px; padding: 3px 8px; }
.active { color: var(--ink); background: var(--selected); }
.warning { color: var(--accent); }
.running, .guide, .review { border-radius: 9px; background: var(--wash); padding: 13px; }
.running p + p, .review p, .end { margin-top: 6px; }
.end { justify-content: end; }
strong { color: var(--ink); }
.guide > div { display: grid; grid-template-columns: repeat(3, 1fr); gap: 14px; margin-top: 12px; }
.guide strong { display: block; margin-bottom: 5px; }
.privacy { font-size: 12px; }
.archive { font-size: 13px; display: flex; align-items: center; gap: 7px; color: var(--ink); }
.archive input { accent-color: var(--sea); width: 15px; height: 15px; min-height: 0; margin: 0; }
@media (max-width: 690px) {
  .guide > div { grid-template-columns: 1fr; }
  .fields button { flex: 1 1 130px; }
}
</style>
