// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import TransferCenter from './TransferCenter.vue'

const settings = { version: 1, entries: [], resident: true, trayAvailable: true, warning: null }
const item = { key: 'app', path: 'C:\\Apps\\Discord.exe', port: 10808 }
const preview = { token: 'reviewed', next: { ...settings, entries: [item] }, changed: true,
  checks: [{ label: 'T3 Code', error: 'transfer_kept' }, { label: 'Discord', error: null }] }

function setup(reply: () => unknown = () => preview) {
  const change = vi.fn().mockResolvedValue(true)
  const commands = vi.fn((command: string) => {
    if (command === 'preview_transfer') return reply()
    if (command === 'backup_preferences') return
    throw new Error('unexpected command')
  })
  mockIPC(commands)
  const panel = mount(TransferCenter, { props: { visible: true, saving: false, settings, change }, global: { stubs: { LegacyHistory: true } } })
  return { panel, change, commands }
}
afterEach(clearMocks)
enableAutoUnmount(afterEach)

it('previews the preset without writing and confirms with only the reviewed token', async () => {
  const { panel, change, commands } = setup()
  expect(commands).not.toHaveBeenCalled()
  await panel.get('#preset-preview').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('保留已保存')
  expect(panel.text()).toContain('Discord · 将添加')
  expect(panel.text()).toContain('保存时路径 · ' + item.path)
  await panel.get('#cancel-transfer').trigger('click')
  expect(change).not.toHaveBeenCalled()
  await panel.get('#preset-preview').trigger('click')
  await flushPromises()
  await panel.get('#apply-transfer').trigger('click')
  await flushPromises()
  expect(change).toHaveBeenCalledExactlyOnceWith('apply_transfer', { source: 'preset', token: 'reviewed' })
  expect(panel.emitted('applied')).toHaveLength(1)
  expect(panel.find('#apply-transfer').exists()).toBe(false)
})

it('does not offer an identical or stale restore after settings change or hide', async () => {
  let resolve!: (value: typeof preview) => void
  const { panel, change } = setup(() => new Promise(r => { resolve = r }))
  await panel.get('#restore-preview').trigger('click')
  await panel.setProps({ visible: false })
  resolve(preview)
  await flushPromises()
  await panel.setProps({ visible: true })
  expect(panel.find('#apply-transfer').exists()).toBe(false)
  await panel.get('#undo-preview').trigger('click')
  resolve({ ...preview, changed: false })
  await flushPromises()
  expect(panel.text()).toContain('无需写入')
  expect(panel.find('#apply-transfer').exists()).toBe(false)
  await panel.setProps({ settings: { ...settings, resident: false } })
  expect(panel.find('#cancel-transfer').exists()).toBe(false)
  expect(change).not.toHaveBeenCalled()
})

it('keeps backup creation separate from restore and explains unreadable snapshots', async () => {
  const { panel, change } = setup(() => Promise.reject('transfer_invalid'))
  await panel.get('#backup').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('备份已保存在本机')
  await panel.get('#restore-preview').trigger('click')
  await flushPromises()
  expect(panel.get('[role=alert]').text()).toContain('备份内容或版本无效')
  expect(change).not.toHaveBeenCalled()
})

it('only allows manual recovery when damaged, including a backup equal to the fallback', async () => {
  const { panel, commands, change } = setup(() => ({ ...preview, next: settings, checks: [] }))
  await panel.setProps({ settings: { ...settings, warning: 'settings_damaged' } })
  const enabled = () => panel.findAll('button:enabled').map(button => button.attributes('id'))
  expect(enabled()).toEqual(['restore-preview'])
  await panel.get('#restore-preview').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('另存损坏原件')
  expect(panel.text()).toContain('本次恢复无法撤销')
  expect(panel.text()).not.toContain('无需写入')
  await panel.get('#cancel-transfer').trigger('click')
  expect(commands).toHaveBeenCalledTimes(1)
  expect(change).not.toHaveBeenCalled()

  await panel.get('#restore-preview').trigger('click')
  await flushPromises()
  await panel.get('#apply-transfer').trigger('click')
  await flushPromises()
  expect(change).toHaveBeenCalledExactlyOnceWith('apply_transfer', { source: 'backup', token: 'reviewed' })
  expect(panel.text()).toContain('原有撤销点未变')
  expect(panel.text()).not.toContain('可从下方撤销')
  expect(panel.emitted('applied')).toHaveLength(1)
})

it.each(['settings_version', 'settings_unavailable'])('keeps transfers read-only for %s', async warning => {
  const { panel, commands, change } = setup()
  await panel.setProps({ settings: { ...settings, warning } })
  expect(panel.findAll('button:enabled')).toHaveLength(0)
  await panel.get('#restore-preview').trigger('click')
  expect(commands).not.toHaveBeenCalled()
  expect(change).not.toHaveBeenCalled()
})
