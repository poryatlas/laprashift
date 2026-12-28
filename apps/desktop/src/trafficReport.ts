export interface TrafficQuery {
  hours: number
  port: number | null
  app: string | null
  node: string | null
}

export interface Bytes {
  up: number
  down: number
}

export interface TrafficPoint {
  at: number
  // The two traffic series are bucket rates (B/s), unlike report totals.
  core: Bytes | null
  selected: Bytes | null
  cpu: number | null
  memory: number | null
  gap: boolean
}

export interface TrafficEvent {
  at: number
  kind: string
  app: string | null
  node: string | null
  port: number
  value: number | null
}

interface TrafficNode extends Bytes {
  node: string
  last: number
  latency?: { at: number, ms: number } | null
  oldestMs?: number | null
  replacements?: number
}

export interface TrafficReportData {
  at: number
  first: number | null
  last: number | null
  count: number
  valid: number
  matched: number
  resources: number
  core: Bytes | null
  selected: Bytes | null
  attributed: Bytes | null
  direct: Bytes | null
  unassigned: Bytes | null
  elapsed: number
  selectedMs: number
  points: TrafficPoint[]
  nodes: TrafficNode[]
  apps: (Bytes & { key: string, last: number })[]
  options: { apps: string[], ports: number[], nodes: string[] }
  truncated: boolean
  events?: TrafficEvent[]
  eventOverflow?: boolean
}

export const historyDate = new Intl.DateTimeFormat('zh-CN', {
  month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false,
})

export function nodeName(name: string) {
  return name === 'DIRECT' ? 'DIRECT（直连）' : name || '未知节点'
}

export function total(bytes: Bytes | null) {
  return bytes === null ? null : bytes.down + bytes.up
}

const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB', 'EiB']

export function size(bytes: number | null | undefined) {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return '—'
  if (bytes > 0 && bytes < .1) return '<0.1 B'
  let index = 0
  while (bytes >= 1024 && index < units.length - 1) {
    bytes /= 1024
    index++
  }
  return Number(bytes.toFixed(1)) + ' ' + units[index]
}

export function rate(bytes: number | null | undefined, ms = 1000) {
  if (bytes == null || !Number.isFinite(ms) || ms <= 0) return '—'
  const value = size(bytes * 1000 / ms)
  return value === '—' ? value : value + '/s'
}

export function duration(ms: number) {
  if (ms > 0 && ms < 1000) return ms + ' 毫秒'
  const seconds = Math.floor(ms / 1000)
  if (seconds < 60) return seconds + ' 秒'
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return minutes + ' 分 ' + seconds % 60 + ' 秒'
  return Math.floor(minutes / 60) + ' 小时 ' + minutes % 60 + ' 分'
}

export type Metric = 'selected' | 'core' | 'cpu' | 'memory'

function label(metric: Metric, value: number) {
  if (metric === 'cpu') return value > 0 && value < .1 ? '<0.1%' : value.toFixed(1) + '%'
  return metric === 'memory' ? size(value) : rate(value)
}

export function trend(points: TrafficPoint[], metric: Metric) {
  let peak: number | null = null
  const bars = points.map(point => {
    const sample = point[metric]
    const value = typeof sample === 'number' ? sample : total(sample)
    if (value !== null) peak = Math.max(peak ?? 0, value)
    const text = sample === null ? '无数据' : typeof sample === 'number'
      ? label(metric, sample) : '↓ ' + rate(sample.down) + '　↑ ' + rate(sample.up)
    const upload = typeof sample === 'object' && sample && value ? sample.up * 100 / value : 0
    return { at: point.at, gap: point.gap || value === null, value, text, upload }
  })
  return { bars, peak: peak === null ? null : label(metric, peak), scale: peak || 1 }
}
