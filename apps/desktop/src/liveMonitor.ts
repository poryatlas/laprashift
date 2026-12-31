import { invoke } from '@tauri-apps/api/core'
import { ref, shallowRef, watch } from 'vue'
import { explain, type Target } from './session'

export interface Sample {
  at: number
  processes: number
  workingSet: number | null
  cpuTicks: string | null
  logicalCpus: number
  identity: string
  tcpConnections: number | null
  ports: number[]
  portCounts: [number, number][]
}

export type Metric = 'cpu' | 'workingSet' | 'tcpConnections' | 'processes'
type Point = Pick<Sample, 'at' | 'workingSet' | 'processes' | 'tcpConnections'> & {
  cpu: number | null
  gap: boolean
}

// A visible document may sleep without a visibility event. A delayed native
// reply can carry a fresh completion timestamp but pre-sleep counters.
export function sampleDeadline(limitMs: number) {
  const started = Date.now()
  const monotonic = performance.now()
  return () => {
    const elapsed = Date.now() - started
    return elapsed < 0 || elapsed >= limitMs || performance.now() - monotonic >= limitMs
  }
}

export interface Reading { key: string, sample: Sample | null, error: string | null }

export async function sampleSaved(options: { key?: string, limitMs?: number } = {}) {
  const expired = sampleDeadline(options.limitMs ?? 30_000)
  const results = options.key === undefined
    ? await invoke<Reading[]>('sample_saved')
    : await invoke<Reading[]>('sample_saved', { key: options.key })
  return expired() ? null : results
}

export function point(sample: Sample, previous: Sample | null, intervalMs: number): Point {
  const { at, processes, workingSet, tcpConnections, cpuTicks, logicalCpus, identity } = sample
  const current: Point = { at, processes, workingSet, tcpConnections, cpu: null, gap: true }
  if (!previous || previous.identity !== identity || previous.processes !== processes ||
      previous.logicalCpus !== logicalCpus) return current
  const elapsed = at - previous.at
  if (elapsed <= 0 || elapsed >= 2 * intervalMs) return current
  current.gap = false
  if (!identity || !processes || logicalCpus < 1 || !cpuTicks || !previous.cpuTicks) return current

  // Subtract before converting the 100 ns counters to a JS number.
  const delta = BigInt(cpuTicks) - BigInt(previous.cpuTicks)
  if (delta >= 0n) current.cpu = Math.min(100, Number(delta) / (elapsed * 100 * logicalCpus))
  return current
}

export function append(points: Point[], next: Point) {
  if (points.length && next.at <= points.at(-1)!.at) return [next]
  const cutoff = next.at - 15 * 60_000
  return [...points.slice(-449).filter(item => item.at >= cutoff), next]
}

export function trend(points: Point[], metric: Metric) {
  const values = points.map(point => point[metric]).filter(value => value !== null)
  if (!values.length) return null
  const peak = Math.max(...values)
  const end = points.at(-1)!.at
  const start = Math.min(points[0].at, end - 1000)
  let line = ''
  let area = ''
  let connected = false
  for (const point of points) {
    const value = point[metric]
    if (point.gap || value === null) {
      if (connected) area += 'V70Z'
      connected = false
    }
    if (value === null) continue
    const x = (500 * (point.at - start) / (end - start)).toFixed(1)
    const y = (70 - 68 * value / Math.max(1, peak)).toFixed(1)
    line += connected ? `L${x} ${y}` : `M${x} ${y}l0 0`
    area += connected ? `L${x} ${y}` : `M${x} 70V${y}`
    connected = true
  }
  if (connected) area += 'V70Z'
  return { line, area, peak }
}

// The panel can close and reopen while an uncancellable IPC call is in flight.
// Only the most recent subscriber can request a fresh baseline on completion.
type Read = () => Promise<void>
let busy = false
let pending: Read | undefined

export function requestSample(read: Read) {
  if (busy) {
    pending = read
    return
  }
  busy = true
  void read().finally(() => {
    busy = false
    const next = pending
    pending = undefined
    if (next) requestSample(next)
  })
}

export function useLiveMonitor(props: { target: Target, visible: boolean }) {
  const seconds = ref(2)
  const paused = ref(false)
  const error = ref('')
  const latest = shallowRef<Sample | null>(null)
  const points = shallowRef<Point[]>([])

  watch([() => props.target.id, () => props.visible, paused, seconds] as const,
    ([id, visible, stopped, delay], [previousId], onCleanup) => {
      if (previousId !== id) {
        points.value = []
        latest.value = null
        error.value = ''
      }
      if (!visible) {
        paused.value = true
        return
      }
      if (stopped) return
      let stale = false
      let timer: number | undefined
      let baseline: Sample | null = null
      latest.value = null
      error.value = ''

      async function read() {
        try {
          const expired = sampleDeadline(2 * delay * 1000)
          const sample = await invoke<Sample>('sample_target', { id })
          if (stale) return
          if (expired()) {
            latest.value = baseline = null
            error.value = '采样中断，等待下一次采样。'
            return
          }
          points.value = append(points.value, point(sample, baseline, delay * 1000))
          latest.value = baseline = sample
          error.value = ''
        } catch (reason) {
          if (stale) return
          if (reason === 'hidden') {
            paused.value = true
            return
          }
          latest.value = baseline = null
          error.value = explain(reason)
        } finally {
          if (!stale) timer = window.setTimeout(() => requestSample(read), delay * 1000)
        }
      }

      onCleanup(() => {
        stale = true
        window.clearTimeout(timer)
        if (pending === read) pending = undefined
      })
      requestSample(read)
    }, { immediate: true, flush: 'sync' })

  return { seconds, paused, latest, points, error }
}
