<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { Activity, CircleAlert, Info, RefreshCw } from '@lucide/vue'
import T3Environment from './T3Environment.vue'
import { codexEvidence, exitHint, explain, selectionExpired, time, usePortCheck, type Attempt, type Report, type Target } from './session'

const props = defineProps<{
  target: Target
  demo: boolean
  attempt: Attempt | null
  observation: Report | null
  busy: boolean
  inspecting: boolean
  blocked: string
}>()
defineEmits<{ inspect: [], edit: [] }>()

const heading = ref<HTMLElement>()
onMounted(() => heading.value?.focus())

const { status, check, at } = usePortCheck()
// Rechecking an instance must leave the submitted request and its preflight intact.
const original = computed(() => props.attempt?.report ?? props.observation!)
const latest = computed(() => props.observation ?? original.value)
const snapshot = computed(() => latest.value.snapshot)
const endpoint = computed(() => props.attempt?.codexEndpoint ?? props.attempt?.t3Endpoint)
const pending = computed(() => props.blocked === 'codex_pending' || original.value.error === 'codex_pending')
const mayHaveStarted = computed(() => !props.demo &&
  (original.value.request === 'submitted' || original.value.request === 'unknown' || pending.value))
const possibleHandoff = computed(() => mayHaveStarted.value && snapshot.value?.processes.length === 0)
const canPrepare = computed(() => !props.target.readOnly && !mayHaveStarted.value &&
  !selectionExpired(original.value.error) && original.value.error !== 'codex_early_exit')
const running = computed(() => !!snapshot.value?.processes.length || latest.value.error === 'already_running')
const hint = computed(() => canPrepare.value && running.value && exitHint(props.target))
const reselectHost = computed(() => props.target.codexProxy &&
  (props.target.running || props.blocked || original.value.error === 'codex_busy'))
const ports = computed(() => [...new Set(snapshot.value?.processes.flatMap(p => p.ports))])
const requests = {
  skipped: '未执行', submitted: '系统已接受请求', failed: '提交失败',
  verified: '验证程序已收到预览中的参数', unknown: '提交结果不明',
}
const probes = {
  skipped: '未执行', open: 'TCP 可达', closed: '无法连接', unknown: '结果不明',
  idle: '', checking: '检测中…', error: '检测未完成，请重试',
}
const connection = computed(() => {
  if (props.demo) return '未检查。验证程序不产生业务流量。'
  if (!snapshot.value || possibleHandoff.value) return '无法确认连接归属'
  if (!snapshot.value.processes.length) return '未发现运行中的实例'
  if (!snapshot.value.tcp) return '未能读取 TCP 连接，无法判断'
  const port = props.attempt?.port
  if (port && original.value.request === 'submitted') {
    if (ports.value.includes(port)) return '已观察到目标端口连接 · ' + port
    return '未观察到目标端口 ' + port + ' 的连接，可能遗漏短连接'
      + (ports.value.length ? '。其他本机端口 · ' + ports.value.join('、') : '')
  }
  return ports.value.length
    ? '已观察到本机 TCP 连接 · ' + ports.value.join('、')
    : '未观察到本机 TCP 连接，可能遗漏短连接'
})
const canEdit = computed(() => {
  if (!canPrepare.value || reselectHost.value) return false
  if (props.demo) return true
  if (snapshot.value) return !latest.value.error && !snapshot.value.processes.length
  return props.attempt && !props.observation && (
    original.value.request === 'failed' || original.value.error === 'port_closed' ||
    original.value.error === 'proxy_conflict' || original.value.error === 't3_conflict' ||
    original.value.error === 'codex_conflict'
  )
})
</script>

<template>
  <section class="diagnostics">
    <h2 ref="heading" tabindex="-1">本次诊断 <time>{{ time(latest.at) }}</time></h2>
    <div role="status">
      <p v-if="original.error && attempt" class="error">
        <CircleAlert aria-hidden="true" :size="17" />
        {{ original.error === 'already_running' ? '提交时发现已有实例，未再次启动。' : '提交时 · ' + explain(original.error) }}
      </p>
      <p v-if="observation?.error" class="error">
        <CircleAlert aria-hidden="true" :size="17" />{{ explain(observation.error) }}
      </p>
      <p v-if="target.codexProxy" class="notice">
        <Info aria-hidden="true" :size="17" />ChatGPT / Codex 与 Skydive 共享宿主。{{ codexEvidence }}
      </p>
      <p v-else-if="!demo" class="notice">
        <Info aria-hidden="true" :size="17" />本机端口可能用于其他服务。代理协议和本次业务均未验证。
      </p>
      <dl>
        <template v-if="attempt">
          <dt>本次入口</dt>
          <dd>{{ attempt.routeLabel }}</dd>
        </template>
        <dt>启动请求</dt>
        <dd>
          {{ requests[original.request] }} <time v-if="attempt">{{ time(original.at) }}</time>
        </dd>
        <dt>代理参数</dt>
        <dd>
          <template v-if="!attempt">未检查，未添加参数</template>
          <template v-else>
            {{ original.request === 'verified' ? '已核对' : '计划' }} ·
            <code>{{ attempt.args.join(' ') || '不添加代理参数' }}</code>
          </template>
        </dd>
        <template v-if="attempt?.allProxy">
          <dt>进程环境</dt>
          <dd>计划 · <code>ALL_PROXY={{ attempt.allProxy }}</code>（仅本次 Discord 进程树）</dd>
        </template>
        <template v-else-if="endpoint">
          <dt>计划环境</dt>
          <dd><T3Environment :endpoint="endpoint" :codex="!!attempt?.codexEndpoint" /></dd>
        </template>
        <dt>端口检测</dt>
        <dd>
          <template v-if="attempt?.port">{{ attempt.port }} · </template>{{ probes[original.probe] }}
          <time v-if="attempt && original.probe !== 'skipped'">{{ time(original.at) }}</time>
        </dd>
        <dt>实例状态</dt>
        <dd v-if="demo">无窗口，仅核对参数</dd>
        <dd v-else-if="possibleHandoff">未发现所选路径的进程，可能已转交，无法确认应用状态。</dd>
        <dd v-else-if="!snapshot">{{ latest.error === 'already_running' ? '已有实例' : '未确认' }}</dd>
        <dd v-else-if="!snapshot.processes.length">未运行</dd>
        <dd v-else>
          <details>
            <summary>已核对 {{ snapshot.processes.length }} 个进程 · 查看 PID 和端口</summary>
            <div v-for="process in snapshot.processes" :key="process.pid + '-' + process.started">
              PID {{ process.pid }} · {{ !snapshot.tcp ? '无法判断' : process.ports.join('、') || '未观察到连接' }}
            </div>
          </details>
        </dd>
        <dt>当前连接</dt>
        <dd>{{ connection }} <time v-if="!demo">{{ time(latest.at) }}</time></dd>
        <template v-if="status !== 'idle'">
          <dt>端口复查</dt>
          <dd>{{ attempt?.port }} · {{ probes[status] }} <time v-if="at">{{ time(at) }}</time></dd>
        </template>
      </dl>
      <p v-if="possibleHandoff">再次启动前，请自行确认应用及托盘状态，再重新选择应用。</p>
      <p v-else-if="hint">{{ hint }}</p>
      <p v-else-if="reselectHost && !running">确认共享宿主已退出后，请重新选择应用再启动。</p>
    </div>
    <div class="actions">
      <button v-if="canEdit" id="edit" :disabled="busy || status === 'checking'" @click="$emit('edit')">
          {{ attempt ? '调整本次入口' : '准备启动' }}
      </button>
      <button v-if="attempt?.port" id="recheck" :disabled="busy || status === 'checking'"
        @click="check(attempt.port)">
        <Activity aria-hidden="true" :size="16" />复查端口
      </button>
      <button v-if="!demo" id="inspect" class="primary" :disabled="busy" @click="$emit('inspect')">
        <RefreshCw aria-hidden="true" :size="16" />{{ inspecting ? '复查中…' : '复查当前实例' }}
      </button>
    </div>
  </section>
</template>
