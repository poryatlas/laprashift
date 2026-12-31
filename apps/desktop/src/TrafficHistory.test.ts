// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { emit } from '@tauri-apps/api/event'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import App from './App.vue'
import type { TrafficState } from './traffic'
import type { TrafficReportData } from './trafficReport'

const appKey = 'a'.repeat(64)
const prefs = {
  version: 2, trayAvailable: true, resident: true, warning: null,
  entries: [{ key: appKey, path: 'C:\\Private\\Client.exe', port: 9000 }],
  endpoints: [{ id: 4, name: '测试入口', port: 9000 }],
}
const idle: TrafficState = {
  id: 0, revision: 0, running: false, stopping: false, port: 0, apps: 0, interval: 0, at: 0,
  partial: false, startedAt: 0, elapsed: 0, coreRate: null, routes: [], error: null,
}
const at = 1800000000000
const live: TrafficState = {
  ...idle, id: 3, revision: 5, running: true, port: 9000, interval: 5, apps: 1,
  startedAt: at, at: at + 5000, elapsed: 5000, coreRate: { up: 80, down: 2048 },
  routes: [{ app: appKey, node: '日本 01', bytes: { up: 55, down: 80 }, last: at, connections: 3 }],
}
const stopped: TrafficState = { ...idle, id: 3, revision: 7, startedAt: at }
const report: TrafficReportData = {
  at, first: null, last: null, count: 0, valid: 0, matched: 0, resources: 0, core: null,
  selected: null, attributed: null, direct: null, unassigned: null, elapsed: 0, selectedMs: 0,
  points: [], nodes: [], apps: [], options: { apps: [], ports: [], nodes: [] }, truncated: false,
}
const read = vi.fn()
const status = vi.fn()
const start = vi.fn()
const stop = vi.fn()
const clear = vi.fn()
const watchNode = vi.fn()
const unexpected = vi.fn()
beforeEach(() => {
  vi.stubGlobal('isTauri', true)
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0')
  read.mockReset().mockResolvedValue(report)
  status.mockReset().mockResolvedValue(idle)
  start.mockReset().mockResolvedValue(live)
  stop.mockReset().mockResolvedValue({ ...live, running: false, stopping: true, revision: 6 })
  clear.mockReset().mockResolvedValue({ ...idle, revision: 8 })
  watchNode.mockReset()
  unexpected.mockReset()
  mockIPC((name, args) => {
    if (name === 'chrome_schedule_status') return null
    if (name === 'read_preferences') return prefs
    if (name === 'sample_saved' && !Object.keys(args ?? {}).length) return [] // passive home snapshot
    if (name === 'quality_status') return { revision: 0, current: null }
    if (name === 'traffic_status') return status()
    if (name === 'traffic_history') return read(args)
    if (name === 'traffic_start') return start(args)
    if (name === 'traffic_stop') return stop(args)
    if (name === 'traffic_clear') return clear(args)
    if (name === 'traffic_watch') return watchNode(args)
    if (name === 'preview_chromium') return []
    unexpected(name)
    throw new Error('Unexpected command ' + name)
  }, { shouldMockEvents: true })
})
afterEach(() => {
  clearMocks()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  expect(unexpected).not.toHaveBeenCalled()
})
enableAutoUnmount(afterEach)

async function open() {
  const app = mount(App)
  await flushPromises()
  expect(read).not.toHaveBeenCalled()
  await app.get('#traffic-page').trigger('click')
  await flushPromises()
  return app
}

it('identifies apps unavailable at recording start without exposing paths or keys', async () => {
  status.mockResolvedValue({ ...live, apps: 0, routes: [], unavailableApps: [appKey] })
  const app = await open()
  const warning = app.get('.traffic [role="alert"]').text()
  expect(warning).toContain('Client')
  expect(warning).toContain('重新开始记录')
  expect(warning).not.toContain('Private')
  expect(warning).not.toContain(appKey)
  expect(app.get('.traffic .tag').text()).toBe('记录中')
})

it('does not record on launch, binds recording to the reviewed entry and shows current routes without paths', async () => {
  const app = await open()
  expect(app.get('.traffic .tag').text()).toBe('记录未开启')
  expect(app.get<HTMLSelectElement>('#record-interval').element.value).toBe('10')
  await app.get('#record-port').setValue('0')
  expect(app.get('#review-traffic').attributes('disabled')).toBeDefined()
  await app.get('#record-endpoint').setValue('4')
  await app.get('#record-interval').setValue('5')
  await app.get('#review-traffic').trigger('click')
  expect(start).not.toHaveBeenCalled()
  expect(app.get('.traffic .box').text()).toContain('127.0.0.1:9000')
  await app.get('#confirm-traffic').trigger('click')
  await flushPromises()
  expect(start).toHaveBeenCalledExactlyOnceWith({ revision: 0, config: { port: 9000, interval: 5, limit: 500, keys: [appKey] } })
  expect(app.get('.routes').text()).toContain('日本 01')
  expect(app.get('.routes').text()).not.toContain('Private')
  expect(app.get('.rates').text()).toContain('2 KiB/s')
  expect(app.get('.route').text()).toContain('27 B/s')
  await app.get('.route').trigger('click')
  await flushPromises()
  expect(read).toHaveBeenLastCalledWith({ query: { port: 9000, hours: 1, node: '日本 01', app: appKey } })
})

it('applies a session watch to a known node, distinguishes DIRECT and allows cancellation', async () => {
  const health = {
    apps: [appKey], nodes: ['日本 01', 'DIRECT'], alerts: [], rules: {}, limit: 500,
    delayError: null, samplingMs: 8, writingMs: 2, details: [],
  }
  status.mockResolvedValue({ ...live, health })
  const app = await open()
  expect(app.get('.health').text()).toContain('采样 8 ms')
  expect(app.get('#apply-watch').attributes('disabled')).toBeDefined()
  await app.get('#watch-app').setValue(appKey)
  await app.get('#watch-node').setValue('DIRECT')
  const box = app.get<HTMLInputElement>('.health input')
  expect(box.element.checked && box.element.disabled).toBe(true)
  await app.get('#watch-node').setValue('日本 01')
  expect(box.element.checked || box.element.disabled).toBe(false)
  const rules = { [appKey]: { node: '日本 01', direct: false, status: 'different', streak: 3 } }
  const alerts = [{ at, kind: 'drift', app: appKey, node: '其他', port: 9000, value: null }]
  watchNode.mockResolvedValueOnce({ ...live, revision: 6, health: { ...health, rules, alerts } })
    .mockResolvedValueOnce({ ...live, revision: 7, health })
  await app.get('#apply-watch').trigger('click')
  await flushPromises()
  expect(watchNode).toHaveBeenCalledExactlyOnceWith({ id: 3, key: appKey, node: '日本 01', direct: false })
  expect(app.get('.rule b').text()).toMatch(/偏离预期\s*（3\/3）/)
  expect(app.get('.alerts').text()).toContain('1 项告警待恢复')
  expect(app.get('.alerts').text()).not.toContain('Private')
  await app.get('.unwatch').trigger('click')
  await flushPromises()
  expect(watchNode).toHaveBeenLastCalledWith({ id: 3, key: appKey, node: null, direct: false })
  expect(app.find('.alerts').exists()).toBe(false)
})

it('invalidates review on hide, supports kernel-only sampling and preserves history on cancellation', async () => {
  start.mockRejectedValue('traffic_cancelled')
  const app = await open()
  await app.get('#include-traffic').setValue(false)
  await app.get('#record-limit').setValue('0')
  await app.get('#review-traffic').trigger('click')
  await emit('launcher-visibility', false)
  await flushPromises()
  expect(app.find('#confirm-traffic').exists()).toBe(false)
  const reads = read.mock.calls.length
  await emit('traffic-change', { ...idle, revision: 1 })
  await flushPromises()
  expect(read).toHaveBeenCalledTimes(reads)
  await emit('launcher-visibility', true)
  await flushPromises()
  await app.get('#review-traffic').trigger('click')
  await app.get('#confirm-traffic').trigger('click')
  await flushPromises()
  expect(start).toHaveBeenCalledExactlyOnceWith({ revision: 1, config: { port: 10808, interval: 10, limit: 0, keys: [] } })
  expect(app.text()).toContain('已取消操作')
  expect(app.find('#traffic-hours').exists()).toBe(true)
  expect(clear).not.toHaveBeenCalled()
})

it('stops independently from another page, ignores stale events and requires confirmation even for revision zero', async () => {
  const app = await open()
  await app.get('#clear-traffic').trigger('click')
  expect(app.find('#confirm-clear-traffic').exists()).toBe(true)
  await emit('traffic-change', live)
  await flushPromises()
  expect(app.find('#confirm-clear-traffic').exists()).toBe(false)
  await app.get('#quality-page').trigger('click')
  expect(app.get('.traffic-notice').text()).toContain('9000')
  expect(stop).not.toHaveBeenCalled()
  await app.get('#stop-traffic-background').trigger('click')
  await flushPromises()
  expect(stop).toHaveBeenCalledExactlyOnceWith({ id: 3 })
  await emit('open-traffic')
  await flushPromises()
  expect(app.get('.traffic .tag').text()).toBe('正在停止')
  expect(app.find('#clear-traffic').exists()).toBe(false)
  await emit('traffic-change', stopped)
  await emit('traffic-change', live)
  await flushPromises()
  expect(app.get('.traffic .tag').text()).toBe('已停止')
  await app.get('#clear-traffic').trigger('click')
  expect(clear).not.toHaveBeenCalled()
  await app.get('#confirm-clear-traffic').trigger('click')
  await flushPromises()
  expect(clear).toHaveBeenCalledExactlyOnceWith({ revision: 7 })
  expect(app.get('.traffic .tag').text()).toBe('记录未开启')
})

it('shows missing data, handles stale status and keeps previous filters when a history request fails', async () => {
  status.mockResolvedValue({ ...live, error: 'traffic_owner', coreRate: null, routes: [] })
  const app = await open()
  expect(app.get('.traffic .tag').text()).toBe('流量缺测')
  expect(app.text()).toContain('核对实际入口')
  read.mockRejectedValueOnce('traffic_storage')
  await app.get('#traffic-hours').setValue('168')
  await flushPromises()
  expect(app.get<HTMLSelectElement>('#traffic-hours').element.value).toBe('1')
  expect(app.text()).toContain('保留上次读取的结果')
  status.mockRejectedValueOnce('check_failed')
  await app.get('#refresh-history').trigger('click')
  await flushPromises()
  expect(app.get('.traffic .tag').text()).toBe('状态未知')
  expect(app.find('#stop-traffic').exists()).toBe(true)
  await emit('traffic-change', stopped)
  await flushPromises()
  expect(app.get('.traffic .tag').text()).toBe('已停止')
})
