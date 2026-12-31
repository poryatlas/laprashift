<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { ArchiveRestore, Bookmark, DatabaseBackup, Undo2 } from '@lucide/vue'
import LegacyHistory from './LegacyHistory.vue'
import { routeName, type Preferences } from './preferences'
import { explain, savedName, savedPath } from './session'

const props = defineProps<{
  settings: Preferences
  visible: boolean
  saving: boolean
  change: (command: string, args: Record<string, unknown>) => Promise<boolean>
}>()
const emit = defineEmits<{ applied: [] }>()
const labels = { preset: '补齐 10808 预设', backup: '恢复手动备份', undo: '撤销上次迁移或恢复', original: '恢复升级前的设置' }
type Source = keyof typeof labels
interface Preview {
  token: string
  changed: boolean
  next: Pick<Preferences, 'entries' | 'endpoints' | 'groups' | 'resident' | 'version'>
  checks: { label: string; error: string | null }[]
}
const plan = ref<(Preview & {source: Source})>()
const reading = ref(false)
const notice = ref('')
const error = ref('')
const damaged = computed(() => props.settings.warning === 'settings_damaged')
function locked(source?: Source) {
  return !props.visible || props.saving || reading.value
    || (!!props.settings.warning && !(damaged.value && source === 'backup'))
}
let generation = 0
function clear() {
  generation++
  plan.value = undefined
  reading.value = false
  error.value = notice.value = ''
}
watch(() => [props.visible, props.settings], clear)
async function request(source?: Source) {
  if (locked(source)) return
  clear()
  const current = generation
  reading.value = true
  try {
    if (source) {
      const preview = await invoke<Preview>('preview_transfer', { source })
      if (current === generation) plan.value = { ...preview, source }
    } else {
      await invoke('backup_preferences')
      if (current === generation) notice.value = '手动备份已保存在本机。'
    }
  } catch (e) {
    if (current === generation) error.value = explain(e)
  } finally {
    if (current === generation) reading.value = false
  }
}
async function apply() {
  if (!plan.value?.changed || locked(plan.value.source)) return
  const { source, token } = plan.value
  const recovering = damaged.value
  plan.value = undefined
  if (await props.change('apply_transfer', { source, token })) {
    emit('applied')
    notice.value = recovering
      ? '已恢复手动备份。损坏原件已另存，原有撤销点未变。'
      : '已更新本机偏好。可从下方撤销，运行中的应用不受影响。'
  }
}
</script>

<template>
  <section class="transfer" aria-label="迁移与备份">
    <div class="panel">
      <div class="block">
        <h2><Bookmark :size="16" aria-hidden="true" />从 10808 应用启动台迁移</h2>
        <p>在本机查找 T3 Code、Discord 和 ChatGPT / Codex，只补齐缺少的应用和 127.0.0.1:10808 入口。保留已有偏好。Skydive 共用宿主，可在「启动与检查」切换。</p>
        <button id="preset-preview" type="button" class="primary" :disabled="locked('preset')" @click="request('preset')">预览 10808 预设</button>
      </div>
      <div class="block">
        <h2><DatabaseBackup :size="16" aria-hidden="true" />本机设置</h2>
        <p>包含应用路径、代理入口、组合与托盘偏好。恢复将替换整份设置，不包含监控历史。首次保存组合或 Skydive 入口时会保留升级前的设置。</p>
        <p v-if="damaged">当前设置已损坏。可预览并恢复手动备份，确认前不会写入。</p>
        <div class="buttons">
          <button id="backup" type="button" :disabled="locked()" @click="request()">备份当前设置</button>
          <button id="restore-preview" type="button" :disabled="locked('backup')" @click="request('backup')">预览备份</button>
          <button id="undo-preview" type="button" :disabled="locked('undo')" @click="request('undo')"><Undo2 :size="14" />预览撤销</button>
          <button type="button" :disabled="locked('original')" @click="request('original')">查看升级前设置</button>
        </div>
      </div>
      <p v-if="reading" role="status">正在核对本机设置…</p>
      <p v-if="notice" role="status">{{ notice }}</p>
      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <div v-if="plan" class="summary">
        <h2><ArchiveRestore :size="16" aria-hidden="true" />{{ labels[plan.source] }}</h2>
        <p v-for="check in plan.checks" :key="check.label">{{ check.label }} · {{ check.error ? explain(check.error) : '将添加' }}</p>
        <p v-if="damaged">备份中有 {{ plan.next.entries.length }} 个应用、{{ plan.next.endpoints?.length ?? 0 }} 个入口、{{ plan.next.groups?.length ?? 0 }} 个组合。托盘常驻{{ plan.next.resident ? '开启' : '关闭' }}。</p>
        <p v-else>应用 {{ settings.entries.length }} → {{ plan.next.entries.length }} · 入口 {{ settings.endpoints?.length ?? 0 }} → {{ plan.next.endpoints?.length ?? 0 }} · 组合 {{ settings.groups?.length ?? 0 }} → {{ plan.next.groups?.length ?? 0 }} · 托盘常驻{{ plan.next.resident ? '开启' : '关闭' }}</p>
        <details :open="plan.source !== 'preset'">
          <summary>查看变更后的完整设置</summary>
          <p v-for="e in plan.next.endpoints" :key="e.id">入口 · {{ e.name }} · 127.0.0.1:{{ e.port }}</p>
          <div v-for="e in plan.next.entries" :key="e.key" class="entry">
            <strong>{{ savedName(e.path, e.skydive) }}</strong> · {{ routeName(e.port, e.endpoint, plan.next.endpoints) }}
            <small>{{ savedPath(e.path) }}</small>
          </div>
          <p v-for="g in plan.next.groups" :key="g.id">组合 · {{ g.name }} · {{ plan.next.entries.filter(e => g.keys.includes(e.key)).map(e => savedName(e.path, e.skydive)).join('、') }}</p>
        </details>
        <p v-if="damaged">恢复前会另存损坏原件，保留原有撤销点。本次恢复无法撤销。</p>
        <p v-else-if="plan.changed">确认前不会写入。应用后覆盖上次撤销点，启动时会重新核实应用身份与路径。</p>
        <p v-else>与当前设置一致，无需写入。</p>
        <div class="buttons">
          <button v-if="plan.changed" id="apply-transfer" class="primary" type="button" :disabled="locked(plan.source)" @click="apply">{{ labels[plan.source] }}</button>
          <button id="cancel-transfer" type="button" @click="clear">关闭预览</button>
        </div>
      </div>
    </div>
    <LegacyHistory :visible="visible" />
  </section>
</template>

<style scoped>
.transfer, .panel, .block, .summary { display: grid; gap: 12px; min-width: 0; overflow-wrap: anywhere; }
.panel { background: var(--paper); border: 1px solid var(--border); border-radius: 12px; padding: 18px; grid-template-columns: 1fr 1.2fr; gap: 18px; }
.block { align-content: start; justify-items: start; gap: 9px; }
.panel > p, .summary { grid-column: 1 / -1; }
.summary { background: var(--wash); padding: 14px; border-radius: 10px; gap: 8px; }
.buttons { display: flex; flex-wrap: wrap; gap: 6px; }
button { min-height: 32px; font-size: 13px; padding: 5px 10px; }
.entry { margin: 5px 0; font-size: 13px; }
@media (max-width: 740px) { .panel { grid-template-columns: minmax(0, 1fr); } }
</style>
