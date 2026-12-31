<script setup lang="ts">
import { ref, useId, watch } from 'vue'
import { ChevronDown, Square } from '@lucide/vue'

const props = defineProps<{ name: string, disabled: boolean, refreshing?: boolean, busyLabel?: string }>()
const emit = defineEmits<{ end: [force: boolean] }>()
const normal = ref<HTMLButtonElement>()
const toggle = ref<HTMLButtonElement>()
const more = ref(false)
const warningId = useId()

function focus(force: boolean) {
  (force ? toggle : normal).value?.focus()
}
defineExpose({ focus })

function choose(force: boolean) {
  if (props.disabled || props.refreshing || (force && !more.value)) return
  more.value = false
  emit('end', force)
}
function leave(event: FocusEvent) {
  if (!(event.relatedTarget instanceof Node) || !(event.currentTarget as HTMLElement).contains(event.relatedTarget)) {
    more.value = false
  }
}
function dismiss(event: KeyboardEvent) {
  if (!more.value) return
  event.stopPropagation()
  more.value = false
  focus(true)
}
watch(() => props.disabled, disabled => { if (disabled) more.value = false })
</script>

<template>
  <div class="end-options" @focusout="leave" @keydown.esc="dismiss">
    <button ref="normal" class="end end-action" type="button" :disabled="disabled" title="请求正常退出"
      :aria-disabled="refreshing || undefined"
      :aria-label="busyLabel || '结束 ' + name + '，请求正常退出'" @click="choose(false)">
      <Square :size="14" aria-hidden="true" />{{ busyLabel || '结束' }}
    </button>
    <button ref="toggle" class="end-more" type="button" :disabled="disabled" title="更多结束方式"
      :aria-label="'更多结束方式 · ' + name" :aria-expanded="more" @click="more = !more">
      <ChevronDown :size="14" aria-hidden="true" />
    </button>
    <div v-if="more" class="warning">
      <small :id="warningId">未保存的内容可能丢失</small>
      <button class="force" type="button" :disabled="disabled" :aria-label="'强制结束 ' + name"
        :aria-disabled="refreshing || undefined"
        :aria-describedby="warningId" @click="choose(true)">强制结束…</button>
    </div>
  </div>
</template>

<style scoped>
.end-options, .warning { display: flex; align-items: center; flex-wrap: wrap; justify-content: flex-end; min-width: 0; }
.end-options { max-width: min(100%, 230px); }
.end-options button { flex-basis: auto; min-height: 32px; padding-inline: 10px; font-size: 13px; }
.end-options button[aria-disabled="true"] { cursor: wait; }
.end-options .end { border-radius: 8px 0 0 8px; }
.end-options .end-more { border-radius: 0 8px 8px 0; padding-inline: 7px; margin-left: -1px; }
.end-more[aria-expanded="true"] svg { transform: rotate(180deg); }
.warning { flex-basis: 100%; gap: 6px; padding-top: 6px; }
.warning small, .warning .force { color: var(--accent); }
</style>
