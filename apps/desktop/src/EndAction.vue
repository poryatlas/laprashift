<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import EndOptions from './EndOptions.vue'
import { useLaunchState } from './launchState'
import type { Outcome, Preview } from './overview'
import type { Saved } from './preferences'
import { explain, savedName, type Target } from './session'

const props = defineProps<{ entry?: Saved, target?: Target, disabled: boolean }>()
const emit = defineEmits<{ refresh: [message: string, closed: boolean] }>()
const launch = useLaunchState()
const name = computed(() => props.target?.name ?? savedName(props.entry!.path, props.entry!.skydive) ?? props.entry!.path)
const options = ref<InstanceType<typeof EndOptions>>()
const stage = ref<'prepare' | 'submit'>()
const locked = computed(() => !!stage.value || props.disabled || launch.locked.value)
let generation = 0
function stopError(reason: unknown) {
  return reason === 'stale_plan' ? '结束确认已过期，请重新核对实例。' : explain(reason)
}
function discard(plan: number) {
  void invoke('cancel_batch', { plan }).catch(() => {})
}
function finish(message?: string, closed = false) {
  stage.value = undefined
  launch.acting.value = false
  if (message) emit('refresh', message, closed)
}
function cancel() {
  // Once handed to the native dialog only its result can release the lock.
  if (stage.value !== 'prepare') return
  generation++
  finish()
}
watch(launch.visible, visible => { if (!visible) cancel() }, { flush: 'sync' })
onBeforeUnmount(cancel)

async function end(force: boolean) {
  if (locked.value) return
  stage.value = 'prepare'
  launch.acting.value = true
  const current = ++generation
  let preview: Preview
  try {
    preview = props.target
      ? await invoke<Preview>('prepare_stop', { id: props.target.id })
      : await invoke<Preview>('prepare_batch', { keys: [props.entry!.key], action: 'stop' })
  } catch (error) {
    if (generation === current) finish(stopError(error))
    return
  }
  const { plan, rows } = preview
  if (generation !== current) return discard(plan)
  const row = rows[0]
  const key = props.target?.binding ?? props.entry?.key
  if (rows.length !== 1 || row?.status !== 'ready' || row.error || !row.pids?.length || !key || row.key !== key) {
    discard(plan)
    return finish(stopError(row?.error ?? 'instance_unknown'))
  }
  // The native dialog shows the captured target and a method-specific warning.
  // Only this exact plan can run, and only after the user confirms it there.
  stage.value = 'submit'
  try {
    const [result] = await invoke<Outcome[]>('submit_batch', force ? { plan, force: true } : { plan })
    if (result?.status === 'closed') finish('已退出', true)
    else finish(stopError(result?.error ?? (force ? 'kill_failed' : 'exit_failed')))
  } catch (error) {
    if (error === 'stop_cancelled') {
      finish()
      await nextTick()
      if (launch.visible.value) options.value?.focus(force)
      return
    }
    const reason = typeof error === 'string' && error !== 'check_failed' ? error : 'stop_unknown'
    finish(stopError(reason))
  }
}
</script>

<template>
  <EndOptions ref="options" :name="name" :disabled="locked" @end="end"
    :busy-label="stage === 'prepare' ? '核对中…' : stage === 'submit' ? '等待退出…' : undefined" />
</template>
