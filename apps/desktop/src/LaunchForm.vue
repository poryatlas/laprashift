<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { Activity, CircleCheck, CircleAlert, Monitor, Network, Play, Terminal } from '@lucide/vue'
import T3Environment from './T3Environment.vue'
import { codexEvidence, codexLaunch, explain, time, usePortCheck, type Plan, type Target } from './session'

const props = defineProps<{
  target: Target | null, busy: boolean, submitting: boolean, initialPort: number | null
}>()
const emit = defineEmits<{
  launch: [plan: Plan, port: number | null]
  running: []
  blocked: [error: 'codex_busy' | 'codex_pending']
  reselect: [error: 'discord_updated' | 't3_updated' | 'codex_updated']
}>()
const desktop = isTauri()
const mode = ref<'inherit' | 'http'>(props.initialPort ? 'http' : 'inherit')
const input = ref(String(props.initialPort ?? 10808))
const port = computed(() => {
  if (mode.value !== 'http' || !/^[0-9]{1,5}$/.test(input.value)) return null
  const value = Number(input.value)
  return value > 0 && value <= 65535 ? value : null
})
defineExpose({ port })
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
let revision = 0
let preparing = false
let disposed = false

// The parent keys this form by the native selection. Only a user choice
// starts a preview. The initial standalone tool has no IPC side effects.
onBeforeUnmount(() => { disposed = true })
watch([mode, input], () => {
  revision++
  reset()
  void generatePreview()
}, { flush: 'sync' })
if (props.target) void generatePreview()

async function generatePreview() {
  const current = revision
  const target = props.target
  plan.value = null
  preview.value = ''
  failure.value = ''
  if (mode.value === 'http' && !port.value) return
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
    else if (target && (error === 'discord_updated' || error === 't3_updated' || error === 'codex_updated')) emit('reselect', error)
    else failure.value = target ? explain(error) : '未能生成参数。'
  } finally {
    preparing = false
    if (target && !disposed && current !== revision) void generatePreview()
  }
}

function submit() {
  if (!plan.value || props.busy || status.value === 'checking') return
  // The parent locks submission synchronously. Keep the complete preview
  // visible while the native side checks the port and application.
  emit('launch', plan.value, port.value)
}
</script>

<template>
  <fieldset v-if="!target || target.supportsProxy" :disabled="busy">
    <legend>{{ target ? '本次启动' : '独立工具 · 仅预览参数和检测端口' }}</legend>
    <label class="choice" :class="{ selected: mode === 'inherit' }">
      <Monitor aria-hidden="true" />
      <span>沿用原设置<small>保留现有代理配置</small></span>
      <input v-model="mode" type="radio" name="route" value="inherit" />
    </label>
    <label class="choice" :class="{ selected: mode === 'http' }">
      <Network aria-hidden="true" />
      <span>指定本机代理
        <small v-if="target?.t3Proxy || target?.codexProxy || target?.discordProxy">启动参数和进程环境</small>
        <small v-else>HTTP 或 mixed 端口</small>
      </span>
      <input v-model="mode" type="radio" name="route" value="http" />
    </label>
  </fieldset>
  <h2 v-else><Monitor aria-hidden="true" :size="17" />沿用原设置</h2>

  <section v-if="mode === 'http'" class="proxy">
    <label for="port">本机端口</label>
    <div class="controls">
      <div class="address">
        <span>http://127.0.0.1 :</span>
        <input id="port" v-model="input" inputmode="numeric" autocomplete="off" :disabled="busy"
          spellcheck="false" :aria-invalid="!port" aria-describedby="result" />
      </div>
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

  <footer class="preview">
    <h2>
      <Terminal aria-hidden="true" :size="17" />
      {{ plan?.allProxy || endpoint || target?.codexProxy ? '本次启动预览' : target ? '启动参数预览' : 'Chromium 启动参数预览' }}
    </h2>
    <div role="status">
      <span v-if="failure" class="error">{{ failure }}</span>
      <template v-else-if="plan?.allProxy || endpoint">
        <p>Chromium 参数 <code>{{ preview }}</code></p>
        <T3Environment v-if="endpoint" :endpoint="endpoint" :codex="!!plan?.codexEndpoint" />
        <p v-else>仅本次 Discord 进程树 <code>ALL_PROXY={{ plan?.allProxy }}</code></p>
      </template>
      <code v-else>{{ preview || (port || mode === 'inherit' ? '正在生成…' : '等待有效端口') }}</code>
      <p v-if="target?.codexProxy && plan">{{ target.skydive ? '通过 chatgpt-desktop.exe 冷启动 Skydive，宿主运行中自动跳过。' : codexLaunch }}{{ codexEvidence }}</p>
    </div>
    <button v-if="failure" type="button" :disabled="busy" @click="generatePreview">重新生成</button>
  </footer>

  <div v-if="target" class="actions">
    <p v-if="target.t3Proxy || target.discordProxy || mode === 'http'">
      <template v-if="target.t3Proxy">点击后将正常打开 T3 Code。</template>
      <template v-if="target.discordProxy">点击后将正常打开 Discord。</template>
      <template v-if="mode === 'http'">启动前会检测端口。无法连接时不会启动。</template>
    </p>
    <button id="launch" class="primary" type="button"
      :disabled="busy || !plan || status === 'checking'" @click="submit">
      <Play aria-hidden="true" :size="16" />{{ submitting ? '正在提交…' : '仅本次启动' }}
    </button>
  </div>
</template>
