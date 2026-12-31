<script setup lang="ts">
import { computed } from 'vue'
import { launchKey, useLaunchState } from './launchState'
import { routeName, type Saved } from './preferences'
import { explain, type Attempt, type Target } from './session'

const props = defineProps<{
  entry?: Saved, target?: Target, running?: boolean, disabled: boolean, attempt?: Attempt | null, submitted?: Attempt | null
}>()
const launch = useLaunchState()
const key = computed(() => props.entry?.key ?? launchKey(props.target!))
const locked = computed(() => props.disabled || launch.locked.value)
const supports = computed(() => props.target?.supportsProxy ?? props.entry?.supportsProxy !== false)
const routeLabel = computed(() => props.submitted || props.target?.running || props.running ? '下次启动入口' : '启动入口')
const canSave = computed(() => launch.writable.value && !!(props.target?.binding || props.entry))
const draft = computed(() => launch.draft(key.value, props.entry))
const selected = computed(() => launch.route(key.value, props.entry))
const pending = computed(() => launch.pending(key.value, props.entry))
const notice = computed(() => launch.notices.get(key.value))
const hostChange = computed(() => !!props.target?.codexProxy && !!props.entry && !!props.target.skydive !== !!props.entry.skydive)
const promote = computed(() => props.attempt && (!props.entry || props.entry.port !== props.attempt.port
  || (props.entry.endpoint ?? null) !== props.attempt.endpoint || hostChange.value))
const promoteOnce = computed(() => props.submitted && props.entry && !pending.value && !draft.value.once
  && (!notice.value || notice.value.error) && launch.matchesEndpoint(props.submitted)
  && (props.entry.port !== props.submitted.port || (props.entry.endpoint ?? null) !== props.submitted.endpoint))
const groups = computed(() => launch.settings.value?.groups?.filter(group => group.keys.includes(key.value)).map(group => group.name))
function commit() {
  if (locked.value || !canSave.value || (!props.attempt && !selected.value)) return
  void launch.save(key.value, props.entry, props.target, props.attempt ?? undefined)
}
function choose(event: Event) {
  if (locked.value) return
  const value = (event.target as HTMLSelectElement).value
  const mode = value === 'manual' || value === 'inherit' ? value : Number(value)
  const text = String(selected.value?.port ?? draft.value.text)
  const once = draft.value.once || hostChange.value
  launch.edit(key.value, { mode, text, once })
  if (mode !== 'manual' && !once && props.entry) commit()
}
function setPort(event: Event) {
  if (!locked.value) launch.edit(key.value, { ...draft.value, text: (event.target as HTMLInputElement).value })
}
function toggle(event: Event) {
  if (locked.value) return
  if ((event.target as HTMLInputElement).checked) launch.edit(key.value, { ...draft.value, once: true })
  else launch.clear(key.value)
}
</script>

<template>
  <div class="next" v-if="!attempt || promote || notice">
    <template v-if="!attempt">
      <label v-if="supports" class="route-choice">
        <span>{{ routeLabel }}</span>
        <select :value="draft.mode" :aria-label="routeLabel" :disabled="locked" @change="choose">
          <option value="inherit">沿用原设置</option>
          <option v-for="item in launch.endpoints.value" :key="item.id" :value="item.id">{{ item.name }} · {{ item.port }}</option>
          <option value="manual">手填端口</option>
          <option v-if="draft.mode === -1" value="-1" disabled>请重新选择入口</option>
        </select>
      </label>
      <span v-else>{{ routeLabel }} · 沿用原设置</span>
      <input v-if="supports && draft.mode === 'manual'" class="manual" :id="target ? 'port' : undefined"
        :value="draft.text" aria-label="本机代理端口" :aria-invalid="!selected" :disabled="locked"
        inputmode="numeric" autocomplete="off" spellcheck="false" @input="setPort"
        @keydown.enter.prevent="pending && !hostChange && commit()" />
      <label v-if="supports && entry" class="temporary">
        <input class="once" type="checkbox" :checked="draft.once" :disabled="locked" @change="toggle" />仅这次
      </label>
    </template>
    <p v-if="hostChange" class="impact">
      设为默认将把托盘{{ groups?.length ? '和组合「' + groups.join('」「') + '」' : '' }}中的
      {{ entry?.skydive ? 'Skydive' : 'ChatGPT / Codex' }} 替换为 {{ target?.skydive ? 'Skydive' : 'ChatGPT / Codex' }}。
    </p>
    <button v-if="canSave && (attempt ? promote : !entry || pending || hostChange)" class="commit" type="button"
      :disabled="locked || (attempt ? !launch.matchesEndpoint(attempt) : !selected)" @click="commit">
      {{ !entry ? '加入常用' : attempt || hostChange ? '设为默认' : '确认入口' }}
    </button>
    <button v-if="canSave && promoteOnce && submitted" class="commit" type="button" :disabled="locked"
      @click="launch.save(key, entry, target, submitted)">
      将本次「{{ submitted.routeLabel }}」设为默认
    </button>
    <button v-if="!attempt && pending" type="button" :disabled="locked" @click="launch.clear(key)">取消</button>
    <p v-if="!attempt && !selected" role="alert" class="error">
      {{ draft.mode === 'manual' ? explain('invalid_port') : '入口已移除或变化，请重新选择。' }}
    </p>
    <p v-if="attempt && promote && !launch.matchesEndpoint(attempt)" role="alert" class="error">入口已变化，请重新核对。</p>
    <p v-if="entry && (attempt ? promote : draft.once || pending)" class="default">
      默认 · {{ routeName(entry.port, entry.endpoint, launch.endpoints.value) }}
    </p>
    <p v-if="notice" :role="notice.error ? 'alert' : 'status'" :class="{ error: notice.error }">
      {{ notice.message }}
      <button v-if="notice.undo" type="button" class="undo" :disabled="locked"
        @click="launch.save(key, entry, target, undefined, notice!.undo)">撤销</button>
    </p>
  </div>
</template>

<style scoped>
.next, .next label, .next p { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; min-width: 0; }
.next { font-size: 13px; }
.route-choice span { font-weight: 600; }
.next select, .manual {
  font: inherit; color: var(--ink); background: var(--paper); border: 1px solid var(--border);
  border-radius: 7px; padding: 5px 8px; min-height: 32px;
}
.next select { max-width: min(100%, 200px); }
.manual { width: 72px; font-variant-numeric: tabular-nums; }
.manual[aria-invalid="true"] { border-color: var(--accent); }
.next button { min-height: 32px; font-size: 13px; padding-inline: 9px; }
.temporary { cursor: pointer; white-space: nowrap; }
.once { margin: 0; accent-color: var(--ink); }
.next p { flex-basis: 100%; overflow-wrap: anywhere; }
.next .undo { min-height: 24px; padding-inline: 6px; }
</style>
