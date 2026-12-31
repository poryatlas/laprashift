// @vitest-environment jsdom
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import AiSettings from './AiSettings.vue'
import AiTask from './AiTask.vue'
import { effortOptions, type AiConfig, type AiStatus } from './ai'

const call = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke: call }))
const custom: AiConfig = {
  source: 'custom', provider: 'custom', baseUrl: 'https://effort.example/v1',
  api: 'chat', auth: 'bearer', model: 'demo', proxyPort: null,
}
const pi: AiConfig = { ...custom, source: 'pi', provider: 'example', auth: 'pi', model: 'pi-demo' }
const status: AiStatus = {
  current: custom, previous: null, revision: 5, libraryRevision: 7, effortRevision: 9,
  savedBases: [custom.baseUrl], favorites: [pi],
}
const levels = ['none', 'max', 'turbo_2']
const manual: AiStatus = { ...status, effortRevision: 10, effortRules: [{ config: custom, mode: 'manual', levels }] }
enableAutoUnmount(afterEach)
beforeEach(() => { call.mockReset().mockResolvedValue(undefined) })

async function settings(state = status) {
  call.mockResolvedValueOnce(state)
  if (state.current?.source === 'pi') call.mockResolvedValueOnce({ source: 'portable', path: 'C:\\Demo\\pi.exe' })
  const app = mount(AiSettings, { props: { visible: true } })
  await flushPromises()
  const disabled = (selector: string) => app.get<HTMLButtonElement>(selector).element.disabled
  return { app, disabled }
}
async function preview(state = manual) {
  call.mockResolvedValueOnce(state)
  const submit = vi.fn().mockResolvedValue([])
  const panel = mount(AiTask, { props: { title: '预览', confirm: '发送', submit } })
  await flushPromises()
  return { panel, submit }
}

it('saves checked and custom levels separately from credentials, then tests only the selected level', async () => {
  const { app, disabled } = await settings()
  expect(app.get<HTMLDetailsElement>('#ai-effort-settings').element.open).toBe(false)
  expect(app.find('#ai-test-effort').exists()).toBe(false)
  await app.get('#ai-key').setValue('draft-only')
  await app.get('#ai-effort-settings summary').trigger('click')
  expect(app.get('#ai-effort-settings').text()).toContain('reasoning_effort')
  await app.get('#ai-effort-manual').trigger('click')
  expect(disabled('#ai-effort-save')).toBe(true)
  await app.get('input[value=max]').setValue(true)
  await app.get('input[value=none]').setValue(true)
  const extra = app.get('#ai-effort-extra')
  for (const value of ['max', 'Bad', '1', 'a.b', 'x'.repeat(33)]) {
    await extra.setValue(value)
    expect(disabled('#ai-effort-add')).toBe(true)
    expect(disabled('#ai-effort-save')).toBe(true)
  }
  await extra.setValue('turbo_2')
  await app.get('#ai-effort-add').trigger('click')
  expect(call).toHaveBeenCalledTimes(1)
  call.mockResolvedValueOnce(manual)
  await app.get('#ai-effort-save').trigger('click')
  await flushPromises()
  expect(call).toHaveBeenLastCalledWith('ai_effort_save', {
    revision: 5, effortRevision: 9, config: custom, mode: 'manual', levels,
  })
  expect(app.emitted('busy')).toEqual([[true], [false]])
  expect(app.get('#ai-effort-settings summary').text()).toContain('未经验证')
  const picker = app.get<HTMLSelectElement>('#ai-test-effort')
  expect(picker.element.selectedIndex).toBe(0)
  await picker.setValue('turbo_2')
  call.mockResolvedValueOnce({ text: 'OK' })
  await app.get('#ai-connect').trigger('click')
  await flushPromises()
  expect(call.mock.lastCall?.[1].request).toMatchObject({
    task: 'connection', config: custom, effort: 'turbo_2', effortRevision: 10, key: 'draft-only',
  })
  expect(app.find('.report').exists()).toBe(true)
  await app.get('#ai-api').setValue('responses')
  expect(app.get('#ai-effort-settings').text()).toContain('reasoning.effort')
  expect(app.find('.report').exists()).toBe(false)
  expect(app.find('#ai-test-effort').exists()).toBe(false)
  await app.get('#ai-api').setValue('chat')
  expect(app.get<HTMLSelectElement>('#ai-test-effort').element.selectedIndex).toBe(0)
})

it('disables and restores automatic options from the latest matching catalog without sending a test', async () => {
  const current = { ...custom, model: 'discover' }
  const state = { ...status, current }
  const { app } = await settings(state)
  async function list(levels: string[]) {
    call.mockResolvedValueOnce({ models: [current.model], efforts: [{ model: current.model, levels }] })
    await app.get('#ai-list').trigger('click')
    await flushPromises()
  }
  await list(['low', 'max'])
  expect(app.get('#ai-effort-settings summary').text()).toContain('服务商')
  await app.get('#ai-test-effort').setValue('max')
  await list(['max', 'ultra'])
  expect(app.get<HTMLSelectElement>('#ai-test-effort').element.selectedIndex).toBe(0)
  await app.get('#ai-effort-manual').trigger('click')
  expect(app.get<HTMLInputElement>('input[value=ultra]').element.checked).toBe(true)
  expect(app.get<HTMLInputElement>('input[value=low]').element.checked).toBe(false)
  await app.get('#ai-effort-disabled').trigger('click')
  call.mockResolvedValueOnce({ ...state, effortRevision: 10, effortRules: [{ config: current, mode: 'disabled', levels: [] }] })
  await app.get('#ai-effort-save').trigger('click')
  await flushPromises()
  expect(call.mock.lastCall?.[1]).toMatchObject({ mode: 'disabled', levels: [] })
  expect(app.find('#ai-test-effort').exists()).toBe(false)
  await app.get('#ai-effort-auto').trigger('click')
  call.mockResolvedValueOnce({ ...state, effortRevision: 11 })
  await app.get('#ai-effort-save').trigger('click')
  await flushPromises()
  expect(call.mock.lastCall?.[1]).toMatchObject({ mode: 'auto', levels: [], effortRevision: 10 })
  expect(app.get('#ai-test-effort').text()).toContain('ultra')
  expect(call).toHaveBeenCalledTimes(5)
})

it('clears the previous account’s hints and does not reuse draft-key metadata', async () => {
  const current = { ...custom, model: 'account-specific' }
  const { app } = await settings({ ...status, current })
  const result = { models: [current.model], efforts: [{ model: current.model, levels: ['ultra'] }] }
  call.mockResolvedValueOnce(result)
  await app.get('#ai-list').trigger('click')
  await flushPromises()
  await app.get('#ai-test-effort').setValue('ultra')
  await app.get('#ai-key').setValue('new-draft')
  expect(app.find('#ai-test-effort').exists()).toBe(false)
  call.mockResolvedValueOnce(result)
  await app.get('#ai-list').trigger('click')
  await flushPromises()
  expect(effortOptions(current, status)).toEqual([])
})

it('enforces the level limit without mutating saved rules and discards drafts on model changes', async () => {
  const saved = Array.from({ length: 16 }, (_, i) => 'value-' + i)
  const { app, disabled } = await settings({ ...status, effortRules: [{ config: custom, mode: 'manual', levels: saved }] })
  expect(disabled('#ai-effort-extra')).toBe(true)
  expect(disabled('input[value=max]')).toBe(true)
  await app.get('input[value=value-0]').setValue(false)
  expect(disabled('#ai-effort-extra')).toBe(false)
  await app.get('input[value=max]').setValue(true)
  expect(disabled('#ai-effort-extra')).toBe(true)
  expect(saved[0]).toBe('value-0')
  await app.get('#ai-model').setValue('changed')
  await app.get('#ai-model').setValue(custom.model)
  expect(app.get<HTMLInputElement>('input[value=value-0]').element.checked).toBe(true)
  expect(app.get<HTMLInputElement>('input[value=max]').element.checked).toBe(false)
  expect(disabled('#ai-effort-save')).toBe(true)
  expect(call).toHaveBeenCalledTimes(1)
})

it('leaves default requests usable when stored rules are unavailable', async () => {
  const { app, disabled } = await settings({ ...manual, effortUnavailable: true })
  expect(app.find('#ai-effort-save').exists()).toBe(false)
  expect(app.find('#ai-test-effort').exists()).toBe(false)
  expect(disabled('#ai-connect')).toBe(false)
})

it('requires a verified Pi listing and discards cancelled reads even when the caller returns levels late', async () => {
  const { app, disabled } = await settings({ ...status, current: pi })
  expect(call.mock.calls.map(args => args[0])).toEqual(['ai_status', 'ai_pi_info'])
  expect(disabled('#ai-pi-efforts')).toBe(true)
  expect(app.find('#ai-effort-settings').exists()).toBe(false)
  call.mockResolvedValueOnce([pi])
  await app.get('#ai-refresh').trigger('click')
  await flushPromises()
  expect(call).toHaveBeenCalledTimes(3)
  let finish!: (levels: string[]) => void
  call.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await app.get('#ai-pi-efforts').trigger('click')
  expect(disabled('#ai-connect')).toBe(true)
  const ticket = call.mock.lastCall?.[1].ticket
  await app.get('#ai-stop').trigger('click')
  expect(call).toHaveBeenLastCalledWith('ai_cancel', { ticket })
  finish(['high'])
  await flushPromises()
  expect(effortOptions(pi)).toEqual([])
  expect(app.find('#ai-test-effort').exists()).toBe(false)
  call.mockResolvedValueOnce(['off', 'high'])
  await app.get('#ai-pi-efforts').trigger('click')
  await flushPromises()
  await app.get('#ai-test-effort').setValue('high')
  call.mockRejectedValueOnce('pi_version')
  await app.get('#ai-pi-efforts').trigger('click')
  await flushPromises()
  expect(app.find('#ai-test-effort').exists()).toBe(false)
  expect(app.get('[role=alert]').text()).toContain('服务默认')
  expect(disabled('#ai-connect')).toBe(false)
})

it('keeps task levels specific to the chosen recipient and reads Pi only on demand', async () => {
  const favorite = { ...pi, model: 'preview' }
  const state = { ...manual, favorites: [favorite] }
  const { panel, submit } = await preview(state)
  expect(panel.get('.ai-effort-source').text()).toContain('未经验证')
  await panel.get('.ai-effort').setValue('turbo_2')
  await panel.get('.ai-model').setValue('1')
  expect(call).toHaveBeenCalledTimes(1)
  expect(panel.find('.ai-effort').exists()).toBe(false)
  call.mockResolvedValueOnce(['off', 'high'])
  await panel.get('.ai-pi-efforts').trigger('click')
  await flushPromises()
  expect(call).toHaveBeenLastCalledWith('ai_pi_efforts', expect.objectContaining({ config: favorite, revision: 5, libraryRevision: 7, candidate: false }))
  await panel.get('.ai-effort').setValue('off')
  await panel.get('.ai-model').setValue('0')
  expect(panel.get<HTMLSelectElement>('.ai-effort').element.selectedIndex).toBe(0)
  await panel.get('.ai-model').setValue('1')
  expect(panel.get<HTMLSelectElement>('.ai-effort').element.selectedIndex).toBe(0)
  await panel.get('.ai-effort').setValue('high')
  await panel.get('.ai-confirm').trigger('click')
  expect(submit).toHaveBeenCalledExactlyOnceWith({ ...state, current: favorite, effort: 'high' })
})

it('locks the preview during Pi discovery and allows the default if no levels are reported', async () => {
  const current = { ...pi, model: 'no-levels' }
  const state = { ...status, current }
  const { panel, submit } = await preview(state)
  expect(call).toHaveBeenCalledTimes(1)
  let finish!: (levels: string[]) => void
  call.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await panel.get('.ai-pi-efforts').trigger('click')
  expect(panel.get<HTMLSelectElement>('.ai-model').element.disabled).toBe(true)
  expect(panel.get<HTMLButtonElement>('.ai-confirm').element.disabled).toBe(true)
  finish([])
  await flushPromises()
  expect(panel.find('.ai-effort').exists()).toBe(false)
  expect(panel.text()).toContain('服务默认')
  await panel.get('.ai-confirm').trigger('click')
  expect(submit).toHaveBeenCalledExactlyOnceWith(state)
})
