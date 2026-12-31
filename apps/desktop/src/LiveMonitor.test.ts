// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import LiveMonitor from './LiveMonitor.vue'
import { append, point, trend, type Sample } from './liveMonitor'
import type { Target } from './session'

const target: Target = {
  id: 11, name: '应用', path: 'C:\\应用.exe', running: true, readOnly: false,
  supportsProxy: false, t3Proxy: false, discordProxy: false, telegram: false,
}
const base: Sample = {
  at: 1700000000000, identity: 'group', logicalCpus: 4, processes: 2,
  workingSet: 128 * 1048576, cpuTicks: '9007199254740993',
  tcpConnections: 3, ports: [10808, 11000], portCounts: [[10808, 2], [11000, 1]],
}
const second = { ...base, at: base.at + 2000, cpuTicks: '9007199274740993' }
const read = vi.fn()

enableAutoUnmount(afterEach)
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] })
  read.mockReset().mockResolvedValue(base)
  mockIPC((command, args) => {
    if (command === 'sample_target') return read(args)
    throw new Error(`Unexpected command: ${command}`)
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

it('shows sampled resources and ports separately from the next launch settings', async () => {
  read.mockResolvedValueOnce(base).mockResolvedValueOnce(second)
  const panel = mount(LiveMonitor, { props: { target, visible: true, savedPort: 10809 } })
  await flushPromises()
  expect(read).toHaveBeenCalledWith({ id: 11 })
  expect(panel.get('.metrics').text()).toContain('CPU无数据')
  expect(panel.text()).toContain('128.0 MiB')
  expect(panel.text()).toContain('10808（2 条）、11000（1 条）')
  expect(panel.text()).toContain('未观察到下次启动端口')
  await panel.setProps({ savedPort: null })
  expect(panel.text()).toContain('沿用原设置')
  await panel.setProps({ savedPort: undefined })
  expect(panel.text()).toContain('未保存')
  await advance(1999)
  expect(read).toHaveBeenCalledTimes(1)
  await advance(1)
  expect(panel.get('.metrics').text()).toContain('25.0%')
  expect(panel.get('.trend').text()).toContain('峰值 25.0%')
  await panel.findAll('.metrics button')[2].trigger('click')
  expect(panel.get('.trend').text()).toContain('峰值 3')
  expect(read).toHaveBeenCalledTimes(2)
})

it('stays paused after hiding, preserves the last sample and resumes with a new baseline', async () => {
  read.mockResolvedValueOnce(base).mockResolvedValueOnce(second)
  const panel = mount(LiveMonitor, { props: { target, visible: true } })
  await flushPromises()
  const lastTime = panel.get('time').text()
  await panel.setProps({ visible: false })
  await panel.setProps({ visible: true })
  await panel.get('select').setValue('5')
  await advance(10000)
  expect(read).toHaveBeenCalledTimes(1)
  expect(panel.text()).toContain('已暂停')
  expect(panel.get('time').text()).toBe(lastTime)
  const toggle = panel.get('.monitor-tools button')
  await toggle.trigger('click')
  await flushPromises()
  expect(panel.get('.metrics').text()).toContain('CPU无数据')
  await advance(4999)
  expect(read).toHaveBeenCalledTimes(2)
  await advance(1)
  expect(read).toHaveBeenCalledTimes(3)
  await toggle.trigger('click')
  await advance(25000)
  expect(read).toHaveBeenCalledTimes(3)
  panel.unmount()
  expect(vi.getTimerCount()).toBe(0)
})

it.each([-1, 4000, 3_600_000])('discards an in-flight snapshot after a clock change of %i ms', async jump => {
  let finish!: (result: Sample) => void
  read.mockResolvedValueOnce(base)
    .mockReturnValueOnce(new Promise<Sample>(resolve => { finish = resolve }))
    .mockResolvedValueOnce(second)
  const panel = mount(LiveMonitor, { props: { target, visible: true } })
  await flushPromises()
  await advance(2000)
  vi.setSystemTime(Date.now() + jump)
  finish({ ...second, workingSet: 512 * 1048576 })
  await flushPromises()
  expect(panel.text()).toContain('采样中断')
  expect(panel.text()).not.toContain('512.0 MiB')
  await advance(1999)
  expect(read).toHaveBeenCalledTimes(2)
  await advance(1)
  expect(read).toHaveBeenCalledTimes(3)
  expect(panel.get('.metrics').text()).toContain('CPU无数据')
  expect(panel.text()).not.toContain('采样中断')
})

it('never overlaps slow reads or reuses a response after the panel closes', async () => {
  let resolve!: (sample: Sample) => void
  read.mockReturnValueOnce(new Promise<Sample>(finish => { resolve = finish }))
  const first = mount(LiveMonitor, { props: { target, visible: true } })
  await advance(60000)
  expect(read).toHaveBeenCalledTimes(1)
  first.unmount()
  const next = mount(LiveMonitor, { props: { target: { ...target, id: 12 }, visible: true } })
  await next.get('select').setValue('5')
  await next.get('select').setValue('10')
  expect(read).toHaveBeenCalledTimes(1)
  resolve({ ...base, processes: 100 })
  await flushPromises()
  expect(read).toHaveBeenLastCalledWith({ id: 12 })
  expect(next.get('.metrics').text()).toContain('进程数2')
  await advance(9999)
  expect(read).toHaveBeenCalledTimes(2)
  await advance(1)
  expect(read).toHaveBeenCalledTimes(3)
  next.unmount()
  await advance(30000)
  expect(read).toHaveBeenCalledTimes(3)
})

it('ignores a late response while hidden and does not resubscribe on show', async () => {
  let resolve!: (sample: Sample) => void
  read.mockReturnValueOnce(new Promise<Sample>(finish => { resolve = finish }))
  const panel = mount(LiveMonitor, { props: { target, visible: true } })
  await panel.setProps({ visible: false })
  resolve(base)
  await flushPromises()
  await panel.setProps({ visible: true })
  await advance(60000)
  expect(panel.find('time').exists()).toBe(false)
  expect(panel.text()).toContain('已暂停')
  expect(read).toHaveBeenCalledTimes(1)
})

it('pauses when the native window is hidden before the visibility event arrives', async () => {
  read.mockResolvedValueOnce(base).mockRejectedValueOnce('hidden')
  const panel = mount(LiveMonitor, { props: { target, visible: true } })
  await flushPromises()
  await advance(20000)
  expect(panel.text()).toContain('已暂停')
  expect(panel.text()).toContain('128.0 MiB')
  expect(panel.find('[role=alert]').exists()).toBe(false)
  expect(read).toHaveBeenCalledTimes(2)
})

it('shows failures and missing data without reporting a false zero or bridging a gap', async () => {
  read.mockResolvedValueOnce(base).mockRejectedValueOnce('access_denied')
    .mockResolvedValueOnce({ ...second, workingSet: null, tcpConnections: null })
    .mockResolvedValueOnce({ ...base, tcpConnections: 0, ports: [], portCounts: [] })
    .mockResolvedValueOnce({ ...base, processes: 0, identity: '', cpuTicks: null, tcpConnections: null })
  const panel = mount(LiveMonitor, { props: { target, visible: true } })
  await flushPromises()
  await advance(2000)
  expect(panel.get('[role=alert]').text()).toContain('权限不足')
  expect(panel.get('.metrics').text()).not.toContain('128.0 MiB')
  await advance(2000)
  expect(panel.find('[role=alert]').exists()).toBe(false)
  expect(panel.get('.metrics').text()).toContain('CPU无数据')
  expect(panel.text()).toContain('无法读取本机 TCP 连接')
  await advance(2000)
  expect(panel.text()).toContain('未观察到本机 TCP 连接')
  await advance(2000)
  expect(panel.text()).toContain('未发现运行实例')
})

it('normalizes CPU to the whole machine and rejects discontinuities', () => {
  expect(point(second, base, 2000).cpu).toBe(25)
  expect(point({ ...second, cpuTicks: base.cpuTicks }, base, 2000).cpu).toBe(0)
  for (const changes of [
    { at: base.at }, { at: base.at - 1 }, { at: base.at + 60000 },
    { cpuTicks: null }, { cpuTicks: '0' }, { logicalCpus: 0 }, { identity: 'replacement' },
  ]) {
    expect(point({ ...second, ...changes }, base, 2000).cpu).toBeNull()
  }
})

it('keeps at most 450 points for 15 minutes and leaves gaps in the plotted lines', () => {
  const first = point(base, null, 2000)
  const gap = point(second, null, 2000)
  expect(trend([first, gap], 'workingSet')?.line.match(/M/g)).toHaveLength(2)
  expect(trend([first, gap], 'cpu')).toBeNull()
  const many = Array.from({ length: 500 }, (_, i) => ({ ...first, at: first.at + i }))
  expect(append(many, gap)).toHaveLength(450)
  expect(append(many, { ...gap, at: first.at + 16 * 60_000 })).toHaveLength(1)
  expect(append(many, first)).toEqual([first])
})
