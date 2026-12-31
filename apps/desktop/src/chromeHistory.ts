import { invoke } from '@tauri-apps/api/core'
import { ref, shallowRef, watch } from 'vue'

const minute = 60_000
const hour = 60 * minute
export const ranges = [1, 6, 24, 168] as const
type Hours = typeof ranges[number]
type Operation = 'start' | 'stop' | 'clear'
export interface HistoryPoint {
  at: number
  bytes: number | null
  processes: number
  gap: boolean
}
export interface ChromeHistoryData {
  running: boolean
  failed: boolean
  points: HistoryPoint[]
}
type Reading = HistoryPoint & { bytes: number, segment: number }

function median(values: number[]) {
  values.sort((a, b) => a - b)
  const mid = Math.floor(values.length / 2)
  return values.length % 2 ? values[mid] : (values[mid - 1] + values[mid]) / 2
}

// Use all raw readings from the last uninterrupted segment. Six time windows
// bound the cost of the pairwise slopes, even for a week of minute samples.
function estimate(points: Reading[], elapsed: number) {
  if (elapsed < 30 * minute) return
  const groups = Array.from({ length: 6 }, () => [] as Reading[])
  for (const point of points) {
    const i = Math.floor((point.at - points[0].at) * groups.length / elapsed)
    groups[Math.min(i, groups.length - 1)].push(point)
  }
  if (groups.some(group => group.length < 3)) return
  const levels = groups.map(group => ({
    at: median(group.map(p => p.at)),
    bytes: median(group.map(p => p.bytes)),
  }))
  const slopes = []
  let rises = 0
  for (let i = 1; i < levels.length; ++i) {
    if (levels[i].bytes > levels[i - 1].bytes) ++rises
    for (let j = 0; j < i; ++j) {
      slopes.push((levels[i].bytes - levels[j].bytes) * hour / (levels[i].at - levels[j].at))
    }
  }
  const first = levels[0].bytes
  const last = levels.at(-1)!.bytes
  const hourly = median(slopes)
  const sustained = rises >= 4 && last - first >= 64 * 1048576 && hourly > 0
  return { first, last, rises, hourly, sustained }
}

// Retain each time bucket's endpoints and extrema in time order. A segment
// number survives reduction so even a gap inside a bucket breaks the path.
function plot(points: Reading[], peak: Reading, start: number, hours: Hours) {
  const minutes = { 1: 1, 6: 2, 24: 5, 168: 30 }[hours]
  const buckets = new Map<string, { first: Reading, low: Reading, high: Reading, last: Reading }>()
  for (const p of points) {
    const index = p.segment + '/' + Math.floor((p.at - start) / (minutes * minute))
    const bucket = buckets.get(index)
    if (!bucket) buckets.set(index, { first: p, low: p, high: p, last: p })
    else {
      if (p.bytes < bucket.low.bytes) bucket.low = p
      if (p.bytes > bucket.high.bytes) bucket.high = p
      bucket.last = p
    }
  }
  const x = (p: Reading) => (600 * (p.at - start) / (hours * hour)).toFixed(2)
  const y = (p: Reading) => (94 - 90 * p.bytes / Math.max(1, peak.bytes)).toFixed(2)
  let line = ''
  let breaks = ''
  let previous: Reading | undefined
  for (const { first, low, high, last } of buckets.values()) {
    const ordered = [...new Set([first, low, high, last])].sort((a, b) => a.at - b.at)
    for (const p of ordered) {
      const move = previous?.segment !== p.segment
      if (previous && move) breaks += `M${x(points[p.segment])} 0V96`
      line += (move ? 'M' : 'L') + x(p) + ' ' + y(p) + (move ? 'l0 0' : '')
      previous = p
    }
  }
  return { minutes, line, breaks, peakX: x(peak), peakY: y(peak) }
}

export function analyzeHistory(points: HistoryPoint[], hours: Hours, end: number) {
  const start = end - hours * hour
  const valid: Reading[] = []
  let previous: Reading | undefined
  let peak: Reading | undefined
  let covered = 0
  let segments = 0
  let missing = 0
  let segmentStart = 0
  for (const point of points) {
    if (point.at < start || point.at > end) continue
    if (point.bytes === null) {
      ++missing
      previous = undefined
      continue
    }
    if (!previous || point.gap || point.at <= previous.at || point.at - previous.at > 90_000) {
      segmentStart = valid.length
      ++segments
    } else covered += point.at - previous.at
    previous = { ...point, bytes: point.bytes, segment: segmentStart }
    valid.push(previous)
    if (!peak || previous.bytes > peak.bytes) peak = previous
  }
  const chart = peak && plot(valid, peak, start, hours)
  const summary = { start, end, covered, segments, missing, count: valid.length, peak, chart }
  // A trailing missing sample must not present a prior trend as current.
  if (!previous) return { ...summary, latest: undefined }
  const recent = valid.slice(segmentStart)
  const first = recent[0]
  const elapsed = previous.at - first.at
  const processes = recent.map(p => p.processes)
  const latest = {
    first, last: previous, elapsed, change: previous.bytes - first.bytes,
    minProcesses: Math.min(...processes), maxProcesses: Math.max(...processes),
    trend: estimate(recent, elapsed),
  }
  return { ...summary, latest }
}

function message(reason: unknown) {
  switch (reason) {
    case 'busy': return '正在处理其他操作，请稍后刷新。'
    case 'storage': return '无法读写本机记录，请检查用户目录权限和可用空间。'
    case 'invalid': return '所选时段或操作无效，请刷新后重试。'
    case 'hidden': return '窗口已收起，返回后请刷新。'
    default: return '无法完成操作，请刷新后核对记录状态。'
  }
}

// The resource tab can remount while native confirmation or a large read is
// still pending. Serialize requests across mounts and expire hidden visits.
let pending = Promise.resolve()
export function useChromeHistory(props: { visible: boolean }) {
  const hours = ref<Hours>(6)
  const data = shallowRef<ChromeHistoryData & { at: number }>()
  const busy = ref(false)
  const error = ref('')
  const notice = ref('')
  let request: ((operation?: Operation) => void) | undefined

  watch([() => props.visible, hours], ([visible, range], _, cleanup) => {
    data.value = undefined
    error.value = notice.value = ''
    busy.value = false
    if (!visible) return
    let stale = false
    let timer: number | undefined
    cleanup(() => {
      stale = true
      request = undefined
      window.clearTimeout(timer)
    })

    function refresh(operation?: Operation) {
      if (stale || busy.value) return
      if (operation === 'clear' && data.value?.running !== false) return
      busy.value = true
      error.value = notice.value = ''
      window.clearTimeout(timer)
      pending = pending.then(async () => {
        if (stale) return
        let retry = false
        try {
          if (operation) {
            try {
              await invoke('chrome_history_control', { operation })
              if (stale) return
              if (operation === 'clear') notice.value = '已清空全部长期记录。'
            } catch (reason) {
              if (stale) return
              if (reason === 'hidden') throw reason
              if (reason === 'cancelled') notice.value = '已取消操作。'
              else error.value = message(reason)
            }
          }
          const result = await invoke<ChromeHistoryData>('chrome_history', { hours: range })
          if (stale) return
          data.value = { ...result, at: Date.now() }
          retry = result.running
        } catch (reason) {
          if (stale) return
          data.value = undefined
          error.value = message(reason)
          retry = reason !== 'hidden'
        } finally {
          if (!stale) {
            busy.value = false
            if (retry) timer = window.setTimeout(refresh, 15_000)
          }
        }
      })
    }
    request = refresh
    refresh()
  }, { immediate: true, flush: 'sync' })

  return { hours, data, busy, error, notice, refresh: (operation?: Operation) => request?.(operation) }
}
