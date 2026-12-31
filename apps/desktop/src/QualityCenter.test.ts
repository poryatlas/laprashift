// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { emit } from '@tauri-apps/api/event'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import App from './App.vue'
import type { QualityState, QualityView } from './quality'

const saved = {
  version: 2, resident: true, trayAvailable: true, warning: null,
  entries: [
    { key: 'one', path: 'C:\\Apps\\First.exe', port: 9000 },
    { key: 'two', path: 'C:\\Apps\\Second.exe', port: null },
  ],
  endpoints: [{ id: 3, name: '本机代理', port: 9000 }],
}
const session: QualityState = {
  id: 7, port: 9000, target: 'local', interval: 60, startedAt: 1700000000000,
  running: true, probing: false, alert: false, readings: [], events: [],
}
const running = { revision: 4, current: session }
const stopped = { revision: 6, current: { ...session, running: false } }
const empty: QualityView = { revision: 0, current: null }
const preferences = vi.fn()
const status = vi.fn()
const start = vi.fn()
const stop = vi.fn()
const clear = vi.fn()
const sample = vi.fn()

beforeEach(() => {
  vi.stubGlobal('isTauri', true)
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0')
  preferences.mockReset().mockResolvedValue(saved)
  status.mockReset().mockResolvedValue(empty)
  start.mockReset().mockResolvedValue(running)
  stop.mockReset().mockResolvedValue(stopped)
  clear.mockReset().mockResolvedValue({ revision: 7, current: null })
  sample.mockReset().mockResolvedValue([])
  mockIPC((name, args) => {
    if (name === 'chrome_schedule_status') return null
    if (name === 'read_preferences') return preferences()
    if (name === 'quality_status') return status()
    if (name === 'traffic_status') return { revision: 0, running: false, stopping: false }
    if (name === 'quality_start') return start(args)
    if (name === 'quality_stop') return stop(args)
    if (name === 'quality_clear') return clear(args)
    if (name === 'sample_saved') return sample(args)
    if (name === 'preview_chromium') return []
    throw new Error('Unexpected command ' + name)
  }, { shouldMockEvents: true })
})
afterEach(() => {
  clearMocks()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})
enableAutoUnmount(afterEach)

async function openCenter() {
  const app = mount(App)
  await flushPromises()
  await app.get('#quality-page').trigger('click')
  await flushPromises()
  return app
}

it('requires a valid port and an explicit local review even if preferences are unavailable', async () => {
  preferences.mockRejectedValue('settings_unavailable')
  const app = await openCenter()
  expect(app.get<HTMLSelectElement>('#quality-target').element.value).toBe('local')
  expect(app.get<HTMLSelectElement>('#quality-interval').element.value).toBe('0')
  expect(app.get<HTMLInputElement>('#quality-archive').element.checked).toBe(false)
  expect(app.find('#read-connection').exists()).toBe(false)
  await app.get('#quality-port').setValue('65536')
  expect(app.get('#review-quality').attributes('disabled')).toBeDefined()
  await app.get('#quality-port').setValue('9000')
  await app.get('#review-quality').trigger('click')
  expect(app.get('.review').text()).toContain('不会发送 HTTP 请求')
  expect(start).not.toHaveBeenCalled()
  await app.get('#confirm-quality').trigger('click')
  await flushPromises()
  expect(start).toHaveBeenCalledExactlyOnceWith({ previous: null, config: { port: 9000, target: 'local', interval: 0 } })
})

it('archives only after explicit opt-in and invalidates a stale review', async () => {
  const app = await openCenter()
  await app.get('#quality-port').setValue('9000')
  await app.get('#quality-archive').setValue(true)
  await app.get('#review-quality').trigger('click')
  expect(app.get('.review').text()).toContain('最多回看 7 天')
  await app.get('#confirm-quality').trigger('click')
  await flushPromises()
  expect(start).toHaveBeenCalledExactlyOnceWith({ previous: null, config: { port: 9000, target: 'local', interval: 0, archive: true } })
})

it('invalidates consent on hide and preserves the report when native confirmation is cancelled', async () => {
  status.mockResolvedValue(stopped)
  start.mockRejectedValue('quality_cancelled')
  const app = await openCenter()
  await app.get('#quality-endpoint').setValue('3')
  await app.get('#quality-target').setValue('cloudflare')
  await app.get('#quality-interval').setValue('30')
  await app.get('#review-quality').trigger('click')
  expect(app.get('.review').text()).toContain('https://www.cloudflare.com/robots.txt')
  expect(app.get('.review').text()).toContain('替换本次检测')
  await emit('launcher-visibility', false)
  await flushPromises()
  expect(app.find('#confirm-quality').exists()).toBe(false)
  await emit('launcher-visibility', true)
  await flushPromises()
  expect(start).not.toHaveBeenCalled()
  await app.get('#review-quality').trigger('click')
  await app.get('#confirm-quality').trigger('click')
  await flushPromises()
  expect(start).toHaveBeenCalledExactlyOnceWith({ previous: 7, config: { port: 9000, target: 'cloudflare', interval: 30 } })
  expect(app.text()).toContain('已取消远端检测')
  expect(app.get('.quality-report h2').text()).toContain('仅本机 TCP')
  expect(clear).not.toHaveBeenCalled()
})

it('keeps monitoring across pages, discards stale updates and waits for a stopped probe to finish before clearing', async () => {
  status.mockResolvedValue(running)
  stop.mockResolvedValue({ revision: 5, current: { ...stopped.current, probing: true } })
  const app = await openCenter()
  await app.get('#launch-page').trigger('click')
  expect(app.get('.quality-notice').text()).toContain('9000')
  expect(stop).not.toHaveBeenCalled()
  await app.get('#stop-background').trigger('click')
  await flushPromises()
  expect(stop).toHaveBeenCalledExactlyOnceWith({ id: session.id })
  await emit('open-diagnosis')
  await flushPromises()
  expect(app.get('.center .status').text()).toBe('正在结束')
  expect(app.find('#review-quality').exists()).toBe(false)
  await emit('quality-change', stopped)
  await emit('quality-change', running)
  await flushPromises()
  expect(app.get('.center .status').text()).toBe('已停止')
  await app.get('#clear-quality').trigger('click')
  expect(clear).not.toHaveBeenCalled()
  await app.get('#confirm-clear-quality').trigger('click')
  await flushPromises()
  expect(clear).toHaveBeenCalledExactlyOnceWith({ id: session.id })
  await app.get('#sync-quality').trigger('click')
  await flushPromises()
  expect(app.get('.center .status').text()).toBe('未开启')
  expect(app.find('.quality-report').exists()).toBe(false)
})

it('marks an old snapshot as unknown on sync errors, then recovers after a tray stop', async () => {
  status.mockRejectedValue('check_failed')
  const app = await openCenter()
  expect(app.get('.center .status').text()).toBe('状态未知')
  expect(app.get('#review-quality').attributes('disabled')).toBeDefined()
  status.mockResolvedValue(running)
  await app.get('#sync-quality').trigger('click')
  await flushPromises()
  expect(app.text()).not.toContain('暂时无法读取检测状态')
  expect(app.get('.center .status').text()).toBe('监控中')
  await app.get('#launch-page').trigger('click')
  status.mockRejectedValue('check_failed')
  await emit('launcher-visibility', false)
  await flushPromises()
  await emit('launcher-visibility', true)
  await flushPromises()
  expect(app.get('.quality-notice').text()).toContain('状态未知')
  expect(app.find('#stop-background').exists()).toBe(true)
  await emit('quality-change', stopped)
  await flushPromises()
  expect(app.find('.quality-notice').exists()).toBe(false)
  expect(app.text()).not.toContain('状态未知')
})

it('drops an expired comparison even if wall time only advanced slightly', async () => {
  const app = await openCenter()
  await app.get('.compare select').setValue('two')
  await app.get('#quality-port').setValue('9000')
  let finish!: (rows: unknown) => void
  sample.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const clock = vi.spyOn(performance, 'now').mockReturnValue(0)
  await app.get('#read-connection').trigger('click')
  clock.mockReturnValue(30_000)
  finish([{ key: 'two', error: null, sample: {
    at: 1700000000000, processes: 2, tcpConnections: 1, ports: [9000],
  } }])
  await flushPromises()
  expect(app.get('.compare').text()).toContain('快照已过期')
  expect(app.find('.compare .snapshot').exists()).toBe(false)
  expect(app.get('#read-connection').attributes('disabled')).toBeUndefined()
})

it('compares only the requested application and discards snapshots after port or session changes', async () => {
  const app = await openCenter()
  expect(sample).toHaveBeenCalledExactlyOnceWith({}) // passive dashboard snapshot only
  sample.mockClear()
  const rows = [{ key: 'two', error: null, sample: {
    at: 1700000000000, processes: 2, tcpConnections: 1, ports: [9000],
  } }]
  await app.get('.compare select').setValue('two')
  await app.get('#quality-port').setValue('9000')
  expect(sample).not.toHaveBeenCalled()
  sample.mockResolvedValueOnce(rows)
  await app.get('#read-connection').trigger('click')
  await flushPromises()
  expect(sample).toHaveBeenCalledExactlyOnceWith({ key: 'two' })
  expect(app.get('.compare .snapshot').text()).toContain('同端口号')
  await app.get('#quality-port').setValue('9001')
  expect(app.find('.compare .snapshot').exists()).toBe(false)
  await app.get('#quality-port').setValue('9000')
  let finish!: (rows: unknown) => void
  sample.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await app.get('#read-connection').trigger('click')
  await emit('quality-change', running)
  await flushPromises()
  finish(rows)
  await flushPromises()
  expect(app.find('.compare .snapshot').exists()).toBe(false)
  expect(app.get('#read-connection').attributes('disabled')).toBeUndefined()
})
