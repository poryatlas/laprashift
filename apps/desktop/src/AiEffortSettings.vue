<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { effortLabel, effortOptions, effortRule, effortSource, validEffort, type AiConfig, type AiStatus } from './ai'

type Mode = 'auto' | 'manual' | 'disabled'
const props = defineProps<{ config: AiConfig, status: AiStatus, busy: boolean }>()
const emit = defineEmits<{ save: [mode: Mode, levels: string[]] }>()
const standard = ['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max']
const mode = ref<Mode>('auto')
const draft = ref<string[]>()
const levels = computed({
  get: () => draft.value ?? effortOptions(props.config, props.status),
  set: (values: string[]) => { draft.value = values },
})
const extra = ref('')
const rule = computed(() => effortRule(props.config, props.status))
const custom = computed(() => levels.value.filter(value => !standard.includes(value)))
const full = computed(() => levels.value.length >= 16)
const duplicate = computed(() => levels.value.includes(extra.value))
const canAdd = computed(() => !full.value && validEffort(extra.value) && !duplicate.value)
const changed = computed(() => mode.value !== (rule.value?.mode ?? 'auto') ||
  (mode.value === 'manual' && (levels.value.length !== rule.value?.levels.length ||
    levels.value.some(level => !rule.value?.levels.includes(level)))))
const canSave = computed(() => {
  if (props.busy || props.status.effortUnavailable || !changed.value) return false
  return mode.value !== 'manual' || (!extra.value && levels.value.length > 0)
})

// A draft only belongs to this model. Never edit the status arrays in place.
watch([() => props.config, () => props.status.effortRevision], () => {
  mode.value = rule.value?.mode ?? 'auto'
  draft.value = undefined
  extra.value = ''
}, { immediate: true })
function add() {
  if (props.busy || !canAdd.value) return
  levels.value = [...levels.value, extra.value]
  extra.value = ''
}
function save() {
  if (!canSave.value) return
  const selected = standard.filter(value => levels.value.includes(value))
  emit('save', mode.value, mode.value === 'manual' ? [...selected, ...custom.value] : [])
}
</script>

<template>
  <p v-if="status.effortUnavailable" class="error" role="alert">无法读取思考强度设置。仍可使用服务默认。</p>
  <details v-else id="ai-effort-settings">
    <summary>思考强度 · {{ effortSource(config, status) }} · 高级设置</summary>
    <div class="editor">
      <div class="row" role="group" aria-label="思考强度设置">
        <button v-for="(name, id) in { auto: '自动', manual: '手动指定', disabled: '禁用' }"
          :key="id" type="button" :id="'ai-effort-' + id" :aria-pressed="mode === id"
          :disabled="busy" @click="mode = id">{{ name }}</button>
        <small>请求字段 <code>{{ config.api === 'chat' ? 'reasoning_effort' : 'reasoning.effort' }}</code></small>
      </div>
      <template v-if="mode === 'manual'">
        <div class="row" role="group" aria-label="可选档位">
          <label v-for="level in [...standard, ...custom]" :key="level">
            <input v-model="levels" type="checkbox" :value="level" :disabled="busy || (full && !levels.includes(level))" />
            {{ effortLabel(level) }}<code v-if="['low', 'medium', 'high'].includes(level)">{{ level }}</code>
          </label>
        </div>
        <div class="row">
          <input id="ai-effort-extra" v-model.trim="extra" type="text" autocomplete="off" spellcheck="false"
            placeholder="自定义档位" aria-label="自定义档位" :aria-invalid="!!extra && !canAdd" :disabled="busy || (full && !extra)"
            @keydown.enter.prevent="add" />
          <button type="button" id="ai-effort-add" :disabled="busy || !canAdd" @click="add">添加</button>
          <small>{{ levels.length }} / 16</small>
          <small v-if="extra && !canAdd" class="error" role="alert">{{ full ? '最多 16 档。' : duplicate ? '已选此档位。' : '小写字母开头，仅限小写字母、数字、下划线或短横线，最多 32 个字符。' }}</small>
        </div>
        <p>请选择 1 至 16 档。手动档位未经验证，保存后可在下方选一档并点「测试连接」核对。服务默认会省略字段，none 会明确发送。</p>
      </template>
      <p v-else-if="mode === 'disabled'">此模型仅用服务默认，省略思考强度字段。</p>
      <p v-else>按服务商返回的档位或内置模型资料提供选项，未知模型使用服务默认。</p>
      <div class="row">
        <button type="button" id="ai-effort-save" :disabled="!canSave" @click="save">
          {{ mode === 'auto' ? '恢复自动' : '保存档位设置' }}
        </button>
        <small v-if="changed">档位设置尚未保存，测试仍使用原设置。</small>
        <small v-else>仅保存此模型的档位设置，不会发送请求或更改默认模型。</small>
      </div>
    </div>
  </details>
</template>

<style scoped>
details { font-size: 13px; }
summary { font-weight: 600; }
.editor { display: grid; gap: 8px; margin-top: 8px; padding: 10px 12px; background: var(--wash); border-radius: 8px; color: inherit; }
.row, label { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; padding: 0; color: inherit; }
label { gap: 4px; cursor: pointer; }
button { padding: 4px 10px; min-height: 32px; }
input[type="checkbox"] { margin: 0; accent-color: var(--ink); }
#ai-effort-extra { border: 1px solid var(--border); background: var(--paper); padding: 6px 8px; border-radius: 7px; min-width: 0; }
</style>
