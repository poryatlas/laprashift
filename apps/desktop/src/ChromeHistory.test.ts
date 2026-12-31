// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import ChromeHistory from './ChromeHistory.vue'
import { analyzeHistory, type ChromeHistoryData, type HistoryPoint } from './chromeHistory'

const now = 1700000000000
const minute = 60_000
const mib = 1048576
const props = { visible: true }
const stopped: ChromeHistoryData = { running: false, failed: false, points: [] }
const active = { ...stopped, running: true }
const read = vi.fn()
const control = vi.fn()

function series(count: number, increment = 4): HistoryPoint[] {
  return Array.from({ length: count }, (_, i) => ({
    at: now - (count - i - 1) * minute, bytes: (200 + increment * i) * mib, processes: 5, gap: i === 0,
  }))
}

enableAutoUnmount(afterEach)
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout'] })
  vi.setSystemTime(now)
  read.mockReset().mockResolvedValue(stopped)
  control.mockReset().mockResolvedValue(undefined)
  mockIPC((command, args) => {
    if (command === 'chrome_history') return read(args)
    if (command === 'chrome_history_control') return control(args)
    throw new Error('Unexpected IPC')
  })
})
afterEach(() => {
  vi.useRealTimers()
  clearMocks()
})

async function advance(ms: number) {
  await vi.advanceTimersByTimeAsync(ms)
  await flushPromises()
}

it('uses the elapsed time and robust window estimates while retaining the raw peak and change', () => {
  const points = series(31)
  points[17].bytes = 6000 * mib
  points[20].processes = 8
  const result = analyzeHistory(points, 1, now)
  expect(result).toMatchObject({
    covered: 30 * minute, segments: 1, count: 31, missing: 0, peak: points[17],
    latest: {
      change: 120 * mib, elapsed: 30 * minute, minProcesses: 5, maxProcesses: 8,
      trend: { first: 208 * mib, last: 310 * mib, hourly: 240 * mib, rises: 5, sustained: true },
    },
  })
  expect(result.chart?.line.startsWith('M300.00 ')).toBe(true)
  expect(analyzeHistory(series(30), 1, now).latest?.trend).toBeUndefined()
})

it('does not call an isolated spike, a single step, a small rise or a decline sustained growth', () => {
  const spike = series(31, 0)
  spike[30].bytes = 3000 * mib
  expect(analyzeHistory(spike, 1, now).latest).toMatchObject({
    change: 2800 * mib, trend: { hourly: 0, rises: 0, sustained: false },
  })
  const step = series(31, 0)
  step.slice(15).forEach(p => { p.bytes = 500 * mib })
  expect(analyzeHistory(step, 1, now).latest?.trend).toMatchObject({ rises: 1, sustained: false })
  expect(analyzeHistory(series(31, 1), 1, now).latest?.trend).toMatchObject({ rises: 5, sustained: false })
  expect(analyzeHistory(series(31, -4), 1, now).latest?.trend).toMatchObject({ hourly: -240 * mib, sustained: false })
})

it('excludes restarts, missing samples and long intervals from coverage and the last comparison', () => {
  const points = series(41)
  points[31].gap = true
  points[35].bytes = null
  points.splice(37, 1)
  const report = analyzeHistory(points, 1, now)
  expect(report).toMatchObject({
    segments: 4, missing: 1, covered: 35 * minute,
    latest: { change: 8 * mib, elapsed: 2 * minute, trend: undefined },
  })
  expect(report.chart?.line.match(/M/g)).toHaveLength(4)
  expect(report.chart?.breaks.match(/M/g)).toHaveLength(3)
  points.at(-1)!.bytes = null
  expect(analyzeHistory(points, 1, now).latest).toBeUndefined()
})

it('bounds the seven-day plot and keeps a peak and interruption within the same bucket', () => {
  const week = series(10081, 0)
  week[5].bytes = 8000 * mib
  week[6].gap = true
  const result = analyzeHistory(week, 168, now)
  expect(result).toMatchObject({ count: 10081, segments: 2, peak: week[5], chart: { minutes: 30 } })
  expect(result.chart?.line.match(/M/g)).toHaveLength(2)
  expect(result.chart?.breaks).toBe('M0.36 0V96')
  expect(result.chart?.line.match(/[ML]/g)!.length).toBeLessThan(1400)
  expect(result.chart?.line).toContain(result.chart!.peakX + ' ' + result.chart!.peakY)
  expect(result.latest?.trend).toMatchObject({ hourly: 0, sustained: false })
})

it('shows every restart inside one half-hour bucket even with no change in memory', () => {
  const week = series(10081, 0)
  week[6].gap = week[12].gap = true
  const result = analyzeHistory(week, 168, now)
  expect(result.segments).toBe(3)
  expect(result.chart?.line.match(/M/g)).toHaveLength(3)
  expect(result.chart?.breaks).toBe('M0.36 0V96M0.71 0V96')
})

it('loads ranges on demand without starting the recorder or polling an idle history', async () => {
  read.mockResolvedValue({ ...stopped, points: series(31) })
  const panel = mount(ChromeHistory, { props })
  await advance(60_000)
  expect(read).toHaveBeenCalledExactlyOnceWith({ hours: 6 })
  expect(panel.text()).toContain('观察到持续增长')
  expect(panel.text()).toContain('+240 MiB')
  expect(panel.text()).toContain('64 MiB')
  expect(panel.text()).toContain('退出桌面端后停止')
  expect(panel.text()).toContain('启动桌面端、查看或写入历史时清理 7 天前的记录')
  for (const i of [0, 2, 3]) {
    await panel.findAll('.ranges button')[i].trigger('click')
    await flushPromises()
  }
  expect(read.mock.calls.map(([args]) => args.hours)).toEqual([6, 1, 24, 168])
  expect(control).not.toHaveBeenCalled()
  expect(vi.getTimerCount()).toBe(0)
})

it('waits for native confirmation, locks duplicate actions and requires stopping before clearing', async () => {
  const saved = { ...stopped, points: series(4) }
  read.mockResolvedValueOnce(saved).mockResolvedValueOnce(saved)
    .mockResolvedValueOnce(active).mockResolvedValueOnce(saved)
  control.mockRejectedValueOnce('cancelled')
  const panel = mount(ChromeHistory, { props })
  await flushPromises()
  await panel.get('.toggle').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('已取消操作')
  expect(panel.get('.toggle').text()).toBe('开始长期记录')
  const start = panel.get('.toggle')
  await Promise.all([start.trigger('click'), start.trigger('click')])
  await flushPromises()
  expect(panel.get('.toggle').text()).toBe('停止记录')
  expect(panel.get<HTMLButtonElement>('.clear').element.disabled).toBe(true)
  await panel.get('.clear').trigger('click')
  await panel.get('.toggle').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('连续数据不足')
  await panel.get('.clear').trigger('click')
  await flushPromises()
  expect(control.mock.calls).toEqual(['start', 'start', 'stop', 'clear'].map(operation => [{ operation }]))
  expect(panel.text()).toContain('已清空全部长期记录')
  expect(panel.find('.graph').exists()).toBe(false)
  expect(vi.getTimerCount()).toBe(0)
})

it('polls only while visible and running, picks up an external stop and respects native hiding', async () => {
  read.mockResolvedValueOnce(active).mockResolvedValueOnce({ ...stopped, failed: true })
  const panel = mount(ChromeHistory, { props: { visible: false } })
  await advance(60_000)
  expect(read).not.toHaveBeenCalled()
  await panel.setProps(props)
  await flushPromises()
  await advance(14999)
  expect(read).toHaveBeenCalledTimes(1)
  await advance(1)
  expect(panel.get('[role=alert]').text()).toContain('记录意外停止')
  await advance(60_000)
  expect(read).toHaveBeenCalledTimes(2)
  read.mockRejectedValueOnce('hidden')
  await panel.get('.refresh').trigger('click')
  await advance(60_000)
  expect(read).toHaveBeenCalledTimes(3)
  expect(vi.getTimerCount()).toBe(0)
  expect(control).not.toHaveBeenCalled()
})

it('discards slow reads across hide and remount, serializes new reads and clears timers', async () => {
  let finish!: (result: ChromeHistoryData) => void
  read.mockReturnValueOnce(new Promise(resolve => { finish = resolve })).mockResolvedValueOnce(active)
  const panel = mount(ChromeHistory, { props })
  await flushPromises()
  await panel.setProps({ visible: false })
  panel.unmount()
  const reopened = mount(ChromeHistory, { props })
  await advance(60_000)
  expect(read).toHaveBeenCalledTimes(1)
  finish({ ...stopped, points: series(31) })
  await flushPromises()
  expect(read).toHaveBeenCalledTimes(2)
  expect(reopened.get('.toggle').text()).toBe('停止记录')
  expect(reopened.find('.graph').exists()).toBe(false)
  await reopened.setProps({ visible: false })
  await advance(60_000)
  expect(read).toHaveBeenCalledTimes(2)
  expect(control).not.toHaveBeenCalled()
  expect(vi.getTimerCount()).toBe(0)
})

it('allows a stop on storage errors but never clears unknown data or echoes native details', async () => {
  read.mockRejectedValueOnce('storage').mockRejectedValueOnce('private path')
  const panel = mount(ChromeHistory, { props })
  await flushPromises()
  expect(panel.get('[role=alert]').text()).toContain('无法读写本机记录')
  expect(panel.get<HTMLButtonElement>('.clear').element.disabled).toBe(true)
  await panel.get('.record-controls button').trigger('click')
  await flushPromises()
  expect(control).toHaveBeenCalledExactlyOnceWith({ operation: 'stop' })
  expect(panel.text()).not.toContain('private path')
  await panel.get('.refresh').trigger('click')
  await flushPromises()
  expect(panel.find('[role=alert]').exists()).toBe(false)
})
