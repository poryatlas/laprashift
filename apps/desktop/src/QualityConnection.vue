<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { ScanSearch } from '@lucide/vue'
import { explain, savedName, savedPath, time } from './session'
import type { Sample } from './liveMonitor'
import type { Saved } from './preferences'

const props = defineProps<{
  entries: Saved[], visible: boolean, initialKey?: string, port: number | null, sessionId?: number
}>()
interface Reading { key: string, sample: Sample | null, error: string | null }
const key = ref(props.initialKey ?? '')
const selected = computed(() => props.entries.find(item => item.key === key.value))
const sample = shallowRef<Sample>()
const issue = ref('')
const reading = ref(false)
let serial = 0
function reset() {
  serial++
  sample.value = undefined
  issue.value = ''
}
watch([key, () => props.visible, () => props.port, () => props.sessionId], reset, { flush: 'sync' })
onBeforeUnmount(reset)

async function inspect() {
  const entry = selected.value
  if (reading.value || !props.visible || !entry) return
  reset()
  const current = serial
  reading.value = true
  try {
    const [row] = await invoke<Reading[]>('sample_saved', { key: entry.key })
    if (serial !== current) return
    if (!row || row.key !== entry.key || !row.sample || row.error) {
      issue.value = explain(row?.error ?? 'check_failed')
    } else {
      sample.value = row.sample
    }
  } catch (error) {
    if (serial === current) issue.value = explain(error)
  } finally {
    reading.value = false
  }
}
</script>

<template>
  <section aria-label="对照应用连接" class="compare">
    <div>
      <h2>对照应用连接</h2>
      <select v-model="key" :disabled="reading" aria-label="选择对照应用">
        <option value="">选择已保存应用</option>
        <option v-for="app in entries" :key="app.key" :value="app.key">{{ savedName(app.path, app.skydive) }} · {{ savedPath(app.path) }}</option>
      </select>
      <button id="read-connection" type="button" :disabled="!selected || !visible || reading" @click="inspect">
        <ScanSearch :size="14" aria-hidden="true" />{{ reading ? '读取中…' : '读取连接' }}
      </button>
    </div>
    <p v-if="issue" class="error" role="alert">{{ issue }}</p>
    <p v-if="selected">
      下次启动 · {{ selected.port ? '本机 ' + selected.port : '沿用原设置' }}　
      <template v-if="port">{{ sessionId ? '报告端口' : '待测端口' }} · {{ port }}</template>
    </p>
    <div v-if="sample" class="snapshot" role="status">
      <p><time>{{ time(sample.at) }}</time> · {{ sample.processes }} 个进程 ·
        {{ sample.tcpConnections === null ? '连接数未知' : sample.tcpConnections + ' 条回环连接' }}
        <template v-if="sample.ports.length"> · 端口 {{ sample.ports.join('、') }}</template>
      </p>
      <p v-if="!sample.processes">读取时未发现此应用的运行实例。</p>
      <p v-else-if="sample.tcpConnections === null">无法读取应用连接，暂时不能判断端口归属。</p>
      <p v-else-if="port && sample.ports.includes(port)">本次观察到同端口号的回环连接。仅凭端口号无法确认代理地址或具体业务走向。</p>
      <p v-else-if="port">本次未观察到应用连接此端口。请在应用产生流量时复查，短连接可能漏计。</p>
    </div>
    <p v-else-if="!issue">仅手动读取一次应用的进程和本机连接，不会启动应用或切换代理。</p>
  </section>
</template>

<style scoped>
.compare { padding-top: 12px; border-top: 1px solid var(--border); }
.compare > div:first-child { display: flex; align-items: center; flex-wrap: wrap; gap: 8px 12px; }
button, select { padding-inline: 10px; min-height: 32px; font-size: 13px; }
select { min-width: 0; flex: 1 1 170px; max-width: 100%; font-family: inherit; border-radius: 8px; background: var(--paper); color: var(--ink); border: 1px solid var(--border); }
p { margin-top: 6px; }
.snapshot { border-left: 3px solid var(--sea); padding-left: 10px; margin-top: 10px; }
</style>
