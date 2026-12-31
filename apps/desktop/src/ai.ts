import { invoke } from '@tauri-apps/api/core'

export type AiSource = 'pi' | 'custom'
export interface AiConfig {
  source: AiSource
  provider: string
  baseUrl: string
  api: 'chat' | 'responses'
  model: string
  auth: 'bearer' | 'none' | 'pi'
}
export interface AiChoice extends AiConfig { preferred?: boolean }
export interface AiStatus { revision: number; current: AiConfig | null; previous: AiConfig | null; savedBases: string[]; cleanupFailed?: boolean }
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
  invalid: '请核对服务地址、接口、模型和输入范围。',
  auth: '授权失败。请核对本服务的密钥及模型权限。',
  missing_key: '此地址没有已保存的密钥，请填写密钥或选择无需认证。',
  vault: '无法使用 Windows 凭据管理器。请检查授权后重试。',
  storage: '本机设置不可用，请检查配置和目录权限。',
  pi_missing: '未找到可用的 Pi CLI。请检查安装路径或选择本机的 pi.exe。',
  pi_auth: 'Pi 未获得模型服务授权。请在 Pi 中检查此提供方的登录状态、密钥和模型权限，再重新测试。',
  pi_version: `Pi 版本不兼容。支持 ${piVersions}。`,
  pi_empty: 'Pi 没有可用的兼容模型。请检查提供方的授权、服务地址和接口类型。',
  pi: 'Pi CLI 运行异常。请检查 Pi 能否正常启动、配置是否有效。',
  rate: '服务限流或额度不足，请稍后手动重试。',
  timeout: '等待响应超时，已停止等待。服务端可能已收到请求。',
  network: '无法连接所选服务，请检查网络和证书。',
  not_found: '找不到接口或模型。请核对 Base URL、接口类型和模型 ID。',
  server: '模型服务暂不可用。',
  protocol: '服务返回的内容不符合约定，无法核验。',
  stale: '全局模型或服务配置已变化，请重新核对。',
  hidden: '窗口已收起，请重新核对数据。',
  busy: '另一个 AI 请求尚未结束。',
  cancelled: '已取消，不再使用结果。已发送的请求可能仍会计费。',
}
export function aiError(error: unknown) {
  return typeof error === 'string' && Object.hasOwn(errors, error) ? errors[error] : 'AI 请求失败，请核对配置。'
}
export const readAi = () => invoke<AiStatus>('ai_status')
export const readPiInfo = (probe: boolean) => invoke<PiInfo>('ai_pi_info', { probe })
export const pickPi = (revision: number, reset: boolean) =>
  invoke<AiStatus | null>('ai_pi_pick', { revision, reset })
export const aiChoices = (source: 'pi') => run(job =>
  invoke<AiChoice[]>('ai_choices', { source, ticket: job.ticket }))
export const saveAi = (revision: number, config: AiConfig | null, key: string) =>
  invoke<AiStatus>('ai_save', { revision, config, key })
export const forgetAi = (revision: number, baseUrl: string) =>
  invoke<AiStatus>('ai_forget', { revision, baseUrl })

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
export function listModels(config: AiConfig, key: string) {
  return run(job => invoke<string[]>('ai_exchange', { request: { ticket: job.ticket, config, key, task: 'models' } }))
}
const examples: AiTab[] = [
  { id: 1, host: 'docs.example', title: 'API 使用手册' },
  { id: 2, host: 'docs.example', title: 'API 参考' },
  { id: 3, host: 'news.example', title: '天气' },
]
type Task = 'connection' | 'tabs' | 'monitor' | 'monitorCheck'
async function complete(job: Job, config: AiConfig, key: string, task: Task, input: unknown, revision?: number) {
  if (job.cancelled) throw 'cancelled'
  const request = { ticket: job.ticket, task, revision, input, config, key }
  const answer = await invoke<string>('ai_exchange', { request })
  if (job.cancelled) throw 'cancelled'
  if (typeof answer !== 'string' || !answer.trim() || answer.length > 32768) throw 'protocol'
  return answer.trim()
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

export function testModel(config: AiConfig, key: string, all: boolean) {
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
        const answer = await complete(job, candidate, key, kind === 'monitor' ? 'monitorCheck' : kind,
          kind === 'connection' ? 'ping' : kind === 'tabs' ? examples : { startGB: 3.2, endGB: 4.6, cpuPercent: null })
        received = true
        if (kind === 'connection' && answer !== 'OK') throw 'protocol'
        if (kind === 'tabs' && !groups(answer, 3).length) throw 'protocol'
        if (kind === 'monitor') {
          const sample = json(answer)
          if (Object.keys(sample).length !== 3 || typeof sample.deltaGB !== 'number' ||
            Math.abs(sample.deltaGB - 1.4) > 0.00001 || sample.cpuPercent !== null || sample.cause !== null) throw 'protocol'
        }
        results.push({ kind, status: 'passed', ms: elapsed() })
      } catch (reason) {
        if (job.cancelled || reason === 'cancelled') throw 'cancelled'
        if (reason === 'stale') throw reason
        results.push({ kind, status: 'failed', ms: elapsed(), reason: aiError(reason) })
        stop = !received || kind === 'connection'
      }
    }
    return results
  })
}

export async function classifyAi(status: AiStatus, tabs: AiTab[]) {
  const { current, revision } = status
  if (!current) throw 'stale'
  if (tabs.length < 2 || tabs.length > 30) throw 'invalid'
  const input = tabs.map(({ id, host, title }, i) => {
    if (id !== i + 1 || !/^[a-z0-9.:\[\]_-]{1,253}$/i.test(host) ||
      (title !== undefined && !clean(title, 120))) throw 'invalid'
    return { id, host, ...(title === undefined ? {} : { title }) }
  })
  return run(async job => groups(await complete(job, { ...current }, '', 'tabs', input, revision), input.length))
}

export async function analyzeAi(status: AiStatus, metrics: AiMetrics) {
  const { current, revision } = status
  if (!current) throw 'stale'
  const { scope, minutes, startMiB, endMiB, peakMiB, processes, cpuPercent, samples, missing } = metrics
  if (!['chrome', 'application'].includes(scope) || !Number.isInteger(samples) || samples < 1 ||
    !Number.isInteger(missing) || missing < 0 || [minutes, startMiB, endMiB, peakMiB, processes, cpuPercent]
      .some(n => n !== null && (!Number.isFinite(n) || n < 0))) throw 'invalid'
  const input = { scope, minutes, startMiB, endMiB, peakMiB, processes, cpuPercent, samples, missing }
  return run(async job => analysis(await complete(job, { ...current }, '', 'monitor', input, revision)))
}
