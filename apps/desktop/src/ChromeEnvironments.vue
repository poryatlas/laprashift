<script lang="ts">
// In-memory only. Navigating away unmounts the Chrome panel, including during a one-off edit.
const drafts = reactive(new Map<string, { once: boolean, choice: EnvironmentChoice }>())
</script>

<script setup lang="ts">
import { computed, nextTick, reactive, ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Activity, Link2, Play, Plus, RefreshCw } from '@lucide/vue'
import EndOptions from './EndOptions.vue'
import ChromeEnvironmentRoute from './ChromeEnvironmentRoute.vue'
import {
  environmentChoice, environmentRoute, validEnvironmentName, type ChromeEnvironment, type EnvironmentChoice,
} from './chrome'
import { routeName, type Endpoint } from './preferences'
import { explain, time } from './session'

const props = defineProps<{ visible: boolean, endpoints: Endpoint[], disabled?: boolean }>()
const emit = defineEmits<{ busy: [value: boolean], memory: [], connect: [] }>()
const rows = shallowRef<ChromeEnvironment[]>([])
const loading = ref(false)
const submitting = ref(false)
const busy = computed(() => !!props.disabled || submitting.value || !props.visible)
const live = ref(false)
const readError = ref('')
const error = ref('')
const notice = ref('')
const targetId = ref('')
const activeRow = computed(() => rows.value.find(row => row.id === targetId.value))
const feedback = computed(() => submitting.value ? '正在处理，请稍候…' : error.value || notice.value)
const creating = ref(false)
const newName = ref('')
const newChoice = ref<EnvironmentChoice>({ mode: 'inherit' })
const renaming = ref('')
const name = ref('')
const undo = shallowRef<{ id: string, previous: EnvironmentChoice }>()
const confirmation = shallowRef<ChromeEnvironment>()
const dialog = ref<HTMLDialogElement>()
watch(confirmation, (pending, _, cleanup) => {
  if (!pending) return
  const timer = window.setTimeout(() => {
    confirmation.value = undefined
    error.value = explain('stale_plan')
    targetId.value = pending.id
    void refresh()
  }, 120_000)
  cleanup(() => window.clearTimeout(timer))
})
const states = { stopped: '未运行', running: '运行中', unverified: '未核实' }
const errors: Record<string, string> = {
  chrome_env_name: '请使用 1 至 32 个字的环境名称，至少包含一个文字或数字。',
  chrome_env_duplicate: '已有同名环境，请换一个名称。',
  chrome_env_full: '最多可保存 32 个独立环境。',
  chrome_env_unavailable: '无法读写独立环境。请检查本机数据目录权限和可用空间。',
  chrome_env_changed: '独立环境或目录已变化，请重新检查。',
  chrome_unavailable: '未能核实本机安装的 Google Chrome 稳定版，请检查安装位置。',
  chrome_policy: '无法确认 Chrome 策略允许独立目录，已停止启动。请核对浏览器策略。',
  endpoint_changed: '入口已变更或移除，请重新选择。',
  proxy_unavailable: '本机代理入口不可用，未启动 Chrome。请检查代理服务和端口。',
  already_running: '此环境已在运行。请先退出该环境，再用所选入口启动。',
  exit_failed: '未能确认退出。请检查该环境的窗口和后台进程，处理首次使用或保存提示后再手动结束。',
  exit_timeout: '等待退出超时，请核对 Chrome 提示。未自动强制结束。',
}
function describe(failure: unknown) {
  return typeof failure === 'string' && Object.hasOwn(errors, failure) ? errors[failure] : explain(failure)
}

let generation = 0
function display(next: ChromeEnvironment[]) {
  if (!Array.isArray(next)) throw 'chrome_env_unavailable'
  rows.value = next
  for (const id of drafts.keys()) if (!next.some(row => row.id === id)) drafts.delete(id)
  readError.value = ''
}
async function refresh() {
  if (!props.visible || loading.value || submitting.value || confirmation.value) return
  const token = ++generation
  loading.value = true
  try {
    const next = await invoke<ChromeEnvironment[]>('chrome_env_list')
    if (token === generation) display(next)
  } catch (failure) {
    if (token === generation) readError.value = describe(failure)
  } finally {
    if (token === generation) loading.value = false
  }
}
watch(() => props.visible, (shown, _, cleanup) => {
  if (!shown) return
  void refresh()
  cleanup(() => {
    generation++
    loading.value = false
    confirmation.value = undefined
    rows.value = []
  })
}, { immediate: true })
watch(() => props.visible && live.value, (enabled, _, cleanup) => {
  if (!enabled) return
  const timer = window.setInterval(refresh, 5000)
  cleanup(() => window.clearInterval(timer))
})

async function submit(command: 'save' | 'launch' | 'remove' | 'end', args: Record<string, unknown>) {
  if (busy.value || readError.value) return false
  // Ignore an older sample even if its response arrives after a command.
  generation++
  loading.value = false
  submitting.value = true
  emit('busy', true)
  targetId.value = typeof args.id === 'string' ? args.id : ''
  error.value = notice.value = ''
  try {
    const next = await invoke<ChromeEnvironment[]>('chrome_env_' + command, args)
    if (props.visible) display(next)
    return true
  } catch (failure) {
    if (command === 'end' && failure === 'stop_cancelled') notice.value = '已取消，未发送退出请求。'
    else error.value = describe(failure)
    return false
  } finally {
    submitting.value = false
    emit('busy', false)
    // The native confirmation consumes the reviewed token, even on cancel.
    if (error.value || (command === 'end' && notice.value)) void refresh()
  }
}

function choice(row: ChromeEnvironment) {
  return drafts.get(row.id)?.choice ?? environmentChoice(row, props.endpoints)
}
function route(row: ChromeEnvironment) {
  return environmentRoute(choice(row), props.endpoints)
}
function setOnce(row: ChromeEnvironment, once: boolean) {
  undo.value = undefined
  error.value = notice.value = ''
  if (once) drafts.set(row.id, { once, choice: choice(row) })
  else drafts.delete(row.id)
}
function choose(row: ChromeEnvironment, value: EnvironmentChoice) {
  const once = !!drafts.get(row.id)?.once
  error.value = notice.value = ''
  undo.value = undefined
  drafts.set(row.id, { once, choice: value })
  if (!once && value.mode !== 'manual') void remember(row, value)
}
async function remember(row: ChromeEnvironment, value: EnvironmentChoice, reverting = false) {
  const selected = environmentRoute(value, props.endpoints)
  if (!selected || drafts.get(row.id)?.once) return
  const previous = environmentChoice(row, props.endpoints)
  if (!await submit('save', { id: row.id, name: row.name, ...selected })) return
  drafts.delete(row.id)
  undo.value = !reverting && environmentRoute(previous, props.endpoints) ? { id: row.id, previous } : undefined
  const label = routeName(selected.port, selected.endpoint, props.endpoints)
  notice.value = row.name + (reverting ? ' · 已恢复' : ' · 已记住') + label + (row.status === 'running' ? '，当前实例不变。' : '。')
}
function revert(row: ChromeEnvironment) {
  if (undo.value?.id === row.id) void remember(row, undo.value.previous, true)
}
async function create() {
  const selected = environmentRoute(newChoice.value, props.endpoints)
  if (!validEnvironmentName(newName.value) || !selected) return
  if (!await submit('save', { id: null, name: newName.value.trim(), ...selected })) return
  creating.value = false
  newName.value = ''
  newChoice.value = { mode: 'inherit' }
  notice.value = '已创建独立环境，点击「启动」打开 Chrome。'
}
async function rename(row: ChromeEnvironment) {
  const selected = environmentRoute(environmentChoice(row, props.endpoints), props.endpoints)
  if (!validEnvironmentName(name.value) || !selected) return
  if (!await submit('save', { id: row.id, name: name.value.trim(), ...selected })) return
  renaming.value = ''
  undo.value = undefined
  notice.value = '名称已更新，仍使用原来的独立目录。'
}
function ready(row: ChromeEnvironment) {
  const draft = drafts.get(row.id)
  return row.status === 'stopped' && (!draft || draft.once) && !!route(row)
}
async function launch(row: ChromeEnvironment) {
  const selected = route(row)
  if (!selected || !ready(row)) return
  if (!await submit('launch', { id: row.id, ...selected, once: !!drafts.get(row.id)?.once })) return
  drafts.delete(row.id)
  const current = rows.value.find(item => item.id === row.id)
  notice.value = row.name + ' · ' + routeName(selected.port, selected.endpoint, props.endpoints)
    + (current?.status === 'running' ? ' · 已启动。' : ' · 启动请求已提交，请重新检查。')
}
function canEnd(row: ChromeEnvironment) {
  return row.status === 'running' && !!row.endToken
}
async function end(row: ChromeEnvironment, force: boolean) {
  // Windows reviews the named environment once and revalidates ownership
  // after the prompt. Do not offer a second target if a sample is in flight.
  if (busy.value || loading.value || confirmation.value || !canEnd(row) || !rows.value.includes(row)) return
  if (await submit('end', { id: row.id, token: row.endToken, force })) {
    notice.value = row.name + ' · 原实例已退出。'
  }
}
async function reviewRemoval(row: ChromeEnvironment) {
  if (busy.value || confirmation.value) return
  confirmation.value = row
  await nextTick()
  dialog.value?.showModal()
}
async function confirmRemoval(event: MouseEvent) {
  const row = confirmation.value
  if (!row || !dialog.value?.contains(event.currentTarget as Node)) return
  confirmation.value = undefined
  const current = rows.value.find(item => item.id === row.id)
  if (!current || current.name !== row.name || current.endToken !== row.endToken) {
    targetId.value = row.id
    error.value = explain('instance_changed')
    return
  }
  if (await submit('remove', { id: row.id })) notice.value = row.name + ' · 已解除关联，浏览器数据仍保留在本机。'
}
</script>

<template>
  <section class="environments" aria-label="Chrome 独立环境">
    <header class="line">
      <h2 class="grow">独立环境 <small>{{ rows.length }} / 32</small></h2>
      <label><input v-model="live" type="checkbox" :disabled="busy" />每 5 秒采样</label>
      <button type="button" :disabled="busy || loading" @click="refresh">
        <RefreshCw :size="14" aria-hidden="true" />重新检查
      </button>
      <button v-if="rows.length && !creating" type="button" class="primary" :disabled="busy || rows.length >= 32"
        @click="creating = true"><Plus :size="15" aria-hidden="true" />新建环境</button>
    </header>
    <p>使用已安装的 Chrome，每个环境单独保留登录、书签和缓存。首次打开需自行登录，不复制日常资料，无需扩展。</p>
    <p v-if="!visible" role="status">窗口已收起</p>
    <p v-else-if="readError" role="alert" class="error">{{ readError }} 请重新检查。</p>
    <p v-else-if="!rows.length && loading" role="status">正在检查独立环境…</p>
    <template v-else>
      <p v-if="!activeRow && feedback" :class="error ? 'error' : 'notice'" :role="error ? 'alert' : 'status'">{{ feedback }}</p>
      <form v-if="!rows.length || creating" class="create" @submit.prevent="create">
        <label>环境名称
          <input id="chrome-env-name" v-model="newName" :disabled="busy" autocomplete="off" placeholder="例如 工作"
            :aria-invalid="!!newName && !validEnvironmentName(newName)" />
        </label>
        <div class="field">启动入口
          <ChromeEnvironmentRoute v-model="newChoice" name="新环境" :endpoints="endpoints" :disabled="busy" />
        </div>
        <div class="line">
          <button v-if="rows.length" type="button" :disabled="busy" @click="creating = false">取消</button>
          <button id="chrome-env-create" class="primary" :disabled="busy || !validEnvironmentName(newName)
            || !environmentRoute(newChoice, endpoints)"><Plus :size="14" aria-hidden="true" />创建环境</button>
        </div>
        <small v-if="newName && !validEnvironmentName(newName)" class="error" role="alert">
          名称限 1 至 32 个字，可用文字、数字、空格及 ._-·()（），至少包含一个文字或数字。
        </small>
      </form>
      <section v-for="row of rows" :key="row.id" class="environment" :aria-label="row.name">
        <div class="environment-status">
          <div class="line">
            <h2><bdi>{{ row.name }}</bdi></h2>
            <strong :class="{ running: row.status === 'running' }">{{ states[row.status] }}</strong>
            <time>{{ time(row.at) }}</time>
          </div>
          <template v-if="row.status === 'running'">
            <small>启动时 · {{ routeName(row.startedPort) }}</small>
            <small v-if="row.startedPort !== null">
              {{ row.observed === null ? '连接未核实' : row.observed ? '已观察到目标端口连接' : '未观察到目标端口连接' }}
            </small>
            <small v-if="row.processes != null">
              {{ row.processes }} 个进程 · {{ row.privateWorkingSet == null ? '内存缺测' : (row.privateWorkingSet / 1048576).toFixed(1) + ' MiB' }}
              · CPU {{ row.cpuPercent == null ? '—' : row.cpuPercent.toFixed(1) + '%' }}
            </small>
            <small v-if="!canEnd(row)">请在该环境内退出 Chrome。</small>
          </template>
          <small v-else-if="row.status === 'unverified'">请在 Chrome 内核对窗口和后台进程，再重新检查。</small>
        </div>
        <div class="field route-selection">
          <div class="line">
            <span class="grow">{{ row.status === 'running' ? '下次启动入口' : '启动入口' }}</span>
            <label><input type="checkbox" :disabled="busy" :aria-label="row.name + '仅这次'"
              :checked="!!drafts.get(row.id)?.once" @change="setOnce(row, ($event.target as HTMLInputElement).checked)" />仅这次</label>
          </div>
          <ChromeEnvironmentRoute :model-value="choice(row)" :name="row.name" :endpoints="endpoints"
            :disabled="busy" @update:model-value="choose(row, $event)" />
          <small v-if="drafts.get(row.id)?.once">
            默认 · {{ row.endpointChanged ? '入口已变化' : routeName(row.port, row.endpoint, endpoints) }}
          </small>
          <div v-else-if="drafts.has(row.id)" class="line">
            <button type="button" :disabled="busy || !route(row)" @click="remember(row, choice(row))">记住入口</button>
            <button type="button" :disabled="busy" @click="setOnce(row, false)">取消</button>
          </div>
          <button v-else-if="undo?.id === row.id" type="button" :disabled="busy || !environmentRoute(undo.previous, endpoints)"
            @click="revert(row)">撤销</button>
        </div>
        <div class="line environment-actions">
          <EndOptions :key="row.endToken ?? row.id" :name="row.name" :disabled="busy || !canEnd(row)" :refreshing="loading"
            @end="end(row, $event)" />
          <button type="button" class="primary launch" :disabled="busy || !ready(row)" @click="launch(row)">
            <Play :size="14" aria-hidden="true" />启动
          </button>
        </div>
        <p v-if="activeRow === row && feedback" class="feedback" :class="error ? 'error' : 'notice'"
          :role="error ? 'alert' : 'status'">{{ feedback }}</p>
        <div class="line manage">
          <form v-if="renaming === row.id" class="line" @submit.prevent="rename(row)">
            <input v-model="name" :disabled="busy" aria-label="新环境名称" autocomplete="off" />
            <button :disabled="busy || !validEnvironmentName(name) || name.trim() === row.name">确认改名</button>
            <button type="button" :disabled="busy" @click="renaming = ''">取消</button>
          </form>
          <button v-else type="button" :disabled="busy || row.endpointChanged" @click="renaming = row.id; name = row.name">改名</button>
          <button type="button" :disabled="busy" @click="reviewRemoval(row)">解除关联</button>
        </div>
      </section>
    </template>
    <p>本机代理请使用 HTTP 或 mixed 端口。启动参数可能受策略或扩展影响，端口连接不能证明最终出口。CPU 需要连续两次采样，内存为已核实进程的私有工作集。</p>
    <footer class="line">
      <button type="button" :disabled="busy" @click="emit('memory')"><Activity :size="15" aria-hidden="true" />查看整体资源</button>
      <p class="grow">已有登录资料，想在运行时切换代理或整理标签？</p>
      <button type="button" :disabled="busy" @click="emit('connect')"><Link2 :size="15" aria-hidden="true" />连接现有资料</button>
    </footer>
    <dialog v-if="confirmation" ref="dialog" aria-labelledby="chrome-confirm-title" @cancel="confirmation = undefined">
      <h2 id="chrome-confirm-title">解除关联「{{ confirmation.name }}」？</h2>
      <p>将从启动台移除此环境，保留本机数据和已打开的窗口。解除后无法在这里重新关联原目录。</p>
      <div class="line">
        <button type="button" autofocus @click="confirmation = undefined">取消</button>
        <button type="button" class="force" @click="confirmRemoval">确认解除关联</button>
      </div>
    </dialog>
  </section>
</template>

<style scoped>
.environments { display: grid; gap: 10px; grid-template-columns: minmax(0, 1fr); container-type: inline-size; }
.line, label { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
label { font-size: 13px; cursor: pointer; }
.grow { flex: 1 1 auto; }
h2 { font-size: 16px; }
button { min-height: 33px; font-size: 13px; padding-inline: 10px; }
.create, .environment {
  display: grid; grid-template-columns: minmax(0, 1fr) minmax(190px, .9fr) auto;
  gap: 10px 18px; padding: 14px; border: 1px solid var(--border); border-radius: 10px; background: var(--paper);
}
.create { align-items: start; }
.create > .line { margin-top: 26px; }
.create small, .feedback { grid-column: 1 / -1; }
.field, .create > label { display: grid; font-size: 13px; gap: 6px; grid-template-columns: minmax(0, 1fr); align-content: start; }
input:not([type="checkbox"]) {
  color: var(--ink); background: var(--paper); border: 1px solid var(--border); border-radius: 7px;
  padding-inline: 8px; min-height: 33px; min-width: 0; max-width: 100%; font-size: 13px;
}
input[type="checkbox"] { width: 15px; height: 15px; accent-color: var(--ink); margin: 0; }
.environment-status h2 { min-width: 0; }
.environment-status strong { font-size: 13px; color: var(--muted); }
.environment-status .running { color: var(--sea); background: var(--selected); padding: 1px 6px; border-radius: 5px; }
.environment-status small { margin-top: 3px; }
.environment-actions { align-content: center; }
.manage { grid-column: 1 / -1; border-top: 1px solid var(--wash); padding-top: 5px; }
.manage > button, .route-selection > button { justify-self: start; min-height: 26px; padding-inline: 4px; color: var(--muted); border-color: transparent; }
.manage > form { min-width: 0; }
footer { border-top: 1px solid var(--border); padding-top: 12px; }
footer p { text-align: right; }
dialog { border: 1px solid var(--border); border-radius: 12px; background: var(--paper); color: var(--ink); max-width: min(420px, 90vw); padding: 20px; }
dialog::backdrop { background: #1024386b; }
dialog p { margin: 12px 0 20px; }
.force { color: var(--accent); }
@container (max-width: 580px) {
  .create, .environment { grid-template-columns: minmax(0, 1fr); }
  .create > .line { margin-top: 0; }
  footer p { flex-basis: 100%; text-align: left; }
}
</style>
