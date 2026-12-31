<script setup lang="ts">
import AiUsage from './AiUsage.vue'
import AiEffortSettings from './AiEffortSettings.vue'
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { Activity, CircleAlert, CircleCheck, FolderOpen, RefreshCw, Save, ShieldCheck, SlidersHorizontal, Star, Undo2 } from '@lucide/vue'
import {
  aiChoices, aiDuration, aiError, aiRoute, cancelAi, clearDirectEfforts, effortLabel, effortOptions, effortSource, forgetAi, listModels,
  piVersions, pickPi, readAi, readPiInfo, refreshPiEffort, sameAiConfig, saveAi, saveAiConnection, saveEffortRule,
  saveFavorite, testModel, useAiElapsed,
  type AiCheck, type AiChoice, type AiConfig, type AiEffort, type AiSource, type AiStatus, type PiInfo,
} from './ai'
import { parsePort } from './preferences'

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
const defaultPort = 10808
const draft = ref<Omit<AiConfig, 'proxyPort'> | null>(null)
const source = computed(() => draft.value?.source ?? 'rules')
const proxy = ref(false)
const portText = ref(String(defaultPort))
const loopback = computed(() => /^https?:\/\/(?:(?:[a-z0-9-]+\.)*localhost|127(?:\.\d{1,3}){3})(?:[:/]|$)/.test(draft.value?.baseUrl ?? ''))
const viaProxy = computed(() => source.value === 'custom' && proxy.value && !loopback.value)
const port = computed(() => parsePort(portText.value))
const validProxy = computed(() => !viaProxy.value || port.value !== null)
// Invalid port text must never turn a pending proxy request into a direct one.
const candidate = computed<AiConfig | null>(() => {
  const config = draft.value
  if (config?.source !== 'custom') return config
  if (!validProxy.value) return null
  return { ...config, proxyPort: viaProxy.value ? port.value : null }
})
const route = computed(() => candidate.value ? aiRoute(candidate.value) : '代理端口无效')
const pi = shallowRef<PiInfo | null>()
const piLocated = computed(() => source.value === 'pi' && !!pi.value?.path)
const catalog = shallowRef<AiChoice[]>([])
const providers = computed(() => {
  const counts = new Map<string, number>()
  for (const { provider } of catalog.value) counts.set(provider, (counts.get(provider) ?? 0) + 1)
  return counts
})
const providerFilter = ref('')
const remote = shallowRef<string[]>()
const search = ref('')
const models = computed<AiChoice[]>(() => {
  const config = candidate.value
  if (!config) return []
  const choices = remote.value?.map(model => ({ ...config, model })) ?? catalog.value
  const terms = search.value.toLowerCase().trim().split(/\s+/)
  return choices.filter(c => {
    if (providerFilter.value && c.provider !== providerFilter.value) return false
    const text = (c.source === 'pi' ? c.provider + ' ' + c.model : c.model).toLowerCase()
    return terms.every(t => text.includes(t))
  })
})
const key = ref('')
const validKey = computed(() => /^[!-~]{1,2048}$/.test(key.value))
// Keep the association visible for removal even when Windows no longer has the key.
const missingBases = ref(new Set<string>())
function keyState(baseUrl: string) {
  if (missingBases.value.has(baseUrl)) return 'missing'
  return state.value?.savedBases.includes(baseUrl) ? 'linked' : 'none'
}
const canReuseKey = computed(() => !!draft.value && keyState(draft.value.baseUrl) === 'linked')
const checks = shallowRef<AiCheck[]>([])
const report = computed(() => samples.map(s => ({ ...s, result: checks.value.find(c => c.kind === s.id) })))
const failed = computed(() => checks.value.some(c => c.status === 'failed'))
const error = ref('')
const notice = ref('')
type Review = { kind: 'apply' | 'rules' | 'connection' } | { kind: 'forget', baseUrl: string }
const review = ref<Review>()
type Operation = 'read' | 'probe' | 'catalog' | 'efforts' | 'list' | 'connect' | 'test' | 'write'
const operation = ref<Operation>()
const busy = computed(() => !!operation.value || !props.visible)
const progress: Partial<Record<Operation, string>> = {
  catalog: '正在读取 Pi 模型', efforts: '正在读取 Pi 档位', list: '正在拉取模型列表',
  connect: '正在测试候选模型', test: '正在测试候选模型',
}
const activity = computed(() => operation.value && progress[operation.value])
const sending = computed(() => !!activity.value)
const elapsed = useAiElapsed(sending)

function sameModel(a: AiConfig, b: AiConfig | null) {
  return !!b && sameAiConfig(a, b)
}
function label(config: AiConfig) {
  const name = sources.find(s => s.id === config.source)?.name
  return [name, config.source !== 'custom' && config.provider, config.model].filter(Boolean).join(' · ')
}
function authLabel(config: AiConfig) {
  if (config.auth === 'pi') return 'Pi 管理授权'
  if (config.auth === 'none') return '无需认证'
  return { missing: '未找到密钥', linked: '已关联密钥', none: '需填写密钥' }[keyState(config.baseUrl)]
}

// The native service validates the full address again. Never repeat a URL
// containing userinfo or a query in the confirmation or request preview.
const validAddress = computed(() => {
  const url = draft.value?.baseUrl ?? ''
  return /^(?:https:\/\/[a-z0-9.-]+(?::[1-9]\d{0,4})?|http:\/\/(?:127\.0\.0\.1|localhost):[1-9]\d{0,4})(?:\/[A-Za-z0-9~._-]+)*$/.test(url)
    && !/\/(?:\.{1,2}|models|completions|responses|embeddings)(?:\/|$)/i.test(url)
})
const discovered = computed(() => {
  const config = candidate.value
  if (!config) return false
  return config.source === 'pi' ? catalog.value.some(c => sameModel(c, config)) : !!remote.value?.includes(config.model)
})
const canRequest = computed(() => {
  const config = candidate.value
  if (!config || !validAddress.value) return false
  if (config.source === 'pi') return piLocated.value && discovered.value
  return config.auth === 'none' || (key.value ? validKey.value : canReuseKey.value)
})
const validModel = computed(() => /^(?!-)(?!.*:\/\/)[a-zA-Z0-9_.:+/@~-]{1,200}$/.test(draft.value?.model ?? ''))
const canSaveConnection = computed(() => source.value === 'custom' && canRequest.value && (!draft.value?.model || validModel.value))
const ready = computed(() => canRequest.value && validModel.value)
const favoriteLimit = 20
const favorites = computed(() => state.value?.favorites ?? [])
const favoriteIndex = computed(() => favorites.value.findIndex(item => sameModel(item, candidate.value)))
const needsPiApproval = computed(() => state.value?.inactiveFavorites?.includes(favoriteIndex.value))
const isFavorite = computed(() => favoriteIndex.value >= 0 && !needsPiApproval.value)
const needsSavedKey = computed(() => draft.value?.auth === 'bearer' && (!!key.value || !canReuseKey.value))
const canAddFavorite = computed(() => !state.value?.libraryUnavailable && !needsSavedKey.value &&
  !isFavorite.value && (needsPiApproval.value || favorites.value.length < favoriteLimit) && (canSaveConnection.value || ready.value))
const testEffort = ref<AiEffort>()
const efforts = computed(() => candidate.value ? effortOptions(candidate.value, state.value) : [])
const testSummary = computed(() => {
  if (!checks.value.length) return discovered.value ? '仅发现 · 连接与能力待验证' : '待验证'
  const total = checks.value.reduce((ms, c) => ms + c.ms, 0)
  const result = failed.value ? '有测试未通过' : checks.value.length === samples.length ? '3 项通过' : '连接通过 · 能力待验证'
  return `已实测 · ${result} · 总用时 ${aiDuration(total)}`
})

function invalidate() {
  checks.value = []
  review.value = undefined
  error.value = notice.value = ''
}
watch(candidate, () => { testEffort.value = undefined }, { flush: 'sync' })
watch(efforts, levels => {
  if (testEffort.value && !levels.includes(testEffort.value)) testEffort.value = undefined
})
watch([draft, key, proxy, portText, testEffort], invalidate, { deep: true, flush: 'sync' })
watch([() => draft.value?.baseUrl, () => draft.value?.auth, source], () => {
  key.value = ''
  remote.value = undefined
  if (source.value !== 'pi') search.value = ''
}, { flush: 'sync' })
watch(key, () => {
  testEffort.value = undefined
  clearDirectEfforts()
}, { flush: 'sync' })
watch([key, proxy, portText], () => { remote.value = undefined }, { flush: 'sync' })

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
  key.value = search.value = providerFilter.value = ''
  catalog.value = []
  remote.value = undefined
  proxy.value = config?.proxyPort != null
  portText.value = String(config?.proxyPort ?? defaultPort)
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
    if (reason === 'missing_key' && draft.value?.auth === 'bearer' && !key.value) {
      missingBases.value.add(draft.value.baseUrl)
      remote.value = undefined
      invalidate()
    } else if (reason === 'rollback_failed') {
      // The user must revoke this key. Never offer to retry with it.
      key.value = ''
    } else if (reason === 'stale') {
      if (source.value === 'pi' || kind === 'connect' || kind === 'test') {
        state.value = undefined
        edit(null)
      } else invalidate()
    } else if (localPi && reason !== 'pi_empty') {
      checks.value = []
      catalog.value = []
      void loadPiPath()
    }
    if (kind === 'efforts' && reason !== 'stale') {
      error.value = '未能读取 Pi 档位。仍可使用服务默认。'
    } else {
      error.value = localPi && reason === 'timeout'
        ? '等待 Pi CLI 响应超时。请检查本机 Pi 能否正常启动后重试。' : aiError(reason)
    }
  } finally {
    if (current === generation) operation.value = undefined
    if (kind === 'write') emit('busy', false)
  }
}
function cancel() {
  if (sending.value) void cancelAi()
  notice.value = operation.value === 'probe' ? '已停止等待版本检测。'
    : operation.value === 'efforts' ? '已取消读取 Pi 档位。'
    : operation.value === 'catalog' ? '已取消读取 Pi 模型。' : aiError('cancelled')
  generation++
  operation.value = undefined
}
function read() {
  if (busy.value) return
  missingBases.value.clear()
  state.value = undefined
  edit(null)
  void perform('read', readAi, status => {
    state.value = status
    // Reopening settings to repair a model must never preselect a different receiver.
    edit(status.current ?? status.connection ?? null)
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
  if (sameModel(choice, candidate.value)) return
  const { source, provider, api, auth, model, baseUrl } = choice
  draft.value = { source, provider, api, auth, model, baseUrl }
}
function piProvider(provider: string) {
  providerFilter.value = provider
  search.value = ''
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
    if (!pi.value || info.source !== pi.value.source || info.path !== pi.value.path ||
      (pi.value.version && info.version !== pi.value.version)) {
      catalog.value = []
      piProvider('')
      notice.value = 'Pi 路径或版本已变化，请重新读取 Pi 模型。'
    }
    pi.value = info
  })
}
function refresh() {
  if (busy.value || !piLocated.value) return
  testEffort.value = undefined
  checks.value = []
  catalog.value = []
  void perform('catalog', () => aiChoices('pi'), choices => {
    const current = state.value?.current ?? null
    const rank = (c: AiChoice) => sameModel(c, current) ? 2 : c.preferred ? 1 : 0
    catalog.value = choices.filter(c => c.source === 'pi' && c.auth === 'pi').sort((a, b) => rank(b) - rank(a))
    search.value = ''
    if (!catalog.value.length) throw 'pi_empty'
    if (!discovered.value) {
      const changed = !!draft.value?.model
      piProvider(providers.value.has(providerFilter.value) ? providerFilter.value : '')
      if (changed) notice.value = '原模型或地址已变更，请重新选择。'
    }
  })
}
function readPiEfforts() {
  const status = state.value
  const config = candidate.value
  if (!status || config?.source !== 'pi' || !ready.value || busy.value) return
  testEffort.value = undefined
  checks.value = []
  void perform('efforts', () => refreshPiEffort(status, { ...config }, true), levels => {
    notice.value = levels.length ? '已更新 Pi 档位。' : 'Pi 未提供可选档位，使用服务默认。'
  })
}
function saveLevels(mode: 'auto' | 'manual' | 'disabled', levels: string[]) {
  const status = state.value
  const config = candidate.value
  if (!status || status.effortUnavailable || config?.source !== 'custom' || !validAddress.value || !validModel.value || busy.value) return
  void perform('write', () => saveEffortRule(status, config, mode, levels), result => {
    state.value = result
    testEffort.value = undefined
    checks.value = []
    notice.value = mode === 'auto' ? '已恢复自动识别档位。' : '已保存此模型的档位设置。'
  })
}
function select(id: AiSource | 'rules') {
  if (busy.value || id === source.value) return
  edit(null)
  if (id === 'pi') piProvider('')
  if (id === 'custom') {
    const status = state.value
    const last = [status?.connection, status?.current, status?.previous].find(c => c?.source === 'custom')
    edit(last ?? { source: id, provider: 'custom', baseUrl: 'https://api.openai.com/v1', model: '', api: 'chat', auth: 'bearer', proxyPort: defaultPort })
  }
}
function list() {
  if (candidate.value?.source !== 'custom' || !canRequest.value || busy.value) return
  const config = { ...candidate.value, model: '' }
  testEffort.value = undefined
  checks.value = []
  remote.value = undefined
  void perform('list', () => listModels(config, key.value), ids => {
    search.value = ''
    remote.value = ids
    if (key.value) notice.value = '已读取模型。使用新密钥时只列出型号，保存连接并重新拉取后才采用服务商提供的档位。'
  })
}
function test(all: boolean) {
  if (!candidate.value || !ready.value || busy.value) return
  const config = { ...candidate.value }
  const effort = testEffort.value
  checks.value = []
  void perform(all ? 'test' : 'connect', () => effort
    ? testModel(config, key.value, all, effort, state.value) : testModel(config, key.value, all), results => { checks.value = results })
}
function updateFavorite(remove?: AiConfig) {
  const status = state.value
  const config = remove ?? candidate.value
  if (!status || status.libraryUnavailable || !config || busy.value || (!remove && !canAddFavorite.value)) return
  // Only the library changes. Keep the draft, any unsaved key and its test results intact.
  void perform('write', () => saveFavorite(status, { ...config }, !!remove), result => {
    state.value = result
    notice.value = remove ? '已移出常用。当前模型和密钥未变。' : '已加入常用。当前模型未变。'
  })
}
function preview(action: Review) {
  if (busy.value) return
  error.value = notice.value = ''
  review.value = action
}
function commit() {
  const action = review.value
  const status = state.value
  if (!status || !action || busy.value) return
  const config = candidate.value && { ...candidate.value }
  const token = config?.auth === 'bearer' ? key.value : ''
  function write(revision: number, action: Review) {
    if (action.kind === 'forget') return forgetAi(revision, action.baseUrl)
    if (action.kind === 'rules') return saveAi(revision, null, '')
    if (action.kind === 'connection' && config && canSaveConnection.value) return saveAiConnection(revision, config, token)
    if (action.kind === 'apply' && config && ready.value) return saveAi(revision, config, token)
    throw 'invalid'
  }
  void perform('write', () => write(status.revision, action), result => {
    state.value = result
    if (action.kind === 'forget') missingBases.value.delete(action.baseUrl)
    else if (action.kind !== 'rules' && config && token) missingBases.value.delete(config.baseUrl)
    if (action.kind === 'connection') {
      edit(result.connection ?? config)
      notice.value = '连接已保存。当前模型和网络设置未变。要启用此连接，请点「保存并使用模型」。'
    } else {
      edit(result.current)
      notice.value = action.kind === 'forget' ? '已移除此地址的密钥关联。' : '已更新全局选择。'
    }
    if (result.cleanupFailed) {
      notice.value = ''
      error.value = (action.kind === 'forget' ? '已解除关联' : '已保存新密钥') + '，但 Windows 未能移除旧凭据。请先核对密钥是否仍在使用，必要时先轮换，再到服务端撤销不再使用的密钥。'
    }
  })
}
</script>

<template>
  <section v-if="visible" class="ai-settings" aria-label="AI 服务">
    <div class="current panel">
      <div class="row">
        <h2><SlidersHorizontal :size="16" aria-hidden="true" />AI 服务</h2>
        <p>监控分析和 Chrome 标签整理共用一个默认模型。可将其他模型加入常用，发送前临时切换。</p>
      </div>
      <template v-if="state">
        <div class="row" id="ai-current">
          <span>当前使用</span>
          <div class="detail">
            <template v-if="state.current">
              <strong><bdi>{{ label(state.current) }}</bdi></strong>
              <small><bdi>{{ state.current.baseUrl }}</bdi> · {{ protocols[state.current.api] }} · {{ authLabel(state.current) }} · {{ aiRoute(state.current) }}</small>
            </template>
            <strong v-else class="open">仅用规则 · AI 未启用</strong>
          </div>
          <button v-if="state.current && !review && !sameModel(state.current, candidate)"
            type="button" id="ai-load-current" :disabled="busy" @click="edit(state.current)">载入当前</button>
          <button v-if="state.current && !review" type="button" id="ai-disable" :disabled="busy"
            @click="preview({ kind: 'rules' })">切回仅用规则</button>
        </div>
        <div v-if="state.connection && !sameModel(state.connection, state.current)" class="row" id="ai-connection">
          <span>已保存连接</span>
          <div class="detail">
            <bdi>{{ state.connection.model || '未选模型' }}</bdi> · 未启用
            <small><bdi>{{ state.connection.baseUrl }}</bdi> · {{ protocols[state.connection.api] }} · {{ authLabel(state.connection) }} · {{ aiRoute(state.connection) }}</small>
          </div>
          <button v-if="!review && !sameModel(state.connection, candidate)" type="button" id="ai-load-connection"
            :disabled="busy" @click="edit(state.connection)">载入连接</button>
        </div>
        <div v-if="state.previous" class="row" id="ai-previous">
          <span>上一模型</span>
          <div class="detail">
            <bdi>{{ label(state.previous) }}</bdi>
            <small><bdi>{{ state.previous.baseUrl }}</bdi> · {{ protocols[state.previous.api] }} · {{ authLabel(state.previous) }} · {{ aiRoute(state.previous) }}</small>
          </div>
          <button v-if="!review" type="button" id="ai-restore" :disabled="busy" @click="edit(state.previous)">
            <Undo2 :size="14" aria-hidden="true" />选回上一个
          </button>
        </div>
        <p v-if="state.libraryUnavailable" class="error" role="alert">常用模型与连接暂不可用。仍可保存连接和切换全局模型。</p>
        <details v-else-if="favorites.length && !review" id="ai-favorites">
          <summary>常用模型与连接 · {{ favorites.length }} / {{ favoriteLimit }}</summary>
          <p v-if="key">有未保存的密钥。请先保存连接或清空密钥，再载入常用项。</p>
          <p v-else>载入后可编辑，确认使用后才会切换全局模型。移出常用会保留密钥。</p>
          <div class="favorite-list">
            <div v-for="(item, index) in favorites" :key="JSON.stringify(item)" class="row" role="group"
              :aria-labelledby="'ai-favorite-' + index">
              <div class="detail" :id="'ai-favorite-' + index">
                <strong><bdi>{{ label(item) }}</bdi>{{ item.model ? '' : ' · 未选模型' }}</strong>
                <small v-if="state.inactiveFavorites?.includes(index)" class="error">原 Pi 程序已变更或不可用。请重新读取 Pi 模型，核对后更新常用项。</small>
                <small><bdi>{{ item.baseUrl }}</bdi> · {{ protocols[item.api] }} · {{ authLabel(item) }} · {{ aiRoute(item) }}</small>
              </div>
              <button type="button" class="load-favorite" :disabled="busy || !!key" @click="edit(item)">载入编辑</button>
              <button type="button" class="remove-favorite" :disabled="busy" @click="updateFavorite(item)">移出常用</button>
            </div>
          </div>
        </details>
      </template>
      <p v-else-if="operation === 'read'" role="status">正在读取本机设置…</p>
      <p v-if="notice" role="status" class="open">{{ notice }}</p>
    </div>

    <div v-if="state && review" class="panel" id="ai-review">
      <template v-if="review.kind === 'forget'">
        <h2>移除这个地址的密钥关联？</h2>
        <code>{{ review.baseUrl }}</code>
        <p>将解除关联并尝试删除 Windows 凭据管理器中的对应密钥。使用此密钥的模型需要重新授权。此操作不会撤销服务端密钥。</p>
      </template>
      <template v-else-if="review.kind === 'rules'">
        <h2>切回仅用规则？</h2>
        <p>监控和标签整理将停止发起新的模型请求。已保存的密钥会保留，可另行移除。</p>
      </template>
      <template v-else-if="draft">
        <h2>{{ review.kind === 'connection' ? '确认保存连接' : '确认全局模型' }}</h2>
        <strong><bdi>{{ label(draft) }}</bdi>{{ draft.model ? '' : ' · 未选模型' }}</strong>
        <p><code>{{ draft.baseUrl }}</code> · {{ protocols[draft.api] }} · {{ route }}</p>
        <p v-if="key">将{{ canReuseKey ? '替换' : '保存' }}此地址在 Windows 凭据管理器中的密钥。共用此密钥的 OpenAI 兼容模型都会使用新密钥。</p>
        <p v-else>{{ authLabel(draft) }}</p>
        <p v-if="review.kind === 'connection'">仅保存连接和候选模型，不发起请求。当前模型和网络设置保持不变。要启用此连接，请点「保存并使用模型」。</p>
        <template v-else>
          <p :class="{ error: failed }">{{ testSummary }}{{ failed ? '。应用后，该模型可能无法完成任务。' : '' }}</p>
          <p v-if="testEffort && checks.length">本次测试的思考强度为「{{ effortLabel(testEffort) }}」，不会随模型保存。</p>
          <p>确认后，监控分析和标签整理都将使用这个模型和上方网络设置。{{ viaProxy ? '代理连接失败时不会回退到直连。' : '' }}应用设置不会发送监控数据或标签。</p>
        </template>
        <p v-if="review.kind === 'connection' && key && state.current?.auth === 'bearer' && state.current.baseUrl === draft.baseUrl">
          当前模型下次请求将通过原线路（{{ aiRoute(state.current) }}）使用新密钥。
        </p>
      </template>
      <div class="buttons">
        <button type="button" id="ai-back" :disabled="busy" @click="review = undefined; error = ''">取消</button>
        <button type="button" class="primary" id="ai-confirm" :disabled="busy" @click="commit">
          {{ review.kind === 'forget' ? '确认移除' : review.kind === 'rules' ? '确认仅用规则' : review.kind === 'connection' ? '确认保存' : '确认使用' }}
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
          <p v-if="!catalog.length && draft.model">加入常用、测试或应用前，请先读取 Pi 模型，核对保存的接收地址和接口是否仍然可用。</p>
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

        <template v-if="draft.provider || catalog.length">
          <div class="fields" v-if="draft.source === 'custom'">
            <label>认证方式
              <select id="ai-auth" v-model="draft.auth" :disabled="busy">
                <option value="bearer">API 密钥 · Bearer</option>
                <option value="none">无需认证</option>
              </select>
            </label>
            <label v-if="draft.auth === 'bearer'">API 密钥{{ canReuseKey ? ' · 已关联' : '' }}
              <input id="ai-key" type="password" v-model="key" :disabled="busy || !validAddress" aria-describedby="ai-key-hint"
                autocomplete="new-password" spellcheck="false" :placeholder="canReuseKey ? '留空时尝试读取关联密钥' : '确认保存后存入 Windows 凭据管理器'" />
            </label>
          </div>
          <p v-if="draft.auth === 'bearer'" id="ai-key-hint">
            请先核对接收地址。只填密钥本身，省略 Bearer 前缀。拉取列表和测试不会保存密钥。
          </p>
          <p v-if="key && !validKey" class="error" role="alert">密钥最多 2048 个字符，不能含空白或非 ASCII 字符。</p>
          <div v-if="draft.source === 'custom'" class="connection">
            <div class="row">
              <div class="row" role="group" aria-label="网络连接">
                <button type="button" id="ai-direct" :disabled="busy || loopback" :aria-pressed="!viaProxy" @click="proxy = false">直连</button>
                <button type="button" id="ai-proxy" :disabled="busy || loopback" :aria-pressed="viaProxy" @click="proxy = true">本机代理</button>
              </div>
              <label v-if="viaProxy" class="port">127.0.0.1
                <input id="ai-proxy-port" v-model="portText" inputmode="numeric" aria-label="本机代理端口"
                  spellcheck="false" autocomplete="off" :disabled="busy" :aria-invalid="!validProxy" />
              </label>
              <small v-if="loopback">本机回环地址始终直连</small>
              <small v-else-if="viaProxy">HTTP / mixed</small>
              <button type="button" id="ai-save-connection" class="primary" :disabled="busy || !canSaveConnection"
                @click="preview({ kind: 'connection' })"><Save :size="15" aria-hidden="true" />保存连接</button>
            </div>
            <p v-if="!validProxy" class="error" role="alert">请输入 1 至 65535 的代理端口号。</p>
            <p>未选模型也能保存连接。要更改当前模型或代理，请点「保存并使用模型」。</p>
          </div>
          <div v-if="draft.source === 'custom'" class="row">
            <label class="detail">完整模型 ID
              <input id="ai-model" v-model.trim="draft.model" :disabled="busy" autocomplete="off" spellcheck="false"
                placeholder="手动输入，或从下方列表选择" dir="ltr" :aria-invalid="!!draft.model && !validModel" />
            </label>
            <button type="button" id="ai-list" :disabled="busy || !canRequest" @click="list">
              <RefreshCw :size="14" aria-hidden="true" />拉取模型列表
            </button>
          </div>
          <p v-if="draft.model && !validModel" class="error" role="alert">请填写有效的模型 ID，最多 200 个字符，不含空格或网址。</p>
          <p v-if="draft.source === 'custom'">拉取列表 · {{ route }}{{ viaProxy ? '，失败不会回退到直连' : '' }}。仅请求 /models{{ draft.auth === 'bearer' ? ' 并携带密钥' : '' }}，列表不可用时可手填 ID。</p>
          <div v-if="remote || catalog.length" class="picker">
            <div class="row">
              <select v-if="catalog.length" id="ai-provider" :value="providerFilter" :disabled="busy" aria-label="筛选提供方"
                @change="piProvider(($event.target as HTMLSelectElement).value)">
                <option value="">全部提供方（{{ providers.size }}）</option>
                <option v-for="[name, count] in providers" :key="name" :value="name">{{ name }}（{{ count }}）</option>
              </select>
              <input type="search" id="ai-search" v-model="search" :disabled="busy"
                :placeholder="remote ? '搜索模型 ID' : '搜索提供方或模型 ID'" :aria-label="remote ? '搜索模型 ID' : '搜索提供方或模型 ID'" />
              <small role="status">{{ models.length }} / {{ remote?.length ?? catalog.length }} 个模型</small>
            </div>
            <div class="models" v-if="models.length">
              <button v-for="choice in models" :key="choice.provider + ' ' + choice.model" type="button" :disabled="busy"
                :aria-pressed="sameModel(choice, candidate)" @click="pick(choice)">
                <span><bdi>{{ choice.model }}</bdi><small v-if="choice.source === 'pi'"><bdi>{{ choice.provider }}</bdi>{{ choice.preferred ? ' · Pi 默认' : '' }}</small></span>
                <small v-if="sameModel(choice, state.current)">当前</small>
              </button>
            </div>
            <p v-else-if="!remote?.length && !catalog.length">服务未返回可识别的模型，可手动输入完整模型 ID。</p>
            <p v-else>没有匹配的模型。请调整搜索条件。</p>
            <small v-if="catalog.length">Pi 列出的模型可能没有调用权限。先选模型，再用「测试连接」核对授权。</small>
          </div>
          <div class="candidate row">
            <div class="detail">
              <small>{{ candidate && sameModel(candidate, state.current) && !key ? '当前模型' : '待应用模型' }}</small>
              <strong><bdi>{{ validModel ? label(draft) : draft.source === 'pi' ? '请从列表选择模型' : '请选择或输入模型 ID' }}</bdi></strong>
              <small v-if="validAddress"><bdi>{{ draft.baseUrl }}</bdi> · {{ protocols[draft.api] }} · {{ key ? '使用新密钥' : authLabel(draft) }} · {{ route }}</small>
              <small v-if="!state.libraryUnavailable && needsSavedKey">请先保存连接并关联密钥，再加入常用。</small>
              <small v-else-if="!isFavorite && !needsPiApproval && favorites.length >= favoriteLimit">常用项已满，请先移出一项。</small>
            </div>
            <small v-if="validModel && !sending" class="row" :class="{ error: failed, open: checks.length && !failed }">
              <CircleAlert v-if="failed" :size="15" aria-hidden="true" />
              <CircleCheck v-else-if="checks.length" :size="15" aria-hidden="true" />
              {{ testSummary }}
            </small>
            <button type="button" id="ai-add-favorite" :disabled="busy || !canAddFavorite" @click="updateFavorite()">
              <Star :size="15" aria-hidden="true" />
              {{ needsPiApproval ? '用当前 Pi 更新常用项' : isFavorite ? '已加入常用' : !draft.model && draft.source === 'custom' ? '加入常用连接' : '加入常用' }}
            </button>
          </div>
          <template v-if="candidate && validModel && validAddress">
            <AiEffortSettings v-if="candidate.source === 'custom'" :config="candidate" :status="state" :busy="busy" @save="saveLevels" />
            <div v-else class="row">
              <small class="detail">思考强度 · {{ effortSource(candidate, state) }}</small>
              <button type="button" id="ai-pi-efforts" :disabled="busy || !ready" @click="readPiEfforts">
                <RefreshCw :size="14" aria-hidden="true" />{{ efforts.length ? '刷新' : '读取' }} Pi 档位
              </button>
            </div>
          </template>
          <div class="row">
            <p class="detail">测试 · {{ route }}，可能计费。连接测试使用固定短句，能力测试还发送 3 个虚构页面和一组模拟指标。均不读取真实标签或监控数据。</p>
            <label v-if="efforts.length">思考强度 · 仅本次测试
              <select id="ai-test-effort" v-model="testEffort" :disabled="busy">
                <option :value="undefined">{{ effortLabel() }}</option>
                <option v-for="effort in efforts" :key="effort" :value="effort">{{ effortLabel(effort) }}</option>
              </select>
            </label>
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
              <small v-if="result && result.status !== 'skipped'">{{ aiDuration(result.ms) }}</small>
              <p v-if="result?.reason" class="error">{{ result.reason }}</p>
            </div>
          </div>
        </template>
        <div v-if="sending" class="row" role="status">
          <p class="detail">{{ activity }} · 已等待 {{ elapsed }}</p>
          <button type="button" id="ai-stop" @click="cancel">取消请求</button>
        </div>
        <div v-else class="buttons">
          <button type="button" id="ai-reset" :disabled="busy" @click="edit(state.current)">取消</button>
          <button type="button" class="primary" id="ai-apply" :disabled="busy || !ready" @click="preview({ kind: 'apply' })">
            {{ draft.source === 'custom' ? '保存并使用模型' : '使用此模型' }}
          </button>
        </div>
      </div>

      <AiUsage />
      <details id="ai-credentials" class="panel" v-if="state.savedBases.length" :open="missingBases.size > 0">
        <summary>Windows 凭据管理器 · 已关联 {{ state.savedBases.length }} 个地址</summary>
        <small>打开设置时仅读取地址关联，使用时才读取密钥。</small>
        <div v-for="baseUrl in state.savedBases" :key="baseUrl" class="row">
          <code class="detail">{{ baseUrl }}</code>
          <small v-if="missingBases.has(baseUrl)" class="error">未找到密钥</small>
          <button type="button" class="forget" :disabled="busy" @click="preview({ kind: 'forget', baseUrl })">
            {{ missingBases.has(baseUrl) ? '移除关联' : '移除密钥' }}
          </button>
        </div>
      </details>
    </template>
    <div v-if="error" role="alert" class="row">
      <p class="error detail">{{ error }}</p>
      <button type="button" id="ai-reload" :disabled="busy" @click="read">重新读取设置</button>
    </div>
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
#ai-favorites { font-size: 13px; }
#ai-favorites summary { font-weight: 600; }
#ai-favorites p { margin-top: 6px; }
.favorite-list { max-height: 15rem; overflow: auto; padding: 0 5px; }
.favorite-list .row { padding-bottom: 8px; }
.favorite-list .detail { padding: 0; }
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
.connection { display: grid; gap: 6px; padding: 10px 12px; border-radius: 8px; background: var(--wash); }
.port { display: flex; align-items: center; gap: 6px; font-variant-numeric: tabular-nums; }
#ai-proxy-port { width: 78px; }
#ai-save-connection { margin-left: auto; }
.pi-location {
  display: grid; gap: 7px; min-width: 0; font-size: 13px;
  background: var(--wash); padding: 12px; border-radius: 8px;
}
.pi-location > code { user-select: text; }
.pi-location .row > span { color: var(--muted); }
#ai-list { align-self: end; }
#ai-provider, #ai-search { min-width: 0; flex: 1 1 180px; font-size: 13px; }
#ai-search { flex-grow: 2; }
.candidate, .report { font-variant-numeric: tabular-nums; }
.models { display: flex; flex-wrap: wrap; gap: 5px; max-height: 126px; overflow: auto; padding: 5px; }
.models button { min-width: 0; max-width: 100%; overflow-wrap: anywhere; }
.models button span { min-width: 0; }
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
