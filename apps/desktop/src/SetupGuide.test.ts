// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import SetupGuide from './SetupGuide.vue'
import type { Preferences } from './preferences'

const found = { discord: 'found', telegram: 'missing', codex: 'updated', t3: 'ambiguous', legacy: true }
const saved: Preferences = {
  version: 2, resident: true, trayAvailable: true, warning: null,
  endpoints: [{ id: 1, name: '常用', port: 10808 }, { id: 2, name: '备用', port: 10809 }],
  entries: [
    { key: 'a', path: 'C:\\private\\a.exe', port: 10809, endpoint: 2 },
    { key: 'b', path: 'C:\\private\\b.exe', port: 8080 },
    { key: 'c', path: 'C:\\private\\c.exe', port: null },
  ],
}

function setup(settings?: Preferences) {
  const discover = vi.fn().mockResolvedValue(found)
  const probe = vi.fn().mockResolvedValue(true)
  const commands = vi.fn((command: string, args?: unknown) => {
    if (command === 'setup_discover') return discover()
    if (command === 'check_port') return probe(args)
    throw new Error('Unexpected command ' + command)
  })
  mockIPC(commands)
  const guide = mount(SetupGuide, { props: { visible: true, settings } })
  const click = (id: string) => guide.get('#setup-' + id).trigger('click')
  return { guide, click, commands, discover, probe }
}
enableAutoUnmount(afterEach)
afterEach(clearMocks)

it('only shows the proposed scope on entry and allows skipping everything', async () => {
  const { guide, click, commands } = setup(saved)
  await flushPromises()
  expect(guide.get('[aria-current="step"]').text()).toContain('本机检测')
  expect(guide.get('.ports').text()).toContain('10808')
  expect(guide.text()).not.toContain('private')
  await click('skip')
  expect(guide.emitted('finish')).toHaveLength(1)
  expect(guide.emitted('navigate')).toBeUndefined()
  expect(commands).not.toHaveBeenCalled()
})

it('checks only unique, valid preset and saved ports and makes no launch selection', async () => {
  const { guide, click, commands, probe } = setup({
    ...saved, entries: [...saved.entries, ...[0, 65536, 3.1].map(port => ({ key: String(port), path: 'invalid', port }))],
  })
  probe.mockResolvedValueOnce(true).mockResolvedValueOnce(false).mockRejectedValueOnce('check_failed')
  await click('detect')
  await flushPromises()
  expect(commands.mock.calls).toEqual([
    ['setup_discover', {}], ['check_port', { port: 10808 }],
    ['check_port', { port: 10809 }], ['check_port', { port: 8080 }],
  ])
  expect(guide.findAll('.ports li').map(item => item.text())).toEqual([
    '10808 · TCP 可连接', '10809 · TCP 未连通', '8080 · 检测失败',
  ])
  for (const text of ['Discord · 已找到', 'T3 Code · 多个位置', 'Telegram Desktop · 未找到', 'Codex · 安装未通过核验',
    '发现同名文件', 'TCP 连通无法证明代理可用']) expect(guide.text()).toContain(text)
  expect(guide.emitted('navigate')).toBeUndefined()
  await click('next')
  expect(guide.text()).toContain('预览 10808 预设')
  await click('transfer')
  expect(guide.emitted('navigate')).toEqual([['transfer']])
  expect(commands).toHaveBeenCalledTimes(4)
})

it('supports manual setup, navigation and finishing without discovery or optional services', async () => {
  const { guide, click, commands } = setup(saved)
  await click('next')
  await click('back')
  await click('next')
  for (const id of ['launch', 'endpoints', 'overview']) await click(id)
  await click('next')
  expect(guide.text()).toContain('标签管理需另行授权')
  expect(guide.text()).toContain('默认「仅用规则」')
  await click('chrome')
  await click('ai')
  expect(guide.emitted('navigate')).toEqual([['launch'], ['endpoints'], ['overview'], ['chrome'], ['ai']])
  expect(guide.emitted('finish')).toBeUndefined()
  await click('finish')
  expect(guide.emitted('finish')).toHaveLength(1)
  expect(commands).not.toHaveBeenCalled()
})

it('permits retry after unavailable discovery and keeps a fresh profile limited to 10808', async () => {
  const { guide, click, discover, probe } = setup()
  discover.mockRejectedValueOnce('unknown_internal_path').mockResolvedValueOnce({ ...found, legacy: null })
  await click('detect')
  await flushPromises()
  expect(guide.get('[role="alert"]').text()).toContain('重试')
  expect(guide.text()).not.toContain('unknown_internal_path')
  expect(probe).not.toHaveBeenCalled()
  await click('detect')
  await flushPromises()
  expect(guide.text()).toContain('无法核实旧版启动台')
  expect(probe).toHaveBeenCalledExactlyOnceWith({ port: 10808 })
  await click('next')
  expect(guide.find('#setup-transfer').exists()).toBe(false)
  expect(guide.find('#setup-endpoints').exists()).toBe(false)
  await click('launch')
  expect(guide.emitted('navigate')).toEqual([['launch']])
})

it('does not offer to supplement presets if damaged preferences need recovery', async () => {
  const { guide, click, discover } = setup({ ...saved, warning: 'settings_damaged' })
  discover.mockResolvedValueOnce({ ...found, legacy: false })
  await click('detect')
  await flushPromises()
  expect(guide.text()).toContain('附近未发现旧版启动台')
  await click('next')
  expect(guide.text()).toContain('暂不能补齐预设')
  expect(guide.text()).not.toContain('点「预览 10808 预设」')
  await click('transfer')
  expect(guide.emitted('navigate')).toEqual([['transfer']])
})

it('ignores a late discovery after hiding and never auto-runs on resume', async () => {
  const { guide, click, discover, probe } = setup(saved)
  let resolve!: (result: typeof found) => void
  discover.mockReturnValueOnce(new Promise(done => { resolve = done }))
  await click('detect')
  expect(guide.get<HTMLButtonElement>('#setup-detect').element.disabled).toBe(true)
  await guide.setProps({ visible: false })
  expect(guide.get<HTMLButtonElement>('#setup-detect').element.disabled).toBe(true)
  await guide.setProps({ visible: true })
  resolve(found)
  await flushPromises()
  expect(guide.text()).not.toContain('已找到')
  expect(discover).toHaveBeenCalledTimes(1)
  expect(probe).not.toHaveBeenCalled()
})

it.each(['skip', 'hide', 'new settings', 'unmount'])('drops outstanding checks and queued ports on %s', async action => {
  const { guide, click, probe } = setup({
    ...saved, entries: [], endpoints: Array.from({ length: 8 }, (_, id) => ({ id: id + 1, name: String(id), port: 8000 + id })),
  })
  let resolve!: (open: boolean) => void
  probe.mockReturnValue(new Promise(done => { resolve = done }))
  await click('detect')
  await flushPromises()
  expect(probe).toHaveBeenCalledTimes(4)
  if (action === 'skip') await click('skip')
  else if (action === 'hide') await guide.setProps({ visible: false })
  else if (action === 'new settings') await guide.setProps({ settings: saved })
  else guide.unmount()
  resolve(true)
  await flushPromises()
  expect(probe).toHaveBeenCalledTimes(4)
  if (action !== 'unmount') expect(guide.text()).not.toContain('TCP 可连接')
})
