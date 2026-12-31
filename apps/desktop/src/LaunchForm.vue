<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { Activity, CircleCheck, CircleAlert, Monitor, Network, Play, Terminal } from '@lucide/vue'
import T3Environment from './T3Environment.vue'
import { parsePort } from './preferences'
import { codexEvidence, codexLaunch, explain, selectionExpired, time, usePortCheck, type Plan, type Route, type SelectionError, type Target } from './session'

const props = defineProps<{
  target: Target | null, busy: boolean, submitting: boolean, initialPort: number | null
  tool: boolean, route?: Route, pending: boolean, defer: boolean
}>()
const emit = defineEmits<{
  launch: [plan: Plan, port: number | null]
  running: []
  blocked: [error: 'codex_busy' | 'codex_pending']
  reselect: [error: SelectionError]
}>()
const desktop = isTauri()
// Only the standalone argument tool and the built-in verifier have local
// inputs. The launch target always uses the same route as its list row.
const toolMode = ref<'inherit' | 'http'>(props.initialPort ? 'http' : 'inherit')
const input = ref(String(props.initialPort ?? 10808))
const port = computed(() => props.tool
  ? toolMode.value === 'inherit' ? null : parsePort(input.value) ?? undefined
  : props.route?.port)
const { status, at, reset, check } = usePortCheck()
const messages = {
  idle: '支持 HTTP 端口及 Mihomo 的 mixed 端口。',
  checking: '正在尝试连接本机端口…',
  open: 'TCP 连接成功。代理协议和应用流量仍需验证。',
  closed: '无法连接。请检查本机代理是否已启动及端口是否正确。',
  error: '检测未完成，请在桌面窗口中重试。',
}
const plan = ref<Plan | null>(null)
const endpoint = computed(() => plan.value?.codexEndpoint ?? plan.value?.t3Endpoint)
const preview = ref('不添加代理参数')
const failure = ref('')
const deferred = ref(props.defer)
let revision = 0
let preparing = false
let disposed = false

// The parent keys this form by the native selection. Only a user choice
// starts a preview. The initial standalone tool has no IPC side effects.
onBeforeUnmount(() => { disposed = true })
watch(port, () => {
  revision++
  reset()
  void generatePreview()
}, { flush: 'sync' })
if (props.target && !deferred.value) void generatePreview()

async function generatePreview() {
  deferred.value = false
  const current = revision
  const target = props.target
  plan.value = null
  preview.value = ''
  failure.value = ''
  if (port.value === undefined) return
  if (!desktop) {
    preview.value = '请在桌面窗口中生成启动参数。'
    return
  }
  // A prepared plan supersedes the previous one on the native side. Finish
  // one request before preparing only the newest edits for this selection.
  if (target && preparing) return
  preparing = !!target
  try {
    let args: string[]
    if (target) {
      const generated = await invoke<Plan>('prepare_launch', { id: target.id, port: port.value })
      if (current !== revision) return
      plan.value = generated
      args = generated.args
    } else {
      args = await invoke<string[]>('preview_chromium', { port: port.value })
    }
    if (current === revision) preview.value = args.length ? args.join(' ') : '不添加代理参数'
  } catch (error) {
    if (disposed || current !== revision) return
    if (target && error === 'already_running') emit('running')
    else if (target && (error === 'codex_busy' || error === 'codex_pending')) emit('blocked', error)
    else if (target && selectionExpired(error)) emit('reselect', error)
    else failure.value = target ? explain(error) : '未能生成参数。'
  } finally {
    preparing = false
    if (target && !disposed && current !== revision) void generatePreview()
  }
}

async function submit() {
  // A confirmed exit never prepares a launch. The first explicit start
  // can prepare on demand, provided the choice did not change meanwhile.
  if (deferred.value && !props.busy && !props.pending && port.value !== undefined) {
    const current = revision
    const endpoint = props.route?.endpoint
    await generatePreview()
    if (disposed || current !== revision || endpoint !== props.route?.endpoint) return
  }
  if (!plan.value || props.busy || props.pending || port.value === undefined || status.value === 'checking') return
  // The parent locks submission synchronously. Keep the complete preview
  // visible while the native side checks the port and application.
  emit('launch', plan.value, port.value)
}
</script>

<template>
  <fieldset v-if="tool" :disabled="busy">
    <legend>{{ target ? '本次启动' : '独立工具 · 仅预览参数和检测端口' }}</legend>
    <label class="choice" :class="{ selected: toolMode === 'inherit' }">
      <Monitor aria-hidden="true" />
      <span>沿用原设置<small>保留现有代理配置</small></span>
      <input v-model="toolMode" type="radio" name="route" value="inherit" />
    </label>
    <label class="choice" :class="{ selected: toolMode === 'http' }">
      <Network aria-hidden="true" />
      <span>指定本机代理
        <small>HTTP 或 mixed 端口</small>
      </span>
      <input v-model="toolMode" type="radio" name="route" value="http" />
    </label>
  </fieldset>
  <section v-if="tool ? toolMode === 'http' : port" class="proxy">
    <label v-if="tool" for="port">本机端口</label>
    <div class="controls">
      <div v-if="tool" class="address">
        <span>http://127.0.0.1 :</span>
        <input id="port" v-model="input" inputmode="numeric" autocomplete="off" :disabled="busy"
          spellcheck="false" :aria-invalid="!port" aria-describedby="result" />
      </div>
      <code v-else>http://127.0.0.1:{{ port }}</code>
      <button type="button" :disabled="busy || !desktop || !port || status === 'checking'"
        @click="port && check(port)">
        <Activity aria-hidden="true" :size="17" />
        {{ status === 'checking' ? '检测中…' : '检测端口' }}
      </button>
    </div>
    <p id="result" role="status" :class="!port ? 'error' : status">
      <template v-if="!port">{{ explain('invalid_port') }}</template>
      <template v-else-if="!desktop">端口检测需要在桌面窗口中运行。</template>
      <template v-else>
        <CircleCheck v-if="status === 'open'" aria-hidden="true" :size="16" />
        <CircleAlert v-if="status === 'closed' || status === 'error'" aria-hidden="true" :size="16" />
        {{ messages[status] }} {{ at ? time(at) : '' }}
      </template>
    </p>
  </section>

  <details v-if="!tool" :open="!!failure" class="launch-details" @toggle="deferred && generatePreview()">
    <summary>启动参数与进程环境</summary>
    <footer class="preview">
      <div role="status">
        <span v-if="failure" class="error">{{ failure }}</span>
        <template v-else-if="plan?.allProxy || endpoint">
          <p>Chromium 参数 <code>{{ preview }}</code></p>
          <T3Environment v-if="endpoint" :endpoint="endpoint" :codex="!!plan?.codexEndpoint" />
          <p v-else>仅本次 Discord 进程树 <code>ALL_PROXY={{ plan?.allProxy }}</code></p>
        </template>
        <code v-else>{{ preview || (port !== undefined ? '正在生成…' : '等待有效入口') }}</code>
        <p v-if="target?.codexProxy && plan">{{ target.skydive ? '通过 chatgpt-desktop.exe 冷启动 Skydive，宿主运行中自动跳过。' : codexLaunch }}{{ codexEvidence }}</p>
      </div>
      <button v-if="failure" type="button" :disabled="busy" @click="generatePreview">重新生成</button>
    </footer>
  </details>
  <footer v-else class="preview">
    <h2>
      <Terminal aria-hidden="true" :size="17" />
      {{ target ? '启动参数预览' : 'Chromium 启动参数预览' }}
    </h2>
    <div role="status">
      <span v-if="failure" class="error">{{ failure }}</span>
      <code v-else>{{ preview || (port !== undefined ? '正在生成…' : '等待有效端口') }}</code>
    </div>
    <button v-if="failure" type="button" :disabled="busy" @click="generatePreview">重新生成</button>
  </footer>

  <div v-if="target" class="actions">
    <p v-if="target.t3Proxy || target.discordProxy || port">
      <template v-if="target.t3Proxy">点击后将正常打开 T3 Code。</template>
      <template v-if="target.discordProxy">点击后将正常打开 Discord。</template>
      <template v-if="port">启动前会检测端口。无法连接时不会启动。</template>
    </p>
    <button id="launch" class="primary" type="button"
      :disabled="busy || pending || port === undefined || (!plan && !deferred) || status === 'checking'" @click="submit">
      <Play aria-hidden="true" :size="16" />{{ submitting ? '正在提交…' : tool ? '仅本次启动' : '启动' }}
    </button>
  </div>
</template>
