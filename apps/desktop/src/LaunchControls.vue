<script setup lang="ts">
import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Play } from '@lucide/vue'
import EndAction from './EndAction.vue'
import NextLaunch from './NextLaunch.vue'
import { useLaunchState } from './launchState'
import type { Saved } from './preferences'
import { explain, launchResult, savedName, submitAttempt, time, type Plan, type Target } from './session'

const props = withDefaults(defineProps<{ entry: Saved, running?: boolean, disabled: boolean }>(), { running: undefined })
const emit = defineEmits<{ refresh: [] }>()
const launch = useLaunchState()
const name = computed(() => savedName(props.entry.path, props.entry.skydive) ?? props.entry.path)
const locked = computed(() => props.disabled || launch.locked.value)
const current = computed(() => launch.route(props.entry.key, props.entry))
const canStart = computed(() => !locked.value && props.running === false && !!current.value && !launch.pending(props.entry.key, props.entry))
const message = ref('')
const starting = ref(false)
function refresh(result: string) {
  message.value = result
  emit('refresh')
}
async function start() {
  const route = current.value
  if (!canStart.value || !route) return
  const { key } = props.entry
  const label = launch.label(route)
  starting.value = launch.acting.value = true
  message.value = ''
  try {
    const target = await invoke<Target>('select_saved', { key })
    // This command replaces the single native selection. Preserve all draft
    // routes, but retire the old detail preview before preparing a new one.
    launch.invalidate()
    if (target.binding !== key || target.readOnly || !!target.skydive !== !!props.entry.skydive) throw 'saved_changed'
    if (target.running) throw 'already_running'
    if (route.port && !target.supportsProxy) throw 'unsupported_proxy'
    if (!launch.visible.value) throw 'hidden'
    const plan = await invoke<Plan>('prepare_launch', { id: target.id, port: route.port })
    if (!launch.visible.value) throw 'hidden'
    if (route.port !== current.value?.port || route.endpoint !== current.value.endpoint) throw 'endpoint_changed'
    const attempt = await submitAttempt(plan, route, label)
    launch.submitted(key, attempt)
    message.value = time(attempt.report.at) + ' · ' + label + ' · ' + launchResult(attempt)
  } catch (error) {
    message.value = label + ' · ' + explain(error)
  } finally {
    starting.value = launch.acting.value = false
    emit('refresh')
  }
}
</script>

<template>
  <div class="launch-controls" role="group" :aria-label="name">
    <NextLaunch :entry="entry" :running="running" :disabled="locked" />
    <div class="row-actions">
      <button v-if="running == null" type="button" :disabled="locked" @click="emit('refresh')">重新检查</button>
      <EndAction v-else-if="entry.canStop" :entry="entry" :disabled="locked || !running" @refresh="refresh" />
      <small v-else-if="running">请在应用内退出</small>
      <button class="start-action" :class="{ primary: canStart || starting }" type="button"
        :aria-label="'启动 ' + name" :disabled="!canStart" @click="start">
        <Play :size="14" aria-hidden="true" />{{ starting ? '提交中…' : '启动' }}
      </button>
    </div>
    <p v-if="message" role="status">上次操作 · {{ message }}</p>
  </div>
</template>

<style scoped>
.launch-controls, .row-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; min-width: 0; }
.launch-controls { width: 100%; }
.row-actions { margin-inline-start: auto; justify-content: flex-end; }
.launch-controls > p { flex-basis: 100%; text-align: right; overflow-wrap: anywhere; }
.row-actions > button { flex-basis: auto; min-height: 32px; padding-inline: 10px; font-size: 13px; }
</style>
