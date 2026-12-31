// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import ChromeMemory from './ChromeMemory.vue'
import ChromeHistory from './ChromeHistory.vue'
import LiveMonitor from './LiveMonitor.vue'
import * as ai from './ai'

const at = 1_700_000_000_000
const mib = 1048576
const status: ai.AiStatus = {
  revision: 12, previous: null, savedBases: [],
  current: { source: 'custom', provider: '示例', baseUrl: 'https://model.example', model: 'test-chat',
    api: 'chat', auth: 'none' },
}
const response: ai.AiAnalysis = {
  observations: ['观察到内存变化。'], uncertainties: ['不能确定原因。'], suggestions: ['<img src=x>'],
}
const target = {
  id: 71, name: '私人应用', path: 'C:\\private.exe', running: true, readOnly: false,
  supportsProxy: false, discordProxy: false, t3Proxy: false, telegram: false,
}
const sample = {
  at, identity: 'private', logicalCpus: 4, processes: 2,
  workingSet: 128 * mib, cpuTicks: '9000000', tcpConnections: 3,
  ports: [10808], portCounts: [[10808, 3]],
}
const memory = { visible: true, windowCount: 2, tabCount: 71, tabScope: '1,2', discardedCount: 3 }
const history = { running: false, failed: false, points: [
  { at: at - 240_000, bytes: 3000 * mib, processes: 4, gap: true },
  { at: at - 60_000, bytes: 200 * mib, processes: 5, gap: true },
  { at, bytes: 280 * mib, processes: 6, gap: false },
] }
const sampleTarget = vi.fn()
enableAutoUnmount(afterEach)
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'performance'] })
  vi.setSystemTime(at)
  vi.spyOn(ai, 'readAi').mockResolvedValue(status)
  vi.spyOn(ai, 'analyzeAi').mockResolvedValue(response)
  vi.spyOn(ai, 'cancelAi').mockResolvedValue()
  sampleTarget.mockReset().mockResolvedValue(sample)
  mockIPC(command => {
    if (command === 'sample_target') return sampleTarget()
    if (command === 'chrome_memory') return { ...sample, privateWorkingSet: null, session: 'secret', unverified: 0 }
    if (command === 'chrome_history') return history
    throw new Error('Unexpected IPC')
  })
})
afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
  clearMocks()
})

it('freezes the displayed application snapshot and sends only numeric data after one confirmation', async () => {
  sampleTarget.mockResolvedValueOnce(sample).mockResolvedValue({ ...sample, at: at + 2000, workingSet: 256 * mib })
  const panel = mount(LiveMonitor, { props: { target, visible: true, savedPort: 12000 } })
  await flushPromises()
  expect(ai.readAi).not.toHaveBeenCalled()
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  expect(panel.get('.recipient').text()).toContain('https://model.example')
  expect(panel.get('.recipient').text()).toContain('直连')
  expect(panel.get('.ai-task').text()).toContain('私人应用')
  expect(panel.get('.ai-task').text()).toContain('原始日志')
  await vi.advanceTimersByTimeAsync(2000)
  await flushPromises()
  expect(panel.get('.metrics').text()).toContain('256.0 MiB')
  expect(panel.get('.ai-task').text()).toContain('128 MiB')
  expect(ai.analyzeAi).not.toHaveBeenCalled()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(ai.analyzeAi).toHaveBeenCalledExactlyOnceWith(status, {
    scope: 'application', minutes: null, startMiB: null, endMiB: 128, peakMiB: null,
    processes: 2, cpuPercent: null, samples: 1, missing: 0,
  })
  const result = panel.get('.ai-result')
  expect(result.text()).toContain('尚不能确定')
  expect(result.text()).toContain('建议核对项')
  expect(result.text()).toContain('<img src=x>')
  expect(result.find('img').exists()).toBe(false)
  expect(panel.find('.ai-confirm').exists()).toBe(false)
  await panel.setProps({ target: { ...target, id: 72 } })
  expect(panel.find('.ai-result').exists()).toBe(false)
  expect(ai.cancelAi).not.toHaveBeenCalled()
})

it('reviews the active route when a different connection has been saved', async () => {
  const active = { ...status, current: { ...status.current!, proxyPort: 10808 }, connection: { ...status.current!, proxyPort: 7890 } }
  vi.mocked(ai.readAi).mockResolvedValueOnce(active)
  const panel = mount(LiveMonitor, { props: { target, visible: true } })
  await flushPromises()
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  expect(panel.get('.recipient').text()).toContain('127.0.0.1:10808')
  expect(panel.get('.recipient').text()).toContain('不会回退到直连')
  expect(panel.get('.recipient').text()).not.toContain('7890')
  expect(ai.analyzeAi).not.toHaveBeenCalled()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(ai.analyzeAi).toHaveBeenCalledExactlyOnceWith(active, expect.any(Object))
})

it('preserves unknown Chrome memory and CPU and explains the Pi CLI metadata', async () => {
  const pi: ai.AiStatus = { ...status, current: { ...status.current!, source: 'pi', auth: 'pi' } }
  vi.mocked(ai.readAi).mockResolvedValue(pi)
  const panel = mount(ChromeMemory, { props: memory })
  await panel.get('#chrome-live-toggle').trigger('click')
  await flushPromises()
  await panel.get('.memory .ai-analysis').trigger('click')
  await flushPromises()
  expect(panel.get('.ai-task').text()).toContain('缺测（null）')
  expect(panel.get('.recipient').text()).toContain('临时工作目录路径')
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(ai.analyzeAi).toHaveBeenCalledExactlyOnceWith(pi, {
    scope: 'chrome', minutes: null, startMiB: null, endMiB: null, peakMiB: null,
    processes: 2, cpuPercent: null, samples: 1, missing: 1,
  })
})

it('times only the confirmed request and resets the clock on manual review after a Pi rejection', async () => {
  vi.mocked(ai.readAi).mockResolvedValueOnce({ ...status, current: { ...status.current!, source: 'pi', auth: 'pi' } })
  let reject!: (error: string) => void
  vi.mocked(ai.analyzeAi).mockReturnValueOnce(new Promise((_, no) => { reject = no }))
  const panel = mount(LiveMonitor, { props: { target, visible: true } })
  await flushPromises()
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  await vi.advanceTimersByTimeAsync(1500)
  expect(panel.find('.ai-task .duration').exists()).toBe(false)
  await panel.get('.ai-confirm').trigger('click')
  await vi.advanceTimersByTimeAsync(2230)
  expect(panel.get('.ai-task .duration').text()).toContain('已等待 2 秒')
  reject('pi_auth')
  await flushPromises()
  expect(panel.get('.ai-task [role=alert]').text()).toContain('Pi 授权失败')
  expect(panel.get('.ai-task .duration').text()).toContain('本次用时 2.23 秒')
  expect(panel.find('.ai-confirm').exists()).toBe(false)
  expect(panel.find('.ai-result').exists()).toBe(false)
  await panel.get('.ai-task button:not(.ai-settings)').trigger('click')
  await flushPromises()
  expect(panel.find('.ai-task .duration').exists()).toBe(false)
  expect(ai.analyzeAi).toHaveBeenCalledTimes(1)
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(panel.find('.ai-result').exists()).toBe(true)
  expect(panel.get('.ai-task .duration').text()).toContain('本次用时 0 毫秒')
})

it('keeps partial Chrome readings on the chart and excludes them from the AI snapshot and CPU baseline', async () => {
  const partial = { ...sample, privateWorkingSet: 600 * mib, session: 'secret', unverified: 1 }
  const read = vi.fn().mockReturnValueOnce(partial).mockReturnValue({
    ...partial, at: at + 5000, privateWorkingSet: 128 * mib, unverified: 0, cpuTicks: '19000000',
  })
  mockIPC(command => command === 'chrome_memory' ? read() : history)
  const panel = mount(ChromeMemory, { props: memory })
  await panel.get('#chrome-live-toggle').trigger('click')
  await flushPromises()
  expect(panel.get('.plot').text()).toContain('600.0 MiB')
  expect(panel.get<HTMLButtonElement>('.memory .ai-analysis').element.disabled).toBe(true)
  expect(ai.readAi).not.toHaveBeenCalled()
  await vi.advanceTimersByTimeAsync(5000)
  await flushPromises()
  await panel.get('.memory .ai-analysis').trigger('click')
  await flushPromises()
  await panel.get('.memory .ai-confirm').trigger('click')
  await flushPromises()
  expect(ai.analyzeAi).toHaveBeenCalledExactlyOnceWith(status, {
    scope: 'chrome', minutes: null, startMiB: null, endMiB: 128, peakMiB: null,
    processes: 2, cpuPercent: null, samples: 1, missing: 0,
  })
})

it('limits history to the latest run and invalidates the preview on a different time range', async () => {
  const panel = mount(ChromeHistory, { props: { visible: true } })
  await flushPromises()
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  expect(panel.get('.ai-task').text()).toContain('200 MiB')
  expect(panel.get('.ai-task').text()).not.toContain('3000 MiB')
  await panel.get('.ranges button').trigger('click')
  await flushPromises()
  expect(panel.find('.ai-confirm').exists()).toBe(false)
  expect(ai.analyzeAi).not.toHaveBeenCalled()
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(ai.analyzeAi).toHaveBeenCalledExactlyOnceWith(status, {
    scope: 'chrome', minutes: 1, startMiB: 200, endMiB: 280, peakMiB: 280,
    processes: 6, cpuPercent: null, samples: 2, missing: 0,
  })
})

it('cancels only the active Chrome request on hide and ignores late responses', async () => {
  let finish!: (value: ai.AiAnalysis) => void
  vi.mocked(ai.analyzeAi).mockReturnValue(new Promise(resolve => { finish = resolve }))
  const panel = mount(ChromeMemory, { props: memory })
  await panel.get('#chrome-live-toggle').trigger('click')
  await flushPromises()
  await panel.get('.memory .ai-analysis').trigger('click')
  await panel.get('.history .ai-analysis').trigger('click')
  await flushPromises()
  await panel.get('.memory .ai-confirm').trigger('click')
  await panel.get('.history .ai-cancel').trigger('click')
  expect(ai.cancelAi).not.toHaveBeenCalled()
  await panel.setProps({ visible: false })
  expect(ai.cancelAi).toHaveBeenCalledTimes(1)
  finish(response)
  await panel.setProps({ visible: true })
  await flushPromises()
  expect(panel.find('.ai-task').exists()).toBe(false)
  expect(ai.analyzeAi).toHaveBeenCalledTimes(1)
})

it('retains missing historical measurements as null even if storage has a zero count placeholder', async () => {
  mockIPC(() => ({ ...history, points: [{ at, bytes: null, processes: 0, gap: true }] }))
  const panel = mount(ChromeHistory, { props: { visible: true } })
  await flushPromises()
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(ai.analyzeAi).toHaveBeenCalledExactlyOnceWith(status, {
    scope: 'chrome', minutes: null, startMiB: null, endMiB: null, peakMiB: null,
    processes: null, cpuPercent: null, samples: 1, missing: 1,
  })
})

it('blocks analysis when the configured bearer key has been removed', async () => {
  vi.mocked(ai.readAi).mockResolvedValue({ ...status, current: { ...status.current!, auth: 'bearer' } })
  const panel = mount(LiveMonitor, { props: { target, visible: true } })
  await flushPromises()
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  expect(panel.get('.ai-task [role=alert]').text()).toContain('授权不可用')
  expect(panel.get<HTMLButtonElement>('.ai-confirm').element.disabled).toBe(true)
  await panel.get('.ai-settings').trigger('click')
  expect(panel.emitted('ai')).toHaveLength(1)
  expect(ai.analyzeAi).not.toHaveBeenCalled()
})

it.each([['missing_key', '重新填写'], ['vault', '重试']])('guides recovery after %s without resending the analysis', async (code, advice) => {
  const current = { ...status.current!, auth: 'bearer' } as const
  vi.mocked(ai.readAi).mockResolvedValue({ ...status, current, savedBases: [current.baseUrl] })
  vi.mocked(ai.analyzeAi).mockRejectedValueOnce(code)
  const panel = mount(LiveMonitor, { props: { target, visible: true } })
  await flushPromises()
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  expect(ai.analyzeAi).not.toHaveBeenCalled()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(panel.get('.ai-task [role=alert]').text()).toContain(advice)
  expect(panel.find('.ai-confirm').exists()).toBe(false)
  expect(panel.find('.ai-result').exists()).toBe(false)
  if (code === 'missing_key') {
    await panel.get('.ai-settings').trigger('click')
    expect(panel.emitted('ai')).toHaveLength(1)
  } else {
    await panel.get('.ai-task button:not(.ai-settings)').trigger('click')
    await flushPromises()
    expect(panel.get<HTMLButtonElement>('.ai-confirm').element.disabled).toBe(false)
  }
  expect(ai.analyzeAi).toHaveBeenCalledTimes(1)
})

it('keeps rules-only mode local and links to the single global settings page', async () => {
  vi.mocked(ai.readAi).mockResolvedValue({ ...status, current: null })
  const panel = mount(LiveMonitor, { props: { target, visible: true } })
  await flushPromises()
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  expect(panel.get('.ai-task').text()).toContain('仅用规则')
  expect(panel.find('.ai-confirm').exists()).toBe(false)
  await panel.get('.ai-settings').trigger('click')
  expect(panel.emitted('ai')).toHaveLength(1)
  expect(ai.analyzeAi).not.toHaveBeenCalled()
})
