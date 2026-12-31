// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import AppOverview from './AppOverview.vue'
import type { Preferences } from './preferences'

const settings: Preferences = {
  resident: true, trayAvailable: true, warning: null, version: 2,
  entries: [
    { key: 'a', path: 'C:\\ai\\T3 Code.exe', port: 10808, endpoint: 1 },
    { key: 'b', path: 'C:\\chat\\Discord.exe', port: null },
  ],
  endpoints: [{ name: '工作', port: 10808, id: 1 }],
}
const sample = {
  at: 2000, cpuTicks: '10000000', logicalCpus: 2, workingSet: 1048576, processes: 4,
  identity: 'p', tcpConnections: 2, ports: [10809], portCounts: [[10809, 2]],
}
const snapshot = [
  { key: 'a', sample, error: null },
  { key: 'b', sample: null, error: 'saved_changed' },
]
const ready = { key: 'a', pids: [123, 124], status: 'ready', port: 10808, adapter: 't3', error: null }
const skipped = { ...ready, key: 'b', pids: [], status: 'skipped', error: 'already_running' }
const host = {
  key: 'host', port: 10808,
  path: 'C:\\Program Files\\WindowsApps\\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\\app\\ChatGPT.exe',
}
const verified = { binding: 'verified-image', path: host.path.replace('26.1218.6710.0', '27.411.1234.0') }
const preview = { plan: 91, rows: [ready, skipped] }
const read = vi.fn()
const relink = vi.fn()
const prepare = vi.fn()
const submit = vi.fn()
const cancel = vi.fn()
const change = vi.fn()
beforeEach(() => {
  vi.useFakeTimers()
  read.mockReset().mockResolvedValue(snapshot)
  relink.mockReset().mockResolvedValue(verified)
  prepare.mockReset().mockResolvedValue(preview)
  submit.mockReset().mockResolvedValue([{ ...ready, status: 'submitted' }, skipped])
  cancel.mockReset()
  change.mockReset().mockResolvedValue(true)
  mockIPC((name, payload) => {
    if (name === 'sample_saved') return read()
    if (name === 'preview_relink') return relink(payload)
    if (name === 'prepare_batch') return prepare(payload)
    if (name === 'submit_batch') return submit(payload)
    if (name === 'cancel_batch') return cancel(payload)
    throw new Error(name)
  })
})
afterEach(() => { clearMocks(); vi.useRealTimers() })
enableAutoUnmount(afterEach)
async function open(entries = settings.entries, groups?: Preferences['groups']) {
  const app = mount(AppOverview, { props: { settings: { ...settings, entries, groups }, visible: true, saving: false, change } })
  await flushPromises()
  return app
}

it('opens an empty overview without polling and points to the picker', async () => {
  const app = await open([])
  expect(read).not.toHaveBeenCalled()
  await app.get('button').trigger('click')
  expect(app.emitted('add')).toHaveLength(1)
})

it('expires a manual snapshot and only refreshes it on request', async () => {
  let finish!: (value: typeof snapshot) => void
  read.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const app = await open()
  await vi.advanceTimersByTimeAsync(30_000)
  finish(snapshot)
  await flushPromises()
  expect(app.text()).toContain('快照已过期')
  expect(app.text()).not.toContain('10809')
  expect(read).toHaveBeenCalledTimes(1)
  await app.get('#refresh-all').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('10809')
  expect(app.text()).not.toContain('快照已过期')
})

it('drops a stalled live reading and takes the next one on the regular cadence', async () => {
  const app = await open()
  let finish!: (value: typeof snapshot) => void
  read.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await app.get('#live-all').trigger('click')
  await vi.advanceTimersByTimeAsync(10_000)
  finish(snapshot)
  await flushPromises()
  expect(app.text()).toContain('采样中断')
  expect(app.text()).not.toContain('10809')
  await vi.advanceTimersByTimeAsync(4999)
  expect(read).toHaveBeenCalledTimes(2)
  await vi.advanceTimersByTimeAsync(1)
  await flushPromises()
  expect(read).toHaveBeenCalledTimes(3)
  expect(app.text()).toContain('10809')
  expect(app.text()).not.toContain('采样中断')
})

const work = { id: 2, name: 'Work', keys: ['a'] }
const chat = { id: 7, name: '聊天', keys: ['b'] }

it('offers repair only for supported apps and explains where to find the right file', async () => {
  const app = await open([...settings.entries, { key: 'other', path: 'C:\\Tools\\Other.exe', port: null }])
  const buttons = app.findAll('.relink')
  expect(buttons).toHaveLength(2)
  await buttons[0].trigger('click')
  await flushPromises()
  expect(app.get('.relink-panel').text()).toContain('Program Files')
  await app.get('#cancel-relink').trigger('click')
  await buttons[1].trigger('click')
  await flushPromises()
  expect(app.get('.relink-panel').text()).toContain('Discord.exe，不能选择 Update.exe')
})

it('reviews the new image, route, groups and shared host entry before relinking once without a launch', async () => {
  const entry = { ...host, skydive: true, endpoint: 1 }
  const app = await open([entry], [{ ...work, keys: [entry.key] }, chat])
  expect(relink).not.toHaveBeenCalled()
  await app.get('#all-apps').setValue(true)
  await app.get('.relink').trigger('click')
  await flushPromises()
  expect(relink).toHaveBeenCalledExactlyOnceWith({ key: entry.key })
  const panel = app.get('.relink-panel').text()
  expect(panel).toContain('推荐自动检测商店版')
  expect(panel).toContain('2 分钟')
  for (const detail of [entry.path, verified.path, '工作 10808', '保留组合 · Work', '保留 Skydive 入口', '只核对当前安装']) {
    expect(panel).toContain(detail)
  }
  expect(panel).not.toContain('聊天')
  expect(panel).not.toContain(verified.binding)
  expect(app.get<HTMLButtonElement>('#start-group').element.disabled).toBe(true)
  expect(app.find('#start-selected').exists()).toBe(false)
  expect(change).not.toHaveBeenCalled()
  const confirm = app.get('#confirm-relink')
  await Promise.all([confirm.trigger('click'), confirm.trigger('click')])
  await flushPromises()
  expect(change).toHaveBeenCalledExactlyOnceWith('apply_relink', { key: entry.key, binding: verified.binding })
  expect(app.emitted('applied')).toHaveLength(1)
  expect(app.get<HTMLInputElement>('#all-apps').element.checked).toBe(true)
  expect(app.find('.relink-panel').exists()).toBe(false)
  expect(app.text()).toContain('已重新关联')
  expect(prepare).not.toHaveBeenCalled()
  expect(submit).not.toHaveBeenCalled()
})

it('expires only the latest relink preview and lets the user detect again', async () => {
  const app = await open([host])
  await app.get('.relink').trigger('click')
  await flushPromises()
  await vi.advanceTimersByTimeAsync(60_000)
  await app.get('#detect-relink').trigger('click')
  await flushPromises()
  await vi.advanceTimersByTimeAsync(119_999)
  expect(app.find('#confirm-relink').exists()).toBe(true)
  await vi.advanceTimersByTimeAsync(1)
  expect(app.find('#confirm-relink').exists()).toBe(false)
  expect(app.get('.relink-panel [role="alert"]').text()).toContain('预览已过期')
  expect(change).not.toHaveBeenCalled()
  await app.get('#detect-relink').trigger('click')
  await flushPromises()
  expect(app.find('#confirm-relink').exists()).toBe(true)
  expect(app.text()).not.toContain('预览已过期')
})

it('discards an earlier match on picker cancellation and uses only the manually verified identity', async () => {
  const manual = { path: 'D:\\Discord\\app-1.0.9999\\Discord.exe', binding: 'manual' }
  relink.mockResolvedValueOnce({ ...manual, binding: 'auto' }).mockResolvedValueOnce(null).mockResolvedValueOnce(manual)
  const app = await open()
  await app.findAll('.relink')[1].trigger('click')
  await flushPromises()
  expect(app.find('#confirm-relink').exists()).toBe(true)
  await app.get('#pick-relink').trigger('click')
  await flushPromises()
  expect(relink).toHaveBeenLastCalledWith({ key: 'b', manual: true })
  expect(app.find('#confirm-relink').exists()).toBe(false)
  expect(app.get('.relink-panel').text()).toContain('已取消选择')
  expect(change).not.toHaveBeenCalled()
  await app.get('#pick-relink').trigger('click')
  await flushPromises()
  expect(app.get('.relink-panel').text()).toContain(manual.path)
  change.mockResolvedValueOnce(false)
  await app.get('#confirm-relink').trigger('click')
  await flushPromises()
  expect(change).toHaveBeenCalledExactlyOnceWith('apply_relink', { key: 'b', binding: 'manual' })
  expect(app.find('#confirm-relink').exists()).toBe(false)
  expect(app.emitted('applied')).toBeUndefined()
  await app.get('#cancel-relink').trigger('click')
  expect(app.find('.relink-panel').exists()).toBe(false)
})

it.each([
  ['relink_unsupported', '不支持重新关联'], ['relink_incompatible', '不能跳过核验'],
  ['upgrade_conflict', '重复预设'], ['saved_changed', '重新关联'],
])('explains %s and requires a fresh successful preview', async (error, hint) => {
  relink.mockRejectedValueOnce(error)
  const app = await open([host])
  await app.get('.relink').trigger('click')
  await flushPromises()
  expect(app.get('.relink-panel [role="alert"]').text()).toContain(hint)
  expect(app.find('#confirm-relink').exists()).toBe(false)
  await app.get('#detect-relink').trigger('click')
  await flushPromises()
  expect(app.find('#confirm-relink').exists()).toBe(true)
  await app.get('#cancel-relink').trigger('click')
  expect(change).not.toHaveBeenCalled()
  expect(prepare).not.toHaveBeenCalled()
  expect(submit).not.toHaveBeenCalled()
})

it('drops a late relink preview after hiding and closes a reviewed candidate on settings changes', async () => {
  let finish!: (result: typeof verified) => void
  relink.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
  const app = await open([host])
  const button = app.get('.relink')
  await Promise.all([button.trigger('click'), button.trigger('click')])
  expect(relink).toHaveBeenCalledTimes(1)
  expect(app.get<HTMLButtonElement>('#pick-relink').element.disabled).toBe(true)
  await app.setProps({ visible: false })
  await app.setProps({ visible: true })
  finish(verified)
  await flushPromises()
  expect(app.find('.relink-panel').exists()).toBe(false)
  expect(app.emitted('busy')).toEqual([[true], [false]])
  await button.trigger('click')
  await flushPromises()
  expect(app.find('#confirm-relink').exists()).toBe(true)
  await app.setProps({ settings: { ...settings, entries: [{ ...host, port: 10918 }] } })
  expect(app.find('.relink-panel').exists()).toBe(false)
  expect(change).not.toHaveBeenCalled()
})

it('saves a named group from the current selection and validates names and members before saving', async () => {
  const app = await open(settings.entries, [work])
  expect(app.get<HTMLButtonElement>('#add-group').element.disabled).toBe(true)
  await app.get('#all-apps').setValue(true)
  await app.get('#add-group').trigger('click')
  expect(app.find('#start-selected').exists()).toBe(false)
  for (const invalid of [' ', 'a'.repeat(33), 'http://example', 'user@host', 'a\u202eb', ' wOrK ', '-_']) {
    await app.get('#group-name').setValue(invalid)
    expect(app.get<HTMLButtonElement>('#save-group').element.disabled).toBe(true)
    await app.get('form').trigger('submit')
  }
  await app.get('#group-name').setValue(' 工作 1 ')
  await app.get('#all-apps').setValue(false)
  await app.get('form').trigger('submit')
  expect(change).not.toHaveBeenCalled()
  await app.get('input[value="b"]').setValue(true)
  await app.get('form').trigger('submit')
  expect(change).toHaveBeenCalledExactlyOnceWith('save_group', { previous: null, name: '工作 1', keys: ['b'] })
  expect(prepare).not.toHaveBeenCalled()
})

it('restores the old checklist on cancel and edits a group by its original snapshot even at the group limit', async () => {
  const groups = [work, ...Array.from({ length: 11 }, (_, i) => ({ id: i + 10, name: '组合 ' + i, keys: ['b'] }))]
  const app = await open(settings.entries, groups)
  const a = app.get<HTMLInputElement>('input[value="a"]')
  const b = app.get<HTMLInputElement>('input[value="b"]')
  await b.setValue(true)
  expect(app.get<HTMLButtonElement>('#add-group').element.disabled).toBe(true)
  await app.get('#edit-group').trigger('click')
  expect(a.element.checked).toBe(true)
  expect(b.element.checked).toBe(false)
  expect(app.get<HTMLButtonElement>('#save-group').element.disabled).toBe(true)
  await app.get('#cancel-group').trigger('click')
  expect(a.element.checked).toBe(false)
  expect(b.element.checked).toBe(true)
  await app.get('#edit-group').trigger('click')
  await app.get('#group-name').setValue('办公')
  await b.setValue(true)
  change.mockResolvedValueOnce(false)
  await app.get('form').trigger('submit')
  await flushPromises()
  expect(change).toHaveBeenCalledExactlyOnceWith('save_group', { previous: work, name: '办公', keys: ['a', 'b'] })
  expect(app.get<HTMLInputElement>('#group-name').element.value).toBe('办公')
  expect(work.keys).toEqual(['a'])
})

it('removes only the chosen group after confirmation', async () => {
  const app = await open(settings.entries, [work, chat])
  await app.get('#group-picker').setValue('7')
  await app.get('#remove-group').trigger('click')
  expect(app.get('.groups').text()).toContain('聊天')
  await app.get('#cancel-group').trigger('click')
  expect(change).not.toHaveBeenCalled()
  await app.get('#remove-group').trigger('click')
  await app.get('#confirm-remove-group').trigger('click')
  expect(change).toHaveBeenCalledExactlyOnceWith('remove_group', { group: chat })
  expect(prepare).not.toHaveBeenCalled()
})

it('loads members without launching and previews only the chosen group, ignoring unrelated checks', async () => {
  const app = await open(settings.entries, [work, chat])
  await app.get('#choose-group').trigger('click')
  expect(app.get<HTMLInputElement>('input[value="a"]').element.checked).toBe(true)
  expect(prepare).not.toHaveBeenCalled()
  await app.get('#group-picker').setValue('7')
  prepare.mockResolvedValueOnce({ plan: 105, rows: [skipped] })
  await app.get('#start-group').trigger('click')
  await flushPromises()
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ keys: ['b'], action: 'start' })
  expect(app.get('.report').text()).toContain('聊天')
  expect(app.get('.report').text()).toContain('已有实例')
  expect(app.get<HTMLInputElement>('input[value="a"]').element.checked).toBe(false)
  expect(app.get<HTMLInputElement>('input[value="b"]').element.checked).toBe(true)
  for (const id of ['add-group', 'choose-group', 'start-group', 'edit-group', 'remove-group']) {
    expect(app.get<HTMLButtonElement>('#' + id).element.disabled).toBe(true)
  }
  expect(app.find('#confirm-batch').exists()).toBe(false)
  expect(submit).not.toHaveBeenCalled()
})

it('keeps the saved port distinct from observed ports and handles errors per app', async () => {
  const app = await open()
  expect(app.text()).toContain('工作 10808')
  expect(app.text()).toContain('10809')
  expect(app.text()).toContain('1.0 MiB')
  expect(app.text()).toContain('移位')
  expect(app.get<HTMLButtonElement>('#start-selected').element.disabled).toBe(true)
  await vi.advanceTimersByTimeAsync(20000)
  expect(read).toHaveBeenCalledTimes(1)
  await app.get('.open').trigger('click')
  expect(app.emitted('open')).toEqual([[settings.entries[0]]])
})

it('shares a serial sample loop, discards late responses and stays paused on restore', async () => {
  const app = await open()
  let resolve!: (data: unknown) => void
  read.mockImplementationOnce(() => new Promise(done => { resolve = done }))
  await app.get('#live-all').trigger('click')
  await vi.advanceTimersByTimeAsync(20000)
  expect(read).toHaveBeenCalledTimes(2)
  await app.setProps({ visible: false })
  resolve([{ key: 'a', sample: { ...sample, ports: [55555] } }])
  await flushPromises()
  await app.setProps({ visible: true })
  await vi.advanceTimersByTimeAsync(20000)
  expect(app.text()).not.toContain('55555')
  expect(read).toHaveBeenCalledTimes(3)
  await app.get('#live-all').trigger('click')
  await flushPromises()
  read.mockResolvedValueOnce([{ key: 'a', sample: { ...sample, at: 7000, cpuTicks: '20000000' } }])
  await vi.advanceTimersByTimeAsync(5000)
  expect(app.text()).toContain('10.0%')
  await app.get('#live-all').trigger('click')
  await vi.advanceTimersByTimeAsync(20000)
  expect(read).toHaveBeenCalledTimes(5)
})

it('submits only a native plan, once, after listing ready and skipped entries', async () => {
  const app = await open()
  await app.get('#all-apps').setValue(true)
  await app.get('#start-selected').trigger('click')
  await flushPromises()
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ keys: ['a', 'b'], action: 'start' })
  expect(submit).not.toHaveBeenCalled()
  expect(app.get('.report').text()).toContain('已有实例')
  expect(app.get('.report').text()).toContain('C:\\ai\\T3 Code.exe')
  const button = app.get('#confirm-batch')
  expect(button.text()).toContain('1 个应用')
  await Promise.all([button.trigger('click'), button.trigger('click')])
  await flushPromises()
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 91 })
  expect(app.text()).toContain('已提交启动')
  expect(app.emitted('applied')).toHaveLength(1)
  expect(app.get<HTMLInputElement>('#all-apps').element.checked).toBe(false)
})

it.each([null, 10808])('reviews one shared host with port %s before a Codex cold start', async port => {
  const row = { ...ready, key: host.key, adapter: 'codex', pids: [], port }
  prepare.mockResolvedValueOnce({ plan: 92, rows: [row] })
  submit.mockResolvedValueOnce([{ ...row, status: 'submitted' }])
  const app = await open([{ ...host, port }])
  expect(app.get('.open').text()).toContain('ChatGPT / Codex')
  expect(app.get('.open').attributes('title')).toBe('保存时路径 · ' + host.path)
  await app.get('#all-apps').setValue(true)
  await app.get('#start-selected').trigger('click')
  await flushPromises()
  const report = app.get('.report').text()
  expect(report).toContain('保存时路径 · ' + host.path)
  expect(report).toContain('ChatGPT / Codex 与 Skydive 共享宿主')
  expect(report).toContain('不会打开 Skydive')
  expect(report).toContain('未验证模型请求')
  expect(report.includes('NODE_USE_ENV_PROXY')).toBe(!!port)
  expect(report.includes('--proxy-server')).toBe(!!port)
  expect(report).toContain(port ? '127.0.0.1:10808' : '沿用原设置')
  expect(submit).not.toHaveBeenCalled()
  await app.get('#confirm-batch').trigger('click')
  await flushPromises()
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 92 })
  expect(app.get('.report').text()).toContain('已提交启动')
})

it.each([null, 10808])('identifies Skydive in the group preview and receipt for port %s', async port => {
  const row = { ...ready, key: host.key, adapter: 'codex', skydive: true, path: verified.path, pids: [], port }
  prepare.mockResolvedValueOnce({ plan: 94, rows: [row] })
  submit.mockResolvedValueOnce([{ ...row, status: 'submitted' }])
  const entry = { ...host, port, skydive: true }
  const app = await open([entry], [{ id: 5, name: '日常', keys: [host.key] }])
  expect(app.get('.open').text()).toContain('Skydive')
  await app.get('.open').trigger('click')
  expect(app.emitted('open')).toEqual([[entry]])
  await app.get('#start-group').trigger('click')
  await flushPromises()
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ keys: [host.key], action: 'start' })
  expect(submit).not.toHaveBeenCalled()
  const report = app.get('.report').text()
  expect(report).toContain('Skydive 入口')
  expect(report).toContain(verified.path)
  expect(report).not.toContain(host.path)
  expect(app.get<HTMLButtonElement>('.relink').element.disabled).toBe(true)
  expect(report).toContain('--open-skydive')
  expect(report).not.toContain('不会打开 Skydive')
  expect(report.includes('--proxy-server')).toBe(!!port)
  expect(report.includes('NODE_USE_ENV_PROXY')).toBe(!!port)
  await app.get('#confirm-batch').trigger('click')
  await flushPromises()
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 94 })
  await app.setProps({ settings: { ...settings, entries: [host] } })
  expect(app.get('.open').text()).toContain('ChatGPT / Codex')
  expect(app.get('.report').text()).toContain('Skydive 入口')
  expect(app.get('.report').text()).toContain(verified.path)
  expect(app.get('.report').text()).toContain('--open-skydive')
  expect(app.get('.report').text()).toContain('已提交启动')
})

it.each([
  ['stop', 'stop_unsupported', '仅可结束已核实'],
  ['start', 'codex_busy', '不会唤起'],
  ['start', 'codex_pending', '等待转交'],
])('never offers to submit a shared host skipped for %s with %s', async (action, error, message) => {
  prepare.mockResolvedValueOnce({ plan: 93, rows: [{ ...skipped, key: host.key, adapter: 'codex', error }] })
  const app = await open([host])
  await app.get('#all-apps').setValue(true)
  await app.get('#' + action + '-selected').trigger('click')
  await flushPromises()
  expect(app.get('.report').text()).toContain(message)
  expect(app.get('.report').text()).toContain('共享宿主')
  expect(app.find('#confirm-batch').exists()).toBe(false)
  expect(submit).not.toHaveBeenCalled()
})

it('shows stop risks without proxy details and expires without closing anything', async () => {
  const app = await open()
  await app.get('#all-apps').setValue(true)
  await app.get('#stop-selected').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('通话')
  expect(app.text()).toContain('123、124')
  expect(app.text()).not.toContain('NODE_USE_ENV_PROXY')
  expect(app.get('.report').text()).not.toContain('沿用原设置')
  await vi.advanceTimersByTimeAsync(120000)
  expect(cancel).toHaveBeenCalledExactlyOnceWith({ plan: 91 })
  expect(app.find('#confirm-batch').exists()).toBe(false)
  expect(submit).not.toHaveBeenCalled()
})

it('discards even a late preflight if the window was hidden and restored', async () => {
  let resolve!: (data: unknown) => void
  prepare.mockImplementationOnce(() => new Promise(done => { resolve = done }))
  const app = await open()
  await app.get('#all-apps').setValue(true)
  await app.get('#stop-selected').trigger('click')
  await app.setProps({ visible: false })
  await app.setProps({ visible: true })
  resolve(preview)
  await flushPromises()
  expect(cancel).toHaveBeenCalledExactlyOnceWith({ plan: 91 })
  expect(app.find('#confirm-batch').exists()).toBe(false)
  expect(submit).not.toHaveBeenCalled()
})

it('omits confirmation if every app was skipped', async () => {
  prepare.mockResolvedValueOnce({ plan: 11, rows: [skipped] })
  const app = await open()
  await app.get('#all-apps').setValue(true)
  await app.get('#start-selected').trigger('click')
  await flushPromises()
  expect(app.find('#confirm-batch').exists()).toBe(false)
  await app.get('#dismiss-batch').trigger('click')
  expect(cancel).toHaveBeenCalledExactlyOnceWith({ plan: 11 })
})

it('reports a successful normal exit without preparing another launch or escalating', async () => {
  const app = await open()
  submit.mockResolvedValueOnce([{ ...ready, status: 'closed', port: null }])
  await app.get('#all-apps').setValue(true)
  await app.get('#stop-selected').trigger('click')
  await flushPromises()
  await app.get('#confirm-batch').trigger('click')
  await flushPromises()
  await vi.advanceTimersByTimeAsync(120000)
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ keys: ['a', 'b'], action: 'stop' })
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 91 })
  expect(app.get('.outcome strong').text()).toBe('已退出')
  expect(app.get('.report').text()).not.toContain('代理')
  expect(read).toHaveBeenCalledTimes(2)
})

it.each([
  ['stop_cancelled', '已取消结束'], [new Error('IPC'), '结束结果不明'],
])('does not retry an interrupted or cancelled stop', async (error, text) => {
  submit.mockRejectedValueOnce(error)
  const app = await open()
  await app.get('#all-apps').setValue(true)
  await app.get('#stop-selected').trigger('click')
  await flushPromises()
  await app.get('#confirm-batch').trigger('click')
  await flushPromises()
  await vi.advanceTimersByTimeAsync(120000)
  expect(app.text()).toContain(text)
  expect(!!app.emitted('applied')).toBe(error !== 'stop_cancelled')
  expect(submit).toHaveBeenCalledTimes(1)
  expect(app.find('#confirm-batch').exists()).toBe(false)
})
