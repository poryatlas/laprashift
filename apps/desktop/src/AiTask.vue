<script setup lang="ts" generic="T">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { Sparkles, Timer } from '@lucide/vue'
import {
  aiError, aiRoute, cancelAi, effortLabel, effortOptions, effortSource, readAi, refreshPiEffort, sameAiConfig, useAiElapsed,
  type AiEffort, type AiStatus,
} from './ai'

const props = defineProps<{
  title: string
  confirm: string
  blocked?: boolean
  submit: (status: AiStatus) => Promise<T>
}>()
const emit = defineEmits<{ answer: [result: T], cancel: [], ai: [] }>()
const protocols = { chat: 'Chat Completions', responses: 'Responses' }
const auth = { bearer: 'Bearer 密钥', none: '无需认证', pi: 'Pi 管理授权' }
const status = shallowRef<AiStatus>()
const models = computed(() => {
  if (!status.value) return []
  const { current, favorites = [], libraryUnavailable, inactiveFavorites = [] } = status.value
  if (!current) return []
  if (libraryUnavailable) return [current]
  const other = favorites.filter((c, i) => !inactiveFavorites.includes(i) && c.model.trim() && !sameAiConfig(c, current))
  return [current, ...other]
})
const modelIndex = ref(0)
const selected = computed(() => models.value[modelIndex.value])
const effort = ref<AiEffort>()
const efforts = computed(() => selected.value ? effortOptions(selected.value, status.value) : [])
const unlinked = computed(() => {
  const current = selected.value
  return current?.auth === 'bearer' && !status.value?.savedBases?.includes(current.baseUrl)
})
const sending = ref(false)
const reading = ref(false)
const piNotice = ref('')
const elapsed = useAiElapsed(sending)
const done = ref(false)
const locked = computed(() => sending.value || reading.value || done.value)
const error = ref('')
let closed = false

function clearError() {
  error.value = ''
  elapsed.value = ''
}
function changeModel() {
  effort.value = undefined
  piNotice.value = ''
  clearError()
}
watch(efforts, levels => {
  if (effort.value && !levels.includes(effort.value)) effort.value = undefined
})

// Starting Pi requires an explicit action, even for the global default.
async function readPiEfforts() {
  const model = selected.value
  if (closed || locked.value || !status.value || model?.source !== 'pi') return
  changeModel()
  reading.value = true
  try {
    const levels = await refreshPiEffort(status.value, model)
    if (!closed && selected.value === model && !levels.length) piNotice.value = 'Pi 未提供可选档位，使用服务默认。'
  } catch (reason) {
    if (closed || selected.value !== model) return
    if (reason === 'stale') {
      status.value = undefined
      error.value = aiError(reason)
    } else piNotice.value = '未能读取 Pi 档位。仍可使用服务默认。'
  } finally {
    reading.value = false
  }
}

// Mount only after the user requests a preview. Keep its exact model revision
// through confirmation, including during subsequent background sampling.
async function load() {
  status.value = undefined
  modelIndex.value = 0
  changeModel()
  try {
    const next = await readAi()
    if (!closed) status.value = next
  } catch (reason) {
    if (!closed) error.value = aiError(reason)
  }
}
onMounted(load)

async function send() {
  if (closed || locked.value || error.value || props.blocked || unlinked.value) return
  if (!status.value || !selected.value) return
  const request = modelIndex.value || effort.value
    ? { ...status.value, current: selected.value, effort: effort.value }
    : status.value
  sending.value = true
  try {
    const result = await props.submit(request)
    if (!closed) {
      done.value = true
      emit('answer', result)
    }
  } catch (reason) {
    if (!closed) {
      if (reason === 'stale') status.value = undefined
      error.value = aiError(reason)
    }
  } finally {
    sending.value = false
  }
}
function dispose() {
  if (closed) return
  closed = true
  if (sending.value || reading.value) void cancelAi()
}
onBeforeUnmount(dispose)
function cancel() {
  dispose()
  emit('cancel')
}
</script>

<template>
  <section class="ai-task" :aria-label="title" @keydown.esc.stop="cancel">
    <div class="bar">
      <h2><Sparkles :size="16" aria-hidden="true" />{{ title }}</h2>
      <button type="button" class="ai-settings" @click="cancel(); emit('ai')">AI 服务设置</button>
    </div>
    <template v-if="selected">
      <div v-if="models.length > 1 || efforts.length" class="bar picker">
        <label v-if="models.length > 1" class="model">模型（仅本次使用）
          <select v-model="modelIndex" class="ai-model" :disabled="locked" @change="changeModel">
            <option v-for="(model, index) in models" :key="index" :value="index">
              {{ index ? '常用' : '全局默认' }} · {{ model.provider }} · {{ model.model }} · {{ model.baseUrl }}
              · {{ protocols[model.api] }} · {{ auth[model.auth] }} · {{ aiRoute(model) }}
            </option>
          </select>
        </label>
        <label v-if="efforts.length">思考强度（仅本次）
          <select v-model="effort" class="ai-effort" :disabled="locked" @change="clearError">
            <option :value="undefined">{{ effortLabel() }}</option>
            <option v-for="value in efforts" :key="value" :value="value">{{ effortLabel(value) }}</option>
          </select>
        </label>
      </div>
      <div class="recipient">
        <strong><bdi>{{ selected.provider }}</bdi> · <bdi>{{ selected.model }}</bdi></strong>
        <small>接收地址 <bdi>{{ selected.baseUrl }}</bdi> · {{ protocols[selected.api] }} · {{ auth[selected.auth] }}</small>
        <small>{{ aiRoute(selected) }}{{ selected.proxyPort != null ? ' · 失败时不会回退到直连' : '' }}</small>
        <small v-if="selected.source === 'pi'">Pi 还会附加日期和临时工作目录路径，路径可能含用户名。仅使用可信的 Pi 配置。</small>
        <div class="bar">
          <small class="ai-effort-source">思考强度 · {{ effortSource(selected, status) }}</small>
          <button v-if="selected.source === 'pi' && !done" type="button" class="ai-pi-efforts"
            :disabled="locked" @click="readPiEfforts">{{ efforts.length ? '刷新' : '读取' }} Pi 档位</button>
        </div>
        <small v-if="piNotice" role="status">{{ piNotice }}</small>
      </div>
      <p v-if="unlinked" class="error" role="alert">当前授权不可用。此地址未关联密钥，请前往 AI 服务设置保存密钥。</p>
      <template v-else-if="!error">
        <slot :sending="sending" />
        <small v-if="reading" role="status">正在读取 Pi 档位…</small>
        <small v-else-if="!done" role="status">{{ sending ? '正在请求模型。取消后将丢弃结果，已发出的请求仍可能计费。' : '请核对接收方、线路和发送内容。本次请求可能计费，重试可能重复计费。' }}</small>
      </template>
    </template>
    <p v-else-if="status">当前仅用规则。可前往 AI 服务设置选择全局模型。</p>
    <p v-else-if="!error" role="status">正在读取本机模型设置…</p>
    <p v-if="error" role="alert" class="error">{{ error }}</p>
    <small v-if="error && models.length > 1">可更换模型后再次确认。「重新核对」会恢复全局默认。</small>
    <div class="bar">
      <small v-if="elapsed" class="bar duration"><Timer :size="14" aria-hidden="true" />{{ sending ? '已等待' : '本次用时' }} {{ elapsed }}</small>
      <button v-if="error" type="button" @click="load">重新核对</button>
      <button v-if="selected && !done && !error" type="button" class="primary ai-confirm"
        :disabled="blocked || unlinked || locked" @click="send">{{ confirm }}</button>
      <button type="button" class="ai-cancel" @click="cancel">{{ reading ? '取消读取' : sending ? '取消请求' : done ? '关闭结果' : '取消' }}</button>
    </div>
  </section>
</template>

<style scoped>
.ai-task {
  display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px;
  padding: 12px; background: var(--paper); border-radius: 10px; border: 1px solid var(--border);
  overflow-wrap: anywhere; font-size: 13px; font-variant-numeric: tabular-nums;
}
.bar { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.picker label { display: grid; gap: 4px; min-width: 0; }
.model { flex: 1 1 230px; }
select {
  min-width: 0; min-height: 32px; border-radius: 7px; padding-inline: 8px;
  border: 1px solid var(--border); background: var(--paper); color: inherit; font: inherit;
}
select:enabled { cursor: pointer; }
.recipient { padding: 8px 10px; background: var(--wash); border-radius: 7px; }
h2 { margin-right: auto; }
h2 svg { color: var(--accent); }
button { font-size: 13px; min-height: 32px; padding-inline: 10px; }
</style>
