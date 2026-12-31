// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import Dashboard from './Dashboard.vue'
import { ref } from 'vue'
import { createLaunchState, launchStateKey } from './launchState'
import type { Preferences } from './preferences'
import type { TrafficEvent } from './trafficReport'

const settings: Preferences = {
  version: 2, resident: true, trayAvailable: true, warning: null,
  entries: [
    { key: 'a', path: 'C:\\Apps\\Chat.exe', port: 10808, endpoint: 1 },
    { key: 'b', path: 'C:\\Apps\\Code.exe', port: null },
  ],
  endpoints: [{ id: 1, port: 10808, name: '工作' }],
}
const sample = {
  at: 1_700_000_000_000, processes: 3, workingSet: 1048576, cpuTicks: '1000',
  identity: 'one', logicalCpus: 4, tcpConnections: 2, ports: [7890], portCounts: [[7890, 2]],
}
const snapshot = [
  { key: 'b', sample: { ...sample, processes: 0, tcpConnections: null, ports: [] }, error: null },
  { key: 'a', sample, error: null },
]
const command = vi.fn()
beforeEach(() => {
  vi.useFakeTimers()
  command.mockReset().mockResolvedValue(snapshot)
  mockIPC(name => command(name))
})
afterEach(() => { clearMocks(); vi.useRealTimers() })
enableAutoUnmount(afterEach)

function open(entries = settings.entries) {
  const launch = createLaunchState(ref({ ...settings, entries }), async () => false, ref(false), ref(true), ref(false), () => {})
  return mount(Dashboard, { global: { provide: { [launchStateKey]: launch } }, props: {
    settings: { ...settings, entries }, visible: true, welcome: false,
    background: '', unavailable: () => false,
  } })
}

it('reads a single passive snapshot on entry, never polls and coalesces repeated clicks', async () => {
  const app = open()
  await vi.advanceTimersByTimeAsync(60_000)
  expect(command).toHaveBeenCalledExactlyOnceWith('sample_saved')
  expect(app.get('.summary').text()).toContain('运行中 1')
  const actions = app.findAll<HTMLButtonElement>('.start-action')
  expect(actions[0].element.disabled).toBe(true)
  expect(actions[1].element.disabled).toBe(false)
  const refresh = app.get('#home-refresh')
  await Promise.all([refresh.trigger('click'), refresh.trigger('click')])
  await flushPromises()
  await vi.advanceTimersByTimeAsync(60_000)
  expect(command).toHaveBeenCalledTimes(2)
  expect(app.get('.summary').text()).toContain('运行中 1 · 未发现进程 1 · 状态未知 0')
  expect(app.get('.summary time').text()).toContain('快照')
  const [chat, code] = app.findAll('.home-row')
  expect(chat.text()).toContain('默认 · 工作 10808')
  expect(chat.text()).toContain('3 个进程')
  expect(chat.text()).toContain('工作集 1 MiB')
  expect(chat.get('.connections').text()).toContain('当前连接 · 本机 TCP 2 条 · 7890')
  expect(chat.get('.route-choice span').text()).toBe('下次启动入口')
  expect(chat.get('.next select').attributes('aria-label')).toBe('下次启动入口')
  expect(chat.text()).toContain('未观察到所选端口 10808')
  expect(code.text()).toContain('未发现运行进程')
  expect(code.get('.route-choice span').text()).toBe('启动入口')
  expect(code.find('.home-diagnose').exists()).toBe(false)
  expect(app.text()).toContain('不能证明业务请求经过代理')
  await chat.get('.home-diagnose').trigger('click')
  expect(app.emitted('diagnose')).toEqual([[{ key: 'a', port: 10808, endpoint: 1 }]])
  await code.get('.quick').trigger('click')
  expect(app.emitted('open')).toEqual([[settings.entries[1]]])
  expect(command).toHaveBeenCalledTimes(2)
})

it('compares the next launch port without rewriting the observed connections or probing it', async () => {
  const app = open()
  await flushPromises()
  const row = app.get('.home-row')
  const observed = row.get('.connections').text()
  await row.get('.once').setValue(true)
  await row.get('.next select').setValue('manual')
  await row.get('.manual').setValue('7890')
  expect(row.get('.connections').text()).toBe(observed)
  expect(row.get('.port-match').text()).toBe('观察到所选端口 7890')
  expect(row.get('.quick').text()).toContain('默认 · 工作 10808')
  await row.get('.home-diagnose').trigger('click')
  expect(app.emitted('diagnose')).toEqual([[{ key: 'a', port: 7890, endpoint: null }]])
  expect(command).toHaveBeenCalledExactlyOnceWith('sample_saved')
})

it('lets a delayed snapshot expire without applying it or polling the dashboard', async () => {
  let finish!: (result: typeof snapshot) => void
  command.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const app = open()
  await flushPromises()
  await vi.advanceTimersByTimeAsync(30_000)
  finish(snapshot)
  await flushPromises()
  expect(app.text()).toContain('快照已过期')
  expect(app.text()).not.toContain('3 个进程')
  expect(command).toHaveBeenCalledTimes(1)
  await app.get('#home-refresh').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('3 个进程')
  expect(app.text()).not.toContain('快照已过期')
})

it('shows interval CPU only for consecutive snapshots of the same process group during a visit', async () => {
  const app = open()
  await flushPromises()
  const row = app.get('.home-row')
  expect(row.text()).not.toContain('平均 CPU')
  const later = { ...sample, at: sample.at + 2000, cpuTicks: '10001000' }
  command.mockResolvedValueOnce([{ key: 'a', sample: later }])
  await app.get('#home-refresh').trigger('click')
  await flushPromises()
  expect(row.text()).toContain('平均 CPU 12.5%')
  const replaced = { ...later, at: later.at + 2000, identity: 'two' }
  command.mockResolvedValueOnce([{ key: 'a', sample: replaced }])
  await app.get('#home-refresh').trigger('click')
  await flushPromises()
  expect(row.text()).not.toContain('平均 CPU')
  await app.setProps({ visible: false })
  command.mockResolvedValueOnce([{ key: 'a', sample: { ...replaced, at: replaced.at + 2000 } }])
  await app.setProps({ visible: true })
  await flushPromises()
  expect(row.text()).not.toContain('平均 CPU')
  expect(command).toHaveBeenCalledTimes(4)
})

it('distinguishes matches, absent connections, missing data and shared-host processes across all saved apps', async () => {
  const entries = [...settings.entries,
    { key: 'c', path: 'C:\\Apps\\ChatGPT.exe', skydive: true, port: 7890 },
    { key: 'd', path: 'C:\\Apps\\Other.exe', port: 8080 },
    { key: 'e', path: 'C:\\Apps\\Old.exe', port: null },
    { key: 'f', path: 'C:\\Apps\\Missing.exe', port: null },
  ]
  command.mockResolvedValueOnce([
    { key: 'a', sample: { ...sample, ports: [1, 2, 3, 4, 10808], tcpConnections: 5 } },
    { key: 'b', sample },
    { key: 'c', sample: { ...sample, tcpConnections: null, ports: [], workingSet: null } },
    { key: 'd', sample: { ...sample, tcpConnections: 0, ports: [] } },
    { key: 'e', sample: null, error: 'saved_changed' },
    { key: 'other', sample },
  ])
  const app = open(entries)
  await app.get('#home-refresh').trigger('click')
  await flushPromises()
  expect(app.get('.summary').text()).toContain('运行中 4 · 未发现进程 0 · 状态未知 2')
  const rows = app.findAll('.home-row')
  expect(rows).toHaveLength(6)
  expect(rows[0].get('.port-match').text()).toBe('观察到所选端口 10808')
  expect(rows[1].text()).toContain('沿用原设置')
  expect(rows[1].text()).not.toContain('启动端口')
  expect(rows[2].text()).toContain('共享宿主运行中')
  expect(rows[2].text()).toContain('本机 TCP 未知')
  expect(rows[2].text()).toContain('工作集 未知')
  expect(rows[2].text()).not.toContain('未观察到')
  expect(rows[3].text()).toContain('本机 TCP 0 条')
  expect(rows[3].text()).toContain('未观察到所选端口')
  expect(rows[4].text()).toContain('已移位')
  expect(rows[5].text()).toContain('未取得')
  await rows[4].get('.quick').trigger('click')
  expect(app.emitted('reselect')).toEqual([[]])
  expect(app.emitted('open')).toBeUndefined()
})

it('recognizes other x64 Codex package versions for display without labeling unrelated ChatGPT copies', async () => {
  const path = 'D:/WindowsApps/OpenAI.Codex_27.123.4567.0_x64__2p2nqsd0c76g0/app/ChatGPT.exe'
  const entries = [
    path.toUpperCase(), path.replace('27.123.4567.0', '25.1020.102.0'),
    path.replace('2p2nqsd0c76g0', 'anotherpublisher'), path.replace('x64', 'arm64'),
    path.replace('27.123.4567.0', '27.123.beta.0'), 'D:/Apps/ChatGPT.exe',
  ].map((path, index) => ({ key: String(index), path, port: null }))
  command.mockResolvedValueOnce(entries.map(({ key }) => ({ key, sample, error: null })))
  const app = open(entries)
  await app.get('#home-refresh').trigger('click')
  await flushPromises()
  const rows = app.findAll('.home-row')
  expect(rows.map(row => row.get('.quick bdi').text())).toEqual([
    'ChatGPT / Codex', 'ChatGPT / Codex', 'ChatGPT', 'ChatGPT', 'ChatGPT', 'ChatGPT',
  ])
  expect(rows.filter(row => row.text().includes('共享宿主运行中'))).toHaveLength(2)
  expect(rows[0].get('.quick').attributes('title')).toBe('保存时路径 · ' + entries[0].path)
})

it('shows only sustained recorder resource alerts and respects unavailable destinations', async () => {
  const app = open()
  const event: TrafficEvent = { at: sample.at, port: 10808, app: 'a', node: null, kind: 'cpu_high', value: 87 }
  await app.setProps({ alerts: [event, { ...event, app: 'b', kind: 'memory_growth', value: 2300 },
    { ...event, app: 'removed', kind: 'process_growth', value: 9 }, { ...event, kind: 'drift' }],
    unavailable: key => key === 'quality' || key === 'traffic',
  })
  expect(app.get('#home-resources').text()).toContain('3 项资源告警')
  expect(app.get('.resources').text()).toContain('Chat · 应用 CPU 持续偏高 · 87%')
  expect(app.get('.resources').text()).toContain('Code · 工作集持续增长 · 2300 MiB')
  expect(app.get('.resources').text()).toContain('未匹配应用 · 进程数持续增加 · 9 个进程')
  expect(app.get('.resources').text()).not.toContain('节点偏离')
  expect(command).toHaveBeenCalledExactlyOnceWith('sample_saved')
  await app.get('#home-refresh').trigger('click')
  await flushPromises()
  expect(app.get<HTMLButtonElement>('#home-resources').element.disabled).toBe(true)
  expect(app.get<HTMLButtonElement>('.home-diagnose').element.disabled).toBe(true)
  await app.setProps({ unavailable: () => false })
  await app.get('#home-resources').trigger('click')
  expect(app.emitted('navigate')).toEqual([['traffic']])
  await app.setProps({ alerts: [] })
  expect(app.text()).toContain('本次流量记录暂无资源告警')
  await app.setProps({ alerts: undefined })
  expect(app.find('.resources').exists()).toBe(false)
  expect(app.text()).not.toContain('暂无资源告警')
  expect(app.find('.summary time').exists()).toBe(true)
})

it('invalidates an in-flight sample on hide and refreshes on restore or route change', async () => {
  let finish!: (data: typeof snapshot) => void
  command.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const app = open()
  await app.setProps({ visible: false })
  expect(app.get<HTMLButtonElement>('#home-refresh').element.disabled).toBe(true)
  finish(snapshot)
  await flushPromises()
  expect(app.get('.summary').text()).toContain('尚未读取')
  expect(command).toHaveBeenCalledTimes(1)
  await app.setProps({ visible: true })
  await flushPromises()
  expect(app.get('.summary').text()).toContain('运行中 1')
  await app.setProps({ settings: { ...settings, entries: [{ ...settings.entries[0], port: 7890, endpoint: null }] } })
  await flushPromises()
  expect(app.get('.summary').text()).toContain('运行中 1')
  expect(app.get('.port-match').text()).toContain('观察到所选端口 7890')
  expect(app.get('.quick').text()).not.toContain('10808')
  expect(command).toHaveBeenCalledTimes(3)
})

it('drops a queued refresh after leaving the page and never revives old results on failure', async () => {
  let finish!: (data: typeof snapshot) => void
  command.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const app = open()
  await app.get('#home-refresh').trigger('click')
  app.unmount()
  const queued = open()
  await queued.get('#home-refresh').trigger('click')
  queued.unmount()
  finish(snapshot)
  await flushPromises()
  expect(command).toHaveBeenCalledTimes(1)
  const current = open()
  await current.get('#home-refresh').trigger('click')
  await flushPromises()
  expect(current.find('.summary time').exists()).toBe(true)
  command.mockRejectedValueOnce('access_denied')
  await current.get('#home-refresh').trigger('click')
  await flushPromises()
  expect(current.get('[role="alert"]').text()).toContain('权限不足')
  expect(current.find('.summary time').exists()).toBe(false)
  expect(current.text()).not.toContain('7890')
  await current.setProps({ settings: { ...settings, entries: [] } })
  expect(current.find('#home-refresh').exists()).toBe(false)
  expect(current.find('[role="alert"]').exists()).toBe(false)
})
