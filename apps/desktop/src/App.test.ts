// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { emit } from '@tauri-apps/api/event'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import App from './App.vue'
import type { Kind, Plan, Report, Target } from './session'

const defaultArg = '--proxy-server=http://127.0.0.1:10808'
const preview = vi.fn()
const check = vi.fn()
const select = vi.fn()
const prepare = vi.fn()
const submit = vi.fn()
const inspect = vi.fn()
const preferences = vi.fn()
const relink = vi.fn()
const save = vi.fn()
const remove = vi.fn()
const pin = vi.fn()
const sample = vi.fn()
const hide = vi.fn()
const scheduleStatus = vi.fn()
const scheduleChange = vi.fn()
const empty = { version: 1, entries: [], resident: true, trayAvailable: true, warning: null }
const file: Target = {
  id: 11, path: 'C:\\中文 目录\\应用.exe', name: '应用.exe',
  readOnly: false, running: false, supportsProxy: false, discordProxy: false,
  t3Proxy: false, telegram: false,
}
const demo = { ...file, id: 12, path: 'C:\\test.exe', name: '内置验证程序', supportsProxy: true }
const discord = {
  ...file, id: 13, name: 'Discord.exe', path: 'C:\\Discord\\app-1.0.9275\\Discord.exe',
  supportsProxy: true, discordProxy: true,
}
const t3 = {
  ...file, id: 14, name: 'T3 Code (Beta)', path: 'C:\\Programs\\t3code\\T3 Code (Beta).exe',
  supportsProxy: true, t3Proxy: true,
}
const telegram = {
  ...file, id: 15, name: 'Telegram Desktop', path: 'C:\\Telegram Desktop\\Telegram.exe',
  telegram: true,
}
const codex = {
  ...file, id: 16, name: 'ChatGPT.exe', binding: 'host', supportsProxy: true, codexProxy: true,
  path: 'C:\\Program Files\\WindowsApps\\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\\app\\ChatGPT.exe',
}
const running = { ...file, running: true, readOnly: true }
const observation: Report = {
  at: 1700000000000, request: 'skipped', probe: 'skipped', error: null,
  snapshot: {
    tcp: true,
    processes: [
      { pid: 10, started: '123', ports: [10000] },
      { pid: 11, started: '125', ports: [10001, 10000] },
    ],
  },
}

beforeEach(() => {
  vi.stubGlobal('isTauri', true)
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0')
  preview.mockReset().mockResolvedValue([defaultArg])
  check.mockReset().mockResolvedValue(true)
  select.mockReset().mockImplementation(({ kind }) =>
    kind === 'demo' ? demo : kind === 'file' ? file : running)
  let id = 20
  prepare.mockReset().mockImplementation(({ id: targetId, port }): Plan => {
    const proxy = port ? 'http://127.0.0.1:' + port : null
    return {
      plan: id++, args: proxy ? ['--proxy-server=' + proxy] : [],
      allProxy: targetId === discord.id ? proxy : null,
      t3Endpoint: targetId === t3.id ? proxy : null,
      codexEndpoint: targetId === codex.id ? proxy : null,
    }
  })
  submit.mockReset().mockResolvedValue({ ...observation, request: 'submitted' })
  inspect.mockReset().mockResolvedValue(observation)
  preferences.mockReset().mockResolvedValue(empty)
  relink.mockReset()
  save.mockReset().mockResolvedValue(empty)
  remove.mockReset().mockResolvedValue(empty)
  pin.mockReset().mockResolvedValue(empty)
  sample.mockReset().mockRejectedValue('check_failed')
  hide.mockReset().mockResolvedValue(null)
  scheduleStatus.mockReset().mockResolvedValue(null)
  scheduleChange.mockReset().mockResolvedValue(null)
  mockIPC((command, args) => {
    if (command === 'chrome_schedule_status') return scheduleStatus()
    if (command === 'chrome_schedule') return scheduleChange(args)
    if (command === 'read_preferences') return preferences()
    if (command === 'preview_relink') return relink(args)
    if (command === 'apply_relink') return save(args)
    if (command === 'quality_status') return { revision: 0, current: null }
    if (command === 'traffic_status') return { revision: 0, running: false, stopping: false }
    if (command === 'save_endpoint') return save(args)
    if (command === 'set_resident') return pin(args)
    if (command === 'save_preference') return save(args)
    if (command === 'remove_preference') return remove(args)
    if (command === 'select_saved') return select(args)
    if (command === 'sample_target' || command === 'sample_saved') return sample(args)
    if (command === 'hide_to_tray') return hide()
    if (command === 'preview_chromium') return preview(args)
    if (command === 'check_port') return check(args)
    if (command === 'select_target') return select(args)
    if (command === 'prepare_launch') return prepare(args)
    if (command === 'submit_launch') return submit(args)
    if (command === 'inspect_target') return inspect(args)
    throw new Error(`Unexpected command: ${command}`)
  }, { shouldMockEvents: true })
})
afterEach(() => {
  clearMocks()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})
// Vitest runs afterEach hooks in reverse order. Unmount while the mocked
// event plugin is still installed, so every component can unsubscribe.
enableAutoUnmount(afterEach)

it('opens on the dashboard without discovery, preserves guide steps and remembers dismissal', async () => {
  localStorage.removeItem('laprashift.guide.v1')
  const app = mount(App)
  await flushPromises()
  expect(app.get('#home-page').attributes('aria-pressed')).toBe('true')
  expect(app.get('#page-title').text()).toBe('首页')
  await app.get('#start-guide').trigger('click')
  await app.get('#setup-next').trigger('click')
  await app.get('#setup-launch').trigger('click')
  expect(app.get('#launch-page').attributes('aria-pressed')).toBe('true')
  await app.get('#resume-guide').trigger('click')
  expect(app.get('#setup-launch').isVisible()).toBe(true)
  await app.get('#setup-skip').trigger('click')
  expect(app.find('#start-guide').exists()).toBe(false)
  expect(check).not.toHaveBeenCalled()
  expect(select).not.toHaveBeenCalled()
  app.unmount()
  const reopened = mount(App)
  await flushPromises()
  expect(reopened.find('#start-guide').exists()).toBe(false)
  await reopened.get('#settings-page').trigger('click')
  await reopened.get('#reopen-guide').trigger('click')
  expect(reopened.get('#setup-detect').isVisible()).toBe(true)
  localStorage.removeItem('laprashift.guide.v1')
})

it('moves keyboard focus to the application picker when skipping the welcome prompt', async () => {
  localStorage.removeItem('laprashift.guide.v1')
  try {
    const app = mount(App, { attachTo: document.body })
    const skip = app.get<HTMLButtonElement>('#skip-guide')
    skip.element.focus()
    await skip.trigger('click')
    await flushPromises()
    const choose = app.get('.dashboard .links .primary')
    expect(choose.text()).toContain('选择应用')
    expect(document.activeElement).toBe(choose.element)
    expect(select).not.toHaveBeenCalled()
  } finally {
    localStorage.removeItem('laprashift.guide.v1')
  }
})

it('opens a dashboard favorite for review without submitting a launch', async () => {
  const entry = { key: 'test', port: 10808, path: discord.path }
  preferences.mockResolvedValueOnce({ ...empty, entries: [entry] })
  select.mockResolvedValueOnce({ ...discord, binding: 'test' })
  const app = mount(App)
  await flushPromises()
  expect(app.get('.dashboard .quick').text()).toContain('10808')
  await app.get('.dashboard .quick').trigger('click')
  await flushPromises()
  expect(select).toHaveBeenCalledExactlyOnceWith({ key: 'test' })
  expect(app.get('#launch-page').attributes('aria-pressed')).toBe('true')
  expect(submit).not.toHaveBeenCalled()
})

it('clears an earlier draft when reselecting a changed favorite from the dashboard', async () => {
  const entry = { key: 'old', path: discord.path, port: 10808 }
  preferences.mockResolvedValueOnce({ ...empty, entries: [entry] })
  sample.mockResolvedValueOnce([{ key: 'old', error: 'saved_changed', sample: null }])
  const app = mount(App)
  await flushPromises()
  await app.get('#launch-page').trigger('click')
  await app.get('#t3').trigger('click')
  await flushPromises()
  expect(app.find('.identity').exists()).toBe(true)
  await app.get('#home-page').trigger('click')
  await app.get('#home-refresh').trigger('click')
  await flushPromises()
  await app.get('.dashboard .quick').trigger('click')
  expect(app.get('#page-title').text()).toBe('启动与检查')
  expect(app.find('.identity').exists()).toBe(false)
  expect(app.get('.workspace [role="alert"]').text()).toContain('已移位')
  expect(select).toHaveBeenCalledTimes(1)
  expect(submit).not.toHaveBeenCalled()
})

it('keeps the shared-host choice when opening quality from a dashboard snapshot', async () => {
  const entry = { key: 'shared', skydive: true, path: codex.path, port: 10809 }
  preferences.mockResolvedValueOnce({ ...empty, entries: [entry] })
  sample.mockResolvedValueOnce([{ key: entry.key, error: null, sample: {
    at: 1700000000000, processes: 1, ports: [], tcpConnections: 0, workingSet: 1000,
  } }])
  const app = mount(App)
  await flushPromises()
  await app.get('#home-refresh').trigger('click')
  await flushPromises()
  await app.get('.home-diagnose').trigger('click')
  const selected = app.get<HTMLSelectElement>('.compare select').element
  expect(selected.value).toBe(entry.key)
  expect(selected.selectedOptions[0].text).toContain('Skydive')
  expect(selected.selectedOptions[0].text).toContain('保存时路径')
  expect(app.get<HTMLInputElement>('#quality-port').element.value).toBe('10809')
  expect(check).not.toHaveBeenCalled()
})

it('treats a hidden native window as paused while waiting for the visibility event', async () => {
  scheduleStatus.mockRejectedValueOnce('hidden')
  const app = mount(App)
  await flushPromises()
  expect(app.find('.quality-notice').exists()).toBe(false)
  await emit('launcher-visibility', false)
  await flushPromises()
  scheduleStatus.mockRejectedValueOnce('unavailable')
  await emit('launcher-visibility', true)
  await flushPromises()
  expect(app.text()).toContain('定时整理状态未知')
})

it('stops only the current schedule and does not poll hidden windows or idle pages', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  try {
    scheduleStatus.mockResolvedValueOnce(5).mockResolvedValueOnce(6)
    const app = mount(App)
    await flushPromises()
    await app.get('#launch-page').trigger('click')
    await emit('launcher-visibility', false)
    await flushPromises()
    await vi.advanceTimersByTimeAsync(65_000)
    expect(scheduleStatus).toHaveBeenCalledTimes(1)
    await emit('launcher-visibility', true)
    await flushPromises()
    await app.get('#stop-schedule-background').trigger('click')
    await flushPromises()
    expect(scheduleChange).toHaveBeenCalledExactlyOnceWith({ change: { kind: 'stop', token: 6 } })
    expect(app.find('#stop-schedule-background').exists()).toBe(false)
    scheduleStatus.mockClear()
    await vi.advanceTimersByTimeAsync(65_000)
    expect(scheduleStatus).not.toHaveBeenCalled()
  } finally { vi.useRealTimers() }
})

it('changes next launch while leaving a running app and its observation untouched', async () => {
  const entry = { key: 'match', path: discord.path, port: 10809 }
  select.mockResolvedValueOnce({ ...discord, running: true, binding: entry.key })
  save.mockResolvedValueOnce({ ...empty, entries: [entry] })
  const app = await choose('discord')
  await app.get('#inspect').trigger('click')
  await flushPromises()
  await app.get('#preferences').trigger('click')
  await app.get('.next select').setValue('true')
  await app.get('#next-port').setValue('0')
  expect(app.get<HTMLButtonElement>('#save-next').element.disabled).toBe(true)
  await app.get('#next-port').setValue('10809')
  await app.get('.next form').trigger('submit')
  await flushPromises()
  expect(save).toHaveBeenCalledExactlyOnceWith({ id: discord.id, port: 10809 })
  expect(app.get('#preferences').text()).toContain('10809')
  expect(app.get('.diagnostics').text()).toContain('10001')
  expect(inspect).toHaveBeenCalledTimes(1)
  for (const fn of [prepare, submit, check, sample]) expect(fn).not.toHaveBeenCalled()
})

it('loads a matching saved route only after selection and removes it on confirmation', async () => {
  const entry = { key: 'one', path: t3.path, port: 10918 }
  preferences.mockResolvedValueOnce({ ...empty, entries: [entry] })
  select.mockResolvedValueOnce({ ...t3, binding: 'one' })
  const app = mount(App)
  await flushPromises()
  expect(prepare).not.toHaveBeenCalled()
  await app.get('.favorite button').trigger('click')
  await flushPromises()
  expect(select).toHaveBeenCalledExactlyOnceWith({ key: 'one' })
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: t3.id, port: 10918 })
  expect(app.get<HTMLInputElement>('#port').element.value).toBe('10918')
  await app.get('[aria-label="移除启动偏好"]').trigger('click')
  expect(remove).not.toHaveBeenCalled()
  await app.get('.confirm button').trigger('click')
  await flushPromises()
  expect(remove).toHaveBeenCalledExactlyOnceWith({ key: 'one' })
  expect(app.find('.favorite').exists()).toBe(false)
  expect(submit).not.toHaveBeenCalled()
})

it('does not apply a saved port to a replaced file or a stale selection', async () => {
  preferences.mockResolvedValueOnce({ ...empty, entries: [{ key: 'old', path: discord.path, port: 10918 }] })
  select.mockResolvedValueOnce({ ...discord, binding: 'new' }).mockRejectedValueOnce('saved_changed')
  const app = await choose('discord')
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: discord.id, port: null })
  await app.get('.favorite button').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('重新选择')
  expect(app.find('#launch').exists()).toBe(false)
})

it('keeps the saved endpoint after the native selector verifies a newer Discord path under the same key', async () => {
  const entry = { key: 'stable', path: discord.path, port: 10918, endpoint: 4 }
  const updated = { ...discord, path: discord.path.replace('1.0.9275', '1.0.9999'), binding: entry.key }
  preferences.mockResolvedValueOnce({ ...empty, entries: [entry], endpoints: [{ id: 4, name: '日常', port: 10918 }] })
  select.mockResolvedValueOnce(updated)
  const app = mount(App)
  await flushPromises()
  await app.get('.dashboard .quick').trigger('click')
  await flushPromises()
  expect(select).toHaveBeenCalledExactlyOnceWith({ key: entry.key })
  expect(app.get('.path').text()).toBe(updated.path)
  expect(app.get('.identity').text()).not.toContain('1.0.9275')
  expect(app.get('.favorite button').attributes('title')).toBe('保存时路径 · ' + entry.path)
  expect(app.get('#preferences').text()).toContain('日常 10918')
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: updated.id, port: 10918 })
  expect(save).not.toHaveBeenCalled()
  expect(submit).not.toHaveBeenCalled()
})

it('explains a duplicate preset conflict and shows the exact path and affected groups before removal', async () => {
  const first = { key: 'old', path: discord.path, port: 10808 }
  const second = { key: 'new', path: discord.path.replace('9275', '9276'), port: 10809 }
  preferences.mockResolvedValueOnce({ ...empty, entries: [first, second], groups: [{ id: 1, name: '办公', keys: [first.key] }] })
  select.mockRejectedValueOnce('upgrade_conflict')
  const app = await choose('discord')
  const notice = app.get('.workspace [role="alert"]').text()
  expect(notice).toContain('重复预设')
  expect(notice).toContain('已保存')
  expect(app.find('.identity').exists()).toBe(false)
  await app.get('[aria-label="移除启动偏好"]').trigger('click')
  expect(app.get('.confirm').text()).toContain(first.path)
  expect(app.get('.confirm').text()).toContain('办公')
  expect(app.get('.confirm').text()).not.toContain(second.path)
  for (const fn of [remove, save, prepare, submit]) expect(fn).not.toHaveBeenCalled()
})

it('refreshes a relinked favorite and invalidates the previous launch draft without submitting it', async () => {
  const entry = { key: 'host', path: codex.path, port: 10809 }
  const current = { path: entry.path.replace('26.1218.6710.0', '27.103.1234.0'), binding: 'current-image' }
  preferences.mockResolvedValueOnce({ ...empty, entries: [entry] })
  select.mockResolvedValueOnce(codex)
  sample.mockResolvedValue([])
  relink.mockResolvedValueOnce(current)
  save.mockResolvedValueOnce({ ...empty, entries: [{ ...entry, path: current.path }] })
  const app = await choose('codex')
  expect(app.get('.identity').text()).toContain(entry.path)
  await app.get('#overview').trigger('click')
  await flushPromises()
  await app.get('.relink').trigger('click')
  await flushPromises()
  expect(relink).toHaveBeenCalledExactlyOnceWith({ key: entry.key })
  expect(save).not.toHaveBeenCalled()
  await app.get('#confirm-relink').trigger('click')
  await flushPromises()
  expect(save).toHaveBeenCalledExactlyOnceWith({ key: entry.key, binding: current.binding })
  expect(app.get('.overview').text()).toContain('已重新关联')
  expect(app.get('.open').attributes('title')).toContain(current.path)
  expect(sample).toHaveBeenCalledTimes(2)
  await app.get('#launch-page').trigger('click')
  expect(app.find('.identity').exists()).toBe(false)
  expect(app.get('.favorite button').attributes('title')).toContain(current.path)
  expect(app.get('.favorite button').text()).toContain('10809')
  expect(prepare).toHaveBeenCalledTimes(1)
  expect(submit).not.toHaveBeenCalled()
})

it('leaves the launch draft intact when monitoring pauses on hide and restore', async () => {
  select.mockResolvedValueOnce({ ...discord, binding: 'match' })
  const app = await choose('discord')
  await app.get('input[value="http"]').setValue()
  await app.get('#port').setValue('19080')
  await flushPromises()
  expect(sample).not.toHaveBeenCalled()
  await app.get('#monitor').trigger('click')
  await flushPromises()
  expect(sample).toHaveBeenCalledExactlyOnceWith({ id: discord.id })
  await app.get('#hide').trigger('click')
  expect(hide).toHaveBeenCalledTimes(1)
  await emit('launcher-visibility', false)
  await flushPromises()
  await emit('launcher-visibility', true)
  await flushPromises()
  expect(app.get('.monitor').text()).toContain('已暂停')
  await app.get('#monitor').trigger('click')
  expect(app.get<HTMLInputElement>('#port').element.value).toBe('19080')
  expect(sample).toHaveBeenCalledTimes(1)
})

it('keeps the resident preference on disk failure and offers no startup action', async () => {
  pin.mockRejectedValueOnce('settings_write')
  const app = mount(App)
  await flushPromises()
  const toggle = app.get<HTMLInputElement>('#resident')
  await toggle.setValue(false)
  await flushPromises()
  expect(pin).toHaveBeenCalledExactlyOnceWith({ enabled: false })
  expect(app.text()).toContain('无法写入')
  expect(toggle.element.checked).toBe(true)
  expect(app.findAll('input[type="checkbox"]')).toHaveLength(1)
})

async function openPortTool() {
  const app = mount(App)
  await app.get('input[value="http"]').setValue()
  await flushPromises()
  return app
}

async function choose(kind: Kind) {
  const app = mount(App)
  await app.get('#' + kind).trigger('click')
  await flushPromises()
  return app
}

it('updates a bound preview only after confirming the affected paths', async () => {
  const endpoint = { id: 4, name: '工作', port: 10808 }
  const entry = { key: 'bound', endpoint: 4, path: discord.path, port: 10808 }
  preferences.mockResolvedValueOnce({ ...empty, version: 2, entries: [entry], endpoints: [endpoint] })
  select.mockResolvedValueOnce({ ...discord, binding: 'bound' })
  const app = await choose('discord')
  await app.get('#endpoint-page').trigger('click')
  await app.get('.endpoints .edit').trigger('click')
  await app.get('#endpoint-port').setValue('18900')
  await app.get('.endpoints form').trigger('submit')
  expect(app.get('.endpoints').text()).toContain(discord.path)
  expect(save).not.toHaveBeenCalled()
  save.mockResolvedValueOnce({ ...empty, version: 2, entries: [{ ...entry, port: 18900 }], endpoints: [{ ...endpoint, port: 18900 }] })
  await app.get('.endpoints .primary').trigger('click')
  await flushPromises()
  await app.get('#launch-page').trigger('click')
  expect(prepare).toHaveBeenLastCalledWith({ id: discord.id, port: 18900 })
  expect(app.get('.favorite').text()).toContain('工作 18900')
  expect(app.get('footer').text()).not.toContain('10808')
  expect(submit).not.toHaveBeenCalled()
})

it('passes a named route ID alongside the reviewed port without starting the app', async () => {
  const endpoint = { id: 4, name: '工作', port: 12080 }
  preferences.mockResolvedValueOnce({ ...empty, version: 2, endpoints: [endpoint] })
  select.mockResolvedValueOnce({ ...discord, binding: 'bound' })
  const app = await choose('discord')
  await app.get('#preferences').trigger('click')
  await app.get('.next select').setValue('4')
  await app.get('.next form').trigger('submit')
  await flushPromises()
  expect(save).toHaveBeenCalledExactlyOnceWith({ id: discord.id, port: 12080, endpointId: 4 })
  expect(submit).not.toHaveBeenCalled()
})

// Resolve IPC calls in a chosen order without relying on timers.
function pending<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>(finish => { resolve = finish })
  return { promise, resolve }
}

it('handles only known tray destinations and never replays a blocked navigation', async () => {
  const app = mount(App)
  await flushPromises()
  await emit('tray-navigate', 'launch')
  expect(app.get('#page-title').text()).toBe('首页')
  await app.get('#launch-page').trigger('click')
  const picker = pending<null>()
  select.mockReturnValueOnce(picker.promise)
  await app.get('#file').trigger('click')
  await emit('tray-navigate', 'home')
  expect(app.text()).toContain('重新选择托盘菜单')
  picker.resolve(null)
  await flushPromises()
  expect(app.get('#page-title').text()).toBe('启动与检查')
  expect(app.text()).not.toContain('重新选择托盘菜单')
  await emit('tray-navigate', 'home')
  expect(app.get('#page-title').text()).toBe('首页')
  expect(submit).not.toHaveBeenCalled()
})

it('loads only preferences at startup without inspecting any program or port', async () => {
  const app = mount(App)
  await flushPromises()
  expect(app.get<HTMLInputElement>('input[value="inherit"]').element.checked).toBe(true)
  expect(app.find('#port').exists()).toBe(false)
  expect(app.get('footer code').text()).toBe('不添加代理参数')
  expect(preferences).toHaveBeenCalledTimes(1)
  for (const fn of [select, prepare, inspect, submit, preview, check]) expect(fn).not.toHaveBeenCalled()
})

it('keeps the app choices in order and moves focus between selection, results and the picker', async () => {
  const app = mount(App, { attachTo: document.body })
  expect(app.findAll('.choices button').map(button => button.attributes('id'))).toEqual([
    't3', 'discord', 'telegram', 'codex', 'skydive', 'file', 'demo',
  ])
  select.mockResolvedValueOnce({ ...t3, running: true })
  await app.get('#t3').trigger('click')
  await flushPromises()
  expect(document.activeElement).toBe(app.get('.identity h2').element)
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(document.activeElement).toBe(app.get('.diagnostics h2').element)
  const snapshot = pending<Report>()
  inspect.mockReturnValueOnce(snapshot.promise)
  await app.get('#inspect').trigger('click')
  expect(app.get('#inspect').text()).toContain('复查中')
  expect(app.get<HTMLButtonElement>('#inspect').element.disabled).toBe(true)
  snapshot.resolve(observation)
  await flushPromises()
  expect(app.get('#inspect').text()).toContain('复查当前实例')
  await app.get('#clear').trigger('click')
  await flushPromises()
  expect(document.activeElement).toBe(app.get('#t3').element)
})

it('previews a selected port but connects only on request', async () => {
  const app = await openPortTool()
  expect(preview).toHaveBeenCalledExactlyOnceWith({ port: 10808 })
  expect(app.get('footer code').text()).toBe(defaultArg)
  expect(check).not.toHaveBeenCalled()

  await app.get('.controls button').trigger('click')
  await flushPromises()
  expect(check).toHaveBeenCalledExactlyOnceWith({ port: 10808 })
  expect(app.get('#result').text()).toContain('TCP 连接成功')
})

it('disables native actions in a browser', async () => {
  vi.stubGlobal('isTauri', false)
  const app = await openPortTool()
  expect(app.get<HTMLButtonElement>('#file').element.disabled).toBe(true)
  await app.get('#port').setValue('1')
  expect(app.get<HTMLButtonElement>('.controls button').element.disabled).toBe(true)
  expect(app.get('footer').text()).toContain('桌面窗口')
  expect(preview).not.toHaveBeenCalled()
  expect(check).not.toHaveBeenCalled()
})

it('retains the standalone tools on other desktops', async () => {
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Macintosh')
  const app = await openPortTool()
  expect(app.find('#file').exists()).toBe(false)
  expect(preview).toHaveBeenCalledExactlyOnceWith({ port: 10808 })
  await app.get('.controls button').trigger('click')
  expect(check).toHaveBeenCalledExactlyOnceWith({ port: 10808 })
})

it.each(['', '0', '65536', '1e3', '-1', '1.5'])('clears stale results for invalid input "%s"', async value => {
  const app = await openPortTool()
  await app.get('.controls button').trigger('click')
  await flushPromises()
  await app.get('#port').setValue(value)
  expect(app.get('#port').attributes('aria-invalid')).toBe('true')
  expect(app.get<HTMLButtonElement>('.controls button').element.disabled).toBe(true)
  expect(app.get('#result').text()).not.toContain('TCP 连接成功')
  expect(app.get('footer').text()).not.toContain(defaultArg)
  expect(preview).toHaveBeenCalledTimes(1)
  expect(check).toHaveBeenCalledTimes(1)
})

it.each([1, 65535])('passes the boundary port %i as a number', async port => {
  const app = await openPortTool()
  await app.get('#port').setValue(String(port))
  await app.get('.controls button').trigger('click')
  await flushPromises()
  expect(preview).toHaveBeenLastCalledWith({ port })
  expect(check).toHaveBeenCalledExactlyOnceWith({ port })
})

it('keeps inherited settings when the previous preview arrives late', async () => {
  const first = pending<string[]>()
  preview.mockReturnValueOnce(first.promise).mockResolvedValueOnce([])
  const app = await openPortTool()
  await app.get('input[value="inherit"]').setValue()
  await flushPromises()
  expect(preview).toHaveBeenLastCalledWith({ port: null })
  expect(app.find('#port').exists()).toBe(false)
  first.resolve([defaultArg])
  await flushPromises()
  expect(app.get('footer code').text()).toBe('不添加代理参数')
})

it('ignores the first check after changing ports and switching back', async () => {
  const first = pending<boolean>()
  check.mockReturnValueOnce(first.promise).mockResolvedValueOnce(false)
  const app = await openPortTool()
  const button = app.get<HTMLButtonElement>('.controls button')
  await button.trigger('click')
  expect(button.element.disabled).toBe(true)
  await app.get('#port').setValue('8080')
  await app.get('#port').setValue('10808')
  await button.trigger('click')
  await flushPromises()
  expect(app.get('#result').text()).toContain('无法连接')
  first.resolve(true)
  await flushPromises()
  expect(app.get('#result').text()).toContain('无法连接')
})

it('allows a failed port check to be retried independently of the preview', async () => {
  check.mockRejectedValueOnce(new Error('IPC failed'))
  const app = await openPortTool()
  await app.get('.controls button').trigger('click')
  await flushPromises()
  expect(app.get('#result').text()).toContain('检测未完成')
  await app.get('.controls button').trigger('click')
  await flushPromises()
  expect(app.get('#result').text()).toContain('TCP 连接成功')
  expect(preview).toHaveBeenCalledTimes(1)
})

it.each(['completed', 'pending'])('retries the preview without disturbing a %s check', async state => {
  const probe = pending<boolean>()
  check.mockReturnValueOnce(probe.promise)
  preview.mockRejectedValueOnce(new Error('IPC failed'))
  const app = await openPortTool()
  expect(app.get('footer').text()).toContain('未能生成参数')
  await app.get('.controls button').trigger('click')
  if (state === 'completed') {
    probe.resolve(true)
    await flushPromises()
    expect(app.get('#result').text()).toContain('TCP 连接成功')
  }
  const retry = app.get('footer button')
  expect(retry.text()).toContain('重新生成')
  await retry.trigger('click')
  await flushPromises()
  expect(preview).toHaveBeenCalledTimes(2)
  expect(preview).toHaveBeenLastCalledWith({ port: 10808 })
  expect(app.get('footer code').text()).toBe(defaultArg)
  expect(app.find('footer button').exists()).toBe(false)
  if (state === 'pending') {
    expect(app.get<HTMLButtonElement>('.controls button').element.disabled).toBe(true)
    probe.resolve(true)
    await flushPromises()
  }
  expect(check).toHaveBeenCalledTimes(1)
  expect(app.get('#result').text()).toContain('TCP 连接成功')
})

it.each(['t3', 'discord', 'telegram', 'codex'] as const)('only takes explicit snapshots of %s', async kind => {
  const app = await choose(kind)
  expect(select).toHaveBeenCalledExactlyOnceWith({ kind })
  expect(inspect).not.toHaveBeenCalled()
  expect(app.find('#launch').exists()).toBe(false)
  expect(app.find('#port').exists()).toBe(false)
  if (kind === 'codex') expect(app.text()).toContain('不含独立 CLI')
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(inspect).toHaveBeenCalledExactlyOnceWith({ id: running.id })
  const result = app.get('.diagnostics').text()
  expect(result.match(/未执行/g)).toHaveLength(2)
  expect(result).toContain('PID 10')
  expect(result).toContain('10000、10001')
  expect(result).toContain('本次业务均未验证')
  expect(app.find('#edit').exists()).toBe(false)
  for (const fn of [prepare, submit, preview, check]) expect(fn).not.toHaveBeenCalled()
})

it('keeps the running host protected when saving the Skydive entry', async () => {
  select.mockResolvedValueOnce({ ...codex, running: true, skydive: true })
  const entry = { key: 'host', path: codex.path, port: null }
  preferences.mockResolvedValueOnce({ ...empty, entries: [entry] })
  save.mockResolvedValueOnce({ ...empty, entries: [{ ...entry, skydive: true }] })
  const app = await choose('skydive')
  expect(app.get('.identity h2').text()).toBe('Skydive')
  expect(app.find('#launch').exists()).toBe(false)
  await app.get('#preferences').trigger('click')
  expect(app.text()).toContain('将替换已保存的 ChatGPT / Codex 入口')
  await app.get('.next form').trigger('submit')
  await flushPromises()
  expect(app.get('.favorite button').text()).toContain('Skydive')
  expect(submit).not.toHaveBeenCalled()
  expect(prepare).not.toHaveBeenCalled()
})

it('keeps unverified Codex inspect-only even when the displayed package path matches', async () => {
  select.mockResolvedValueOnce({ ...codex, codexProxy: false })
  const app = await choose('codex')
  expect(app.get('.identity').text()).toContain('未经验证')
  expect(app.get('.identity').text()).not.toContain('自动沿用')
  expect(app.find('#preferences').exists()).toBe(false)
  expect(app.find('#launch').exists()).toBe(false)
  inspect.mockResolvedValueOnce({ ...observation, snapshot: { tcp: true, processes: [] } })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.find('#edit').exists()).toBe(false)
  for (const fn of [prepare, submit, save, check]) expect(fn).not.toHaveBeenCalled()
})

it('saves named and manual routes while the shared host runs, without waking or restarting it', async () => {
  const endpoint = { id: 4, name: '工作', port: 12080 }
  const entry = { key: 'host', path: codex.path, port: 12080, endpoint: 4 }
  const prefs = { ...empty, version: 2, endpoints: [endpoint] }
  preferences.mockResolvedValueOnce(prefs)
  select.mockResolvedValueOnce({ ...codex, running: true })
  save.mockResolvedValueOnce({ ...prefs, entries: [entry] })
    .mockResolvedValueOnce({ ...prefs, entries: [{ ...entry, endpoint: null, port: 18080 }] })
  const app = await choose('codex')
  expect(app.get('.identity').text()).toContain('不含独立 CLI')
  expect(app.get('.actions').text()).toContain('不会自动重启')
  expect(app.find('#launch').exists()).toBe(false)
  await app.get('#preferences').trigger('click')
  expect(app.get('.next').text()).toContain('Skydive')
  await app.get('.next select').setValue('4')
  await app.get('.next form').trigger('submit')
  await flushPromises()
  expect(save).toHaveBeenCalledExactlyOnceWith({ id: codex.id, port: 12080, endpointId: 4 })
  expect(app.get('.favorite button').text()).toContain('ChatGPT / Codex')
  expect(app.get('.favorite button').attributes('title')).toBe('保存时路径 · ' + codex.path)
  expect(app.get('#preferences').text()).toContain('工作 12080')
  await app.get('#preferences').trigger('click')
  await app.get('.next select').setValue('true')
  await app.get('#next-port').setValue('18080')
  await app.get('.next form').trigger('submit')
  await flushPromises()
  expect(save).toHaveBeenLastCalledWith({ id: codex.id, port: 18080 })
  expect(app.get('#preferences').text()).toContain('本机 18080')
  expect(sample).not.toHaveBeenCalled()
  await app.get('#monitor').trigger('click')
  await flushPromises()
  expect(sample).toHaveBeenCalledExactlyOnceWith({ id: codex.id })
  await app.get('#monitor').trigger('click')
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.get('.diagnostics').text()).toContain('PID 10')
  inspect.mockResolvedValueOnce({ ...observation, snapshot: { tcp: true, processes: [] } })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.get('.diagnostics').text()).toContain('重新选择')
  expect(app.find('#edit').exists()).toBe(false)
  for (const fn of [prepare, submit, check]) expect(fn).not.toHaveBeenCalled()
})

it('previews a verified Codex cold start without adding proxy settings by default', async () => {
  select.mockResolvedValueOnce(codex)
  const app = await choose('codex')
  expect(app.get('.identity').text()).toContain('商店版 OpenAI.Codex（x64 正式版）')
  expect(app.get('.identity').text()).toContain('启动前复核身份')
  expect(app.get('.path').text()).toBe(codex.path)
  expect(app.get('footer').text()).toContain('chatgpt-desktop.exe')
  expect(app.get('footer').text()).toContain('不会打开 Skydive')
  expect(app.get('footer code').text()).toBe('不添加代理参数')
  expect(app.get('footer').text()).not.toContain('PROXY')
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: codex.id, port: null })
  await app.get('#launch').trigger('click')
  await flushPromises()
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 20 })
  expect(app.get('.diagnostics').text()).not.toContain('PROXY')
  expect(check).not.toHaveBeenCalled()
})

it('restores a saved Codex route and preserves the shared host preview in diagnostics', async () => {
  const entry = { key: 'host', path: codex.path, port: 10808 }
  preferences.mockResolvedValueOnce({ ...empty, entries: [entry] })
  const updated = { ...codex, path: codex.path.replace('26.1218.6710.0', '27.102.1234.0') }
  select.mockResolvedValueOnce(updated)
  const app = mount(App)
  await flushPromises()
  await app.get('.favorite button').trigger('click')
  await flushPromises()
  expect(select).toHaveBeenCalledExactlyOnceWith({ key: 'host' })
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: codex.id, port: 10808 })
  expect(app.get('.identity h2').text()).toBe('ChatGPT / Codex')
  expect(app.get('.path').text()).toBe(updated.path)
  expect(app.get('.identity').text()).not.toContain('26.1218.6710.0')
  const codes = [defaultArg, 'NODE_USE_ENV_PROXY=1', 'HTTP_PROXY', 'HTTPS_PROXY', 'http://127.0.0.1:10808', 'NO_PROXY']
  function expectHostPlan(selector: string) {
    const panel = app.get(selector)
    expect(panel.findAll('code').map(code => code.text())).toEqual(codes)
    expect(panel.text()).toContain('ChatGPT / Codex 进程树')
    expect(panel.text()).toContain('Skydive')
    expect(panel.text()).toContain('未验证模型请求')
    expect(panel.text()).not.toContain('T3 Code')
  }
  expectHostPlan('footer')
  submit.mockResolvedValueOnce({ ...observation, probe: 'open', request: 'submitted' })
  await app.get('#launch').trigger('click')
  await flushPromises()
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expectHostPlan('.diagnostics')
  expect(app.get('.diagnostics').text()).toContain('10808 · TCP 可达')
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 20 })
  expect(check).not.toHaveBeenCalled()
})

it.each([
  ['codex_busy', '不会唤起'], ['codex_pending', '等待转交'],
])('removes launch controls and keeps inspection available on %s', async (error, hint) => {
  select.mockResolvedValueOnce(codex)
  prepare.mockRejectedValueOnce(error)
  const app = await choose('codex')
  expect(app.get('.actions').text()).toContain(hint)
  expect(app.find('#launch').exists()).toBe(false)
  expect(app.find('#preferences').exists()).toBe(true)
  inspect.mockResolvedValueOnce({ ...observation, snapshot: { tcp: true, processes: [] } })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.find('#edit').exists()).toBe(false)
  expect(prepare).toHaveBeenCalledTimes(1)
  for (const fn of [submit, check]) expect(fn).not.toHaveBeenCalled()
})

it.each([
  ['codex_alias', 'chatgpt-desktop.exe'], ['codex_environment', '正常桌面环境'],
])('explains %s without allowing a direct executable fallback', async (error, hint) => {
  select.mockResolvedValueOnce(codex)
  prepare.mockRejectedValueOnce(error)
  const app = await choose('file')
  expect(app.get('footer').text()).toContain(hint)
  expect(app.get<HTMLButtonElement>('#launch').element.disabled).toBe(true)
  expect(submit).not.toHaveBeenCalled()
})

it('never retries when the Windows alias process exits abnormally after Codex submission', async () => {
  select.mockResolvedValueOnce(codex)
  submit.mockResolvedValueOnce({ ...observation, request: 'submitted', error: 'codex_early_exit', snapshot: null })
  const app = await choose('codex')
  await app.get('#launch').trigger('click')
  await flushPromises()
  expect(app.get('.diagnostics').text()).toContain('系统已接受请求')
  expect(app.get('.diagnostics').text()).toContain('异常提前退出')
  expect(app.find('#edit').exists()).toBe(false)
  expect(submit).toHaveBeenCalledTimes(1)
})

it.each(['t3', 'file'] as const)('uses matched T3 capabilities for %s and inherits by default', async kind => {
  select.mockResolvedValueOnce(t3)
  const app = await choose(kind)
  expect(select).toHaveBeenCalledExactlyOnceWith({ kind })
  expect(app.get('.path').text()).toBe(t3.path)
  const identity = app.get('.identity').text()
  expect(identity).toContain('T3 Code (Beta)')
  expect(identity).not.toContain('0.1.18.0')
  expect(identity).toContain('实验性代理')
  expect(identity).toContain('分流沿用代理工具')
  expect(identity).toContain('自动沿用启动偏好和组合')
  expect(identity).toContain('模型请求的实际路径仍待验证')
  expect(app.get<HTMLInputElement>('input[value="inherit"]').element.checked).toBe(true)
  expect(app.find('input[value="http"]').exists()).toBe(true)
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: t3.id, port: null })
  expect(app.get('footer').text()).not.toContain('PROXY')
  expect(app.get('footer code').text()).toBe('不添加代理参数')
  await app.get('#launch').trigger('click')
  await flushPromises()
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 20 })
  expect(app.get('.diagnostics').text()).not.toContain('PROXY')
  for (const fn of [preview, check, inspect]) expect(fn).not.toHaveBeenCalled()
})

it('keeps the T3 preview and report scoped to the selected process tree across rechecks', async () => {
  select.mockResolvedValueOnce(t3)
  const app = await choose('t3')
  await app.get('input[value="http"]').setValue()
  await app.get('#port').setValue('9900')
  await flushPromises()
  const endpoint = 'http://127.0.0.1:9900'
  const codes = ['--proxy-server=' + endpoint, 'NODE_USE_ENV_PROXY=1', 'HTTP_PROXY', 'HTTPS_PROXY', endpoint, 'NO_PROXY']
  expect(app.findAll('footer code').map(code => code.text())).toEqual(codes)
  expect(app.get('footer').text()).toContain('仅本次 T3 Code 进程树')
  expect(app.get('footer').text()).toContain('保留 NO_PROXY 原有条目，补充本机回环地址')
  expect(app.text()).not.toContain('ALL_PROXY')
  expect(prepare).toHaveBeenLastCalledWith({ id: t3.id, port: 9900 })
  submit.mockResolvedValueOnce({ ...observation, probe: 'open', request: 'submitted' })
  await app.get('#launch').trigger('click')
  await flushPromises()
  await app.get('#inspect').trigger('click')
  await flushPromises()
  const result = app.get('.diagnostics')
  expect(result.findAll('code').map(code => code.text())).toEqual(codes)
  expect(result.text()).toContain('9900 · TCP 可达')
  expect(result.text()).toContain('本次业务均未验证')
  expect(result.text()).not.toContain('ALL_PROXY')
  expect(result.text()).not.toContain('NO_PROXY=')
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 22 })
  expect(check).not.toHaveBeenCalled()
  select.mockResolvedValueOnce(telegram)
  await app.get('#telegram').trigger('click')
  await flushPromises()
  expect(app.text()).not.toContain('PROXY')
  expect(app.text()).not.toContain('9900')
})

it('clears a conflicting T3 environment and offers an explicit return to inherit', async () => {
  select.mockResolvedValueOnce(t3)
  const app = await choose('t3')
  await app.get('input[value="http"]').setValue()
  await flushPromises()
  prepare.mockRejectedValueOnce('t3_conflict')
  await app.get('#port').setValue('9000')
  await flushPromises()
  expect(app.get<HTMLButtonElement>('#launch').element.disabled).toBe(true)
  const failure = app.get('footer').text()
  expect(failure).toContain('冲突')
  expect(failure).toContain('沿用原设置')
  expect(failure).not.toContain('PROXY')
  expect(failure).not.toContain('10808')
  await app.get('input[value="inherit"]').setValue()
  await flushPromises()
  expect(prepare).toHaveBeenLastCalledWith({ id: t3.id, port: null })
  expect(app.get('footer code').text()).toBe('不添加代理参数')
  for (const fn of [submit, check]) expect(fn).not.toHaveBeenCalled()
})

it('blocks submission when the T3 runtime environment is unsuitable even in inherit mode', async () => {
  select.mockResolvedValueOnce(t3)
  prepare.mockRejectedValueOnce('t3_environment')
  const app = await choose('t3')
  expect(app.get('footer').text()).toContain('正常桌面环境')
  expect(app.get<HTMLButtonElement>('#launch').element.disabled).toBe(true)
  expect(submit).not.toHaveBeenCalled()
})

it.each([
  ['t3', 't3_missing', 'T3 Code (Beta)'],
  ['telegram', 'telegram_missing', '便携版'],
] as const)('explains a missing %s installation without attempting any launch', async (kind, error, hint) => {
  select.mockRejectedValueOnce(error)
  const app = await choose(kind)
  expect(app.get('[role="alert"]').text()).toContain(hint)
  expect(app.find('#launch').exists()).toBe(false)
  for (const fn of [prepare, submit, inspect, check]) expect(fn).not.toHaveBeenCalled()
})

it.each(['telegram', 'file'] as const)('leaves Telegram internal proxy settings alone via %s', async kind => {
  select.mockResolvedValueOnce(telegram)
  const app = await choose(kind)
  expect(select).toHaveBeenCalledExactlyOnceWith({ kind })
  expect(app.get('.identity').text()).toContain('内置代理')
  expect(app.get('.identity').text()).toContain('仅沿用原设置')
  expect(app.find('input[value="http"]').exists()).toBe(false)
  expect(app.find('#port').exists()).toBe(false)
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: telegram.id, port: null })
  await app.get('#launch').trigger('click')
  await flushPromises()
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 20 })
  expect(app.get('.diagnostics').text()).toContain('不添加代理参数')
  for (const fn of [inspect, preview, check]) expect(fn).not.toHaveBeenCalled()
})

it('only inspects running Telegram Desktop, then prepares inherited settings after explicit recheck', async () => {
  select.mockResolvedValueOnce({ ...telegram, running: true })
  const app = await choose('telegram')
  expect(app.find('#launch').exists()).toBe(false)
  expect(app.get('.identity').text()).toContain('内置代理')
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.find('#edit').exists()).toBe(false)
  expect(prepare).not.toHaveBeenCalled()
  inspect.mockResolvedValueOnce({ ...observation, snapshot: { processes: [], tcp: true } })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  await app.get('#edit').trigger('click')
  await flushPromises()
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: telegram.id, port: null })
  expect(app.find('input[value="http"]').exists()).toBe(false)
  for (const fn of [submit, check]) expect(fn).not.toHaveBeenCalled()
})

it.each(['discord', 'file'] as const)('uses native Discord support for %s and inherits by default', async kind => {
  select.mockResolvedValueOnce(discord)
  const app = await choose(kind)
  expect(app.get('.path').text()).toBe(discord.path)
  expect(app.get('.identity').text()).toContain('Windows 版 Discord Stable')
  expect(app.get('.identity').text()).toContain('实验性')
  expect(app.get('.identity').text()).toContain('自动沿用启动偏好和组合')
  expect(app.get('.identity').text()).toContain('消息同步、更新和语音通话仍待验证')
  expect(app.get<HTMLInputElement>('input[value="inherit"]').element.checked).toBe(true)
  expect(app.find('input[value="http"]').exists()).toBe(true)
  expect(app.get('footer').text()).not.toContain('ALL_PROXY')
  expect(app.get('.actions').text()).toContain('正常打开 Discord')
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: discord.id, port: null })
  for (const fn of [submit, inspect, check]) expect(fn).not.toHaveBeenCalled()
  await app.get('#launch').trigger('click')
  await flushPromises()
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 20 })
  expect(app.get('.diagnostics').text()).not.toContain('ALL_PROXY')
  expect(check).not.toHaveBeenCalled()
})

it.each([
  ['discord', discord], ['t3', t3], ['file', t3],
] as const)('keeps unverified %s read-only regardless of the displayed path', async (kind, target) => {
  select.mockResolvedValueOnce({ ...target, readOnly: true, supportsProxy: false, discordProxy: false, t3Proxy: false })
  const app = await choose(kind)
  expect(app.get('.identity').text()).toContain('未经验证')
  expect(app.find('#launch').exists()).toBe(false)
  expect(app.find('input[value="http"]').exists()).toBe(false)
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.find('#edit').exists()).toBe(false)
  for (const fn of [prepare, submit, check]) expect(fn).not.toHaveBeenCalled()
})

it.each([
  ['discord', discord, '托盘正常退出 Discord', '不会自动重启'],
  ['t3', t3, '保存工作，正常退出 T3 Code', '不会自动结束或重启'],
] as const)('requires a manual recheck after quitting %s before offering a launch', async (kind, target, hint, action) => {
  select.mockResolvedValueOnce({ ...target, running: true })
  const app = await choose(kind)
  expect(app.text()).toContain(hint)
  expect(app.find('#launch').exists()).toBe(false)
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.get('.diagnostics').text()).toContain(action)
  expect(app.find('#edit').exists()).toBe(false)
  inspect.mockResolvedValueOnce({ ...observation, snapshot: { processes: [], tcp: true } })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.text()).not.toContain(hint)
  expect(inspect).toHaveBeenCalledTimes(2)
  expect(prepare).not.toHaveBeenCalled()
  await app.get('#edit').trigger('click')
  await flushPromises()
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: target.id, port: null })
  expect(app.find('input[value="http"]').exists()).toBe(true)
  for (const fn of [submit, check]) expect(fn).not.toHaveBeenCalled()
})

it('shows the Discord environment separately and preserves the plan through independent rechecks', async () => {
  select.mockResolvedValueOnce(discord)
  const app = await choose('discord')
  await app.get('input[value="http"]').setValue()
  await flushPromises()
  const codes = [defaultArg, 'ALL_PROXY=http://127.0.0.1:10808']
  expect(app.findAll('footer code').map(code => code.text())).toEqual(codes)
  expect(app.get('footer').text()).toContain('仅本次 Discord 进程树')
  expect(check).not.toHaveBeenCalled()
  expect(prepare).toHaveBeenLastCalledWith({ id: discord.id, port: 10808 })
  submit.mockResolvedValueOnce({ ...observation, probe: 'open', request: 'submitted' })
  await app.get('#launch').trigger('click')
  await flushPromises()
  expect(app.get('.diagnostics').text()).toContain('10808 · TCP 可达')
  check.mockResolvedValueOnce(false)
  await app.get('#recheck').trigger('click')
  await flushPromises()
  expect(check).toHaveBeenCalledExactlyOnceWith({ port: 10808 })
  expect(inspect).not.toHaveBeenCalled()
  inspect.mockResolvedValueOnce({ ...observation, snapshot: { processes: [], tcp: true } })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  const result = app.get('.diagnostics')
  expect(result.findAll('code').map(code => code.text())).toEqual(codes)
  expect(result.text()).toContain('10808 · TCP 可达')
  expect(result.text()).toContain('10808 · 无法连接')
  expect(result.text()).toContain('可能已转交')
  expect(result.text()).toContain('本次业务均未验证')
  expect(app.find('#edit').exists()).toBe(false)
  expect(inspect).toHaveBeenCalledExactlyOnceWith({ id: discord.id })
  expect(check).toHaveBeenCalledTimes(1)
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 21 })
})

it('clears the Discord environment on a conflict and allows an explicit return to inherited settings', async () => {
  select.mockResolvedValueOnce(discord)
  const app = await choose('discord')
  await app.get('input[value="http"]').setValue()
  await flushPromises()
  prepare.mockRejectedValueOnce('proxy_conflict')
  await app.get('#port').setValue('9000')
  await flushPromises()
  expect(app.get<HTMLButtonElement>('#launch').element.disabled).toBe(true)
  const failure = app.get('footer').text()
  expect(failure).not.toContain('ALL_PROXY=')
  for (const key of ['HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY', 'NO_PROXY', 'NODE_USE_ENV_PROXY']) {
    expect(failure).toContain(key)
  }
  await app.get('input[value="inherit"]').setValue()
  await flushPromises()
  expect(app.get('footer code').text()).toBe('不添加代理参数')
  expect(app.get('footer').text()).not.toContain('ALL_PROXY')
  expect(prepare).toHaveBeenLastCalledWith({ id: discord.id, port: null })
  for (const fn of [submit, check]) expect(fn).not.toHaveBeenCalled()
})

it.each([
  ['proxy_conflict', 'discord', discord], ['port_closed', 'discord', discord], ['t3_conflict', 't3', t3],
  ['codex_conflict', 'codex', codex],
] as const)('allows editing a plan blocked by %s', async (error, kind, target) => {
  select.mockResolvedValueOnce(target)
  const app = await choose(kind)
  await app.get('input[value="http"]').setValue()
  await flushPromises()
  submit.mockResolvedValueOnce({ ...observation, error, snapshot: null })
  await app.get('#launch').trigger('click')
  await flushPromises()
  await app.get('#edit').trigger('click')
  await flushPromises()
  expect(prepare).toHaveBeenLastCalledWith({ id: target.id, port: 10808 })
  expect(submit).toHaveBeenCalledTimes(1)
  expect(check).not.toHaveBeenCalled()
})

it.each([
  ['discord', discord], ['t3', t3], ['codex', codex],
] as const)('requires a new selection if the %s installation is missing or updated', async (kind, target) => {
  select.mockRejectedValueOnce(kind + '_missing')
  const app = await choose(kind)
  expect(app.get('[role="alert"]').text()).toContain('未找到受支持的')
  expect(app.get('[role="alert"]').text()).not.toMatch(/1\.0\.9275|0\.1\.18\.0|26\.1218\.6710\.0/)
  select.mockResolvedValueOnce(target)
  prepare.mockRejectedValueOnce(kind + '_updated')
  await app.get('#' + kind).trigger('click')
  await flushPromises()
  expect(app.get('[role="alert"]').text()).toContain('更新完成后重新选择')
  expect(app.get('[role="alert"]').text()).toContain(kind === 'codex' ? '执行别名' : '数字签名')
  expect(app.find('#launch').exists()).toBe(false)
  expect(app.find('.identity').exists()).toBe(false)
  expect(submit).not.toHaveBeenCalled()
})

it.each([
  ['discord', discord], ['t3', t3], ['codex', codex],
] as const)('never reuses an invalidated %s version, even after a later empty snapshot', async (kind, target) => {
  select.mockResolvedValueOnce(target)
  const app = await choose(kind)
  submit.mockResolvedValueOnce({ ...observation, error: kind + '_updated', snapshot: null })
  await app.get('#launch').trigger('click')
  await flushPromises()
  inspect.mockResolvedValueOnce({ ...observation, snapshot: { processes: [], tcp: true } })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.get('.diagnostics').text()).toContain('重新选择')
  expect(app.find('#edit').exists()).toBe(false)
  expect(prepare).toHaveBeenCalledTimes(1)
  expect(submit).toHaveBeenCalledTimes(1)
})

it.each([['target_changed', '文件已变化'], ['upgrade_conflict', '重复预设']])(
  'discards a stale plan and selection on %s during preview without retrying', async (error, hint) => {
    select.mockResolvedValueOnce(codex)
    prepare.mockRejectedValueOnce(error)
    const app = await choose('codex')
    expect(app.get('.workspace [role="alert"]').text()).toContain(hint)
    expect(app.find('.identity').exists()).toBe(false)
    expect(app.find('#launch').exists()).toBe(false)
    expect(prepare).toHaveBeenCalledTimes(1)
    expect(submit).not.toHaveBeenCalled()
  },
)

it.each([
  [{ snapshot: null, error: 'access_denied' }, '权限不足'],
  [{ snapshot: null, error: 'instance_changed' }, '实例已退出'],
  [{ snapshot: null, error: 'instance_unknown' }, '无法确认实例状态'],
  [{ snapshot: { tcp: false, processes: observation.snapshot!.processes } }, '未能读取 TCP'],
  [{ snapshot: { tcp: true, processes: [] } }, '未运行'],
  [{ snapshot: { tcp: true, processes: [{ pid: 1, started: '20', ports: [] }] } }, '未观察到本机 TCP'],
] as const)('distinguishes missing or incomplete evidence for %j', async (snapshot, hint) => {
  const app = await choose('discord')
  inspect.mockResolvedValueOnce({ ...observation, ...snapshot })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.get('.diagnostics').text()).toContain(hint)
  expect(app.get('.diagnostics').text()).not.toContain('10000')
})

it('discards a delayed observation after changing selections', async () => {
  const late = pending<Report>()
  inspect.mockReturnValueOnce(late.promise)
  const app = await choose('codex')
  await app.get('#inspect').trigger('click')
  await app.get('#demo').trigger('click')
  await flushPromises()
  late.resolve(observation)
  await flushPromises()
  expect(app.find('.diagnostics').exists()).toBe(false)
  expect(app.get('#demo').attributes('aria-pressed')).toBe('true')
})

it('keeps a next-launch draft after cancelling the file picker', async () => {
  select.mockResolvedValueOnce({ ...discord, running: true, binding: 'current' })
  const app = await choose('discord')
  await app.get('#preferences').trigger('click')
  await app.get('.next select').setValue('true')
  await app.get('#next-port').setValue('12345')
  select.mockResolvedValueOnce(null)
  await app.get('#file').trigger('click')
  await flushPromises()
  expect(app.get<HTMLInputElement>('#next-port').element.value).toBe('12345')
  expect(save).not.toHaveBeenCalled()
})

it('preserves the previous plan on cancellation and clears it on deselection', async () => {
  const app = await choose('file')
  expect(app.get('.path').text()).toBe(file.path)
  expect(app.text()).toContain('兼容性未知')
  expect(app.find('input[value="http"]').exists()).toBe(false)
  select.mockResolvedValueOnce(null)
  await app.get('#file').trigger('click')
  await flushPromises()
  expect(app.get('.path').text()).toBe(file.path)
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: file.id, port: null })
  await app.get('#clear').trigger('click')
  expect(app.find('#launch').exists()).toBe(false)
  expect(submit).not.toHaveBeenCalled()
})

it('can prepare a fresh plan after confirming an ordinary executable has exited', async () => {
  select.mockResolvedValueOnce({ ...file, running: true })
  const app = await choose('file')
  expect(prepare).not.toHaveBeenCalled()
  inspect.mockResolvedValueOnce({ ...observation, snapshot: { processes: [], tcp: true } })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  await app.get('#edit').trigger('click')
  await flushPromises()
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: file.id, port: null })
  expect(submit).not.toHaveBeenCalled()
})

it('offers only inspection when an instance appears during preparation', async () => {
  prepare.mockRejectedValueOnce('already_running')
  const app = await choose('file')
  expect(app.text()).toContain('已有实例在运行')
  expect(app.get('#inspect').text()).toContain('仅检查当前实例')
  expect(app.find('#launch').exists()).toBe(false)
  for (const fn of [inspect, submit, check]) expect(fn).not.toHaveBeenCalled()
})

it('sends only the plan once, keeping the initial submission through a new observation', async () => {
  const first = pending<Report>()
  submit.mockReturnValueOnce(first.promise)
  const app = await choose('file')
  const launch = app.get('#launch')
  await Promise.all([launch.trigger('click'), launch.trigger('click')])
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 20 })
  expect(app.get<HTMLButtonElement>('#demo').element.disabled).toBe(true)
  first.resolve({ ...observation, request: 'submitted' })
  await flushPromises()
  inspect.mockResolvedValueOnce({ ...observation, error: 'access_denied', snapshot: null })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.get('.diagnostics').text()).toContain('系统已接受请求')
  expect(app.get('.diagnostics').text()).toContain('权限不足')
  expect(app.get('.diagnostics').text()).not.toContain('10000')
  expect(submit).toHaveBeenCalledTimes(1)
  expect(check).not.toHaveBeenCalled()
})

it('does not assume a lost submission failed and does not retry automatically', async () => {
  const app = await choose('file')
  submit.mockRejectedValueOnce(new Error('lost IPC reply'))
  await app.get('#launch').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('提交结果不明')
  expect(app.find('#edit').exists()).toBe(false)
  expect(app.find('#launch').exists()).toBe(false)
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(submit).toHaveBeenCalledTimes(1)
  expect(app.text()).toContain('提交结果不明')
})

it('does not offer another launch if the program may have handed off the request', async () => {
  const app = await choose('file')
  const empty = { ...observation, snapshot: { tcp: true, processes: [] } }
  submit.mockResolvedValueOnce({ ...empty, request: 'submitted' })
  await app.get('#launch').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('可能已转交，无法确认应用状态')
  expect(app.text()).toContain('再重新选择应用')
  expect(app.find('#edit').exists()).toBe(false)
  inspect.mockResolvedValueOnce(empty)
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.text()).not.toContain('未运行')
  expect(app.find('#edit').exists()).toBe(false)
  expect(submit).toHaveBeenCalledTimes(1)
})

it('separates a blocked launch from a later inspection of the exited instance', async () => {
  const app = await choose('file')
  submit.mockResolvedValueOnce({ ...observation, error: 'already_running', snapshot: null })
  await app.get('#launch').trigger('click')
  await flushPromises()
  inspect.mockResolvedValueOnce({ ...observation, snapshot: { tcp: true, processes: [] } })
  await app.get('#inspect').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('提交时发现已有实例，未再次启动')
  expect(app.text()).toContain('未运行')
  expect(app.find('#edit').exists()).toBe(true)
  expect(submit).toHaveBeenCalledTimes(1)
})

it('coalesces edits during preparation and submits only the newest valid port', async () => {
  const late = pending<Plan>()
  prepare.mockReturnValueOnce(late.promise)
  const app = await choose('demo')
  await app.get('input[value="http"]').setValue()
  await app.get('#port').setValue('1')
  await app.get('#port').setValue('65535')
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ id: demo.id, port: null })
  expect(app.get<HTMLButtonElement>('#launch').element.disabled).toBe(true)
  late.resolve({ plan: 19, args: [], allProxy: null, t3Endpoint: null })
  await flushPromises()
  expect(prepare).toHaveBeenCalledTimes(2)
  expect(prepare).toHaveBeenLastCalledWith({ id: demo.id, port: 65535 })
  expect(app.get('footer code').text()).toContain(':65535')
  await app.get('#port').setValue('1e3')
  expect(app.get<HTMLButtonElement>('#launch').element.disabled).toBe(true)
  expect(app.get('footer code').text()).not.toContain(':65535')
  expect(prepare).toHaveBeenCalledTimes(2)
  await app.get('#port').setValue('1')
  await flushPromises()
  submit.mockResolvedValueOnce({ ...observation, probe: 'open', request: 'verified', snapshot: null })
  await app.get('#launch').trigger('click')
  await flushPromises()
  expect(submit).toHaveBeenCalledExactlyOnceWith({ plan: 21 })
  expect(app.text()).toContain('验证程序已收到预览中的参数')
  expect(app.find('#inspect').exists()).toBe(false)
  expect(check).not.toHaveBeenCalled()
})

it('rechecks a port independently and restores the failed plan for editing', async () => {
  const app = await choose('demo')
  await app.get('input[value="http"]').setValue()
  await app.get('#port').setValue('9000')
  await flushPromises()
  submit.mockResolvedValueOnce({ ...observation, probe: 'closed', error: 'port_closed', snapshot: null })
  await app.get('#launch').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('未启动应用')
  expect(check).not.toHaveBeenCalled()
  await app.get('#recheck').trigger('click')
  await flushPromises()
  expect(check).toHaveBeenCalledExactlyOnceWith({ port: 9000 })
  expect(app.text()).toContain('9000 · TCP 可达')
  expect(app.text()).toContain('9000 · 无法连接')
  await app.get('#edit').trigger('click')
  await flushPromises()
  expect(app.get<HTMLInputElement>('#port').element.value).toBe('9000')
  expect(prepare).toHaveBeenLastCalledWith({ id: demo.id, port: 9000 })
  expect(submit).toHaveBeenCalledTimes(1)
})
