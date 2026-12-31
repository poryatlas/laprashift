import { invoke } from '@tauri-apps/api/core'
import { ref, shallowRef, watch, type Ref } from 'vue'
import effortModels from './ai-effort.txt?raw'
import { recordAiUsage } from './aiUsage'

export type AiSource = 'pi' | 'custom'
export interface AiConfig {
  source: AiSource
  provider: string
  baseUrl: string
  api: 'chat' | 'responses'
  model: string
  auth: 'bearer' | 'none' | 'pi'
  proxyPort?: number | null
}
export interface AiChoice extends AiConfig { preferred?: boolean }
export type AiEffort = string
interface EffortRule { config: AiConfig; mode: 'manual' | 'disabled'; levels: string[] }
interface EffortHints { config: AiConfig; levels: string[] }
const effortCache = shallowRef<EffortHints[]>([])
const builtin = new Map(effortModels.trim().split(/\r?\n/).map(line => {
  const [name, ...values] = line.trim().split(/\s+/)
  return [name, values] as const
}))
export function validEffort(value: string) {
  return typeof value === 'string' && /^[a-z][a-z0-9_-]{0,31}$/.test(value)
}
export function effortRule(config: AiConfig, status?: Partial<AiStatus>) {
  return config.source === 'custom' ? status?.effortRules?.find(item => sameAiConfig(item.config, config)) : undefined
}
function resolvedEffort(config: AiConfig, status?: Partial<AiStatus>) {
  if (config.source === 'custom' && status?.effortUnavailable) return { source: '档位设置读取失败', levels: [] }
  const rule = effortRule(config, status)
  if (rule) return rule.mode === 'disabled'
    ? { source: '已禁用思考参数', levels: [] }
    : { source: '手动配置', levels: rule.levels }
  const known = effortCache.value.find(item => sameAiConfig(item.config, config))
  if (known) return { source: config.source === 'pi' ? 'Pi 自动识别' : '服务商模型列表', levels: known.levels }
  if (config.source === 'pi') return { source: 'Pi 尚未读取', levels: [] }
  if (/^https:\/\/api\.openai\.com(?::443)?\/v1$/.test(config.baseUrl)) {
    const levels = builtin.get(config.model + '/' + config.api) ?? builtin.get(config.model)
    if (levels && !config.model.includes('/')) return { source: '内置模型资料', levels }
  }
  return { source: '未提供档位', levels: [] }
}
export function effortOptions(config: AiConfig, status?: Partial<AiStatus>): AiEffort[] {
  return resolvedEffort(config, status).levels
}
export function effortSource(config: AiConfig, status?: Partial<AiStatus>): string {
  const { source, levels } = resolvedEffort(config, status)
  if (source === '手动配置') return '手动配置 · 未经验证'
  return levels.length ? source : source + ' · 服务默认'
}
const labels = new Map(Object.entries({
  off: '关闭（off）', none: '无（none）', minimal: '极低（minimal）', low: '低', medium: '中', high: '高',
  xhigh: '极高（xhigh）', max: '最高（max）',
}))
export function effortLabel(value?: AiEffort): string {
  return value ? labels.get(value) ?? value : '服务默认'
}
export function sameAiConfig(a: AiConfig, b: AiConfig) {
  return a.source === b.source && a.provider === b.provider && a.baseUrl === b.baseUrl &&
    a.api === b.api && a.model === b.model && a.auth === b.auth && (a.proxyPort ?? null) === (b.proxyPort ?? null)
}
export interface AiStatus {
  revision: number
  current: AiConfig | null
  previous: AiConfig | null
  connection?: AiConfig | null
  // Address associations only. Reading settings does not open the Windows vault.
  savedBases: string[]
  cleanupFailed?: boolean
  favorites?: AiConfig[]
  inactiveFavorites?: number[]
  libraryRevision?: number
  libraryUnavailable?: boolean
  effortRules?: EffortRule[]
  effortRevision?: number
  effortUnavailable?: boolean
  effort?: AiEffort
}
export interface PiInfo {
  source: 'saved' | 'env' | 'portable' | 'node' | 'path' | 'missing'
  path: string | null
  version: string | null
}
export interface AiCheck {
  kind: 'connection' | 'tabs' | 'monitor'
  status: 'passed' | 'failed' | 'skipped'
  ms: number
  reason?: string
}
export interface AiTab { id: number; host: string; title?: string }
export interface AiGroup { name: string; ids: number[] }
export interface AiMetrics {
  scope: 'chrome' | 'application'
  minutes: number | null
  startMiB: number | null
  endMiB: number | null
  peakMiB: number | null
  processes: number | null
  cpuPercent: number | null
  samples: number
  missing: number
}
export interface AiAnalysis { observations: string[]; uncertainties: string[]; suggestions: string[] }

export const piVersions = '0.78.1 起的 0.x 正式版和 1.12.0'
const errors: Record<string, string> = {
  library_full: '最多保存 20 个常用模型或连接。请先移除不再使用的常用项。',
  invalid: '请求配置或输入无效。请核对基础地址、接口类型、模型 ID 和输入范围。',
  auth: '授权失败（HTTP 401 或 403）。请核对此地址的认证方式、密钥和模型权限。',
  missing_key: 'Windows 凭据管理器中未找到此地址的密钥。请在「AI 服务设置」重新填写并保存密钥，或移除关联。',
  vault: '暂时无法使用 Windows 凭据管理器。请检查当前 Windows 账户的访问权限后重试。',
  rollback_failed: '设置保存失败，原选择未变。Windows 未能清理新凭据。请先核对密钥是否仍在使用，必要时先轮换，再到服务端撤销不再使用的密钥。',
  storage: '本机设置不可用，请检查配置和目录权限。',
  pi_missing: '未找到可用的 Pi CLI。请检查安装路径或选择本机的 pi.exe。',
  pi_auth: 'Pi 授权失败（如 HTTP 401、403）。请在 Pi 中检查该提供方的登录、密钥和模型权限。更新授权后重新读取模型，再测试连接。也可手动选择其他提供方。',
  pi_version: `Pi 版本不兼容。支持 ${piVersions}。`,
  effort_unavailable: '当前 Pi 版本无法安全读取或切换思考档位。请使用服务默认，或切换到 Pi 1.12.0。',
  effort_changed: '模型档位已经变化。请刷新档位并重新选择，本次未发送生成请求。',
  effort_full: '档位设置已达容量上限（64 项或 64 KiB）。请先将不用的型号恢复为自动识别。',
  pi_mismatch: 'Pi 返回的模型与选择不一致，已丢弃回复。请重新读取模型列表后再选择。',
  pi_start: 'Pi 未能启动。请检查程序路径、权限和临时目录。',
  provider_invalid: '模型服务拒绝了本次请求。请核对模型和接口支持的选项。',
  output_limit: '回复达到输出上限，未取得完整结果。可降低思考强度或减少输入，再手动重试。此次调用可能已计费。',
  pi_empty: 'Pi 没有可用的兼容模型。请检查提供方的授权、服务地址和接口类型。',
  pi: 'Pi CLI 运行异常。请检查 Pi 能否正常启动、配置是否有效。',
  rate: '服务限流或额度不足（如 HTTP 429）。请核对账号额度和频率限制，稍后手动重试。',
  timeout: '等待响应超时。请检查网络和服务状态。服务端可能已收到请求，重试可能重复计费。',
  network: '无法连接所选服务。请检查接收地址、网络、DNS 和证书。本机服务请确认端口已开启。',
  proxy: '无法通过本机代理连接。请检查代理服务是否已启动，端口是否支持 HTTP 或 mixed。不会回退到直连。',
  not_found: '找不到接口或模型（如 HTTP 404）。请核对 Base URL、接口类型和模型 ID，或刷新模型列表。',
  server: '模型服务暂不可用。请查看提供方的服务状态，稍后手动重试。',
  protocol: '返回内容不符合约定，无法核验。请核对接口类型和模型的输出格式。',
  stale: '全局模型或服务配置已变化，请重新核对。',
  hidden: '窗口已收起，请重新核对数据。',
  busy: '另一个 AI 请求尚未结束。',
  cancelled: '已取消，不再使用结果。已发送的请求可能仍会计费。',
}
export function aiError(error: unknown) {
  return typeof error === 'string' && Object.hasOwn(errors, error) ? errors[error] : 'AI 请求失败，请核对配置。'
}

export function aiRoute(config: AiConfig) {
  if (config.source === 'pi') return '由 Pi 管理网络'
  return config.proxyPort == null ? '直连' : `本机代理 127.0.0.1:${config.proxyPort}`
}

export function aiDuration(ms: number) {
  return ms < 1000 ? `${ms} 毫秒` : `${(ms / 1000).toFixed(2)} 秒`
}

// Time only explicit requests, including CLI startup. Dispose the interval on
// cancellation and unmount as well as normal completion.
export function useAiElapsed(running: Readonly<Ref<boolean>>) {
  const elapsed = ref('')
  watch(running, (active, _, cleanup) => {
    if (!active) return
    const start = performance.now()
    elapsed.value = '0 秒'
    const timer = window.setInterval(() => {
      elapsed.value = `${Math.floor((performance.now() - start) / 1000)} 秒`
    }, 1000)
    cleanup(() => {
      window.clearInterval(timer)
      elapsed.value = aiDuration(Math.round(performance.now() - start))
    })
  }, { flush: 'sync' })
  return elapsed
}

export const readAi = () => invoke<AiStatus>('ai_status')
export function saveFavorite(status: AiStatus, config: AiConfig, remove: boolean) {
  const { source, provider, baseUrl, api, model, auth, proxyPort } = config
  return invoke<AiStatus>('ai_favorite', {
    revision: status.revision, libraryRevision: status.libraryRevision, remove,
    config: { source, provider, baseUrl, api, model, auth, proxyPort },
  })
}
export const readPiInfo = (probe: boolean) => invoke<PiInfo>('ai_pi_info', { probe })
export async function pickPi(revision: number, reset: boolean) {
  const next = await invoke<AiStatus | null>('ai_pi_pick', { revision, reset })
  if (next) clearPiEfforts()
  return next
}
export const aiChoices = (source: 'pi') => run(job => {
  clearPiEfforts()
  return invoke<AiChoice[]>('ai_choices', { source, ticket: job.ticket })
})
export const saveAi = (revision: number, config: AiConfig | null, key: string) =>
  invoke<AiStatus>('ai_save', { revision, config, key })
export const saveAiConnection = (revision: number, config: AiConfig, key: string) =>
  invoke<AiStatus>('ai_save_connection', { revision, config, key })
export function forgetAi(revision: number, baseUrl: string) {
  clearDirectEfforts()
  return invoke<AiStatus>('ai_forget', { revision, baseUrl })
}

// One explicit foreground operation at a time. A cancelled operation cannot
// advance to the next synthetic sample or deliver a late response.
let active: { ticket: string; cancelled: boolean } | undefined
type Job = NonNullable<typeof active>
async function run<T>(work: (job: Job) => Promise<T>) {
  if (active) throw 'busy'
  const job = { ticket: crypto.randomUUID(), cancelled: false }
  active = job
  try {
    const result = await work(job)
    if (job.cancelled) throw 'cancelled'
    return result
  } finally {
    if (job === active) active = undefined
  }
}
export async function cancelAi() {
  const job = active
  if (job) {
    job.cancelled = true
    await invoke('ai_cancel', { ticket: job.ticket }).catch(() => undefined)
  }
}
function cleanConfig(config: AiConfig): AiConfig {
  const { source, provider, baseUrl, api, model, auth, proxyPort } = config
  return { source, provider, baseUrl, api, model, auth, proxyPort }
}
function checkLevels(levels: string[]) {
  if (!Array.isArray(levels) || levels.length > 16 || !levels.every(validEffort) ||
      new Set(levels).size !== levels.length) throw 'invalid'
}
export async function saveEffortRule(status: AiStatus, config: AiConfig, mode: 'auto' | 'manual' | 'disabled', levels: string[]) {
  if (config.source !== 'custom' || !config.model || status.effortUnavailable || !status.effortRevision ||
      (mode === 'manual') !== !!levels.length) throw 'invalid'
  checkLevels(levels)
  return invoke<AiStatus>('ai_effort_save', { revision: status.revision, effortRevision: status.effortRevision,
    config: cleanConfig(config), mode, levels: [...levels] })
}
function clearPiEfforts() {
  effortCache.value = effortCache.value.filter(item => item.config.source !== 'pi')
}
export function clearDirectEfforts() {
  effortCache.value = effortCache.value.filter(item => item.config.source !== 'custom')
}
export async function refreshPiEffort(status: AiStatus, config: AiConfig, candidate = false) {
  if (config.source !== 'pi' || !config.model) throw 'invalid'
  const target = cleanConfig(config)
  effortCache.value = effortCache.value.filter(item => !sameAiConfig(item.config, target))
  const levels = await run(job => invoke<string[]>('ai_pi_efforts', {
    revision: status.revision, libraryRevision: status.libraryRevision, candidate, config: target, ticket: job.ticket,
  }))
  checkLevels(levels)
  const old = effortCache.value
  effortCache.value = [{ config: target, levels }, ...old.filter(i => i.config.source === 'pi').slice(0, 31),
    ...old.filter(i => i.config.source !== 'pi')]
  return levels
}

interface ModelList { models: string[]; efforts: { model: string; levels: string[] }[] }
export async function listModels(config: AiConfig, key: string) {
  const target = cleanConfig(config)
  const result = await run(job => invoke<string[] | ModelList>('ai_exchange', {
    request: { ticket: job.ticket, config: target, key, task: 'models' },
  }))
  // Retain only this connection's latest discovery, never credentials or raw catalog records.
  const pi = effortCache.value.filter(item => item.config.source === 'pi')
  if (Array.isArray(result)) {
    effortCache.value = pi
    return result
  }
  if (key) { effortCache.value = pi; return result.models }
  const hints = result.efforts.map(({ model, levels }) => {
    checkLevels(levels)
    return { config: { ...target, model }, levels }
  })
  effortCache.value = [...pi, ...hints]
  return result.models
}
const examples: AiTab[] = [
  { id: 1, host: 'docs.example', title: 'API 使用手册' },
  { id: 2, host: 'docs.example', title: 'API 参考' },
  { id: 3, host: 'news.example', title: '天气' },
]
type Task = 'connection' | 'tabs' | 'monitor' | 'monitorCheck'
interface Completion { text: string | null; truncated?: boolean; inputTokens?: number; outputTokens?: number }
async function complete<T>(job: Job, config: AiConfig, key: string, task: Task, input: unknown,
  options: Partial<AiStatus>, parse: (answer: string) => T) {
  if (job.cancelled) throw 'cancelled'
  const { revision, libraryRevision, effort } = options
  if (effort && !effortOptions(config, options).includes(effort)) throw 'invalid'
  const request = { ticket: job.ticket, task, revision, input, config, key,
    ...(libraryRevision === undefined ? {} : { libraryRevision }), ...(effort ? { effort, effortRevision: options.effortRevision } : {}) }
  const start = performance.now()
  let response: Completion | undefined
  let ok = false
  let attempted = true
  try {
    const raw = await invoke<string | Completion>('ai_exchange', { request })
    response = typeof raw === 'string' ? { text: raw } : raw
    if (job.cancelled) throw 'cancelled'
    if (response?.truncated) throw 'output_limit'
    const answer = response?.text
    if (typeof answer !== 'string' || !answer.trim() || answer.length > 32768) throw 'protocol'
    const result = parse(answer.trim())
    ok = true
    return result
  } catch (reason) {
    // Failures before a provider can be contacted are not model attempts.
    if (!response && typeof reason === 'string' &&
      ['busy', 'stale', 'hidden', 'storage', 'invalid', 'missing_key', 'vault', 'pi_missing', 'pi_version', 'pi_start',
        'effort_unavailable', 'effort_changed'].includes(reason)) {
      attempted = false
    }
    throw reason
  } finally {
    if (attempted) recordAiUsage({ ok, ms: performance.now() - start, inputTokens: response?.inputTokens, outputTokens: response?.outputTokens })
  }
}
function json(answer: string): Record<string, unknown> {
  try {
    const parsed = JSON.parse(answer)
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return parsed
  } catch { /* Never display or log the raw response. */ }
  throw 'protocol'
}
function clean(value: unknown, max: number): value is string {
  return typeof value === 'string' && !!value.trim() && Array.from(value).length <= max &&
    !/[\p{Cc}\p{Cs}\p{Bidi_Control}]|:\/\/|www\./iu.test(value)
}
function groups(answer: string, count: number): AiGroup[] {
  const data = json(answer)
  if (Object.keys(data).length !== 1 || !Array.isArray(data.groups) || data.groups.length > count / 2) throw 'protocol'
  const seen = new Set<number>()
  return data.groups.map(g => {
    if (!g || Object.keys(g).length !== 2 || !clean(g.name, 24) || !Array.isArray(g.ids) || g.ids.length < 2) throw 'protocol'
    for (const id of g.ids) {
      if (!Number.isInteger(id) || id < 1 || id > count || seen.has(id)) throw 'protocol'
      seen.add(id)
    }
    return { name: g.name.trim(), ids: [...g.ids] }
  })
}
function analysis(answer: string): AiAnalysis {
  const data = json(answer)
  if (Object.keys(data).length !== 3) throw 'protocol'
  function lines(key: string) {
    const list = data[key]
    if (!Array.isArray(list) || !list.length || list.length > 4 || !list.every(s => clean(s, 300))) throw 'protocol'
    return list as string[]
  }
  return { observations: lines('observations'), uncertainties: lines('uncertainties'), suggestions: lines('suggestions') }
}

export function testModel(config: AiConfig, key: string, all: boolean, effort?: AiEffort, status?: AiStatus) {
  const candidate = { ...config }
  return run(async job => {
    const results: AiCheck[] = []
    let stop = false
    for (const kind of ['connection', 'tabs', 'monitor'] as const) {
      if (!all && kind !== 'connection') break
      if (stop) {
        results.push({ kind, status: 'skipped', ms: 0 })
        continue
      }
      const start = performance.now()
      const elapsed = () => Math.round(performance.now() - start)
      let received = false
      try {
        await complete(job, candidate, key, kind === 'monitor' ? 'monitorCheck' : kind,
          kind === 'connection' ? 'ping' : kind === 'tabs' ? examples : { startGB: 3.2, endGB: 4.6, cpuPercent: null },
          { effort, effortRules: status?.effortRules, effortRevision: status?.effortRevision, effortUnavailable: status?.effortUnavailable }, answer => {
            received = true
            if (kind === 'connection' && answer !== 'OK') throw 'protocol'
            if (kind === 'tabs') {
              const result = groups(answer, examples.length)
              const ids = result[0]?.ids
              if (result.length !== 1 || ids?.length !== 2 || !ids.includes(1) || !ids.includes(2)) throw 'protocol'
            }
            if (kind === 'monitor') {
              const sample = json(answer)
              if (Object.keys(sample).length !== 3 || typeof sample.deltaGB !== 'number' ||
                Math.abs(sample.deltaGB - 1.4) > 4 * Number.EPSILON || sample.cpuPercent !== null || sample.cause !== null) throw 'protocol'
            }
          })
        results.push({ kind, status: 'passed', ms: elapsed() })
      } catch (reason) {
        if (job.cancelled || reason === 'cancelled') throw 'cancelled'
        // Local configuration and credential failures require action in settings.
        if (reason === 'stale' || reason === 'missing_key' || reason === 'vault') throw reason
        results.push({ kind, status: 'failed', ms: elapsed(), reason: aiError(reason) })
        stop = !received || kind === 'connection'
      }
    }
    return results
  })
}

export async function classifyAi(status: AiStatus, tabs: AiTab[]) {
  const { current } = status
  if (!current) throw 'stale'
  if (tabs.length < 2 || tabs.length > 30) throw 'invalid'
  const input = tabs.map(({ id, host, title }, i) => {
    if (id !== i + 1 || !/^[a-z0-9.:\[\]_-]{1,253}$/i.test(host) ||
      (title !== undefined && !clean(title, 120))) throw 'invalid'
    return { id, host, ...(title === undefined ? {} : { title }) }
  })
  return run(job => complete(job, { ...current }, '', 'tabs', input, status, answer => groups(answer, input.length)))
}

export async function analyzeAi(status: AiStatus, metrics: AiMetrics) {
  const { current } = status
  if (!current) throw 'stale'
  const { scope, minutes, startMiB, endMiB, peakMiB, processes, cpuPercent, samples, missing } = metrics
  if (!['chrome', 'application'].includes(scope) || !Number.isInteger(samples) || samples < 1 ||
    !Number.isInteger(missing) || missing < 0 || [minutes, startMiB, endMiB, peakMiB, processes, cpuPercent]
      .some(n => n !== null && (!Number.isFinite(n) || n < 0))) throw 'invalid'
  const input = { scope, minutes, startMiB, endMiB, peakMiB, processes, cpuPercent, samples, missing }
  return run(job => complete(job, { ...current }, '', 'monitor', input, status, analysis))
}
