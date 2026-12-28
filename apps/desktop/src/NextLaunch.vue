<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Bookmark, Check, ChevronDown } from '@lucide/vue'
import { parsePort, routeName, type Endpoint, type Saved } from './preferences'
import type { Target } from './session'

const props = defineProps<{
  target: Target
  saved?: Saved
  endpoints?: Endpoint[]
  busy: boolean
  draft?: number | null
}>()
const emit = defineEmits<{ save: [port: number | null, endpointId?: number] }>()
const opened = ref(false)
// Keep an explicit manual choice even when a named port happens to match.
const proxy = ref<boolean | number>(false)
const input = ref('')
const selected = computed(() => props.endpoints?.find(item => item.id === proxy.value))
const port = computed(() => proxy.value === true ? parsePort(input.value) : selected.value?.port ?? null)
watch(selected, (current, prior) => {
  if (prior && !current && typeof proxy.value === 'number') proxy.value = -1
})
function toggle() {
  if (!opened.value) {
    const current = props.draft === undefined ? props.saved?.port : props.draft
    proxy.value = props.target.supportsProxy && !!current
    if (proxy.value && props.saved?.endpoint && current === props.saved.port) {
      proxy.value = props.saved.endpoint
    }
    input.value = String(current ?? props.saved?.port ?? 10808)
  }
  opened.value = !opened.value
}
function save() {
  if (props.busy || (proxy.value && !port.value)) return
  if (selected.value) emit('save', selected.value.port, selected.value.id)
  else emit('save', port.value)
}
</script>

<template>
  <section class="next" aria-label="下次启动">
    <button id="preferences" type="button" :aria-expanded="opened" :disabled="busy" @click="toggle">
      <Bookmark :size="15" :fill="saved ? 'currentColor' : 'none'" aria-hidden="true" />
      <span>{{ saved ? '下次启动 · ' + routeName(saved.port, saved.endpoint, endpoints) + (saved.skydive ? ' · Skydive' : '') : '保存启动偏好' }}</span>
      <ChevronDown aria-hidden="true" :size="15" />
    </button>
    <form v-if="opened" @submit.prevent="save">
      <p v-if="target.codexProxy">保存后托盘和所有组合将使用 {{ target.skydive ? 'Skydive' : 'ChatGPT / Codex' }} 入口。
        <strong v-if="saved && !!saved.skydive !== !!target.skydive">将替换已保存的 {{ saved.skydive ? 'Skydive' : 'ChatGPT / Codex' }} 入口。</strong>
      </p>
      <div class="preference-row">
        <select v-if="target.supportsProxy" v-model="proxy" aria-label="下次启动方式" :disabled="busy">
          <option :value="false">沿用原设置</option>
          <option :value="true">{{ endpoints?.length ? '手动指定端口' : '指定本机代理' }}</option>
          <optgroup v-if="endpoints?.length" label="本机 HTTP 入口">
            <option v-for="item in endpoints" :key="item.id" :value="item.id">{{ item.name }} · {{ item.port }}</option>
          </optgroup>
        </select>
        <strong v-else>沿用原设置</strong>
        <label v-if="proxy === true">127.0.0.1
          <input id="next-port" aria-label="下次启动端口" v-model="input" inputmode="numeric"
            :aria-invalid="!port" :disabled="busy" autocomplete="off" />
        </label>
        <code v-else-if="selected">127.0.0.1:{{ selected.port }}</code>
        <button id="save-next" class="primary" :disabled="busy || (!!proxy && !port)">
          <Check :size="14" aria-hidden="true" />保存
        </button>
        <button type="button" :disabled="busy" @click="opened = false">取消</button>
      </div>
      <p v-if="proxy === true && !port" role="alert" class="error">请输入 1 至 65535 的整数端口。</p>
      <p v-else-if="typeof proxy === 'number' && !selected" role="alert" class="error">入口已移除，请重新选择。</p>
      <p v-else-if="selected">以后修改「{{ selected.name }}」的端口时，下次启动会跟随更改。</p>
      <p v-if="target.codexProxy">下次从启动台冷启动时，设置会影响 ChatGPT / Codex 和 Skydive 的共享宿主。</p>
      <p>将应用路径和启动方式保存在本机。保存不会启动应用或改变现有连接。</p>
    </form>
  </section>
</template>

<style scoped>
.next { display: contents; }
#preferences { font-size: 13px; padding-inline: 10px; min-height: 32px; max-width: 100%; overflow-wrap: anywhere; }
.next form { order: 3; flex: 1 1 100%; min-width: 0; background: var(--wash); padding: 12px; border-radius: 9px; overflow-wrap: anywhere; }
.preference-row { display: flex; align-items: center; flex-wrap: wrap; gap: 7px; margin-bottom: 6px; }
.preference-row input, .preference-row select {
  border: 1px solid var(--border); padding: 5px 8px; font: inherit; color: var(--ink);
  background: var(--paper); border-radius: 7px; min-height: 34px;
}
.preference-row input { width: 74px; }
.preference-row select { max-width: min(100%, 240px); }
.preference-row button { min-height: 34px; font-size: 13px; padding-inline: 10px; }
</style>
