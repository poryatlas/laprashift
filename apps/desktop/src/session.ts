import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'

export type Kind = 't3' | 'discord' | 'telegram' | 'codex' | 'skydive' | 'file' | 'demo'

export interface Target {
  id: number
  binding?: string | null
  name: string
  path: string
  running: boolean
  readOnly: boolean
  supportsProxy: boolean
  discordProxy: boolean
  t3Proxy: boolean
  codexProxy?: boolean
  skydive?: boolean
  telegram: boolean
}

export interface Plan {
  plan: number
  args: string[]
  allProxy: string | null
  t3Endpoint: string | null
  codexEndpoint?: string | null
}

export interface Report {
  at: number
  request: 'skipped' | 'submitted' | 'failed' | 'verified' | 'unknown'
  probe: 'skipped' | 'open' | 'closed' | 'unknown'
  error: string | null
  snapshot: {
    tcp: boolean
    processes: { pid: number, started: string, ports: number[] }[]
  } | null
}

export interface Route { port: number | null, endpoint: number | null }

export interface Attempt extends Omit<Plan, 'plan'>, Route {
  report: Report
  routeLabel: string
}

export function submitAttempt({ plan, ...preview }: Plan, route: Route, routeLabel: string): Promise<Attempt> {
  return invoke<Report>('submit_launch', { plan })
    .catch(error => failedReport(error, true))
    .then(report => ({ report, ...preview, ...route, routeLabel }))
}

export function launchResult(attempt: Attempt) {
  const { report, port } = attempt
  const snapshot = report.snapshot
  const messages: string[] = []
  if (report.request === 'submitted') {
    messages.push('请求已提交')
    if (snapshot?.processes.length && report.error !== 'codex_early_exit') {
      messages.push('已启动')
      if (port && snapshot.tcp) messages.push(snapshot.processes.some(p => p.ports.includes(port))
        ? '已观察到目标端口连接' : '未观察到目标端口连接')
    }
  }
  if (report.error) messages.push(explain(report.error))
  return messages.join(' · ') || '请重新检查应用状态。'
}

export const discordEdition = 'Windows 版 Discord Stable'
export const t3Edition = 'T3 Code (Beta)'
export const codexEdition = '商店版 OpenAI.Codex（x64 正式版）'
export const codexName = 'ChatGPT / Codex'
export const codexLaunch = '通过 chatgpt-desktop.exe 冷启动共享宿主，不会打开 Skydive。'
export const codexEvidence = '尚未验证模型请求是否经过代理。'

// Match old and new package paths for display only. Native selection determines launch capability.
const codexHost = /\\windowsapps\\openai\.codex_(?:\d{1,5}\.){3}\d{1,5}_x64__2p2nqsd0c76g0\\app\\chatgpt\.exe$/i
export function savedName(path: string, skydive?: boolean) {
  if (skydive) return 'Skydive'
  const normalized = path.replaceAll('/', '\\')
  if (codexHost.test(normalized)) return codexName
  return normalized.split('\\').at(-1)?.replace(/\.exe$/i, '')
}

export function savedPath(path: string) {
  return '保存时路径 · ' + path
}

export function exitHint(target: Target) {
  if (target.codexProxy) return '请在应用内退出共享宿主后重新选择。更改入口不影响当前实例。'
  if (target.t3Proxy || target.discordProxy) return '更改入口不影响当前实例。结束前请保存工作，退出后可手动启动。'
  return ''
}

const errors: Record<string, string> = {
  quality_busy: '已有检测正在运行或收尾，请先停止并等待完成。',
  quality_changed: '检测记录已变化，请核对当前结果后再操作。',
  quality_interval: '请选择支持的检测间隔。',
  quality_unavailable: '暂时无法启动检测。上一次的记录已保留。',
  quality_cancelled: '已取消远端检测，没有发送请求。',
  skydive_unavailable: '未能核实 Skydive 入口。请检查共享宿主版本与安装清单，不会切换到其他入口。',
  group_name: '组合名称限 1 至 32 个字，至少包含一个文字或数字。',
  group_duplicate: '组合名称已存在，请换一个名称。',
  group_full: '最多可保存 12 个组合。',
  group_changed: '组合或应用已变化，请重新选择。',
  transfer_rollback: '设置未写入。上一个撤销点仍保存在 preferences.undo.previous.json，请先检查目录权限。',
  transfer_cancelled: '已取消，未改变设置。',
  transfer_changed: '设置或待迁移内容已变化，请重新预览。如果本机设置已被其他程序修改，请重新打开启动台。',
  transfer_invalid: '备份内容或版本无效，当前设置未变。',
  transfer_missing: '未找到这份本机备份，或文件不可读。',
  transfer_kept: '保留已保存的应用和代理偏好。',
  endpoint_name: '名称限 1 至 32 个字，可用文字、数字、空格及 ._-·()（），至少包含一个文字或数字。',
  endpoint_duplicate: '入口名称已存在，请换一个名称。',
  endpoint_full: '最多可保存 32 个本机入口。',
  endpoint_changed: '入口或引用它的应用已变化，请重新核对。',
  endpoint_in_use: '请先为引用此入口的应用选择其他启动方式，或移除对应偏好。',
  stop_unsupported: '仅可结束已核实的 Discord Stable 和 T3 Code (Beta) 桌面实例。其他应用请自行退出。',
  stop_cancelled: '已取消结束，未向任何应用发送退出请求。',
  stop_unknown: '结束结果不明，请重新检查进程状态。',
  kill_failed: '未能强制结束已确认的实例。请重新检查进程状态。',
  exit_failed: '未能确认应用正常退出。请检查应用提示和托盘状态。',
  exit_timeout: '仍有进程未退出。请检查应用提示和托盘状态。',
  duplicate_image: '同一应用文件已包含在本批次中。',
  invalid_selection: '请勾选要操作的应用，每个应用只能选择一次。',
  tray_unavailable: '托盘暂不可用，窗口将保持打开。请重新打开启动台后重试。',
  saved_changed: '已保存的应用已移位或未通过身份核验。可在「应用与组合」点「重新关联」核对新版。其他应用请在「启动与检查」重新选择。',
  relink_unsupported: '此预设不支持重新关联。仅支持商店版 ChatGPT / Codex 与 Skydive、Discord Stable 和 T3 Code (Beta)。',
  relink_expired: '重新关联预览已过期，请重新检测或选择文件。',
  relink_incompatible: '当前安装与原预设不匹配或未通过身份核验。请核对来源和路径，再到「应用与组合」重新关联。手动选择也不能跳过核验。',
  upgrade_conflict: '同一应用有多条启动偏好。请在「启动与检查」的「已保存」中核对路径、端口和组合，移除重复预设后重试。',
  settings_damaged: '本地偏好损坏，已使用默认设置。下次保存时会先备份原文件。',
  settings_write: '无法写入本地偏好，已保留原设置。请检查目录权限和可用空间。',
  settings_version: '偏好文件版本不支持或过大。已保留原文件，本次无法保存。',
  settings_unavailable: '无法读取本地偏好。本次仍可单次启动和检查。',
  settings_full: '已达本地偏好容量上限，请先移除不用的应用。',
  hidden: '窗口已收起，实时监控已暂停。',
  invalid_target: '无法确认应用身份。请重新选择本机的 .exe 文件。',
  not_running: '未找到可识别的桌面实例。请确认应用正在运行，再重新选择。',
  ambiguous_target: '发现多个安装位置。请核对 .exe 路径，如有其他版本在运行，请先正常退出该版本后重试。',
  access_denied: '权限不足，无法核对应用或连接。请确认所选应用属于当前用户。',
  instance_unknown: '无法确认实例状态。请核对后台与托盘中的应用，再重试。',
  instance_changed: '实例已退出或发生变化。请重新选择正在运行的应用。',
  target_changed: '选择后应用路径或文件已变化。如应用正在更新，请等更新完成后重新选择并核对当前路径。',
  already_running: '已有实例在运行。可仅检查当前实例，或自行退出应用后重试。',
  read_only: '此入口仅支持检查当前实例。请重新选择正在运行的应用。',
  invalid_port: '请输入 1 到 65535 之间的整数端口。',
  unsupported_proxy: '此版本的兼容性未知。请沿用原设置。',
  proxy_conflict: '已有代理环境变量可能冲突。请检查 HTTP_PROXY、HTTPS_PROXY、ALL_PROXY、NO_PROXY 和 NODE_USE_ENV_PROXY，或选择「沿用原设置」。',
  discord_missing: `未找到受支持的 Discord 安装。请确认已安装 ${discordEdition}。`,
  discord_updated: '无法核实当前的 Discord Stable 安装。请等更新完成后重新选择 Discord。若仍失败，请核对安装位置和数字签名。',
  discord_environment: '当前环境设置了 ELECTRON_RUN_AS_NODE 或 NODE_OPTIONS，可能改变 Discord 的运行方式。请从正常桌面环境打开启动台后重试。',
  t3_missing: `未找到受支持的 T3 Code 安装。请核对 ${t3Edition} 的安装位置。`,
  t3_updated: '无法核实当前的 T3 Code (Beta) 安装。请等更新完成后重新选择 T3 Code (Beta)。若仍失败，请核对安装位置和数字签名。',
  t3_environment: '当前环境可能改变 T3 Code 的运行方式。请从正常桌面环境打开启动台后重试。',
  t3_conflict: '现有代理环境变量与本次设置冲突。为保留原有配置，请选择「沿用原设置」。',
  codex_missing: '未找到受支持的 ChatGPT / Codex。请确认已安装' + codexEdition + '。',
  codex_updated: '无法核实当前的 ChatGPT / Codex 安装。请等商店更新完成后重新选择原入口。若仍失败，请核对商店包和 chatgpt-desktop.exe 执行别名。',
  codex_alias: '无法核对 chatgpt-desktop.exe。请检查 Windows 设置中的应用执行别名，再重新选择应用。',
  codex_environment: '当前环境可能改变 ChatGPT / Codex 的运行方式。请从正常桌面环境打开启动台后重试。',
  codex_conflict: '现有代理环境变量与共享宿主的设置冲突。可选择「沿用原设置」。',
  codex_busy: '发现同组实例，可能来自其他版本。已跳过启动，不会唤起应用。请在正常退出后重新选择。',
  codex_pending: '刚提交的启动请求仍在等待转交。请稍后检查共享宿主，启动台在提交后 30 秒内不会重复启动。',
  codex_early_exit: 'Windows 别名转交后进程异常提前退出。请核对共享宿主，启动台不会改用其他入口或自动重试。',
  telegram_missing: '未找到标准安装的 Telegram Desktop。使用便携版时，请通过「选择 .exe」选中 Telegram.exe。',
  stale_plan: '启动计划已失效。请重新核对应用和启动参数。',
  busy: '上次操作尚未完成，请稍后重试。',
  launch_failed: '系统未接受启动请求。请核对路径与执行权限后重试。',
  port_closed: '无法连接本机端口，未启动应用。请检查代理服务或调整端口后重试。',
  check_failed: '检查未完成。请核对应用后重试。',
  verification_failed: '无法确认验证程序是否收到参数。请检查启动计划后重试。',
  unsupported_platform: '选择和检查应用需要 Windows 桌面版。',
  unknown_result: '启动结果不明。请先核对实例状态，避免重复启动。',
}

export function explain(error: unknown) {
  return typeof error === 'string' && Object.hasOwn(errors, error)
    ? errors[error] : '操作未完成，请稍后重试。'
}

// A new native selection is required even if a later snapshot finds no processes.
const selectionErrors = ['discord_updated', 't3_updated', 'codex_updated', 'target_changed', 'saved_changed', 'upgrade_conflict'] as const
export type SelectionError = typeof selectionErrors[number]
export function selectionExpired(error: unknown): error is SelectionError {
  return selectionErrors.some(code => code === error)
}

// A lost IPC response is not evidence that the system rejected the launch.
export function failedReport(error: unknown, launching: boolean): Report {
  const known = typeof error === 'string' && Object.hasOwn(errors, error)
  const unknown = launching && (!known || error === 'check_failed')
  return {
    at: Date.now(),
    request: unknown ? 'unknown' : error === 'launch_failed' ? 'failed' : 'skipped',
    probe: unknown ? 'unknown' : 'skipped',
    error: unknown ? 'unknown_result' : known ? error : 'check_failed',
    snapshot: null,
  }
}

export function time(at: number) {
  return new Date(at).toLocaleTimeString('zh-CN', { hour12: false })
}

export function usePortCheck() {
  const status = ref<'idle' | 'checking' | 'open' | 'closed' | 'error'>('idle')
  const at = ref(0)
  let revision = 0

  function reset() {
    revision++
    status.value = 'idle'
    at.value = 0
  }

  async function check(port: number) {
    if (status.value === 'checking') return
    const current = revision
    status.value = 'checking'
    at.value = 0
    try {
      const open = await invoke<boolean>('check_port', { port })
      if (current === revision) status.value = open ? 'open' : 'closed'
    } catch {
      if (current === revision) status.value = 'error'
    } finally {
      if (current === revision) at.value = Date.now()
    }
  }

  return { at, status, check, reset }
}
