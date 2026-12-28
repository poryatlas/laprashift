import type { Saved } from './preferences'
import type { QualityConfig } from './quality'
import { formatMs } from './qualityReport'
import { savedName } from './session'
import { historyDate, nodeName } from './trafficReport'

export const sources = { launch: '启动', quality: '质量', traffic: '流量', resource: '资源' }
export const levels = { info: '信息', warning: '异常', recovery: '恢复' }

export interface Entry {
  at: number
  source: keyof typeof sources
  label: string
  skydive?: boolean
  app: string | null
  node: string | null
  port: number | null
  detail: string
  level: keyof typeof levels
}

interface Samples {
  count: number
  success: number
  missing: number
  p50: number | null
  p95: number | null
}

export interface Stats extends Samples {
  port: number
  target: QualityConfig['target']
  alerts: number
  recoveries: number
  last: number
  trend?: (Samples & { at: number })[]
}

export interface JournalHistory {
  coverage?: string
  at: number
  revision: number
  token: number
  events: Entry[]
  quality: Stats[]
  issues: string[]
  advice: string[]
  truncated: boolean
  report: string
}

export function successRate(row: Samples) {
  const measured = row.count - row.missing
  return measured > 0 ? (100 * row.success / measured).toFixed(1) + '%' : '—'
}

// Align to the end of the current minute, including empty leading and trailing buckets.
export function qualityTrend(points: Stats['trend'], at: number, hours: number) {
  const length = hours === 1 ? 60 : 72
  const minutes = hours * 60 / length
  const step = minutes * 60_000
  const start = (Math.floor(at / 60_000) + 1 - hours * 60) * 60_000
  const buckets = new Map(points?.map(point => [point.at, point]))
  let latest = 0
  let peak = 0
  const bars = Array.from({ length }, (_, i) => {
    const from = start + i * step
    const range = historyDate.format(from) + ' – ' + historyDate.format(Math.min(at, from + step - 1))
    const point = buckets.get(from)
    if (!point?.count) return { empty: true, detail: range + ' · 无记录' }
    latest = i
    peak = Math.max(peak, point.p95 ?? 0)
    const { count, success, missing, p50, p95 } = point
    const failed = count - success - missing
    const detail = range + ' · 成功 ' + success + '（' + successRate(point) + '） · 失败 ' + failed +
      ' · 缺测 ' + missing + ' · P50 ' + formatMs(p50) + ' · P95 ' + formatMs(p95)
    return { empty: false, detail, failed, missing, p50, p95 }
  })
  return { bars, latest, peak, minutes, start }
}

// Only index the labels shown in the timeline. Never include paths or raw application keys.
export function timeline(events: Entry[], entries: Saved[]) {
  const names = new Map(entries.map(entry => [entry.key, savedName(entry.path.replaceAll('/', '\\'))]))
  return events.map(({ at, source, level, label, app, skydive, port, node, detail }) => {
    const time = historyDate.format(at)
    const application = skydive ? 'Skydive' : app === null ? '' : app === '~' ? '未匹配应用' : names.get(app) || '未保存应用'
    const endpoint = port === null ? '' : '入口 ' + port
    const route = node === null ? '' : nodeName(node)
    const search = [time, sources[source], levels[level], label, application, endpoint, route, detail]
      .join(' ').normalize('NFKC').toLowerCase()
    return { time, source, level, label, port, application, endpoint, route, detail, search }
  })
}

export function journalMessage(reason: unknown) {
  switch (reason) {
    case 'journal_cancelled': return '已取消操作。'
    case 'journal_busy': return '正在保存质量历史或处理其他操作。请先停止保存中的检测，稍后重试。'
    case 'journal_changed': return '记录或预览已变化，请刷新后重新核对。'
    case 'journal_storage': return '无法读写本机记录，请检查用户目录权限和可用空间。'
    case 'journal_export': return '无法导出报告，请检查保存位置和可用空间。'
    case 'hidden': return '窗口已收起，请返回事件中心重试。'
    default: return '操作未完成，请稍后重试。'
  }
}
