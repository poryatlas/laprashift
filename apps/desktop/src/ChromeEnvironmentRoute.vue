<script setup lang="ts">
import { computed } from 'vue'
import { environmentRoute, type EnvironmentChoice } from './chrome'
import type { Endpoint } from './preferences'

const props = defineProps<{
  name: string, endpoints: Endpoint[], modelValue: EnvironmentChoice, disabled: boolean
}>()
const emit = defineEmits<{ 'update:modelValue': [choice: EnvironmentChoice] }>()
const route = computed(() => environmentRoute(props.modelValue, props.endpoints))
const value = computed(() => {
  if (props.modelValue.mode === 'named') return route.value ? String(route.value.endpoint) : 'changed'
  return props.modelValue.mode
})
function choose(key: string) {
  if (key === 'manual') emit('update:modelValue', { mode: 'manual', text: String(route.value?.port ?? 10808) })
  else if (key === 'inherit') emit('update:modelValue', { mode: 'inherit' })
  else {
    const entry = props.endpoints.find(item => String(item.id) === key)
    if (entry) emit('update:modelValue', { mode: 'named', entry: { ...entry } })
  }
}
</script>

<template>
  <div class="chooser">
    <select :aria-label="name + '启动入口'" :disabled="disabled" :value="value"
      @change="choose(($event.target as HTMLSelectElement).value)">
      <option v-if="value === 'changed'" value="changed" disabled>请重新选择入口</option>
      <option value="inherit">沿用原设置</option>
      <option v-for="entry in endpoints" :key="entry.id" :value="String(entry.id)">
        {{ entry.name }} · {{ entry.port }}
      </option>
      <option value="manual">手填端口</option>
    </select>
    <input v-if="modelValue.mode === 'manual'" :value="modelValue.text" :disabled="disabled"
      :aria-label="name + '本机代理端口'" :aria-invalid="!route" inputmode="numeric" autocomplete="off"
      placeholder="端口" @input="emit('update:modelValue', { mode: 'manual', text: ($event.target as HTMLInputElement).value })" />
    <small v-if="value === 'changed'" role="alert">入口已变更或移除，请重新选择。</small>
    <small v-else-if="!route" role="alert">请输入 1 至 65535 之间的整数端口。</small>
  </div>
</template>

<style scoped>
.chooser { display: flex; gap: 6px; flex-wrap: wrap; min-width: 0; }
select, input {
  background: var(--paper); color: var(--ink); border: 1px solid var(--border); border-radius: 7px;
  padding-inline: 8px; min-height: 33px; font: inherit; font-size: 13px; min-width: 0; max-width: 100%;
}
select { flex: 1 1 112px; width: 100%; cursor: pointer; }
input { width: 78px; }
small { flex-basis: 100%; color: var(--accent); }
</style>
