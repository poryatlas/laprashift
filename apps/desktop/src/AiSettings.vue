<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { Activity, FolderOpen, RefreshCw, ShieldCheck, SlidersHorizontal, Undo2 } from '@lucide/vue'
import {
  aiChoices, aiError, cancelAi, forgetAi, listModels, piVersions, pickPi, readAi, readPiInfo, saveAi, testModel,
  type AiCheck, type AiChoice, type AiConfig, type AiSource, type AiStatus, type PiInfo,
} from './ai'

const props = defineProps<{ visible: boolean }>()
const emit = defineEmits<{ busy: [value: boolean] }>()
const sources = [
  { id: 'pi', name: 'Pi CLI', hint: '使用 Pi 配置和授权' },
  { id: 'custom', name: 'OpenAI 兼容', hint: '官方或自定义地址' },
  { id: 'rules', name: '仅用规则', hint: '不调用模型' },
] as const
const protocols = { chat: 'Chat Completions', responses: 'Responses' }
const piSources = {
  saved: '手动指定', env: '环境变量', portable: '自动发现 · 程序目录',
  node: '自动发现 · Pi Node', path: '自动发现 · PATH', missing: '自动发现 · 未找到 Pi',
} satisfies Record<PiInfo['source'], string>
const samples = [
  { id: 'connection', name: '连接与响应', input: '固定短句' },
  { id: 'tabs', name: '标签分类', input: '3 个虚构页面' },
  { id: 'monitor', name: '监控分析', input: '内存从 3.2 GB 升至 4.6 GB，CPU 缺测' },
] as const
const outcomes = { passed: '通过', failed: '未通过', skipped: '未测试' }
const state = shallowRef<AiStatus>()
const draft = ref<AiConfig | null>(null)
const source = computed(() => draft.value?.source ?? 'rules')
const pi = shallowRef<PiInfo | null>()
const piLocated = computed(() => source.value === 'pi' && !!pi.value?.path)
const catalog = shallowRef<AiChoice[]>([])
const providers = computed(() => [...new Set(catalog.value.map(c => c.provider))])
const local = computed(() => catalog.value.filter(c => c.provider === draft.value?.provider))
const preferred = computed(() => local.value.find(c => c.preferred)?.model)
const remote = shallowRef<string[]>()
const search = ref('')
const models = computed(() => {
  const ids = remote.value ?? local.value.map(c => c.model)
  const term = search.value.trim().toLowerCase()
  return ids.filter(id => id.toLowerCase().includes(term))
})
const key = ref('')
const saved = computed(() => !!draft.value && state.value?.savedBases.includes(draft.value.baseUrl))
const checks = shallowRef<AiCheck[]>([])
const report = computed(() => samples.map(s => ({ ...s, result: checks.value.find(c => c.kind === s.id) })))
const error = ref('')
const notice = ref('')
type Review = { kind: 'apply' | 'rules' } | { kind: 'forget', baseUrl: string }
const review = ref<Review>()
type Operation = 'read' | 'probe' | 'catalog' | 'list' | 'connect' | 'test' | 'write'
const operation = ref<Operation>()
const busy = computed(() => !!operation.value || !props.visible)
const sending = computed(() => ['catalog', 'list', 'connect', 'test'].includes(operation.value ?? ''))

function label(config: AiConfig) {
  const name = sources.find(s => s.id === config.source)?.name
  return [name, config.source !== 'custom' && config.provider, config.model].filter(Boolean).join(' · ')
}
function authLabel(config: AiConfig) {
  if (config.auth === 'pi') return 'Pi 管理授权'
  if (config.auth === 'none') return '无需认证'
  return state.value?.savedBases.includes(config.baseUrl) ? '已保存密钥' : '需填写密钥'
}

// The native service validates the full address again. Never repeat a URL
// containing userinfo or a query in the confirmation or request preview.
const validAddress = computed(() => {
  const url = draft.value?.baseUrl ?? ''
  return /^(?:https:\/\/[a-z0-9.-]+(?::[1-9]\d{0,4})?|http:\/\/(?:127\.0\.0\.1|localhost):[1-9]\d{0,4})(?:\/[A-Za-z0-9~._-]+)*$/.test(url)
    && !/\/(?:\.{1,2}|models|completions|responses|embeddings)(?:\/|$)/i.test(url)
})
const authorized = computed(() => {
  const config = draft.value
  if (!config || !validAddress.value) return false
  if (config.source === 'pi') return piLocated.value && local.value.some(c => c.model === config.model &&
    c.api === config.api && c.baseUrl === config.baseUrl && c.auth === 'pi')
  return config.auth === 'none' || (key.value ? /^[!-~]{1,2048}$/.test(key.value) : saved.value)
})
const validModel = computed(() => /^(?!-)(?!.*:\/\/)[a-zA-Z0-9_.:+/@~-]{1,200}$/.test(draft.value?.model ?? ''))
const ready = computed(() => authorized.value && validModel.value)

function invalidate() {
  checks.value = []
  review.value = undefined
  error.value = notice.value = ''
}
watch([draft, key], invalidate, { deep: true, flush: 'sync' })
watch([() => draft.value?.baseUrl, () => draft.value?.auth, () => draft.value?.provider, source], () => {
  key.value = ''
  remote.value = undefined
  search.value = ''
}, { flush: 'sync' })
watch(key, () => { remote.value = undefined }, { flush: 'sync' })

// Discovery only inspects local paths. Never launch Pi on page entry.
let pathRead = 0
async function loadPiPath() {
  const current = ++pathRead
  pi.value = undefined
  if (source.value !== 'pi') return
  try {
    const info = await readPiInfo(false)
    if (current === pathRead) pi.value = info
  } catch (reason) {
    if (current !== pathRead) return
    pi.value = null
    error.value = aiError(reason)
  }
}
watch(source, loadPiPath, { flush: 'sync' })

function edit(config: AiConfig | null) {
  key.value = search.value = ''
  catalog.value = []
  remote.value = undefined
  draft.value = config && { ...config }
  invalidate()
}

// Only writes lock the launcher's navigation. Leaving the page invalidates
// local reads too, including a response that arrives after the next visit.
let generation = 0
async function perform<T>(kind: Operation, request: () => Promise<T>, accept: (value: T) => void) {
  if (busy.value) return
  const current = ++generation
  operation.value = kind
  if (kind === 'write') emit('busy', true)
  error.value = notice.value = ''
  try {
    const value = await request()
    if (current === generation) accept(value)
  } catch (reason) {
    if (current !== generation) return
    const localPi = kind === 'probe' || kind === 'catalog'
    if (reason === 'stale' && (source.value === 'pi' || kind === 'connect' || kind === 'test')) {
      state.value = undefined
      edit(null)
    } else if (localPi && reason !== 'pi_empty') {
      checks.value = []
      catalog.value = []
      void loadPiPath()
    }
    error.value = localPi && reason === 'timeout'
      ? '等待 Pi CLI 响应超时。请检查本机 Pi 能否正常启动后重试。' : aiError(reason)
  } finally {
    if (current === generation) operation.value = undefined
    if (kind === 'write') emit('busy', false)
  }
}
function cancel() {
  if (sending.value) void cancelAi()
  notice.value = operation.value === 'probe' ? '已停止等待版本检测。'
    : operation.value === 'catalog' ? '已取消读取 Pi 模型。' : aiError('cancelled')
  generation++
  operation.value = undefined
}
function read() {
  if (busy.value) return
  state.value = undefined
  edit(null)
  void perform('read', readAi, status => {
    state.value = status
    edit(status.current)
  })
}
function leave() {
  cancel()
  edit(null)
  state.value = undefined
}
watch(() => props.visible, visible => visible ? read() : leave(), { immediate: true })
onBeforeUnmount(leave)

function pick(choice: AiChoice) {
  const { source, provider, api, auth, model, baseUrl } = choice
  draft.value = { source, provider, api, auth, model, baseUrl }
}
function piProvider(provider: string) {
  draft.value = { source: 'pi', provider, baseUrl: '', model: '', api: 'chat', auth: 'pi' }
}
function changePi(reset: boolean) {
  const status = state.value
  if (!status || !pi.value || pi.value.source === 'env' || (reset && pi.value.source !== 'saved')) return
  void perform('write', () => pickPi(status.revision, reset), result => {
    if (!result || result.revision === status.revision) return
    state.value = result
    edit(null)
    piProvider('')
    notice.value = (reset ? '已恢复自动发现。' : '已保存 Pi 路径。') + '请重新读取 Pi 模型，选好后再启用。'
  })
}
function probePi() {
  if (!piLocated.value) return
  void perform('probe', () => readPiInfo(true), info => {
    if (info.source !== pi.value?.source || info.path !== pi.value?.path) {
      catalog.value = []
      piProvider('')
      notice.value = 'Pi 路径已变化，请重新读取 Pi 模型。'
    }
    pi.value = info
  })
}
function chooseModel(id: string) {
  if (draft.value?.source === 'custom') draft.value.model = id
  else {
    const choice = local.value.find(c => c.model === id)
    if (choice) pick(choice)
  }
}
function refresh() {
  if (busy.value || !piLocated.value) return
  checks.value = []
  catalog.value = []
  void perform('catalog', () => aiChoices('pi'), choices => {
    catalog.value = choices.filter(c => c.source === 'pi' && c.auth === 'pi')
    search.value = ''
    const first = catalog.value.find(c => c.preferred) ?? catalog.value[0]
    if (!first) throw 'pi_empty'
    if (!authorized.value) {
      const changed = !!draft.value?.model
      piProvider(local.value[0]?.provider ?? first.provider)
      if (changed) notice.value = '原模型或地址已变更，请重新选择。'
    }
  })
}
function select(id: AiSource | 'rules') {
  if (busy.value || id === source.value) return
  edit(null)
  if (id === 'pi') piProvider('')
  if (id === 'custom') edit({ source: id, provider: 'custom', baseUrl: 'https://api.openai.com/v1', model: '', api: 'chat', auth: 'bearer' })
}
function list() {
  if (draft.value?.source !== 'custom' || !authorized.value || busy.value) return
  const config = { ...draft.value, model: '' }
  remote.value = undefined
  void perform('list', () => listModels(config, key.value), ids => {
    search.value = ''
    remote.value = ids
  })
}
function test(all: boolean) {
  if (!draft.value || !ready.value || busy.value) return
  const config = { ...draft.value }
  checks.value = []
  void perform(all ? 'test' : 'connect', () => testModel(config, key.value, all), results => { checks.value = results })
}
function preview(action: Review) {
  if (busy.value) return
  error.value = notice.value = ''
  review.value = action
}
function commit() {
  const action = review.value
  const status = state.value
  if (!status || !action || busy.value || (action.kind === 'apply' && !ready.value)) return
  const config = action.kind === 'apply' && draft.value ? { ...draft.value } : null
  void perform('write', () => action.kind === 'forget'
    ? forgetAi(status.revision, action.baseUrl)
    : saveAi(status.revision, config, config?.auth === 'bearer' ? key.value : ''), result => {
    state.value = result
    edit(result.current)
    notice.value = action.kind === 'forget' ? '已从 Windows 凭据管理器移除密钥。' : '已更新全局选择。'
    if (result.cleanupFailed) {
      notice.value = ''
      error.value = (action.kind === 'forget' ? '已解除关联' : '新密钥已生效') + '，但 Windows 未能移除旧凭据。请在原服务撤销旧密钥。'
    }
  })
}
</script>

<template>
  <section v-if="visible" class="ai-settings" aria-label="AI 服务">
    <div class="current panel">
      <div class="row">
        <h2><SlidersHorizontal :size="16" aria-hidden="true" />AI 服务</h2>
        <p>监控分析和 Chrome 标签整理共用一个模型。每次发送前分别核对数据。</p>
      </div>
      <template v-if="state">
        <div class="row" id="ai-current">
          <span>当前使用</span>
          <div class="detail">
            <template v-if="state.current">
              <strong><bdi>{{ label(state.current) }}</bdi></strong>
              <small><bdi>{{ state.current.baseUrl }}</bdi> · {{ protocols[state.current.api] }} · {{ authLabel(state.current) }}</small>
            </template>
            <strong v-else class="open">仅用规则 · AI 未启用</strong>
          </div>
          <button v-if="state.current && !review" type="button" id="ai-disable" :disabled="busy"
            @click="preview({ kind: 'rules' })">切回仅用规则</button>
        </div>
        <div v-if="state.previous" class="row" id="ai-previous">
          <span>上一模型</span>
          <div class="detail">
            <bdi>{{ label(state.previous) }}</bdi>
            <small><bdi>{{ state.previous.baseUrl }}</bdi> · {{ protocols[state.previous.api] }} · {{ authLabel(state.previous) }}</small>
          </div>
          <button v-if="!review" type="button" id="ai-restore" :disabled="busy" @click="edit(state.previous)">
            <Undo2 :size="14" aria-hidden="true" />选回上一个
          </button>
        </div>
      </template>
      <p v-else-if="operation === 'read'" role="status">正在读取本机设置…</p>
    </div>

    <div v-if="state && review" class="panel" id="ai-review">
      <template v-if="review.kind === 'forget'">
        <h2>移除这个地址的密钥？</h2>
        <code>{{ review.baseUrl }}</code>
        <p>此操作会删除 Windows 凭据管理器中由 LapraShift 保存的密钥。使用此密钥的 OpenAI 兼容模型需要重新授权。</p>
      </template>
      <template v-else-if="review.kind === 'rules'">
        <h2>切回仅用规则？</h2>
        <p>监控和标签整理将停止发起新的模型请求。已保存的密钥会保留，可另行移除。</p>
      </template>
      <template v-else-if="draft">
        <h2>确认全局模型</h2>
        <strong><bdi>{{ label(draft) }}</bdi></strong>
        <p><code>{{ draft.baseUrl }}</code> · {{ protocols[draft.api] }}</p>
        <p v-if="key">将{{ saved ? '替换' : '保存' }}此地址在 Windows 凭据管理器中的密钥。共用此密钥的 OpenAI 兼容模型都会使用新密钥。</p>
        <p v-else>{{ authLabel(draft) }}</p>
        <p v-if="checks.some(c => c.status === 'failed')" class="error">有测试项未通过。应用后，该模型可能无法完成任务。</p>
        <p>确认后，两项功能下次都会使用这个模型。应用设置不会发送监控数据或标签。</p>
      </template>
      <div class="buttons">
        <button type="button" id="ai-back" :disabled="busy" @click="review = undefined; error = ''">取消</button>
        <button type="button" class="primary" id="ai-confirm" :disabled="busy" @click="commit">
          {{ review.kind === 'forget' ? '确认移除' : review.kind === 'rules' ? '确认仅用规则' : '确认使用' }}
        </button>
      </div>
    </div>

    <template v-else-if="state">
      <div class="sources" role="group" aria-label="选择服务来源">
        <button v-for="choice in sources" :key="choice.id" :id="'ai-' + choice.id" type="button"
          :disabled="busy" :aria-pressed="source === choice.id" @click="select(choice.id)">
          <span>{{ choice.name }}<small>{{ choice.hint }}</small></span>
        </button>
      </div>
      <div v-if="!draft" class="panel row">
        <ShieldCheck :size="18" aria-hidden="true" />
        <p class="detail">仅用规则时，可照常查看监控、按站点分组和精确去重。选择上方服务后可测试模型。</p>
        <button v-if="state.current" type="button" class="primary" :disabled="busy"
          @click="preview({ kind: 'rules' })">使用规则</button>
      </div>

      <div v-else class="panel">
        <template v-if="draft.source === 'pi'">
          <div class="pi-location" id="ai-pi-location">
            <div class="row" role="status">
              <h2>Pi CLI</h2>
              <template v-if="pi">
                <span>{{ piSources[pi.source] }}</span>
                <strong v-if="pi.version" class="open">版本 {{ pi.version }} · 兼容</strong>
              </template>
              <small v-else-if="pi === undefined">正在查找本机 Pi…</small>
              <button v-if="pi !== undefined && !piLocated" type="button" id="ai-pi-locate"
                :disabled="busy" @click="error = ''; loadPiPath()">重新查找 Pi</button>
            </div>
            <code v-if="pi?.path"><bdi dir="ltr">{{ pi.path }}</bdi></code>
            <p v-else-if="pi" class="error">找不到可用的 Pi 程序。请检查本机安装路径。</p>
            <p v-if="pi?.source === 'env'">环境变量 <code>LAPRASHIFT_PI_EXE</code> 优先，路径只读。修改或移除该变量后请重启应用。</p>
            <p v-else-if="state.current?.source === 'pi' || state.previous?.source === 'pi'">
              更改路径会清除当前模型和上一模型中使用 Pi 的选项。请重新读取模型后再启用。
            </p>
            <div class="row">
              <button v-if="pi?.source !== 'env'" type="button" id="ai-pi-pick" :disabled="busy || !pi" @click="changePi(false)">
                <FolderOpen :size="15" aria-hidden="true" />选择 pi.exe
              </button>
              <button v-if="pi?.source === 'saved'" type="button" id="ai-pi-reset" :disabled="busy" @click="changePi(true)">恢复自动发现</button>
              <button v-if="operation === 'probe'" type="button" id="ai-stop" @click="cancel">停止等待</button>
              <button v-else type="button" id="ai-pi-probe" :disabled="busy || !piLocated" @click="probePi">检测版本</button>
            </div>
            <small v-if="operation === 'probe'" role="status">正在检测 Pi 版本…</small>
            <small v-else>检测版本只运行 Pi 的 --version。支持 {{ piVersions }}。</small>
          </div>
          <div class="row">
            <div class="detail">
              <h2>Pi 模型</h2>
              <p>仅列出可核对地址的 OpenAI Chat Completions 和 Responses 模型。</p>
            </div>
            <button type="button" id="ai-refresh" :disabled="busy || !piLocated" @click="refresh">
              <RefreshCw :size="14" aria-hidden="true" />{{ catalog.length ? '刷新 Pi 模型' : '读取 Pi 模型' }}
            </button>
          </div>
          <p>请仅使用可信的 Pi 程序和配置。Pi 会按自身设置处理授权和请求，并附加日期和临时工作目录路径，路径可能含用户名。</p>
          <label v-if="providers.length">提供方
            <select id="ai-provider" :value="draft.provider" :disabled="busy"
              @change="piProvider(($event.target as HTMLSelectElement).value)">
              <option v-for="name in providers" :key="name" :value="name">{{ name }}</option>
            </select>
          </label>
          <p v-else-if="draft.model">测试或应用前，请先读取 Pi 模型，核对保存的接收地址和接口是否仍然可用。</p>
        </template>
        <template v-else>
          <div class="fields">
            <label>接收地址 · Base URL
              <input id="ai-base" v-model.trim="draft.baseUrl" type="url" autocomplete="off" spellcheck="false" dir="ltr"
                :disabled="busy" maxlength="512" placeholder="https://api.example.com/v1" :aria-invalid="!!draft.baseUrl && !validAddress" />
            </label>
            <label>接口类型
              <select id="ai-api" v-model="draft.api" :disabled="busy">
                <option v-for="(name, id) in protocols" :key="id" :value="id">{{ name }}</option>
              </select>
            </label>
          </div>
          <p :class="{ error: draft.baseUrl && !validAddress }">填 HTTPS 基础地址，省略密钥、查询串、操作路径和末尾斜杠。本机可用 http://127.0.0.1:端口。</p>
        </template>

        <template v-if="draft.provider">
          <div class="fields" v-if="draft.source === 'custom'">
            <label>认证方式
              <select id="ai-auth" v-model="draft.auth" :disabled="busy">
                <option value="bearer">API 密钥 · Bearer</option>
                <option value="none">无需认证</option>
              </select>
            </label>
            <label v-if="draft.auth === 'bearer'">API 密钥{{ saved ? ' · 此地址已保存' : '' }}
              <input id="ai-key" type="password" v-model="key" :disabled="busy || !validAddress"
                autocomplete="new-password" spellcheck="false" :placeholder="saved ? '留空使用此地址已保存的密钥' : '确认应用时保存至 Windows 凭据管理器'" />
            </label>
          </div>
          <p v-if="key && !authorized" class="error" role="alert">密钥最多 2048 个字符，不能含空白或非 ASCII 字符。</p>
          <div v-if="draft.source === 'custom'" class="row">
            <label class="detail">完整模型 ID
              <input id="ai-model" v-model.trim="draft.model" :disabled="busy" autocomplete="off" spellcheck="false"
                placeholder="手动输入，或从下方列表选择" dir="ltr" :aria-invalid="!!draft.model && !validModel" />
            </label>
            <button type="button" id="ai-list" :disabled="busy || !authorized" @click="list">
              <RefreshCw :size="14" aria-hidden="true" />拉取模型列表
            </button>
          </div>
          <p v-if="draft.model && !validModel" class="error" role="alert">请填写有效的模型 ID，最多 200 个字符，不含空格或网址。</p>
          <p v-if="draft.source === 'custom'">拉取时直连此地址的 /models{{ draft.auth === 'bearer' ? ' 并携带密钥' : '' }}，不执行推理。列表不可用时可手填 ID。</p>
          <div v-if="remote || catalog.length" class="picker">
            <div class="row">
              <input type="search" id="ai-search" v-model="search" :disabled="busy" placeholder="搜索模型 ID" aria-label="搜索模型 ID" />
              <small>{{ remote ? '服务返回' : 'Pi CLI' }} · {{ models.length }} 个匹配</small>
            </div>
            <div class="models" v-if="models.length">
              <button v-for="id in models" :key="id" type="button" :disabled="busy"
                :aria-pressed="draft.model === id" @click="chooseModel(id)">
                <bdi>{{ id }}</bdi><small v-if="preferred === id">Pi 默认</small>
              </button>
            </div>
            <p v-else>没有匹配的模型。</p>
          </div>
          <div class="candidate">
            <small>待应用模型</small>
            <strong><bdi>{{ validModel ? label(draft) : draft.source === 'pi' ? '请从列表选择模型' : '请选择或输入模型 ID' }}</bdi></strong>
            <small v-if="validAddress"><bdi>{{ draft.baseUrl }}</bdi> · {{ protocols[draft.api] }} · {{ key ? '使用新密钥' : authLabel(draft) }}</small>
          </div>
          <div class="row">
            <p class="detail">测试{{ draft.source === 'pi' ? '通过 Pi 请求' : '直连' }}上方地址，可能计费。连接测试使用固定短句，能力测试还发送 3 个虚构页面和一组模拟指标。均不读取真实标签或监控数据。</p>
            <button type="button" id="ai-connect" :disabled="busy || !ready" @click="test(false)">测试连接</button>
            <button type="button" id="ai-test" :disabled="busy || !ready" @click="test(true)">
              <Activity :size="15" aria-hidden="true" />模型能力测试
            </button>
          </div>
          <div v-if="checks.length" class="report" role="status">
            <div v-for="{ id, name, input, result } in report" :key="id" class="row">
              <div class="detail">{{ name }}<small>{{ input }}</small></div>
              <strong :class="{ open: result?.status === 'passed', error: result?.status === 'failed' }">
                {{ outcomes[result?.status ?? 'skipped'] }}
              </strong>
              <small v-if="result && result.status !== 'skipped'">{{ result.ms }} 毫秒</small>
              <p v-if="result?.reason" class="error">{{ result.reason }}</p>
            </div>
          </div>
        </template>
        <div v-if="sending" class="row" role="status">
          <p class="detail">{{ operation === 'catalog' ? '正在读取 Pi 模型…' : operation === 'list' ? '正在拉取模型列表…' : '正在测试候选模型…' }}</p>
          <button type="button" id="ai-stop" @click="cancel">取消请求</button>
        </div>
        <div v-else class="buttons">
          <button type="button" id="ai-reset" :disabled="busy" @click="edit(state.current)">取消</button>
          <button type="button" class="primary" id="ai-apply" :disabled="busy || !ready" @click="preview({ kind: 'apply' })">使用此模型</button>
        </div>
      </div>

      <details class="panel" v-if="state.savedBases.length">
        <summary>Windows 凭据管理器 · 已保存 {{ state.savedBases.length }} 个地址的密钥</summary>
        <div v-for="baseUrl in state.savedBases" :key="baseUrl" class="row">
          <code class="detail">{{ baseUrl }}</code>
          <button type="button" class="forget" :disabled="busy" @click="preview({ kind: 'forget', baseUrl })">移除密钥</button>
        </div>
      </details>
    </template>
    <div v-if="error" role="alert" class="row">
      <p class="error detail">{{ error }}</p>
      <button type="button" id="ai-reload" :disabled="busy" @click="read">重新读取设置</button>
    </div>
    <p v-if="notice" role="status">{{ notice }}</p>
  </section>
</template>

<style scoped>
.ai-settings, .panel, .picker, label { display: grid; gap: 10px; min-width: 0; overflow-wrap: anywhere; }
.panel { background: var(--paper); border: 1px solid var(--border); border-radius: 12px; padding: 14px 16px; }
.row, .buttons { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
.buttons { justify-content: flex-end; }
.detail { min-width: 0; flex: 1 1 215px; }
.current .row > span { color: var(--muted); font-size: 13px; margin-right: 6px; }
.current .row + .row, .report .row { border-top: 1px solid var(--border); padding-top: 8px; }
.report .row + .row { margin-top: 8px; }
.report p.error { flex-basis: 100%; }
.sources, .fields { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; }
.fields { grid-template-columns: repeat(2, minmax(0, 1fr)); }
button { font-size: 13px; min-height: 32px; padding: 4px 10px; }
.sources button, .models button { text-align: left; justify-content: start; }
.sources button { font-size: 14px; padding: 9px 12px; }
label { gap: 4px; font-weight: 600; font-size: 13px; }
input, select {
  font: inherit; font-weight: 400; color: inherit; background: var(--paper);
  border: 1px solid var(--border); border-radius: 7px; width: 100%; min-width: 0; padding: 7px 9px;
}
.candidate { background: var(--wash); padding: 9px 12px; border-radius: 8px; }
.pi-location {
  display: grid; gap: 7px; min-width: 0; font-size: 13px;
  background: var(--wash); padding: 12px; border-radius: 8px;
}
.pi-location > code { user-select: text; }
.pi-location .row > span { color: var(--muted); }
#ai-list { align-self: end; }
#ai-search { min-width: 0; flex: 1 1 180px; font-size: 13px; }
.models { display: flex; flex-wrap: wrap; gap: 5px; max-height: 126px; overflow: auto; padding: 5px; }
.models button { min-width: 0; max-width: 100%; overflow-wrap: anywhere; }
details.panel { display: block; font-size: 13px; }
details .row { padding: 8px 0 0; }
@media (max-width: 660px) {
  .sources button small { display: none; }
  .fields { grid-template-columns: minmax(0, 1fr); }
  .panel { padding: 12px; }
  .sources button { padding: 7px; }
  .pi-location .row > button { flex: 1 1 auto; }
}
</style>
