<script setup lang="ts">
import { computed, nextTick, ref, shallowReactive, watch } from 'vue'
import { Activity, Network, Plus } from '@lucide/vue'
import { parsePort, type Endpoint, type Preferences, type Saved } from './preferences'
import { explain, savedName, time, usePortCheck } from './session'
const emit = defineEmits<{ diagnose: [item: Endpoint] }>()

const props = defineProps<{
  settings?: Preferences
  busy: boolean
  change: (command: string, args: Record<string, unknown>) => Promise<boolean>
}>()
const writable = computed(() => props.settings && (!props.settings.warning || props.settings.warning === 'settings_damaged'))
const endpoints = computed(() => props.settings?.endpoints ?? [])
const view = ref<'list' | 'edit' | 'review' | 'remove'>('list')
const previous = ref<Endpoint | null>(null)
const affected = ref<Saved[]>([])
const name = ref('')
const input = ref('')
const port = computed(() => parsePort(input.value))
const nameIssue = computed(() => {
  const label = name.value.trim()
  if (!/^[\p{Alphabetic}\p{N} ._·()（）-]{1,32}$/u.test(label) || !/[\p{Alphabetic}\p{N}]/u.test(label)) {
    return 'endpoint_name'
  }
  if (endpoints.value.some(item => item.id !== previous.value?.id && item.name.toLowerCase() === label.toLowerCase())) {
    return 'endpoint_duplicate'
  }
  return ''
})
const unchanged = computed(() => previous.value?.name === name.value.trim() && previous.value?.port === port.value)

function users(id: number) {
  return props.settings?.entries.filter(entry => entry.endpoint === id) ?? []
}

function edit(item: Endpoint | null, remove = false) {
  previous.value = item
  name.value = item?.name ?? ''
  input.value = String(item?.port ?? 10808)
  view.value = remove ? 'remove' : 'edit'
  checks.delete(0)
}

async function save() {
  if (props.busy || !writable.value || !port.value || nameIssue.value || unchanged.value) return
  if (previous.value && view.value === 'edit') {
    affected.value = users(previous.value.id)
    view.value = 'review'
    return
  }
  const saved = await props.change('save_endpoint', {
    previous: previous.value, name: name.value.trim(), port: port.value,
    affected: previous.value ? affected.value.map(entry => entry.key) : [],
  })
  if (!saved) return
  await nextTick()
  const item = endpoints.value.find(item => item.name === name.value.trim() && item.port === port.value)
  const recent = checks.get(0)
  if (item && recent) checks.set(item.id, recent)
  view.value = 'list'
}

async function remove() {
  if (props.busy || !writable.value || !previous.value || users(previous.value.id).length) return
  if (await props.change('remove_endpoint', { endpoint: previous.value })) view.value = 'list'
}

// Probe only on request. Discard a port's record (including late replies)
// when the port changes. ID 0 is reserved for the unsaved editor.
const checks = shallowReactive(new Map<number, ReturnType<typeof usePortCheck>>())
watch(input, () => checks.delete(0))
watch(endpoints, (current, prior) => {
  for (const item of prior) {
    if (!current.some(next => next.id === item.id && next.port === item.port)) checks.delete(item.id)
  }
})
function probe(id: number, value: number) {
  if (!checks.has(id)) checks.set(id, usePortCheck())
  void checks.get(id)?.check(value)
}
function result(id: number) {
  const check = checks.get(id)
  if (!check) return '尚未检测'
  const message = {
    idle: '尚未检测', checking: '正在检测…', open: 'TCP 连接成功', closed: '无法连接', error: '检测未完成',
  }[check.status.value]
  return check.at.value ? message + ' · ' + time(check.at.value) : message
}
</script>

<template>
  <section v-if="writable" class="endpoints" aria-label="本机代理入口">
    <h2 id="endpoints">
      <Network :size="16" aria-hidden="true" />本机代理入口
      <small>{{ endpoints.length ? endpoints.length + ' 个' : '为多个应用保存常用端口' }}</small>
    </h2>
    <div class="body">
      <template v-if="view === 'list'">
        <div class="row">
          <p>仅支持 127.0.0.1 的 HTTP 或 mixed 端口。检测只确认 TCP 连通性。</p>
          <button id="add-endpoint" type="button" :disabled="busy || endpoints.length >= 32" @click="edit(null)">
            <Plus :size="15" aria-hidden="true" />添加入口
          </button>
        </div>
        <p v-if="endpoints.length >= 32">{{ explain('endpoint_full') }}</p>
        <div v-for="item in endpoints" :key="item.id" class="row item">
          <div class="detail">
            <strong>{{ item.name }}</strong> <code>127.0.0.1:{{ item.port }}</code>
            <p>{{ users(item.id).length ? users(item.id).map(entry => savedName(entry.path, entry.skydive)).join('、') : '暂无应用引用' }}</p>
            <p role="status" :class="checks.get(item.id)?.status.value">{{ result(item.id) }}</p>
          </div>
          <button type="button" class="probe" :disabled="busy || checks.get(item.id)?.status.value === 'checking'"
            @click="probe(item.id, item.port)"><Activity :size="14" aria-hidden="true" />检测端口</button>
          <button type="button" class="diagnose" :disabled="busy" @click="emit('diagnose', item)">连接诊断</button>
          <button type="button" class="edit" :disabled="busy" @click="edit(item)">编辑</button>
          <button type="button" class="remove" :disabled="busy || !!users(item.id).length" @click="edit(item, true)">移除</button>
        </div>
        <p v-if="settings?.entries.some(entry => entry.endpoint)" class="hint">
          移除前，请在引用应用的「下次启动」中改用其他入口、手填端口或沿用原设置。
        </p>
      </template>
      <form v-else-if="view === 'edit'" @submit.prevent="save">
        <div class="row">
          <label class="detail">名称
            <input id="endpoint-name" v-model="name" :disabled="busy" autocomplete="off"
              placeholder="如 工作" :aria-invalid="!!name && !!nameIssue" />
          </label>
          <label>127.0.0.1
            <input id="endpoint-port" v-model="input" :disabled="busy" autocomplete="off" aria-label="入口端口"
              inputmode="numeric" :aria-invalid="!port" />
          </label>
          <button type="button" class="probe" :disabled="busy || !port || checks.get(0)?.status.value === 'checking'"
            @click="port && probe(0, port)">检测端口</button>
        </div>
        <p v-if="name && nameIssue" role="alert" class="error">{{ explain(nameIssue) }}</p>
        <p v-if="!port" role="alert" class="error">{{ explain('invalid_port') }}</p>
        <p v-else-if="checks.has(0)" role="status" :class="checks.get(0)?.status.value">{{ result(0) }} · 仅检测 TCP 连通性</p>
        <div class="row hint">
          <p>名称仅在本机显示，请勿填写密码或订阅地址。</p>
          <button type="button" :disabled="busy" @click="view = 'list'">取消</button>
          <button class="primary" :disabled="busy || !port || !!nameIssue || unchanged">
            {{ previous ? '查看影响' : '保存入口' }}
          </button>
        </div>
      </form>
      <div v-else-if="previous && view === 'review'">
        <strong>{{ previous.name }} · {{ previous.port }} → {{ name.trim() }} · {{ port }}</strong>
        <p>{{ affected.length ? '将更新 ' + affected.length + ' 个应用的下次启动偏好。下方列出保存时路径。' : '暂无应用引用这个入口。' }}不会改变运行中的应用。</p>
        <ul v-if="affected.length">
          <li v-for="entry in affected" :key="entry.key"><bdi dir="ltr">{{ entry.path }}</bdi></li>
        </ul>
        <p v-if="affected.length">对应的启动组合和托盘快捷启动也将使用新入口。</p>
        <p>引用这个入口的 Chrome 独立环境需要重新确认入口后才能启动。</p>
        <div class="row hint">
          <button type="button" :disabled="busy" @click="view = 'edit'">返回编辑</button>
          <button type="button" class="primary" :disabled="busy" @click="save">确认修改</button>
        </div>
      </div>
      <div v-else-if="previous && view === 'remove'" class="row">
        <p>移除「{{ previous.name }} · {{ previous.port }}」？引用它的 Chrome 独立环境需要重新选择入口，已有浏览器数据会保留。</p>
        <button type="button" :disabled="busy" @click="view = 'list'">取消</button>
        <button type="button" class="primary" :disabled="busy || !!users(previous.id).length" @click="remove">确认移除</button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.endpoints { margin-block: 10px; background: var(--paper); border-radius: 10px; overflow-wrap: anywhere; }
#endpoints { padding: 12px 14px; border: 1px solid var(--border); border-radius: 10px 10px 0 0; background: var(--wash); }
.body { border: 1px solid var(--border); border-top: none; border-radius: 0 0 10px 10px; padding: 12px 14px; }
.row, label { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
.row { justify-content: end; }
.row > p, .detail { flex: 1 1 190px; min-width: 0; }
.body button { padding-inline: 10px; min-height: 32px; font-size: 13px; }
.item { border-top: 1px solid var(--border); padding-top: 9px; margin-top: 9px; }
.item code { white-space: nowrap; }
.hint { margin-top: 10px; }
input { border: 1px solid var(--border); background: var(--paper); border-radius: 7px; padding: 5px 8px; }
#endpoint-name { flex: 1; min-width: 90px; }
#endpoint-port { width: 72px; }
ul { font-size: 13px; margin: 6px 0; padding-left: 18px; }
</style>
