<script setup lang="ts">
import { computed, nextTick, ref, shallowRef } from 'vue'
import { ListChecks, Play, Plus } from '@lucide/vue'
import type { Change, GroupView } from './overview'
import type { Group, Preferences } from './preferences'
import { explain } from './session'

const props = defineProps<{ settings: Preferences, disabled: boolean, change: Change }>()
const emit = defineEmits<{ start: [group: Group] }>()
const selected = defineModel<string[]>('selected', { required: true })
const view = defineModel<GroupView>('view', { required: true })
const groups = computed(() => props.settings.groups ?? [])
const activeId = ref<number>()
const current = computed(() => groups.value.find(item => item.id === activeId.value) ?? groups.value[0])
const full = computed(() => groups.value.length >= 12)
const previous = shallowRef<Group | null>(null)
const name = ref('')
const input = ref<HTMLInputElement>()
let before: string[] = []

const nameIssue = computed(() => {
  const label = name.value.trim()
  if (!/^[\p{Alphabetic}\p{N} ._·()（）-]{1,32}$/u.test(label) || !/[\p{Alphabetic}\p{N}]/u.test(label)) {
    return 'group_name'
  }
  return groups.value.some(item => item.id !== previous.value?.id && item.name.toLowerCase() === label.toLowerCase())
    ? 'group_duplicate' : ''
})
const canSave = computed(() => {
  if (props.disabled || !selected.value.length || nameIssue.value) return false
  const group = previous.value
  if (!group) return !full.value
  return group.name !== name.value.trim() || group.keys.length !== selected.value.length ||
    group.keys.some(key => !selected.value.includes(key))
})

async function edit(group: Group | null, remove = false) {
  previous.value = group
  name.value = group?.name ?? ''
  before = [...selected.value]
  if (group && !remove) selected.value = [...group.keys]
  view.value = remove ? 'remove' : 'edit'
  await nextTick()
  input.value?.focus()
}
function cancel() {
  selected.value = before
  view.value = 'list'
}
async function save() {
  if (!canSave.value) return
  const label = name.value.trim()
  if (!await props.change('save_group', { previous: previous.value, name: label, keys: [...selected.value] })) return
  await nextTick()
  activeId.value = groups.value.find(item => item.name === label)?.id
  view.value = 'list'
}
async function remove() {
  if (props.disabled || !previous.value) return
  if (await props.change('remove_group', { group: previous.value })) view.value = 'list'
}
</script>

<template>
  <section class="groups" aria-label="启动组合">
    <template v-if="view === 'list'">
      <div class="group-row">
        <template v-if="current">
          <label class="grow">启动组合
            <select id="group-picker" :value="current.id" :disabled="disabled"
              @change="activeId = Number(($event.target as HTMLSelectElement).value)">
              <option v-for="group in groups" :key="group.id" :value="group.id">{{ group.name }} · {{ group.keys.length }} 个</option>
            </select>
          </label>
          <button type="button" id="choose-group" :disabled="disabled" @click="selected = [...current.keys]">
            <ListChecks :size="15" aria-hidden="true" />勾选成员
          </button>
          <button type="button" id="start-group" :disabled="disabled" @click="emit('start', current)">
            <Play :size="15" aria-hidden="true" />补开组合…
          </button>
          <button type="button" id="edit-group" :disabled="disabled" @click="edit(current)">编辑</button>
          <button type="button" id="remove-group" :disabled="disabled" @click="edit(current, true)">删除</button>
        </template>
        <p v-else class="grow">勾选下方应用，保存为启动组合。下次可按各自的偏好补开未运行的应用。</p>
        <button type="button" id="add-group" :disabled="disabled || full || !selected.length" @click="edit(null)">
          <Plus :size="15" aria-hidden="true" />保存为组合
        </button>
      </div>
      <p v-if="full">{{ explain('group_full') }}</p>
    </template>
    <form v-else-if="view === 'edit'" @submit.prevent="save">
      <div class="group-row">
        <label class="grow">组合名称
          <input ref="input" id="group-name" v-model="name" :disabled="disabled" autocomplete="off"
            placeholder="如 日常办公" :aria-invalid="!!name && !!nameIssue" />
        </label>
        <span>已选 {{ selected.length }} 个</span>
        <button type="button" id="cancel-group" :disabled="disabled" @click="cancel">取消</button>
        <button type="submit" id="save-group" class="primary" :disabled="!canSave">{{ previous ? '保存修改' : '保存组合' }}</button>
      </div>
      <p v-if="name && nameIssue" class="error" role="alert">{{ explain(nameIssue) }}</p>
      <p>在下方勾选至少一个应用。<template v-if="settings.trayAvailable">保存后可从托盘一键补开未运行的成员。</template></p>
    </form>
    <div v-else-if="previous" class="group-row">
      <p class="grow">删除组合「{{ previous.name }}」？成员应用的启动偏好会保留。</p>
      <button type="button" id="cancel-group" :disabled="disabled" @click="cancel">取消</button>
      <button type="button" id="confirm-remove-group" class="primary" :disabled="disabled" @click="remove">确认删除</button>
    </div>
  </section>
</template>

<style scoped>
.groups { margin-top: 14px; border-top: 1px solid var(--border); padding-top: 12px; font-size: 13px; overflow-wrap: anywhere; }
.group-row, label { display: flex; align-items: center; gap: 8px; }
.group-row { flex-wrap: wrap; }
.group-row + p { margin-top: 6px; }
.grow { flex: 1 1 220px; min-width: 0; }
label { font-weight: 600; }
input, select { flex: 1; min-width: 0; font: inherit; font-weight: 400; color: inherit; background: var(--paper);
  min-height: 32px; padding: 4px 8px; border: 1px solid var(--border); border-radius: 7px; }
button { min-height: 32px; padding-inline: 10px; }
</style>
