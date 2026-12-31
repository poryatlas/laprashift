<script setup lang="ts" generic="T">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef } from 'vue'
import { Sparkles } from '@lucide/vue'
import { aiError, cancelAi, readAi, type AiStatus } from './ai'

const props = defineProps<{
  title: string
  confirm: string
  blocked?: boolean
  submit: (status: AiStatus) => Promise<T>
}>()
const emit = defineEmits<{ answer: [result: T], cancel: [], ai: [] }>()
const status = shallowRef<AiStatus>()
const missingKey = computed(() => {
  const current = status.value?.current
  return current?.auth === 'bearer' && !status.value?.savedBases?.includes(current.baseUrl)
})
const sending = ref(false)
const done = ref(false)
const error = ref('')
let closed = false

// Mount only after the user requests a preview. Keep its exact model revision
// through confirmation, including during subsequent background sampling.
async function load() {
  error.value = ''
  try {
    const next = await readAi()
    if (!closed) status.value = next
  } catch (reason) {
    if (!closed) error.value = aiError(reason)
  }
}
onMounted(load)

async function send() {
  if (closed || sending.value || done.value || props.blocked || missingKey.value || !status.value?.current) return
  sending.value = true
  try {
    const result = await props.submit(status.value)
    if (!closed) {
      done.value = true
      emit('answer', result)
    }
  } catch (reason) {
    if (!closed) {
      status.value = undefined
      error.value = aiError(reason)
    }
  } finally {
    sending.value = false
  }
}
function dispose() {
  if (closed) return
  closed = true
  if (sending.value) void cancelAi()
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
    <template v-if="status?.current">
      <div class="recipient">
        <strong><bdi>{{ status.current.provider }}</bdi> · <bdi>{{ status.current.model }}</bdi></strong>
        <small>接收地址 <bdi>{{ status.current.baseUrl }}</bdi></small>
        <small v-if="status.current.source === 'pi'">Pi 还会附加日期和临时工作目录路径，路径可能含用户名。仅使用可信的 Pi 配置。</small>
      </div>
      <p v-if="missingKey" class="error" role="alert">当前授权不可用。请前往 AI 服务设置，为此接收地址重新保存密钥。</p>
      <template v-else>
        <slot :sending="sending" />
        <small v-if="!done" role="status">{{ sending ? '正在请求模型。取消后将丢弃结果，已发出的请求仍可能计费。' : '本次将发送至云端，可能计费。请逐项核对。' }}</small>
      </template>
    </template>
    <p v-else-if="error" role="alert" class="error">{{ error }}</p>
    <p v-else-if="status">当前仅用规则。可前往 AI 服务设置选择全局模型。</p>
    <p v-else role="status">正在读取本机模型设置…</p>
    <div class="bar">
      <button v-if="error" type="button" @click="load">重新核对</button>
      <button v-if="status?.current && !done" type="button" class="primary ai-confirm"
        :disabled="blocked || missingKey || sending" @click="send">{{ confirm }}</button>
      <button type="button" class="ai-cancel" @click="cancel">{{ sending ? '取消请求' : done ? '关闭结果' : '取消' }}</button>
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
.recipient { padding: 8px 10px; background: var(--wash); border-radius: 7px; }
h2 { margin-right: auto; }
h2 svg { color: var(--accent); }
button { font-size: 13px; min-height: 32px; padding-inline: 10px; }
</style>
