// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import LegacyHistory from './LegacyHistory.vue'

const stats = {
  first: 1, last: 8, rows: 8, valid: 0, missing: 2, baseline: 0, probes: 4, success: 3,
  core: null, apps: [null, null, null],
}
const next = { ...stats, first: 86400, last: 86401, rows: 2, probes: 0, success: 0 }
const quality = { kind: 'quality', total: { ...stats, last: next.last, rows: 10, missing: 4 }, days: [stats, next] }
const traffic = {
  ...stats, probes: 0, success: 0, valid: 2, baseline: 1,
  core: { up: 150, down: 50 }, apps: [{ up: 20, down: 4 }, null, { up: 2, down: 1 }],
}
const monitor = { kind: 'monitor', total: traffic, days: [traffic] }
const history = vi.fn()
const preview = vi.fn()
const save = vi.fn()
const remove = vi.fn()

beforeEach(() => {
  history.mockReset().mockResolvedValue({ revision: 1, entries: [quality] })
  preview.mockReset().mockResolvedValue({ token: 17, report: monitor })
  save.mockReset().mockResolvedValue({ revision: 2, entries: [monitor, quality] })
  remove.mockReset().mockResolvedValue({ revision: 3, entries: [quality] })
  mockIPC((command, args) => {
    if (command === 'legacy_history') return history(args)
    if (command === 'legacy_preview') return preview(args)
    if (command === 'legacy_import') return save(args)
    if (command === 'legacy_remove') return remove(args)
    throw new Error('Unexpected command ' + command)
  })
})
enableAutoUnmount(afterEach)
afterEach(clearMocks)

async function open(visible = true) {
  const panel = mount(LegacyHistory, { props: { visible } })
  await flushPromises()
  return panel
}

it('reads local summaries only when shown and discards a late preview after hiding', async () => {
  const panel = await open(false)
  expect(history).not.toHaveBeenCalled()
  await panel.setProps({ visible: true })
  await flushPromises()
  expect(history).toHaveBeenCalledOnce()
  expect(preview).not.toHaveBeenCalled()
  let done!: (report: unknown) => void
  preview.mockReturnValueOnce(new Promise(resolve => { done = resolve }))
  await panel.get('#legacy-preview').trigger('click')
  await panel.setProps({ visible: false })
  await panel.setProps({ visible: true })
  done({ token: 10, report: monitor })
  await flushPromises()
  expect(history).toHaveBeenCalledTimes(2)
  expect(panel.find('#legacy-import').exists()).toBe(false)
  expect(save).not.toHaveBeenCalled()
})

it('excludes events from the probe denominator and distinguishes missing days from zero success', async () => {
  const panel = await open()
  expect(panel.text()).toContain('成功率 75.0%')
  expect(panel.text()).toContain('缺测标记 4 条')
  await panel.get('select').setValue('1')
  expect(panel.text()).toContain('1970-01-02 00:00:00')
  expect(panel.text()).toContain('成功率 —')
  expect(panel.text()).toContain('失败 0 次')
  await panel.get('select').setValue('0')
  expect(panel.text()).toContain('成功率 75.0%')
  expect(history).toHaveBeenCalledOnce()
})

it('passes only the native preview token and deletes one category at the displayed revision', async () => {
  const panel = await open()
  await panel.get('#legacy-preview').trigger('click')
  await flushPromises()
  expect(preview).toHaveBeenCalledExactlyOnceWith({})
  expect(save).not.toHaveBeenCalled()
  expect(panel.text()).toContain('内核总量200 B')
  expect(panel.text()).toContain('T3 Code 估算24 B')
  expect(panel.text()).toContain('Discord 估算—')
  expect(panel.text()).toContain('Codex 估算3 B')
  expect(panel.text()).toContain('应用估算合计 27 B')
  await panel.get('#legacy-import').trigger('click')
  await flushPromises()
  expect(save).toHaveBeenCalledExactlyOnceWith({ token: 17 })
  expect(panel.find('#legacy-import').exists()).toBe(false)
  await panel.get('#legacy-remove-monitor').trigger('click')
  await flushPromises()
  expect(remove).toHaveBeenCalledExactlyOnceWith({ kind: 'monitor', revision: 2 })
  expect(panel.text()).toContain('成功率 75.0%')
  expect(panel.text()).not.toContain('内核总量')
})

it('warns about replacement even when viewing one day and keeps saved results on cancellation', async () => {
  preview.mockResolvedValueOnce({ token: 4, report: quality })
  save.mockRejectedValueOnce('legacy_cancelled')
  const panel = await open()
  await panel.get('#legacy-preview').trigger('click')
  await flushPromises()
  await panel.get('.draft select').setValue('1')
  expect(panel.text()).toContain('将导入全部 2 天共 10 条记录')
  expect(panel.get('#legacy-import').text()).toContain('替换同类汇总')
  await panel.get('#legacy-import').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('已取消')
  expect(panel.find('.draft').exists()).toBe(true)
  expect(panel.text()).toContain('已保存 · 旧版质量')
})

it('handles cancelled selection, storage errors and expired previews without exposing paths', async () => {
  preview.mockResolvedValueOnce(null).mockRejectedValueOnce('D:/private/monitor.sqlite3')
  const panel = await open()
  await panel.get('#legacy-preview').trigger('click')
  await flushPromises()
  expect(panel.find('[role="alert"]').exists()).toBe(false)
  await panel.get('#legacy-preview').trigger('click')
  await flushPromises()
  expect(panel.get('[role="alert"]').text()).not.toContain('private')
  expect(panel.text()).toContain('已保存 · 旧版质量')
  await panel.get('#legacy-preview').trigger('click')
  await flushPromises()
  save.mockRejectedValueOnce('legacy_changed')
  await panel.get('#legacy-import').trigger('click')
  await flushPromises()
  expect(panel.get('[role="alert"]').text()).toContain('预览已过期')
  expect(panel.find('.draft').exists()).toBe(false)
})
