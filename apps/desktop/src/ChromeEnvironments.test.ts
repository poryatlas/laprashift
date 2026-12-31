// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import ChromeEnvironments from './ChromeEnvironments.vue'
import type { ChromeEnvironment } from './chrome'

const props = { visible: true, endpoints: [{ id: 2, name: '备用', port: 10901 }] }
const read = vi.fn()
const action = vi.fn()
let stopped: ChromeEnvironment, running: ChromeEnvironment
let sequence = 0
enableAutoUnmount(afterEach)
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'setTimeout', 'clearTimeout'] })
  stopped = {
    id: 'env-' + ++sequence, name: '工作', endpoint: null, port: 10808, endpointChanged: false,
    at: 1_700_000_000_000, status: 'stopped', startedPort: null, processes: null, privateWorkingSet: null,
    cpuPercent: null, observed: null, endToken: null,
  }
  running = {
    ...stopped, status: 'running', startedPort: 10808, processes: 4, privateWorkingSet: 64 * 1048576,
    cpuPercent: 1.5, observed: false, endToken: 'original',
  }
  read.mockReset().mockResolvedValue([stopped])
  action.mockReset().mockResolvedValue([stopped])
  mockIPC((command, args) => command === 'chrome_env_list' ? read() : action(command, args))
  // jsdom does not implement showModal.
  HTMLDialogElement.prototype.showModal = function () { this.open = true }
})
afterEach(() => {
  vi.useRealTimers()
  clearMocks()
})
async function open() {
  const panel = mount(ChromeEnvironments, { props })
  await flushPromises()
  return panel
}

it('creates an environment from just a name and route without launching it', async () => {
  read.mockResolvedValueOnce([])
  const panel = await open()
  await panel.get('#chrome-env-name').setValue('工作')
  await panel.get('select').setValue('manual')
  expect(panel.get<HTMLInputElement>('input[inputmode]').element.value).toBe('10808')
  await panel.get('input[inputmode]').setValue('65536')
  await panel.get('.create').trigger('submit')
  expect(panel.get<HTMLButtonElement>('#chrome-env-create').element.disabled).toBe(true)
  expect(action).not.toHaveBeenCalled()
  await panel.get('select').setValue('2')
  await panel.get('.create').trigger('submit')
  await flushPromises()
  expect(action).toHaveBeenCalledExactlyOnceWith('chrome_env_save', { id: null, name: '工作', endpoint: 2, port: 10901 })
  expect(panel.find('.create').exists()).toBe(false)
})

it('saves a named endpoint immediately without changing observations and can undo that single change', async () => {
  read.mockResolvedValueOnce([running])
  action.mockResolvedValueOnce([{ ...running, endpoint: 2, port: 10901 }]).mockResolvedValueOnce([running])
  const panel = await open()
  expect(panel.get<HTMLButtonElement>('.launch').element.disabled).toBe(true)
  await panel.get('select').setValue('2')
  await flushPromises()
  expect(panel.get('.environment-status').text()).toContain('启动时 · 本机 10808')
  expect(panel.text()).toContain('未观察到目标端口连接')
  expect(panel.text()).toContain('64.0 MiB · CPU 1.5%')
  expect(panel.text()).toContain('已记住备用 10901，当前实例不变')
  expect(panel.text()).not.toContain('直连')
  await panel.get('.route-selection button').trigger('click')
  await flushPromises()
  expect(action.mock.calls).toEqual([
    ['chrome_env_save', { id: running.id, name: '工作', endpoint: 2, port: 10901 }],
    ['chrome_env_save', { id: running.id, name: '工作', endpoint: null, port: 10808 }],
  ])
  expect(panel.text()).not.toContain('撤销')
})

it('never binds a typed number to a named route or silently falls back after a failed save', async () => {
  const panel = await open()
  const input = panel.get<HTMLInputElement>('input[inputmode]')
  await input.setValue('0')
  expect(panel.get<HTMLButtonElement>('.launch').element.disabled).toBe(true)
  expect(panel.get<HTMLButtonElement>('.route-selection button').element.disabled).toBe(true)
  await input.setValue('10901')
  expect(action).not.toHaveBeenCalled()
  action.mockRejectedValueOnce('chrome_env_unavailable')
  await panel.get('.route-selection button').trigger('click')
  await flushPromises()
  expect(action).toHaveBeenCalledExactlyOnceWith('chrome_env_save', { id: stopped.id, name: '工作', port: 10901, endpoint: null })
  expect(panel.get('[role=alert]').text()).toContain('无法读写独立环境')
  expect(input.element.value).toBe('10901')
  expect(panel.get<HTMLButtonElement>('.launch').element.disabled).toBe(true)
  await panel.get('.route-selection button:last-child').trigger('click')
  expect(input.element.value).toBe('10808')
})

it('requires explicit reselection of an invalidated endpoint, even if the numeric ID and port match', async () => {
  read.mockResolvedValueOnce([{ ...stopped, endpointChanged: true, endpoint: 2, port: 10901 }])
  const panel = await open()
  expect(panel.get<HTMLSelectElement>('select').element.value).toBe('changed')
  expect(panel.get<HTMLButtonElement>('.launch').element.disabled).toBe(true)
  await panel.get('select').setValue('inherit')
  await flushPromises()
  expect(action).toHaveBeenCalledExactlyOnceWith('chrome_env_save', { id: stopped.id, name: '工作', endpoint: null, port: null })
  expect(panel.text()).not.toContain('撤销')
})

it('renames the same environment without overwriting its saved route or sending a one-off draft', async () => {
  const panel = await open()
  await panel.get('.route-selection input[type=checkbox]').setValue(true)
  await panel.get('select').setValue('2')
  await panel.get('.manage button').trigger('click')
  await panel.get('.manage input').setValue('新工作')
  action.mockResolvedValueOnce([{ ...stopped, name: '新工作' }])
  await panel.get('.manage form').trigger('submit')
  await flushPromises()
  expect(action).toHaveBeenCalledExactlyOnceWith('chrome_env_save', { id: stopped.id, name: '新工作', endpoint: null, port: 10808 })
  expect(panel.get<HTMLSelectElement>('select').element.value).toBe('2')
})

it('retains one-off choices on navigation and preflight failure, clearing them only on successful submission', async () => {
  const panel = await open()
  await panel.get('.route-selection input[type=checkbox]').setValue(true)
  await panel.get('select').setValue('2')
  expect(action).not.toHaveBeenCalled()
  panel.unmount()
  const next = await open()
  expect(next.get<HTMLSelectElement>('select').element.value).toBe('2')
  action.mockRejectedValueOnce('proxy_unavailable').mockResolvedValueOnce([{ ...running, startedPort: 10901, observed: true }])
  await next.get('.launch').trigger('click')
  await flushPromises()
  expect(next.get('[role=alert]').text()).toContain('未启动 Chrome')
  expect(next.get<HTMLSelectElement>('select').element.value).toBe('2')
  const launch = next.get('.launch')
  await Promise.all([launch.trigger('click'), launch.trigger('click')])
  await flushPromises()
  expect(action.mock.calls).toEqual(Array(2).fill(['chrome_env_launch', { id: stopped.id, port: 10901, endpoint: 2, once: true }]))
  expect(next.get<HTMLInputElement>('input[inputmode]').element.value).toBe('10808')
  expect(next.get('.environment-status').text()).toContain('已观察到目标端口连接')
  expect(next.emitted('busy')).toEqual([[true], [false], [true], [false]])
})

it.each([false, true])('confirms only the selected instance, leaves its one-off draft intact and never launches (force=%s)', async force => {
  read.mockResolvedValueOnce([running])
  const panel = await open()
  await panel.get('.route-selection input[type=checkbox]').setValue(true)
  await panel.get('select').setValue('2')
  if (force) await panel.get('.end-more').trigger('click')
  expect(action).not.toHaveBeenCalled()
  const button = panel.get(force ? '.force' : '.end')
  await Promise.all([button.trigger('click'), button.trigger('click')])
  expect(panel.find('dialog').exists()).toBe(false)
  await flushPromises()
  expect(action).toHaveBeenCalledExactlyOnceWith('chrome_env_end', { id: running.id, token: 'original', force })
  expect(panel.text()).toContain('原实例已退出')
  expect(panel.get<HTMLSelectElement>('select').element.value).toBe('2')
  expect(panel.get<HTMLButtonElement>('.launch').element.disabled).toBe(false)
})

it('renews the token after native cancellation and never escalates or starts automatically', async () => {
  read.mockResolvedValueOnce([running]).mockResolvedValueOnce([{ ...running, endToken: 'renewed' }])
  action.mockRejectedValueOnce('stop_cancelled')
  const panel = await open()
  await panel.get('.end').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('已取消')
  expect(panel.get<HTMLButtonElement>('.launch').element.disabled).toBe(true)
  await panel.get('.end').trigger('click')
  await flushPromises()
  expect(action.mock.calls).toEqual(['original', 'renewed'].map(token => [
    'chrome_env_end', { id: running.id, token, force: false },
  ]))
})

it('keeps a refused first-run exit manual and uses a fresh identity on the next attempt', async () => {
  read.mockResolvedValueOnce([running]).mockResolvedValueOnce([{ ...running, endToken: 'renewed' }])
  action.mockRejectedValueOnce('exit_failed')
  const panel = await open()
  await panel.get('.end').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('首次使用或保存提示')
  expect(panel.get<HTMLButtonElement>('.launch').element.disabled).toBe(true)
  expect(action).toHaveBeenCalledExactlyOnceWith('chrome_env_end', { id: running.id, token: 'original', force: false })
  await panel.get('.end').trigger('click')
  await flushPromises()
  expect(action).toHaveBeenCalledTimes(2)
  expect(action).toHaveBeenLastCalledWith('chrome_env_end', { id: running.id, token: 'renewed', force: false })
})

it('expires an unanswered removal dialog and requests a new observation without removing', async () => {
  read.mockResolvedValue([running])
  const panel = await open()
  await panel.get('.manage button:last-child').trigger('click')
  expect(panel.find('dialog').exists()).toBe(true)
  await vi.advanceTimersByTimeAsync(120_000)
  await flushPromises()
  expect(panel.find('dialog').exists()).toBe(false)
  expect(action).not.toHaveBeenCalled()
  expect(read).toHaveBeenCalledTimes(2)
})

it('does not require a valid port for exit and never escalates a timeout', async () => {
  read.mockResolvedValue([running])
  action.mockRejectedValueOnce('exit_timeout')
  const panel = await open()
  await panel.get('input[inputmode]').setValue('invalid')
  await panel.get('.end').trigger('click')
  await flushPromises()
  expect(action).toHaveBeenCalledExactlyOnceWith('chrome_env_end', { id: running.id, token: 'original', force: false })
  expect(panel.text()).toContain('等待退出超时')
  expect(panel.find('dialog').exists()).toBe(false)
})

it.each([true, false])('preserves expanded end options only for the same process group, changed=%s', async changed => {
  read.mockResolvedValueOnce([running])
  const panel = await open()
  let finish!: (rows: ChromeEnvironment[]) => void
  read.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await panel.get('header input').setValue(true)
  await panel.get('.end-more').trigger('click')
  expect(panel.find('.force').exists()).toBe(true)
  await vi.advanceTimersByTimeAsync(5_000)
  expect(panel.get('.end').attributes('aria-disabled')).toBe('true')
  await panel.get('.force').trigger('click')
  await panel.get('.end').trigger('click')
  finish([{ ...running, endToken: changed ? 'replacement' : running.endToken }])
  await flushPromises()
  expect(panel.find('.force').exists()).toBe(!changed)
  expect(panel.get('.end').attributes('aria-disabled')).toBeUndefined()
  expect(action).not.toHaveBeenCalled()
})

it('does not expose commands for unverified owners and removes only the association after confirmation', async () => {
  read.mockResolvedValueOnce([{ ...stopped, status: 'unverified' }])
  const panel = await open()
  expect(panel.get<HTMLButtonElement>('.launch').element.disabled).toBe(true)
  expect(panel.get<HTMLButtonElement>('.end').element.disabled).toBe(true)
  await panel.get('.manage button:last-child').trigger('click')
  expect(panel.get('dialog').text()).toContain('保留本机数据和已打开的窗口')
  action.mockResolvedValueOnce([])
  await panel.get('dialog .force').trigger('click')
  await flushPromises()
  expect(action).toHaveBeenCalledExactlyOnceWith('chrome_env_remove', { id: stopped.id })
  expect(panel.find('.environment').exists()).toBe(false)
})

it('only samples on demand, ignores stale observations and stops polling when hidden', async () => {
  const panel = await open()
  await vi.advanceTimersByTimeAsync(15_000)
  expect(read).toHaveBeenCalledOnce()
  let finish!: (rows: ChromeEnvironment[]) => void
  read.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await panel.get('header input').setValue(true)
  await vi.advanceTimersByTimeAsync(5_000)
  expect(read).toHaveBeenCalledTimes(2)
  action.mockResolvedValueOnce([running])
  await panel.get('.launch').trigger('click')
  await flushPromises()
  expect(action).toHaveBeenCalledExactlyOnceWith('chrome_env_launch', { id: stopped.id, port: 10808, endpoint: null, once: false })
  finish([stopped])
  await flushPromises()
  expect(panel.get('.environment-status').text()).toContain('运行中')
  await panel.get('.manage button:last-child').trigger('click')
  await panel.setProps({ visible: false })
  expect(panel.find('dialog').exists()).toBe(false)
  await vi.advanceTimersByTimeAsync(15_000)
  expect(read).toHaveBeenCalledTimes(2)
  await panel.setProps({ visible: true })
  await flushPromises()
  expect(read).toHaveBeenCalledTimes(3)
})
