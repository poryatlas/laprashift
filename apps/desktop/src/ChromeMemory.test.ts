// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import ChromeMemory from './ChromeMemory.vue'
import { growth, record, reminder, type ChromeSample } from './chromeMemory'
import { trend } from './liveMonitor'

const props = { visible: true, windowCount: 2, tabCount: 12, tabScope: '1,2', discardedCount: 3 }
const mib = 1048576
const base: ChromeSample = {
  at: 1700000000000, processes: 5, cpuTicks: '9007199254740993', logicalCpus: 4,
  privateWorkingSet: 256 * mib, session: 'browser', identity: 'cohort', unverified: 0,
}
const second = { ...base, at: base.at + 5000, cpuTicks: '9007199304740993', privateWorkingSet: 512 * mib }
const sample = vi.fn()
enableAutoUnmount(afterEach)
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] })
  sample.mockReset().mockResolvedValue(base)
  mockIPC((command, args) => {
    if (command === 'chrome_memory') return sample(args)
    if (command === 'chrome_history') return { running: false, failed: false, points: [] }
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

it('starts only on request and keeps resource totals separate from authorized tab counts', async () => {
  sample.mockResolvedValueOnce(base).mockResolvedValueOnce(second)
  const panel = mount(ChromeMemory, { props })
  await advance(60000)
  expect(sample).not.toHaveBeenCalled()
  expect(panel.text().replace(/\s+/g, ' ')).toContain('2 个窗口 · 12 个标签 · 3 个休眠')
  expect(panel.find('select').exists()).toBe(false)
  expect(panel.get('.history').text()).toContain('开始长期记录')
  await panel.get('#chrome-live-toggle').trigger('click')
  await flushPromises()
  expect(sample).toHaveBeenCalledWith({})
  expect(panel.get('.metrics').text()).toContain('256.0 MiB')
  expect(panel.get('.metrics').text()).toContain('CPU—')
  await panel.setProps({ tabCount: 13 })
  await advance(4999)
  expect(sample).toHaveBeenCalledTimes(1)
  await advance(1)
  expect(panel.get('.metrics').text()).toContain('25.0%')
  expect(panel.get('.delta').text()).toContain('增加 256.0 MiB')
  expect(panel.get('.delta').text()).toContain('标签数增加 1')
  await panel.findAll('.metrics button')[1].trigger('click')
  expect(panel.get('.plot').text()).toContain('峰值 25.0%')
  await panel.setProps({ tabCount: -1, discardedCount: -1 })
  expect(panel.text()).toContain('标签数据未授权')
  expect(panel.text()).not.toContain('标签数增加')
  await panel.setProps({ tabCount: 13, discardedCount: 3 })
  expect(panel.text()).not.toContain('标签数增加')
  await panel.setProps({ windowCount: 0 })
  expect(panel.text()).toContain('当前没有来自扩展的窗口和标签数据')
  await panel.get('#chrome-live-toggle').trigger('click')
  await advance(60000)
  expect(sample).toHaveBeenCalledTimes(2)
  expect(panel.text()).toContain('已暂停')
})

it('starts a new tab comparison without interrupting memory when one profile loses authorization', async () => {
  sample.mockResolvedValueOnce(base).mockResolvedValueOnce(second)
    .mockResolvedValueOnce({ ...second, at: second.at + 5000 })
    .mockResolvedValueOnce({ ...second, at: second.at + 10000 })
  const panel = mount(ChromeMemory, { props })
  await panel.get('#chrome-live-toggle').trigger('click')
  await flushPromises()
  await advance(5000)
  expect(panel.get('.delta').text()).toContain('标签数未变')
  await panel.setProps({ tabScope: '2', tabCount: 4 })
  expect(panel.get('.delta').text()).not.toContain('标签数')
  await advance(5000)
  expect(panel.get('.delta').text()).not.toContain('标签数')
  await panel.setProps({ tabCount: 5 })
  await advance(5000)
  expect(panel.get('.delta').text()).toContain('15 秒内，内存增加')
  expect(panel.get('.delta').text()).toContain('5 秒内，已授权标签数增加 1')
})

it('drops a pre-sleep memory reply even if the document stayed visible', async () => {
  let finish!: (result: ChromeSample) => void
  sample.mockResolvedValueOnce(base)
    .mockReturnValueOnce(new Promise<ChromeSample>(resolve => { finish = resolve }))
    .mockResolvedValueOnce(second)
  const panel = mount(ChromeMemory, { props })
  await panel.get('#chrome-live-toggle').trigger('click')
  await flushPromises()
  await advance(5000)
  await advance(10_000)
  finish({ ...second, privateWorkingSet: 999 * mib })
  await flushPromises()
  expect(panel.text()).not.toContain('999.0 MiB')
  expect(panel.find('.delta').exists()).toBe(false)
  expect(sample).toHaveBeenCalledTimes(2)
  await advance(5000)
  expect(sample).toHaveBeenCalledTimes(3)
  expect(panel.get('.metrics').text()).toContain('512.0 MiB')
  expect(panel.get('.metrics').text()).toContain('CPU—')
  expect(panel.find('.delta').exists()).toBe(false)
})

it('never overlaps slow samples or accepts late results, and stays paused after hiding', async () => {
  let finish!: (result: ChromeSample) => void
  sample.mockReturnValueOnce(new Promise<ChromeSample>(resolve => { finish = resolve }))
  const panel = mount(ChromeMemory, { props })
  await panel.get('#chrome-live-toggle').trigger('click')
  await advance(30000)
  await panel.setProps({ visible: false })
  expect(panel.get('#chrome-live-toggle').attributes('disabled')).toBeDefined()
  finish(base)
  await panel.setProps({ visible: true })
  await advance(30000)
  expect(sample).toHaveBeenCalledTimes(1)
  expect(panel.find('time').exists()).toBe(false)
  await panel.get('#chrome-live-toggle').trigger('click')
  await flushPromises()
  sample.mockRejectedValueOnce('hidden')
  await advance(30000)
  expect(panel.text()).toContain('已暂停')
  expect(panel.text()).toContain('256.0 MiB')
  expect(sample).toHaveBeenCalledTimes(3)
  expect(vi.getTimerCount()).toBe(0)
})

it('shows incomplete counters and read failures without exposing error details or false zeroes', async () => {
  sample.mockResolvedValueOnce(base).mockRejectedValueOnce('sensitive details')
    .mockResolvedValueOnce({ ...second, unverified: 3, privateWorkingSet: null })
  const panel = mount(ChromeMemory, { props })
  await panel.get('#chrome-live-toggle').trigger('click')
  await flushPromises()
  await advance(5000)
  expect(panel.get('[role=alert]').text()).toContain('5 秒后重试')
  expect(panel.text()).not.toContain('sensitive details')
  expect(panel.get('.metrics').text()).not.toContain('256.0 MiB')
  await advance(5000)
  expect(panel.text()).toContain('3 个同名进程无法核实')
  expect(panel.text()).toContain('内存暂时缺测')
  expect(panel.get('.metrics').text()).toContain('专用工作集—')
  expect(panel.find('.delta').exists()).toBe(false)
  panel.unmount()
  expect(vi.getTimerCount()).toBe(0)
})

it('breaks growth across pauses, sleep, incomplete coverage and restarts, but counts new renderers', () => {
  const first = record([], base, null, null)
  const paused = record(first, second, null, null)
  expect(growth(paused)).toBeNull()
  expect(trend(paused, 'workingSet')?.line.match(/M/g)).toHaveLength(2)
  for (const changes of [
    { at: base.at }, { at: base.at - 1 }, { at: base.at + 12000 }, { privateWorkingSet: null },
    { session: 'restart' }, { unverified: 1 },
  ]) {
    expect(growth(record(first, { ...second, ...changes }, base, null))).toBeNull()
  }
  const renderer = record(first, { ...second, identity: 'changed', processes: 6 }, base, null)
  expect(renderer.at(-1)?.cpu).toBeNull()
  expect(growth(renderer)).toMatchObject({ bytes: 256 * mib, tabs: null, full: false })
  const missing = { ...second, privateWorkingSet: null }
  const interrupted = record(first, missing, base, null)
  const resumed = record(interrupted, { ...second, at: second.at + 5000 }, missing, null)
  expect(growth(resumed)).toBeNull()
  expect(trend(resumed, 'workingSet')?.line.match(/M/g)).toHaveLength(2)
  expect(trend(resumed, 'processes')?.line.match(/M/g)).toHaveLength(1)
})

it('keeps a rolling 15 minutes and requires a complete observation period for reminders', () => {
  let previous = base
  let history = record([], previous, null, 12)
  for (let i = 1; i <= 200; ++i) {
    const current = { ...base, at: base.at + i * 5000, privateWorkingSet: i * mib }
    history = record(history, current, previous, 12)
    if (i === 179) expect(growth(history)?.full).toBe(false)
    previous = current
  }
  expect(history).toHaveLength(181)
  expect(growth(history)).toEqual({ bytes: 180 * mib, tabs: 0, elapsed: 900000, tabElapsed: 900000, full: true })
  expect(growth(history, 5)?.bytes).toBe(60 * mib)
})

it('latches the alert until sustained recovery, then re-arms and resets on missing data', () => {
  let state: ReturnType<typeof reminder> = { active: false }
  const observe = (seconds: number, high: boolean | null) => {
    state = reminder(state, seconds * 1000, high, 120000)
    return state.active
  }
  expect(observe(0, true)).toBe(false)
  expect(observe(119, true)).toBe(false)
  expect(observe(120, true)).toBe(true)
  expect(observe(200, false)).toBe(true)
  expect(observe(319, true)).toBe(true)
  expect(observe(320, false)).toBe(true)
  expect(observe(440, false)).toBe(false)
  expect(observe(460, true)).toBe(false)
  expect(observe(580, true)).toBe(true)
  expect(observe(581, null)).toBe(false)
})
