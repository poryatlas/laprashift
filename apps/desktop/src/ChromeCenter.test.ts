// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import ChromeCenter from './ChromeCenter.vue'
import ChromeMemory from './ChromeMemory.vue'
import * as ai from './ai'
import type { ChromeSchedule, ChromeStatus, ChromeTab, OrganizerEntry, Profile, ProtectionRule } from './chrome'

const tab: ChromeTab = {
  id: 1, title: '项目文档', host: 'docs.example', active: false, pinned: false, audible: false,
  discarded: false, grouped: false, loading: false, canClose: true, canDiscard: true,
}
const work: Profile = {
  id: '27faf2dd-f62f-4b20-a21b-9abe7270ad72', session: 41, revision: 5, alias: '工作', tabsEnabled: true,
  proxy: { mode: 'local', port: 10808, control: 'ours' },
  windows: [
    { id: 31, focused: false, tabs: [{ ...tab, id: 8, title: '另一窗口', active: true, canClose: false, canDiscard: false }] },
    { id: 32, focused: true, tabs: [
      tab,
      { ...tab, id: 2, title: '项目首页', active: true, canClose: false, canDiscard: false },
      { ...tab, id: 3, title: '<img src="x">', host: 'page.example' },
      { ...tab, id: 4, title: '固定页', pinned: true, canClose: false, canDiscard: false },
      { ...tab, id: 5, title: '休眠页', discarded: true, canClose: false, canDiscard: false },
      { ...tab, id: 6, title: '已有分组', grouped: true },
    ] },
  ],
}
const other: Profile = {
  id: '9ad510d8-b1ab-4e54-a747-c626797fe6e5', session: 54, revision: 1, alias: '个人', tabsEnabled: false,
  proxy: { mode: 'system', port: null, control: 'available' },
  windows: [{ id: 32, focused: true, tabs: [] }],
}
const snapshot: ChromeStatus = { registered: true, damaged: false, listening: true, profiles: [work, other] }
const props = { visible: true, endpoints: [{ id: 2, name: '测试入口', port: 10901 }] }
const read = vi.fn()
const run = vi.fn()
enableAutoUnmount(afterEach)
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout'] })
  read.mockReset().mockResolvedValue(snapshot)
  run.mockReset().mockResolvedValue(undefined)
  mockIPC((command, args) => {
    if (command === 'chrome_env_list') return []
    if (command === 'chrome_history') return { running: false, failed: false, points: [] }
    return command === 'chrome_status' ? read() : run(command, args)
  })
})
afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  vi.useRealTimers()
  clearMocks()
})

async function open() {
  const panel = mount(ChromeCenter, { props })
  await panel.get('#chrome-windows').trigger('click')
  await flushPromises()
  return panel
}
async function advance(ms = 1500) {
  await vi.advanceTimersByTimeAsync(ms)
  await flushPromises()
}

const aiModel: ai.AiStatus = {
  revision: 12, previous: null, savedBases: [],
  current: { source: 'custom', provider: '示例服务', baseUrl: 'https://model.example/v1', model: 'test-chat',
    api: 'chat', auth: 'none' },
}
const pages = [
  { ...tab, id: 101, title: '内部笔记', host: 'notes.example' },
  { ...tab, id: 202, title: '文'.repeat(140) },
  { ...tab, id: 303, title: 'https://docs.example/secret' },
  { ...tab, id: 404, active: true },
  { ...tab, id: 505, protection: 'site' as const },
  { ...tab, id: 606, grouped: true },
  { ...tab, id: 707, loading: true },
  { ...tab, id: 808, host: 'https://example.org/path' },
]
async function openAi(tabs: ChromeTab[] = pages, status = aiModel) {
  const model = vi.spyOn(ai, 'readAi').mockResolvedValue(status)
  const active = { ...work, windows: [work.windows[0], { id: 32, focused: true, tabs }] }
  read.mockResolvedValue({ ...snapshot, profiles: [active, other] })
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  expect(model).not.toHaveBeenCalled()
  await panel.get('#ai-tabs').trigger('click')
  await flushPromises()
  return panel
}

it('sends only temporary IDs and hostnames on confirmation, then reviews one edited group locally', async () => {
  const classify = vi.spyOn(ai, 'classifyAi').mockResolvedValue([{ name: '建议', ids: [1, 2] }])
  const panel = await openAi()
  expect(panel.get('.ai-task').text()).toContain('示例服务 · test-chat')
  expect(panel.get('.recipient').text()).toContain('https://model.example/v1')
  expect(panel.findAll('.ai-page')).toHaveLength(3)
  expect(classify).not.toHaveBeenCalled()
  const button = panel.get('.ai-confirm')
  await Promise.all([button.trigger('click'), button.trigger('click')])
  await flushPromises()
  expect(classify).toHaveBeenCalledExactlyOnceWith(aiModel, [
    { id: 1, host: 'notes.example' }, { id: 2, host: 'docs.example' }, { id: 3, host: 'docs.example' },
  ])
  expect(run).not.toHaveBeenCalled()
  expect(panel.find('.ai-confirm').exists()).toBe(false)
  await panel.get('.ai-group').setValue('工作记录')
  await panel.get('[aria-label="第 2 页归属"]').setValue('-1')
  expect(panel.get<HTMLButtonElement>('.ai-review').element.disabled).toBe(true)
  await panel.get('[aria-label="第 3 页归属"]').setValue('0')
  await panel.get('.ai-review').trigger('click')
  expect(panel.get<HTMLInputElement>('.review input').element.value).toBe('工作记录')
  expect(panel.get('.review').text()).toContain('内部笔记')
  expect(panel.get('.review').text()).not.toContain('文'.repeat(30))
  expect(run).not.toHaveBeenCalled()
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'groupTabs', name: '工作记录', tabIds: [101, 303], windowId: 32, session: 41, revision: 5 },
  })
})

it('renumbers only checked pages and attaches bounded titles without embedded URLs on opt-in', async () => {
  const classify = vi.spyOn(ai, 'classifyAi').mockResolvedValue([])
  const panel = await openAi()
  await panel.get('.ai-titles').setValue(true)
  await panel.get('.ai-page').setValue(false)
  expect(classify).not.toHaveBeenCalled()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(classify).toHaveBeenCalledExactlyOnceWith(aiModel, [
    { id: 1, host: 'docs.example', title: '文'.repeat(120) }, { id: 2, host: 'docs.example' },
  ])
  expect(panel.get('.ai-task').text()).toContain('没有合适的分组')
  await panel.get('.ai-cancel').trigger('click')
  await panel.get('#ai-tabs').trigger('click')
  await flushPromises()
  expect(panel.get<HTMLInputElement>('.ai-titles').element.checked).toBe(false)
  await panel.get('.ai-settings').trigger('click')
  expect(panel.emitted('ai')).toHaveLength(1)
  expect(run).not.toHaveBeenCalled()
})

it('omits titles containing query parameters even without an absolute URL', async () => {
  const classify = vi.spyOn(ai, 'classifyAi').mockResolvedValue([])
  const panel = await openAi([
    { ...tab, id: 101, title: '检索结果 ?q=示例&item=42' },
    { ...tab, id: 202, title: 'intranet:8080?q=示例' },
    { ...tab, id: 303, title: '普通标题' },
  ])
  await panel.get('.ai-titles').setValue(true)
  expect(panel.get('.ai-task').text()).not.toContain('示例&item')
  expect(panel.get('.ai-task').text()).not.toContain('intranet')
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(classify).toHaveBeenCalledExactlyOnceWith(aiModel, [
    { id: 1, host: tab.host }, { id: 2, host: tab.host }, { id: 3, host: tab.host, title: '普通标题' },
  ])
})

it('blocks tag classification when only a different recipient has saved credentials', async () => {
  const classify = vi.spyOn(ai, 'classifyAi').mockResolvedValue([])
  const panel = await openAi(pages, { ...aiModel, current: { ...aiModel.current!, auth: 'bearer' },
    savedBases: ['https://model.example/v2'] })
  expect(panel.get('.ai-task [role=alert]').text()).toContain('授权不可用')
  expect(panel.get<HTMLButtonElement>('.ai-confirm').element.disabled).toBe(true)
  await panel.get('.ai-settings').trigger('click')
  expect(panel.emitted('ai')).toHaveLength(1)
  expect(classify).not.toHaveBeenCalled()
})

it('requires two to thirty checked pages and does not silently truncate larger sets', async () => {
  const classify = vi.spyOn(ai, 'classifyAi').mockResolvedValue([])
  const panel = await openAi(Array.from({ length: 31 }, (_, i) => ({ ...tab, id: i + 100 })))
  const checks = panel.findAll<HTMLInputElement>('.ai-page')
  const confirm = panel.get<HTMLButtonElement>('.ai-confirm')
  expect(checks.every(check => !check.element.checked)).toBe(true)
  await checks[0].setValue(true)
  expect(confirm.element.disabled).toBe(true)
  for (const check of checks.slice(1, 30)) await check.setValue(true)
  expect(checks[30].element.disabled).toBe(true)
  expect(confirm.element.disabled).toBe(false)
  expect(classify).not.toHaveBeenCalled()
})

it('bounds both lists and maps cross-page selections to window positions through final confirmation', async () => {
  const tabs = Array.from({ length: 2501 }, (_, index) => ({
    ...tab, id: 8000 - index, title: '文档 ' + (index + 1), host: 'page' + (index + 1) + '.example',
  }))
  vi.spyOn(ai, 'readAi').mockResolvedValue(aiModel)
  const classify = vi.spyOn(ai, 'classifyAi').mockResolvedValue([{ name: '文档', ids: [2, 1] }])
  read.mockResolvedValue({ ...snapshot, profiles: [{ ...work, windows: [{ id: 32, focused: true, tabs }] }] })
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  expect(panel.findAll('.tab')).toHaveLength(50)
  await panel.get('[aria-label="选择文档 1"]').setValue(true)
  await panel.get('[aria-label="标签分页"] button:last-child').trigger('click')
  await panel.get('[aria-label="选择文档 51"]').setValue(true)
  await panel.get('#ai-tabs').trigger('click')
  await flushPromises()
  expect(panel.findAll('.ai-page')).toHaveLength(2)
  expect(panel.get('.pages-list').text()).toContain('#2 · page51.example')
  await panel.get('.choices button:last-child').trigger('click')
  expect(panel.findAll('.ai-page')).toHaveLength(50)
  expect(panel.get<HTMLButtonElement>('.ai-confirm').element.disabled).toBe(true)
  await panel.findAll('.choices button')[1].trigger('click')
  await panel.get('.ai-page').setValue(true)
  await panel.get('.choices button').trigger('click')
  await panel.get('.ai-page').setValue(true)
  await panel.get('.choices [aria-pressed]').trigger('click')
  expect(panel.findAll('.ai-page')).toHaveLength(2)
  expect(panel.get('.pages-list').text()).toContain('#1 · page1.example')
  expect(classify).not.toHaveBeenCalled()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(classify).toHaveBeenCalledExactlyOnceWith(aiModel, [
    { id: 1, host: 'page1.example' }, { id: 2, host: 'page51.example' },
  ])
  await panel.get('.ai-review').trigger('click')
  expect(panel.get('.review ul').text()).toContain('51. 文档 51')
  expect(run).not.toHaveBeenCalled()
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'groupTabs', name: '文档', tabIds: [8000, 7950], windowId: 32, session: 41, revision: 5 },
  })
  await panel.get('[type=search]').setValue('page2501.example')
  expect(panel.findAll('.tab')).toHaveLength(1)
  expect(panel.get('.tab').text()).toContain('文档 2501')
})

it('does not send stale selections after a model change and requires a fresh confirmation', async () => {
  const classify = vi.spyOn(ai, 'classifyAi').mockRejectedValueOnce('stale').mockResolvedValue([])
  const panel = await openAi()
  vi.mocked(ai.readAi).mockResolvedValue({ ...aiModel, revision: 13, current: { ...aiModel.current!, model: 'next' } })
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(panel.get('.ai-task [role=alert]').text()).toContain('全局模型')
  expect(panel.find('.ai-confirm').exists()).toBe(false)
  await panel.get('.ai-task button:not(.ai-settings)').trigger('click')
  await flushPromises()
  expect(panel.get('.recipient').text()).toContain('next')
  expect(classify).toHaveBeenCalledTimes(1)
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(classify.mock.calls[1][0].revision).toBe(13)
  expect(run).not.toHaveBeenCalled()
})

async function changeAiScope(panel: Awaited<ReturnType<typeof openAi>>, reason: string) {
  if (reason === 'hidden') await panel.setProps({ visible: false })
  if (reason === 'filter') await panel.get('[aria-label="标签状态"]').setValue('eligible')
  if (reason === 'search') await panel.get('[type=search]').setValue('example')
  if (reason === 'window') await panel.get('[aria-label="选择普通窗口"]').setValue('31')
  if (reason === 'profile') await panel.findAll('.profiles button')[1].trigger('click')
  if (reason === 'revision') {
    const windows = [work.windows[0], { id: 32, focused: true, tabs: pages }]
    read.mockResolvedValue({ ...snapshot, profiles: [{ ...work, revision: 6, windows }, other] })
    await advance()
  }
}
const scopeChanges = ['filter', 'search', 'window', 'profile', 'revision', 'hidden']
it.each(scopeChanges)('drops a pending classification and ignores its response after %s', async reason => {
  let finish!: (value: ai.AiGroup[]) => void
  vi.spyOn(ai, 'classifyAi').mockReturnValue(new Promise(resolve => { finish = resolve }))
  const cancel = vi.spyOn(ai, 'cancelAi').mockResolvedValue()
  const panel = await openAi()
  await panel.get('.ai-confirm').trigger('click')
  await changeAiScope(panel, reason)
  expect(cancel).toHaveBeenCalledTimes(1)
  finish([{ name: '迟到结果', ids: [1, 2] }])
  await flushPromises()
  expect(panel.find('.ai-task').exists()).toBe(false)
  expect(panel.find('.review').exists()).toBe(false)
  expect(run).not.toHaveBeenCalled()
})

it.each(scopeChanges)('invalidates a reviewed AI group after %s even if the IDs still match', async reason => {
  vi.spyOn(ai, 'classifyAi').mockResolvedValue([{ name: '旧建议', ids: [1, 2] }])
  const panel = await openAi()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  await panel.get('.ai-review').trigger('click')
  const confirm = panel.get('#confirm-chrome')
  await changeAiScope(panel, reason)
  expect(panel.find('.review').exists()).toBe(false)
  expect(panel.find('.ai-task').exists()).toBe(false)
  await confirm.trigger('click')
  expect(run).not.toHaveBeenCalled()
})

it('keeps the AI draft across unrelated updates but discards it on a revision of the selected profile', async () => {
  vi.spyOn(ai, 'classifyAi').mockResolvedValue([{ name: '文档', ids: [1, 2] }])
  const panel = await openAi()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  await panel.get('.ai-group').setValue('待核对')
  const windows = [work.windows[0], { id: 32, focused: true, tabs: structuredClone(pages) }]
  read.mockResolvedValue({ ...snapshot, profiles: [{ ...work, windows }, { ...other, revision: 2 }] })
  await advance()
  expect(panel.get<HTMLInputElement>('.ai-group').element.value).toBe('待核对')
  const review = panel.get('.ai-review')
  await changeAiScope(panel, 'revision')
  expect(panel.find('.ai-task').exists()).toBe(false)
  await review.trigger('click')
  expect(panel.find('.review').exists()).toBe(false)
  expect(run).not.toHaveBeenCalled()
})

it('opens environments and overall monitoring without accessing extension sessions', async () => {
  const panel = mount(ChromeCenter, { props })
  await advance(10_000)
  expect(panel.get('#chrome-environments').attributes('aria-pressed')).toBe('true')
  expect(panel.find('.guide').exists()).toBe(false)
  await panel.get('#chrome-memory').trigger('click')
  await advance(10_000)
  expect(panel.getComponent(ChromeMemory).props().tabCount).toBe(-1)
  expect(read).not.toHaveBeenCalled()
  expect(run).not.toHaveBeenCalled()
  await panel.get('#chrome-windows').trigger('click')
  await flushPromises()
  expect(read).toHaveBeenCalledOnce()
})

it('keeps the running schedule accessible on the basic page', async () => {
  read.mockResolvedValueOnce({ ...snapshot, schedule: { options: { session: 41 }, review: [], token: 9 } })
  const panel = mount(ChromeCenter, { props: { ...props, scheduleActive: true } })
  await flushPromises()
  expect(panel.get('.schedule-summary').text()).toContain('停止计划')
  expect(panel.emitted('schedule')).toEqual([[9]])
})

it('offers the packaged directory only on request, with a manual copy fallback', async () => {
  const directory = 'C:/Apps/LapraShift/chrome-extension'
  const panel = await open()
  await panel.get('#chrome-connect').trigger('click')
  expect(panel.get('.connected').text()).toContain('工作 · 窗口、代理、标签页与分组')
  expect(panel.get('.connected').text()).toContain('个人 · 仅窗口与代理')
  expect(panel.text()).not.toContain('chrome://extensions')
  await panel.get('.guide-choice button:last-child').trigger('click')
  const writeText = vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce('denied')
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  const [show, copy] = panel.findAll('.guide li button').slice(-2)
  run.mockResolvedValue(directory)
  await show.trigger('click')
  await flushPromises()
  expect(writeText).not.toHaveBeenCalled()
  expect(run).toHaveBeenLastCalledWith('chrome_extension_path', { open: true })
  await copy.trigger('click')
  await flushPromises()
  expect(run).toHaveBeenLastCalledWith('chrome_extension_path', { open: false })
  expect(writeText).toHaveBeenCalledWith(directory)
  expect(panel.text()).toContain('已复制目录路径')
  await copy.trigger('click')
  await flushPromises()
  expect(panel.get<HTMLInputElement>('.directory').element.value).toBe(directory)
  await panel.get('.guide-choice button').trigger('click')
  expect(panel.find('.directory').exists()).toBe(false)
})

it('does not copy or display a delayed directory result after leaving the installer', async () => {
  const panel = await open()
  await panel.get('#chrome-connect').trigger('click')
  await panel.get('.guide-choice button:last-child').trigger('click')
  let finish!: (path: string) => void
  run.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const writeText = vi.fn()
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  await panel.get('.guide ol .guide-choice button:last-child').trigger('click')
  await panel.get('#chrome-windows').trigger('click')
  finish('private-directory')
  await flushPromises()
  expect(writeText).not.toHaveBeenCalled()
  expect(panel.text()).not.toContain('private-directory')
})

it('requires explicit registration and opt-in, stops the link before allowing removal', async () => {
  const empty = { registered: false, damaged: false, listening: false, profiles: [] }
  read.mockResolvedValueOnce(empty).mockResolvedValueOnce({ ...empty, registered: true })
    .mockResolvedValueOnce({ ...empty, registered: true, listening: true })
    .mockResolvedValueOnce({ ...empty, registered: true }).mockResolvedValueOnce(empty)
  const panel = await open()
  expect(panel.get('.next-step').text()).toContain('先注册本机连接器')
  await panel.get('#chrome-tabs').trigger('click')
  expect(panel.get('.connection').text()).toBe('未连接')
  expect(panel.get('.next-step').text()).toContain('先注册本机连接器')
  expect(panel.text()).not.toContain('chrome://extensions')
  await panel.get('.guide-choice button:last-child').trigger('click')
  expect(panel.text()).toContain('chrome://extensions')
  expect(panel.text()).toContain('chrome-extension')
  expect(panel.get<HTMLButtonElement>('#chrome-link').element.disabled).toBe(true)
  expect(run).not.toHaveBeenCalled()
  await panel.get('#chrome-register').trigger('click')
  await flushPromises()
  expect(panel.get('.next-step').text()).toContain('点击「允许连接」')
  await panel.get('#chrome-link').trigger('click')
  await flushPromises()
  expect(panel.get('.next-step').text()).toMatch(/按需勾选「管理标签页与分组」.*点击「连接桌面端」/)
  expect(panel.get('.guide').text()).toContain('只管理窗口和代理时无需勾选')
  expect(panel.get('.guide').text()).toContain('更改选择前请先断开')
  expect(panel.get<HTMLButtonElement>('#chrome-register').element.disabled).toBe(true)
  await panel.get('#chrome-link').trigger('click')
  await flushPromises()
  await panel.get('#chrome-register').trigger('click')
  await flushPromises()
  expect(run.mock.calls).toEqual([
    ['chrome_registration', { install: true }], ['chrome_link', { enabled: true }],
    ['chrome_link', { enabled: false }], ['chrome_registration', { install: false }],
  ])
})

it('detects damage without a session change and preserves stop and removal controls', async () => {
  const panel = await open()
  read.mockResolvedValueOnce({ ...snapshot, damaged: true })
  await advance()
  expect(panel.get('.repair').text()).toContain('请先停止接收')
  await panel.get('.repair button').trigger('click')
  const stop = panel.get<HTMLButtonElement>('#chrome-link')
  expect(stop.text()).toBe('停止接收')
  expect(stop.element.disabled).toBe(false)
  expect(panel.get<HTMLButtonElement>('#chrome-register').element.disabled).toBe(true)
  read.mockResolvedValueOnce({ registered: true, damaged: true, listening: false, profiles: [] })
  await stop.trigger('click')
  await flushPromises()
  expect(panel.get('.connection').text()).toBe('未连接')
  expect(panel.get('.guide').text()).toContain('修复本机连接器')
  expect(panel.get<HTMLButtonElement>('#chrome-link').element.disabled).toBe(true)
  await panel.get('#chrome-link').trigger('click')
  const remove = panel.get<HTMLButtonElement>('#chrome-register')
  expect(remove.text()).toBe('移除注册')
  expect(remove.element.disabled).toBe(false)
  read.mockResolvedValueOnce({ registered: false, damaged: false, listening: false, profiles: [] })
  await remove.trigger('click')
  await flushPromises()
  expect(panel.find('.repair').exists()).toBe(false)
  expect(panel.get('#chrome-register').text()).toBe('注册连接器')
  expect(run.mock.calls).toEqual([['chrome_link', { enabled: false }], ['chrome_registration', { install: false }]])
})

it('allows a repaired connector to start on the next poll without re-registering it', async () => {
  const idle = { registered: true, damaged: true, listening: false, profiles: [] }
  read.mockResolvedValueOnce(idle).mockResolvedValueOnce({ ...idle, damaged: false })
  const panel = await open()
  expect(panel.get('[role=alert]').text()).toContain('文件缺失或损坏')
  expect(panel.get<HTMLButtonElement>('#chrome-link').element.disabled).toBe(true)
  await advance()
  expect(panel.find('.repair').exists()).toBe(false)
  expect(panel.get<HTMLButtonElement>('#chrome-link').element.disabled).toBe(false)
  expect(run).not.toHaveBeenCalled()
})

it('keeps ungranted tab data distinct from an empty window and counts only authorized tabs', async () => {
  const panel = await open()
  await panel.findAll('.profiles button')[1].trigger('click')
  expect(panel.get('.route').text()).toContain('跟随系统')
  await panel.get('#chrome-tabs').trigger('click')
  expect(panel.text()).toContain('未授权标签管理')
  expect(panel.find('.tab').exists()).toBe(false)
  expect(panel.find('.records').exists()).toBe(false)
  await panel.get('#chrome-memory').trigger('click')
  expect(panel.getComponent(ChromeMemory).props()).toEqual({
    visible: true, windowCount: 3, tabScope: '41', tabCount: 7, discardedCount: 1,
  })
  read.mockResolvedValue({ ...snapshot, profiles: [other] })
  await advance()
  expect(panel.getComponent(ChromeMemory).props()).toMatchObject({ windowCount: 1, tabScope: '', tabCount: -1, discardedCount: -1 })
  expect(run).not.toHaveBeenCalled()
})

it('reviews a saved local endpoint across all ordinary windows and locks duplicate commands', async () => {
  let finish!: () => void
  run.mockReturnValueOnce(new Promise<void>(resolve => { finish = resolve }))
  const panel = await open()
  await panel.get('#change-proxy').trigger('click')
  await panel.get('.port').setValue('65536')
  await panel.get('form').trigger('submit')
  expect(panel.find('.review').exists()).toBe(false)
  await panel.get('form select').setValue('10901')
  await panel.get('form').trigger('submit')
  expect(panel.get('.review').text()).toContain('全部 2 个普通窗口')
  expect(panel.get('.review').text()).toContain('127.0.0.1:10901')
  expect(run).not.toHaveBeenCalled()
  const confirm = panel.get('#confirm-chrome')
  await Promise.all([confirm.trigger('click'), confirm.trigger('click')])
  await advance(5000)
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'setProxy', mode: 'local', port: 10901, session: 41, revision: 5 },
  })
  expect(read).toHaveBeenCalledTimes(1)
  expect(panel.get<HTMLButtonElement>('#chrome-tabs').element.disabled).toBe(true)
  finish()
  await flushPromises()
  expect(panel.emitted('busy')).toEqual([[true], [false]])
  expect(panel.text()).toContain('连接待验证')
})

it.each(['direct', 'release'])('sends no port with %s and never claims verification after failure', async mode => {
  run.mockRejectedValueOnce('verify')
  const panel = await open()
  await panel.get('#change-proxy').trigger('click')
  await panel.get('input[value="' + mode + '"]').setValue(true)
  await panel.get('form').trigger('submit')
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'setProxy', mode, session: 41, revision: 5 },
  })
  expect(panel.get('[role=alert]').text()).toContain('未能核实')
  expect(panel.text()).not.toContain('设置已更新')
})

it('blocks other controllers, never releases unowned settings and cancels a stale review', async () => {
  const panel = await open()
  await panel.get('#change-proxy').trigger('click')
  await panel.get('.port').setValue('18765')
  await panel.get('form').trigger('submit')
  read.mockResolvedValue({ ...snapshot, profiles: [
    { ...work, proxy: { ...work.proxy, control: 'other' }, revision: 6 }, other,
  ] })
  await advance()
  expect(panel.find('.review').exists()).toBe(false)
  expect(panel.get<HTMLButtonElement>('#change-proxy').element.disabled).toBe(true)
  expect(panel.text()).toContain('由其他扩展控制')
  expect(panel.text()).toContain('在 LapraShift 扩展弹窗清除本扩展的旧设置')
  await panel.findAll('.profiles button')[1].trigger('click')
  await panel.get('#change-proxy').trigger('click')
  expect(panel.text()).toContain('切换前请先暂停其他代理扩展')
  expect(panel.find('input[value="release"]').exists()).toBe(false)
  expect(run).not.toHaveBeenCalled()
})

it('sends only the intended connected session and window when opening or focusing a window', async () => {
  const panel = await open()
  await panel.findAll('.profiles button')[1].trigger('click')
  await panel.get('[aria-label="前往窗口 1"]').trigger('click')
  await flushPromises()
  await panel.get('.list-head button').trigger('click')
  await flushPromises()
  expect(run.mock.calls).toEqual([
    ['chrome_action', { action: { kind: 'focusWindow', windowId: 32, session: 54, revision: 1 } }],
    ['chrome_action', { action: { kind: 'newWindow', session: 54, revision: 1 } }],
  ])
})

it('refreshes and disconnects only the explicitly selected profile', async () => {
  const panel = await open()
  await panel.findAll('.profiles button')[1].trigger('click')
  await panel.findAll('.identity-line button')[0].trigger('click')
  await flushPromises()
  await panel.findAll('.identity-line button')[1].trigger('click')
  expect(run).toHaveBeenCalledTimes(1)
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run.mock.calls).toEqual([
    ['chrome_action', { action: { kind: 'refresh', session: 54, revision: 1 } }],
    ['chrome_action', { action: { kind: 'disconnect', session: 54, revision: 1 } }],
  ])
})

it('activates and pins one tab at a time without disclosing its title or host in the command', async () => {
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  expect(panel.text()).toContain('升级 Chrome 扩展')
  expect(panel.find('.records').exists()).toBe(false)
  await panel.get('[aria-label="前往项目文档"]').trigger('click')
  await flushPromises()
  for (const title of ['项目文档', '固定页']) {
    await panel.get('[aria-label="管理' + title + '"]').trigger('click')
    await panel.get('.manage button').trigger('click')
    await flushPromises()
  }
  const scope = { session: 41, revision: 5, windowId: 32 }
  expect(run.mock.calls).toEqual([
    ['chrome_action', { action: { ...scope, kind: 'activateTab', tabIds: [1] } }],
    ['chrome_action', { action: { ...scope, kind: 'pinTab', tabIds: [1] } }],
    ['chrome_action', { action: { ...scope, kind: 'unpinTab', tabIds: [4] } }],
  ])
})

const pageRule: ProtectionRule = {
  id: '166a4ff4-e327-4006-89c5-6238e6d63ec2', scope: 'page', host: tab.host, at: 1_800_000_000_000,
}
function entry(extra: Partial<OrganizerEntry> = {}): OrganizerEntry {
  return {
    id: '745e236f-e5e3-48e0-8f1d-1e9c83e88d86', kind: 'closeDuplicates', at: Date.now() - 20_000,
    status: 'partial', requested: 5, completed: 3, expiresAt: Date.now() + 580_000, ...extra,
  }
}
async function openRecords(history: OrganizerEntry[] = [], rules: ProtectionRule[] = [], windows = work.windows) {
  read.mockResolvedValue({ ...snapshot, profiles: [{ ...work, windows, organizer: { rules, history } }, other] })
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  return panel
}

it.each([
  ['.protect-page', 'protectPage', '完整网址'],
  ['.protect-site', 'protectSite', '主机名完全相同'],
])('confirms %s for one loaded page, sending no title, host or URL', async (selector, kind, match) => {
  const panel = await openRecords()
  await panel.get('[aria-label="管理休眠页"]').trigger('click')
  expect(panel.get<HTMLButtonElement>(selector).element.disabled).toBe(true)
  await panel.get('[aria-label="管理项目文档"]').trigger('click')
  await panel.get(selector).trigger('click')
  const review = panel.get('.review').text()
  expect(review).toContain(match)
  expect(review).toContain('本资料所有普通窗口')
  expect(review).toContain('项目文档')
  expect(review).toContain('docs.example')
  expect(run).not.toHaveBeenCalled()
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind, session: 41, revision: 5, windowId: 32, tabIds: [1] },
  })
})

it('shows matched page positions across windows and removes only the reviewed rule', async () => {
  const windows = structuredClone(work.windows)
  Object.assign(windows[0].tabs[0], { protection: 'page', pageRuleId: pageRule.id })
  Object.assign(windows[1].tabs[0], { protection: 'both', pageRuleId: pageRule.id })
  const second = { ...pageRule, id: '59c0f7f7-a7be-41ba-b56e-b66c6e209ce7' }
  const panel = await openRecords([], [pageRule, second], windows)
  await panel.get('[aria-label="标签状态"]').setValue('protected')
  expect(panel.findAll('.tab')).toHaveLength(1)
  expect(panel.get('.tab').text()).toContain('页面和站点保护')
  expect(panel.get<HTMLInputElement>('.tab input').element.disabled).toBe(true)
  await panel.get('[aria-label="管理项目文档"]').trigger('click')
  const blocked = panel.findAll<HTMLButtonElement>('.manage button').filter(button => button.element.disabled)
  expect(blocked.map(button => button.text())).toEqual(['休眠', '关闭标签', '保护此页', '保护站点'])
  await panel.get('#protection-rules').trigger('click')
  const rows = panel.findAll('.records .row')
  expect(rows[0].text()).toContain('窗口 1 第 1 页、窗口 2 第 1 页')
  expect(rows[1].text()).toContain('当前没有匹配')
  await rows[0].get('button').trigger('click')
  expect(panel.get('.review').text()).toContain('窗口 2 第 1 页')
  expect(panel.get('.review').text()).toContain('#166a4ff4')
  expect(run).not.toHaveBeenCalled()
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'removeRule', entryId: pageRule.id, session: 41, revision: 5 },
  })
})

it('respects the limit of 100 rules', async () => {
  const rules = Array.from({ length: 100 }, (_, i) => ({ ...pageRule, id: i.toString().padStart(8, '0') + pageRule.id.slice(8) }))
  const panel = await openRecords([], rules)
  await panel.get('[aria-label="管理项目文档"]').trigger('click')
  expect(panel.get('.manage').text()).toContain('100 条上限')
  expect(panel.get<HTMLButtonElement>('.protect-page').element.disabled).toBe(true)
  expect(panel.get<HTMLButtonElement>('.protect-site').element.disabled).toBe(true)
  expect(run).not.toHaveBeenCalled()
})

it('keeps the current tab controls mounted on cancel and reports an extension-side rule limit', async () => {
  const panel = await openRecords()
  await panel.get('[aria-label="管理项目文档"]').trigger('click')
  const button = panel.get('.protect-page')
  await button.trigger('click')
  await panel.get('.review').trigger('keydown', { key: 'Escape' })
  expect(panel.get('.protect-page').element).toBe(button.element)
  expect(run).not.toHaveBeenCalled()
  await button.trigger('click')
  run.mockRejectedValueOnce('full')
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(panel.get('[role=alert]').text()).toContain('100 条上限')
  expect(run).toHaveBeenCalledTimes(1)
})

it('lists history without an open window and confirms clearing only this profile', async () => {
  const expired = entry({ id: pageRule.id, expiresAt: Date.now() - 1 })
  const used = entry({ status: 'restorePartial', expiresAt: null })
  const panel = await openRecords([expired, used], [], [])
  await panel.get('#organizer-history').trigger('click')
  const list = panel.get('.records')
  expect(list.text()).toContain('恢复已过期')
  expect(list.text()).toContain('部分恢复')
  expect(list.find('.restore').exists()).toBe(false)
  await panel.get('#clear-organizer-history').trigger('click')
  expect(panel.get('.review').text()).toContain('恢复信息都将删除')
  expect(run).not.toHaveBeenCalled()
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', { action: { kind: 'clearHistory', session: 41, revision: 5 } })
})

it.each([
  ['closeDuplicates', '原窗口后台', 'timeout', '结果未知'],
  ['discardIdle', '重新加载', 'storage', '避免重复操作'],
  ['groupTabs', '移出该组', 'expired', '恢复已失效'],
  ['discardTab', '重新加载', 'offline', '扩展已断开'],
] as const)('reviews %s and never retries a restore with a stale snapshot after %s', async (kind, text, failure, message) => {
  const item = entry({ kind, ...(kind === 'discardTab' ? { status: 'done', completed: 1, requested: 1 } : {}) })
  const panel = await openRecords([item])
  await panel.get('#organizer-history').trigger('click')
  expect(panel.get('.records').text()).toContain(kind === 'discardTab' ? '已完成' : '部分完成')
  expect(panel.get('.records').text()).toContain('整理完成 ' + item.completed + ' / ' + item.requested + ' 页')
  await panel.get('.restore').trigger('click')
  expect(panel.get('.review').text()).toContain(text)
  expect(panel.get('.review').text()).toContain('无法恢复表单草稿')
  expect(run).not.toHaveBeenCalled()
  run.mockRejectedValueOnce(failure)
  await panel.get('#confirm-chrome').trigger('click')
  await advance(4500)
  expect(panel.get('[role=alert]').text()).toContain(message)
  expect(panel.find('.restore').exists()).toBe(false)
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'restore', entryId: item.id, session: 41, revision: 5 },
  })
})

it.each(['busy', 'stale'])('allows a fresh manual review after %s only when recovery is still available', async failure => {
  const item = entry()
  const panel = await openRecords([item])
  await panel.get('#organizer-history').trigger('click')
  await panel.get('.restore').trigger('click')
  const revision = failure === 'stale' ? work.revision + 1 : work.revision
  read.mockResolvedValue({ ...snapshot, profiles: [
    { ...work, revision, organizer: { history: [item], rules: [] } }, other,
  ] })
  run.mockRejectedValueOnce(failure)
  await panel.get('#confirm-chrome').trigger('click')
  await advance(3000)
  expect(run).toHaveBeenCalledTimes(1)
  expect(panel.find('.review').exists()).toBe(false)
  await panel.get('.restore').trigger('click')
  expect(panel.get('.review').text()).toContain('关闭重复页')
  expect(panel.get('.review').text()).toContain('整理完成 3 / 5 页')
  expect(panel.get('.review').text()).toContain('#745e236f')
  expect(run).toHaveBeenCalledTimes(1)
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenLastCalledWith('chrome_action', {
    action: { kind: 'restore', entryId: item.id, session: 41, revision },
  })
})

it('never reoffers recovery if a stale check consumed the opportunity inside the extension', async () => {
  const item = entry()
  const panel = await openRecords([item])
  await panel.get('#organizer-history').trigger('click')
  await panel.get('.restore').trigger('click')
  read.mockResolvedValue({ ...snapshot, profiles: [
    { ...work, revision: 6, organizer: { history: [{ ...item, expiresAt: null, status: 'restoreFailed' }], rules: [] } },
    other,
  ] })
  run.mockRejectedValueOnce('stale')
  await panel.get('#confirm-chrome').trigger('click')
  await advance(3000)
  expect(panel.get('[role=alert]').text()).toContain('本次恢复已失效')
  expect(panel.get('.records').text()).toContain('恢复失败')
  expect(panel.find('.restore').exists()).toBe(false)
  expect(run).toHaveBeenCalledTimes(1)
})

it('expires the review and button at the restore deadline without a new revision', async () => {
  const panel = await openRecords([entry({ expiresAt: Date.now() + 2100 })])
  await panel.get('#organizer-history').trigger('click')
  await panel.get('.restore').trigger('click')
  await advance(2099)
  expect(panel.find('.review').exists()).toBe(true)
  await advance(1)
  expect(panel.find('.review').exists()).toBe(false)
  expect(panel.find('.restore').exists()).toBe(false)
  expect(panel.get('.records').text()).toContain('恢复已过期')
  expect(run).not.toHaveBeenCalled()
  await panel.setProps({ visible: false })
  expect(vi.getTimerCount()).toBe(0)
})

it('drops recovery confirmation on window and profile changes and keeps the history private', async () => {
  const panel = await openRecords([entry()])
  await panel.get('#organizer-history').trigger('click')
  await panel.get('.restore').trigger('click')
  await panel.get('[aria-label="选择普通窗口"]').setValue('31')
  expect(panel.find('.review').exists()).toBe(false)
  await panel.get('.restore').trigger('click')
  await panel.findAll('.profiles button')[1].trigger('click')
  expect(panel.find('.review').exists()).toBe(false)
  expect(panel.find('.records').exists()).toBe(false)
  expect(run).not.toHaveBeenCalled()
})

it('filters the focused window, escapes titles and groups only eligible selected IDs after preview', async () => {
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  expect(panel.findAll('.tab')).toHaveLength(6)
  expect(panel.find('img').exists()).toBe(false)
  expect(panel.text()).toContain('<img src="x">')
  await panel.get('[type=search]').setValue('DOCS.Example')
  await panel.get('.list-head button').trigger('click')
  expect(panel.get('.list-head').text()).toContain('已选 2')
  await panel.get('#group-tabs').trigger('click')
  expect(panel.get('.review').text()).toContain('项目文档')
  expect(panel.get('.review').text()).not.toContain('固定页')
  expect(panel.get('.review').text()).not.toContain('另一窗口')
  expect(run).not.toHaveBeenCalled()
  for (const invalid of [' ', '字'.repeat(25), 'A\u202eB']) {
    await panel.get('.review input').setValue(invalid)
    expect(panel.get<HTMLButtonElement>('#confirm-chrome').element.disabled).toBe(true)
  }
  await panel.get('.review input').setValue(' 验收 ')
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'groupTabs', windowId: 32, tabIds: [1, 2], name: '验收', session: 41, revision: 5 },
  })
})

it('drops prior selections when search, window or profile changes', async () => {
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  await panel.get('.list-head button').trigger('click')
  await panel.get('[type=search]').setValue('项目')
  expect(panel.get('.list-head').text()).toContain('已选 0')
  await panel.get('.list-head button').trigger('click')
  await panel.get('[aria-label="选择普通窗口"]').setValue('31')
  expect(panel.get('.list-head').text()).toContain('已选 0')
  expect(panel.get('.tab').text()).toContain('另一窗口')
  await panel.findAll('.profiles button')[1].trigger('click')
  expect(panel.find('.listing').exists()).toBe(false)
  expect(run).not.toHaveBeenCalled()
})

it('filters aliases without switching and drops the old review even with overlapping window, tab and revision IDs', async () => {
  const personal = { ...other, alias: 'Ｐｒｉｖａｔｅ', revision: work.revision, tabsEnabled: true,
    windows: [{ id: 32, focused: true, tabs: [{ ...tab, title: '私人文档' }] }] }
  read.mockResolvedValue({ ...snapshot, profiles: [work, personal] })
  const panel = await open()
  expect(panel.get('.profiles button').text()).toContain('2 窗 · 7 页')
  await panel.get('#chrome-tabs').trigger('click')
  await panel.get('[aria-label="搜索标签"]').setValue('项目')
  await panel.get('.list-head button').trigger('click')
  await panel.get('#group-tabs').trigger('click')
  const confirm = panel.get('#confirm-chrome')
  await panel.get('#chrome-profile-search').setValue('无结果')
  expect(panel.findAll('.profiles button')).toHaveLength(0)
  expect(panel.get('.identity-line').text()).toContain('工作')
  await panel.get('#chrome-profile-search').setValue(' private ')
  expect(panel.findAll('.profiles button')).toHaveLength(1)
  expect(panel.get('.review').text()).toContain('项目文档')
  await panel.get('.profiles button').trigger('click')
  expect(panel.findAll('.profiles button')).toHaveLength(2)
  expect(panel.find('.review').exists()).toBe(false)
  expect(panel.get<HTMLInputElement>('[aria-label="搜索标签"]').element.value).toBe('')
  expect(panel.get('.list-head').text()).toContain('已选 0')
  expect(panel.get('.tab').text()).toContain('私人文档')
  await confirm.trigger('click')
  expect(run).not.toHaveBeenCalled()
})

it('remembers the window per live session and forgets closed windows and hidden visits', async () => {
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  await panel.get('[aria-label="选择普通窗口"]').setValue('31')
  const switchTo = (index: number) => panel.findAll('.profiles button')[index].trigger('click')
  await switchTo(1)
  await switchTo(0)
  expect(panel.get('.tab').text()).toContain('另一窗口')
  await panel.setProps({ visible: false })
  await panel.setProps({ visible: true })
  await flushPromises()
  expect(panel.get('.tab').text()).toContain('项目文档')
  await panel.get('[aria-label="选择普通窗口"]').setValue('31')
  await switchTo(1)
  read.mockResolvedValueOnce({ ...snapshot, profiles: [{ ...work, revision: 6, windows: [work.windows[1]] }, other] })
  await advance()
  await advance()
  await switchTo(0)
  expect(panel.get('.tab').text()).toContain('项目文档')
  expect(run).not.toHaveBeenCalled()
})

it('searches authorized windows locally, keeps their numbering and opens only the matching pages in one window', async () => {
  const panel = await open()
  const search = panel.get('#chrome-window-search')
  await search.setValue('无此页')
  expect(panel.find('.window-row').exists()).toBe(false)
  expect(panel.text()).toContain('没有匹配的标签页')
  await search.setValue('ＤＯＣＳ.example　项目')
  expect(panel.findAll('.window-row')).toHaveLength(1)
  expect(panel.get('.window-row').text()).toContain('匹配 2 / 6 页')
  await panel.get('[aria-label="查看窗口 2的标签"]').trigger('click')
  expect(panel.findAll('.tab')).toHaveLength(2)
  expect(panel.get('[aria-label="搜索标签"]').element).toHaveProperty('value', 'ＤＯＣＳ.example　项目')
  await panel.get('.list-head button').trigger('click')
  expect(panel.get('.list-head').text()).toContain('已选 2')
  await panel.get('#clear-tab-filters').trigger('click')
  expect(panel.findAll('.tab')).toHaveLength(6)
  expect(panel.get('.list-head').text()).toContain('已选 0')
  expect(run).not.toHaveBeenCalled()
})

it('keeps unauthorized windows out of searches and clears queries when changing profiles', async () => {
  const panel = await open()
  await panel.get('#chrome-window-search').setValue('项目')
  await panel.findAll('.profiles button')[1].trigger('click')
  expect(panel.find('#chrome-window-search').exists()).toBe(false)
  expect(panel.get('.window-row').text()).toContain('未授权标签管理')
  expect(panel.get('.window-row').text()).not.toContain('0 个标签页')
  await panel.findAll('.profiles button')[0].trigger('click')
  expect(panel.get<HTMLInputElement>('#chrome-window-search').element.value).toBe('')
  expect(panel.findAll('.window-row')).toHaveLength(2)
  expect(run).not.toHaveBeenCalled()
})

it('offers connection help without permission and creates a window only for the selected authorized empty profile', async () => {
  read.mockResolvedValue({ ...snapshot, profiles: [other, { ...work, windows: [] }] })
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  await panel.get('.columns .card button').trigger('click')
  expect(panel.get('#chrome-connect').attributes('aria-pressed')).toBe('true')
  expect(run).not.toHaveBeenCalled()
  await panel.get('#chrome-tabs').trigger('click')
  await panel.findAll('.profiles button')[1].trigger('click')
  expect(panel.text()).toContain('当前资料暂无普通窗口')
  await panel.get('.columns .card button').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'newWindow', session: work.session, revision: work.revision },
  })
})

it('filters active, pinned and audible pages, retaining their original position and grouping restrictions', async () => {
  const windows = structuredClone(work.windows)
  windows[1].tabs[0].audible = true
  read.mockResolvedValue({ ...snapshot, profiles: [{ ...work, windows }] })
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  const filter = panel.get('[aria-label="标签状态"]')
  for (const [state, position] of [['active', 2], ['pinned', 4], ['audible', 1]]) {
    await filter.setValue(state)
    expect(panel.findAll('.tab')).toHaveLength(1)
    expect(panel.get('.tab').text()).toContain('第 ' + position + ' 页')
    expect(panel.get<HTMLInputElement>('.tab input').element.disabled).toBe(state !== 'active')
  }
  await panel.get('[aria-label="搜索标签"]').setValue('固定页')
  expect(panel.find('.tab').exists()).toBe(false)
  await panel.get('#clear-tab-filters').trigger('click')
  expect(panel.findAll('.tab')).toHaveLength(6)
  expect(run).not.toHaveBeenCalled()
})

it('requires distinct confirmation for closing, discarding and moving a single page', async () => {
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  await panel.get('[aria-label="管理项目首页"]').trigger('click')
  expect(panel.get<HTMLButtonElement>('.manage .danger').element.disabled).toBe(true)
  for (const [button, kind] of [['关闭标签', 'closeTab'], ['休眠', 'discardTab'], ['移动到此窗口', 'moveTab']]) {
    await panel.get('[aria-label="管理项目文档"]').trigger('click')
    await panel.findAll('.manage button').find(item => item.text() === button)!.trigger('click')
    expect(panel.get('.review').text()).toContain('项目文档')
    if (kind === 'moveTab') {
      expect(panel.get('.review').text()).toContain('移入窗口 1 · 现有 1 页')
      expect(panel.get('.review').text()).toContain('另一窗口')
    }
    expect(run).not.toHaveBeenCalled()
    await panel.get('#confirm-chrome').trigger('click')
    await flushPromises()
    expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
      action: { kind, windowId: 32, tabIds: [1], session: 41, revision: 5, ...(kind === 'moveTab' ? { targetWindowId: 31 } : {}) },
    })
    run.mockClear()
  }
})

it('cancels a review with Escape, on timeout and on disconnection with another profile still online', async () => {
  const panel = await open()
  const disconnect = panel.findAll('.identity-line button')[1]
  await disconnect.trigger('click')
  await panel.get('.review').trigger('keydown', { key: 'Escape' })
  expect(panel.find('.review').exists()).toBe(false)
  await disconnect.trigger('click')
  await advance(60_000)
  expect(panel.find('.review').exists()).toBe(false)
  expect(panel.text()).toContain('确认已过期')
  await disconnect.trigger('click')
  read.mockResolvedValue({ ...snapshot, profiles: [other] })
  await advance()
  expect(panel.text()).toContain('所选资料已断开')
  expect(panel.find('#confirm-chrome').exists()).toBe(false)
  expect(run).not.toHaveBeenCalled()
})

it('clears private rows on failed reads and ignores a late response after hiding', async () => {
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  read.mockRejectedValueOnce('private details')
  await advance()
  expect(panel.text()).not.toContain('项目文档')
  expect(panel.text()).not.toContain('private details')
  let finish!: (value: ChromeStatus) => void
  read.mockReturnValueOnce(new Promise<ChromeStatus>(resolve => { finish = resolve }))
  await advance(10_000)
  expect(read).toHaveBeenCalledTimes(3)
  await panel.setProps({ visible: false })
  finish(snapshot)
  await advance(10_000)
  expect(panel.text()).not.toContain('项目文档')
  expect(read).toHaveBeenCalledTimes(3)
  await panel.setProps({ visible: true })
  await flushPromises()
  expect(panel.text()).toContain('项目文档')
  panel.unmount()
  expect(vi.getTimerCount()).toBe(0)
})

async function interruptProfiles(panel: Awaited<ReturnType<typeof open>>, reason: string) {
  if (reason === 'hidden') {
    await panel.setProps({ visible: false })
  } else {
    if (reason === 'empty') read.mockResolvedValueOnce({ ...snapshot, profiles: [] })
    else read.mockRejectedValueOnce('temporary')
    await advance()
  }
  expect(panel.find('.profiles').exists()).toBe(false)
  expect(panel.find('.review').exists()).toBe(false)
  expect(panel.text()).not.toContain('另一窗口')
  if (reason === 'hidden') {
    await panel.setProps({ visible: true })
    await flushPromises()
  } else await advance()
}

it.each(['read failure', 'hidden'])('restores only the selected session after %s and rejects stale confirmations', async reason => {
  const personal = { ...other, tabsEnabled: true, windows: work.windows }
  read.mockResolvedValue({ ...snapshot, profiles: [work, personal] })
  const panel = await open()
  await panel.findAll('.profiles button')[1].trigger('click')
  await panel.get('#chrome-tabs').trigger('click')
  await panel.get('[aria-label="选择普通窗口"]').setValue('31')
  await panel.get('[aria-label="搜索标签"]').setValue('另一窗口')
  await panel.get('.tab input').setValue(true)
  await panel.get('#chrome-profile-search').setValue('个人')
  await panel.findAll('.identity-line button')[1].trigger('click')
  const staleConfirm = panel.get('#confirm-chrome')
  await interruptProfiles(panel, reason)
  expect(panel.get('.identity-line h2').text()).toBe('个人')
  expect(panel.get('[aria-label="选择普通窗口"]').element).toHaveProperty('value', '32')
  expect(panel.get('[aria-label="搜索标签"]').element).toHaveProperty('value', '')
  expect(panel.get('#chrome-profile-search').element).toHaveProperty('value', '')
  expect(panel.get('.list-head').text()).toContain('已选 0')
  expect(panel.find('.review').exists()).toBe(false)
  await panel.findAll('.identity-line button')[1].trigger('click')
  await staleConfirm.trigger('click')
  expect(run).not.toHaveBeenCalled()
  await panel.get('.review').trigger('keydown', { key: 'Escape' })
  await panel.get('#chrome-windows').trigger('click')
  await panel.get('.list-head button').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'newWindow', session: other.session, revision: other.revision },
  })
})

it.each(['read failure', 'hidden', 'empty'])('requires an explicit choice if the original session disappeared after %s', async reason => {
  const panel = await open()
  await panel.findAll('.profiles button')[1].trigger('click')
  await panel.findAll('.identity-line button')[1].trigger('click')
  const staleConfirm = panel.get('#confirm-chrome')
  const replacement = { ...other, session: 55 }
  read.mockResolvedValue({ ...snapshot, profiles: [work, replacement] })
  await interruptProfiles(panel, reason)
  expect(panel.text()).toContain('所选资料已断开')
  expect(panel.find('.profiles [aria-pressed="true"]').exists()).toBe(false)
  expect(panel.find('.list-head').exists()).toBe(false)
  await staleConfirm.trigger('click')
  expect(run).not.toHaveBeenCalled()
  await panel.findAll('.profiles button')[1].trigger('click')
  await panel.get('.list-head button').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'newWindow', session: replacement.session, revision: replacement.revision },
  })
})

it('stops polling immediately when the native window is hidden before the visibility event', async () => {
  const panel = await open()
  read.mockRejectedValueOnce('hidden')
  await advance(20_000)
  expect(panel.find('.profiles').exists()).toBe(false)
  expect(read).toHaveBeenCalledTimes(2)
  await panel.setProps({ visible: false })
  await panel.setProps({ visible: true })
  await flushPromises()
  expect(panel.find('.profiles').exists()).toBe(true)
})

function organizerSnapshot() {
  const idle = Date.now() - 125 * 60_000
  const tabs = [
    { ...tab, id: 1, title: '重复文档', duplicateOf: 1, lastAccessed: idle },
    { ...tab, id: 2, title: '重复文档', duplicateOf: 1, lastAccessed: idle + 1 },
    { ...tab, id: 3, title: '重复文档', duplicateOf: 1, lastAccessed: idle + 2 },
    { ...tab, id: 4, title: '过期文档', lastAccessed: idle },
    { ...tab, id: 5, title: '最近文档', lastAccessed: idle + 60 * 60_000 },
    { ...tab, id: 6, title: '可分组' }, { ...tab, id: 7, title: '排除我' },
    { ...tab, id: 9, title: '活动页', active: true },
  ]
  return { ...snapshot, profiles: [
    { ...work, windows: [work.windows[0], { ...work.windows[1], tabs }] }, other,
  ] }
}

function scheduled() {
  const state = organizerSnapshot()
  const at = Date.now()
  const schedule: ChromeSchedule = {
    token: 106, options: { session: 41, windowId: 32, group: true, duplicates: true, idleMinutes: 120, intervalMinutes: 30 },
    running: false, lastAt: at, reviewAt: at, nextAt: at + 30 * 60_000, result: 'review', count: 0,
    review: [
      { kind: 'closeDuplicates', revision: 5, windowId: 32, tabIds: [1, 2], keepTabId: 3 },
      { kind: 'discardIdle', revision: 5, windowId: 32, tabIds: [4], idleMinutes: 120 },
    ],
  }
  const profile: Profile = { ...state.profiles[0], organizer: { history: [], rules: [] } }
  return { ...state, profiles: [profile, other], schedule }
}

it('keeps a completed group visible when the reply arrives after a clock jump', async () => {
  const state = scheduled()
  read.mockResolvedValue({ ...state, schedule: {
    ...state.schedule, nextAt: null, result: 'clock', count: 2, reviewAt: null, review: [],
  } })
  const panel = await open()
  await panel.get('#chrome-schedule').trigger('click')
  expect(panel.get('.schedule').text()).toContain('已分组 2 页 · 系统时间发生变化或唤醒延迟')
  expect(panel.get('.schedule').text()).toContain('定时整理已暂停')
  expect(panel.find('#schedule-recheck').exists()).toBe(false)
})

it('requires a preview token and explicit grouping consent, reports schedule changes without a new Chrome revision', async () => {
  const state = scheduled()
  read.mockResolvedValue({ ...state, schedule: null })
  const panel = await open()
  await panel.get('#chrome-schedule').trigger('click')
  expect(panel.get<HTMLButtonElement>('#schedule-preview').element.disabled).toBe(true)
  for (const id of ['group', 'idle', 'duplicates']) await panel.get('#schedule-' + id).setValue(true)
  run.mockResolvedValueOnce({ token: 106, actions: [...state.schedule.review,
    { kind: 'classifyTabs', revision: 5, windowId: 32, tabIds: [6, 7], name: 'docs.example' }] })
  await panel.get('#schedule-preview').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_schedule_preview', { options: state.schedule.options, revision: 5 })
  expect(panel.get('.schedule').text()).toContain('保留第 3 页')
  expect(panel.get('.schedule').text()).toContain('收起到托盘后继续')
  expect(panel.get<HTMLButtonElement>('#schedule-start').element.disabled).toBe(true)
  await panel.get('#schedule-allow-group').setValue(true)
  read.mockResolvedValue(state)
  await panel.get('#schedule-start').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenLastCalledWith('chrome_schedule', { change: { kind: 'start', token: 106, allowGroup: true } })
  expect(panel.emitted('schedule')?.at(-1)).toEqual([106])
  expect(panel.get('.schedule').text()).toContain('下次')
  await panel.get('#chrome-tabs').trigger('click')
  expect(panel.get<HTMLButtonElement>('#auto-organize').element.disabled).toBe(true)
  await panel.get('.schedule-summary button').trigger('click')
  read.mockResolvedValue({ ...state, schedule: null })
  await panel.get('#schedule-stop').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenLastCalledWith('chrome_schedule', { change: { kind: 'stop', token: 106 } })
  expect(panel.emitted('schedule')?.at(-1)).toEqual([null])
  expect(panel.find('#schedule-stop').exists()).toBe(false)
})

it.each(['timeout', 'revision', 'hidden', 'window'])('cancels schedule previews on %s', async reason => {
  const state = { ...scheduled(), schedule: null }
  read.mockResolvedValue(state)
  const panel = await open()
  await panel.get('#chrome-schedule').trigger('click')
  await panel.get('#schedule-idle').setValue(true)
  run.mockResolvedValueOnce({ token: 27, actions: [] })
  await panel.get('#schedule-preview').trigger('click')
  await flushPromises()
  expect(panel.find('#schedule-start').exists()).toBe(true)
  if (reason === 'timeout') await advance(60_000)
  if (reason === 'revision') {
    read.mockResolvedValue({ ...state, profiles: [{ ...state.profiles[0], revision: 6 }] })
    await advance()
  }
  if (reason === 'hidden') await panel.setProps({ visible: false })
  if (reason === 'window') await panel.get('[aria-label="选择普通窗口"]').setValue('31')
  expect(panel.find('#schedule-start').exists()).toBe(false)
  expect(run).toHaveBeenCalledTimes(1)
})

it('rechecks a changed snapshot without grouping and invalidates earlier selections and confirmation on a new round', async () => {
  const state = scheduled()
  read.mockResolvedValue(state)
  const panel = await open()
  await panel.get('#chrome-schedule').trigger('click')
  const copy = '[aria-label="待确认关闭重复页第 1 页"]'
  await panel.get(copy).setValue(true)
  const plan = { ...state.schedule, reviewAt: Date.now() + 1500,
    review: state.schedule.review.map(action => ({ ...action, revision: 6 })) }
  const profiles = [{ ...state.profiles[0], revision: 6 }]
  read.mockResolvedValue({ ...state, profiles, schedule: { ...plan, reviewAt: null, review: [] } })
  await advance()
  expect(panel.find(copy).exists()).toBe(false)
  read.mockResolvedValue({ ...state, profiles, schedule: plan })
  await panel.get('#schedule-recheck').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_schedule', { change: { kind: 'review', token: 106, revision: 6 } })
  expect(panel.get<HTMLInputElement>(copy).element.checked).toBe(false)
  await panel.get(copy).setValue(true)
  await panel.findAll('.schedule button').find(button => button.text() === '核对关闭')!.trigger('click')
  expect(panel.get('.review').text()).toContain('保留第 3 页')
  read.mockResolvedValue({ ...state, profiles, schedule: { ...plan, lastAt: Date.now() + 1500, review: [], reviewAt: null } })
  await advance()
  expect(panel.find('#confirm-chrome').exists()).toBe(false)
  expect(run).toHaveBeenCalledTimes(1)
})

it.each([0, 1])('submits scheduled review %i only after checking a subset and confirming the same round', async index => {
  const state = scheduled()
  read.mockResolvedValue(state)
  const panel = await open()
  await panel.get('#chrome-schedule').trigger('click')
  const label = index === 0 ? '待确认关闭重复页第 2 页' : '待确认休眠第 4 页'
  await panel.get('[aria-label="' + label + '"]').setValue(true)
  await panel.findAll('.schedule button').find(button => button.text() === (index === 0 ? '核对关闭' : '核对休眠'))!.trigger('click')
  expect(run).not.toHaveBeenCalled()
  expect(panel.get('.review').text()).toContain('草稿')
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  const { token, reviewAt, lastAt, review } = state.schedule
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_schedule', {
    change: { kind: 'submit', proof: { token, reviewAt, lastAt },
      action: { ...review[index], tabIds: [index === 0 ? 2 : 4], session: 41 } },
  })
})
async function openOrganizer(state = organizerSnapshot()) {
  read.mockResolvedValue(state)
  const panel = await open()
  await panel.get('#chrome-tabs').trigger('click')
  await panel.get('#auto-organize').trigger('click')
  return panel
}

it('reviews just the renamed site group and respects exclusions without moving duplicates or idle tabs', async () => {
  const panel = await openOrganizer()
  expect(panel.get('.organizer').text()).not.toContain('另一窗口')
  expect(panel.get('.organizer details').text()).toContain('当前页')
  const site = panel.get('.classifyTabs')
  expect(site.findAll('[type=checkbox]')).toHaveLength(3)
  const name = site.get<HTMLInputElement>('input[type=text]')
  expect(name.element.value).toBe('docs.example')
  await name.setValue('x'.repeat(25))
  expect(site.get<HTMLButtonElement>('.review-button').element.disabled).toBe(true)
  await name.setValue(' 验收 ')
  await site.get('[aria-label="本轮保护第 7 页"]').trigger('click')
  expect(site.get<HTMLInputElement>('[aria-label="分组第 7 页"]').element.disabled).toBe(true)
  await site.get('[aria-label="分组第 6 页"]').setValue(false)
  expect(site.get<HTMLButtonElement>('.review-button').element.disabled).toBe(true)
  await site.get('[aria-label="分组第 6 页"]').setValue(true)
  await site.get('.review-button').trigger('click')
  expect(panel.get('.review').text()).toContain('验收')
  expect(panel.get('.review').text()).not.toContain('排除我')
  expect(run).not.toHaveBeenCalled()
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'classifyTabs', session: 41, revision: 5, windowId: 32, name: '验收', tabIds: [5, 6] },
  })
  expect(panel.find('.organizer').exists()).toBe(false)
})

it('makes explicit keeper choices, never closes a protected copy and reports partial closure without retry', async () => {
  const panel = await openOrganizer()
  const copies = panel.get('.closeDuplicates')
  const preview = copies.get<HTMLButtonElement>('.review-button')
  expect(preview.element.disabled).toBe(true)
  expect(copies.get<HTMLInputElement>('[aria-label="保留第 3 页"]').element.checked).toBe(true)
  await copies.get('[aria-label="关闭第 1 页"]').setValue(true)
  await copies.get('[aria-label="保留第 1 页"]').setValue(true)
  expect(copies.get<HTMLInputElement>('[aria-label="关闭第 1 页"]').element.checked).toBe(false)
  expect(preview.element.disabled).toBe(true)
  await copies.get('[aria-label="关闭第 2 页"]').setValue(true)
  await copies.get('[aria-label="本轮保护第 2 页"]').trigger('click')
  expect(preview.element.disabled).toBe(true)
  await copies.get('[aria-label="关闭第 3 页"]').setValue(true)
  await preview.trigger('click')
  expect(panel.get('.review').text()).toContain('保留第 1 页')
  expect(panel.get('.review').text()).toContain('草稿')
  expect(panel.get('.review ul').text()).toContain('3. 重复文档')
  expect(panel.get('.review ul').text()).not.toContain('2. 重复文档')
  expect(panel.get('#confirm-chrome').classes()).toContain('danger')
  expect(run).not.toHaveBeenCalled()
  run.mockRejectedValueOnce('partial')
  await panel.get('#confirm-chrome').trigger('click')
  await advance(6000)
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'closeDuplicates', session: 41, revision: 5, windowId: 32, keepTabId: 1, tabIds: [3] },
  })
  expect(panel.get('[role=alert]').text()).toContain('只有部分操作完成')
  expect(panel.text()).not.toContain('已关闭选中的重复页')
})

it('retains site edits across a temporary idle split and excludes pages protected while split', async () => {
  const state = organizerSnapshot()
  state.profiles[0].windows[1].tabs = [
    { ...tab, id: 1, lastAccessed: Date.now() - 65 * 60_000 },
    { ...tab, id: 2, lastAccessed: Date.now() - 5 * 60_000 },
  ]
  const panel = await openOrganizer(state)
  const threshold = panel.get('[aria-label="闲置时长"]')
  await panel.get('.classifyTabs input[type=text]').setValue('验收')
  await panel.get('[aria-label="分组第 2 页"]').setValue(false)
  await threshold.setValue('60')
  expect(panel.find('.classifyTabs').exists()).toBe(false)
  expect(panel.get<HTMLInputElement>('[aria-label="休眠第 1 页"]').element.checked).toBe(false)
  await threshold.setValue('120')
  expect(panel.get<HTMLInputElement>('.classifyTabs input[type=text]').element.value).toBe('验收')
  expect(panel.get<HTMLInputElement>('[aria-label="分组第 1 页"]').element.checked).toBe(true)
  expect(panel.get<HTMLInputElement>('[aria-label="分组第 2 页"]').element.checked).toBe(false)
  await threshold.setValue('60')
  await panel.get('[aria-label="本轮保护第 1 页"]').trigger('click')
  await threshold.setValue('120')
  expect(panel.get<HTMLInputElement>('[aria-label="分组第 1 页"]').element.checked).toBe(false)
  expect(panel.get('.classifyTabs .footer').text()).toContain('已选 0 页')
  expect(run).not.toHaveBeenCalled()
})

it('recomputes idle membership for the chosen duration and submits only explicitly checked pages', async () => {
  const panel = await openOrganizer()
  expect(panel.get('.discardIdle').findAll('[type=checkbox]')).toHaveLength(1)
  await panel.get('[aria-label="休眠第 4 页"]').setValue(true)
  await panel.get('[aria-label="闲置时长"]').setValue('60')
  expect(panel.get('.discardIdle').findAll('[type=checkbox]')).toHaveLength(2)
  expect(panel.get<HTMLButtonElement>('.discardIdle .review-button').element.disabled).toBe(true)
  expect(panel.get('.classifyTabs').text()).not.toContain('最近文档')
  await panel.get('[aria-label="休眠第 5 页"]').setValue(true)
  await panel.get('.discardIdle .review-button').trigger('click')
  expect(panel.get('.review').text()).toContain('60 分钟')
  expect(panel.get('.review').text()).toContain('草稿')
  expect(run).not.toHaveBeenCalled()
  await panel.get('#confirm-chrome').trigger('click')
  await flushPromises()
  expect(run).toHaveBeenCalledExactlyOnceWith('chrome_action', {
    action: { kind: 'discardIdle', session: 41, revision: 5, windowId: 32, idleMinutes: 60, tabIds: [5] },
  })
})

it.each(['expired', 'hidden', 'revision', 'window', 'profile', 'disconnected'])(
  'invalidates duplicate closure when %s', async reason => {
    const panel = await openOrganizer()
    await panel.get('[aria-label="关闭第 1 页"]').setValue(true)
    await panel.get('.closeDuplicates .review-button').trigger('click')
    expect(panel.find('#confirm-chrome').exists()).toBe(true)
    if (reason === 'expired') await advance(60_000)
    if (reason === 'hidden') await panel.setProps({ visible: false })
    if (reason === 'window') await panel.get('[aria-label="选择普通窗口"]').setValue('31')
    if (reason === 'profile') await panel.findAll('.profiles button')[1].trigger('click')
    if (reason === 'revision' || reason === 'disconnected') {
      const next = organizerSnapshot()
      next.profiles[0].revision++
      if (reason === 'disconnected') next.profiles.shift()
      read.mockResolvedValue(next)
      await advance()
    }
    expect(panel.find('#confirm-chrome').exists()).toBe(false)
    if (reason !== 'expired') expect(panel.find('.organizer').exists()).toBe(false)
    expect(run).not.toHaveBeenCalled()
  },
)
