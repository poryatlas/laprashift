// @vitest-environment jsdom
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import * as ai from './ai'
import AiAnalysis from './AiAnalysis.vue'
import AiTabs from './AiTabs.vue'

const chat: ai.AiConfig = {
  source: 'custom', provider: '示例', baseUrl: 'https://model.example/v1',
  model: 'test-chat', api: 'chat', auth: 'none',
}
const reasoning: ai.AiConfig = {
  source: 'custom', provider: 'custom', baseUrl: 'https://api.openai.com/v1',
  model: 'gpt-5', api: 'responses', auth: 'bearer', proxyPort: 10808,
}
const pi: ai.AiConfig = { ...chat, source: 'pi', provider: '示例 Pi', auth: 'pi' }
const status: ai.AiStatus = {
  revision: 11, libraryRevision: 5, current: chat, previous: null,
  savedBases: [reasoning.baseUrl], favorites: [reasoning, pi],
}
const tabs = [1, 2].map(id => ({
  id, host: 'tab' + id + '.example', title: '标题', active: false, pinned: false, audible: false,
  discarded: false, loading: false, grouped: false, canDiscard: true, canClose: true,
}))

enableAutoUnmount(afterEach)
beforeEach(() => {
  vi.spyOn(ai, 'readAi').mockResolvedValue(status)
  vi.spyOn(ai, 'classifyAi').mockResolvedValue([])
})
afterEach(() => { vi.restoreAllMocks() })

async function openTabs(state = status) {
  vi.mocked(ai.readAi).mockResolvedValue(state)
  const panel = mount(AiTabs, { props: { tabs, initial: [] } })
  await flushPromises()
  return panel
}

it('starts at the global model and distinguishes routes while skipping duplicate and empty favorites', async () => {
  const proxied = { ...chat, proxyPort: 7890 }
  const unlinked = { ...chat, auth: 'bearer' } as const
  const state = { ...status, favorites: [{ ...chat, model: '' }, { ...chat }, proxied, unlinked] }
  const panel = await openTabs(state)
  const model = panel.get<HTMLSelectElement>('.ai-model')
  expect(model.element.options).toHaveLength(3)
  expect(model.element.selectedOptions[0].text).toContain('全局默认')
  expect(panel.get('.recipient').text()).toContain('直连')
  expect(panel.find('.ai-effort').exists()).toBe(false)
  await model.setValue('1')
  expect(panel.get('.recipient').text()).toContain('127.0.0.1:7890')
  await model.setValue('2')
  expect(panel.get('[role=alert]').text()).toContain('未关联密钥')
  expect(panel.get<HTMLButtonElement>('.ai-confirm').element.disabled).toBe(true)
  await model.setValue('0')
  expect(ai.classifyAi).not.toHaveBeenCalled()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(vi.mocked(ai.classifyAi).mock.calls[0][0]).toBe(state)
})

it('lets a monitor preview override an unusable default and locks the reviewed route and effort until closed', async () => {
  const current = { ...chat, auth: 'bearer' } as const
  const state = { ...status, current }
  vi.mocked(ai.readAi).mockResolvedValue(state)
  let finish!: (result: ai.AiAnalysis) => void
  const analyze = vi.spyOn(ai, 'analyzeAi').mockReturnValue(new Promise(resolve => { finish = resolve }))
  const panel = mount(AiAnalysis, { props: {
    source: 'history', points: [{ at: 1_700_000_000_000, bytes: 1048576, processes: 2, gap: false }],
  } })
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  expect(panel.get<HTMLButtonElement>('.ai-confirm').element.disabled).toBe(true)
  const model = panel.get<HTMLSelectElement>('.ai-model')
  await model.setValue('1')
  const recipient = panel.get('.recipient').text()
  expect(recipient).toContain(reasoning.baseUrl)
  expect(recipient).toContain('Responses')
  expect(recipient).toContain('127.0.0.1:10808')
  expect(recipient).toContain('不会回退到直连')
  const effort = panel.get<HTMLSelectElement>('.ai-effort')
  expect(effort.element.selectedIndex).toBe(0)
  await effort.setValue('high')
  expect(analyze).not.toHaveBeenCalled()
  await panel.get('.ai-confirm').trigger('click')
  expect(analyze).toHaveBeenCalledExactlyOnceWith({ ...state, current: reasoning, effort: 'high' },
    expect.objectContaining({ scope: 'chrome', endMiB: 1 }))
  expect(model.element.disabled && effort.element.disabled).toBe(true)
  finish({ observations: ['读数'], uncertainties: ['未知'], suggestions: ['建议'] })
  await flushPromises()
  expect(model.element.disabled && effort.element.disabled).toBe(true)
  expect(panel.get('.ai-result').text()).toContain('读数')
  await panel.get('.ai-cancel').trigger('click')
  await panel.get('.ai-analysis').trigger('click')
  await flushPromises()
  expect(panel.get<HTMLSelectElement>('.ai-model').element.selectedIndex).toBe(0)
  expect(panel.get('.recipient').text()).toContain(current.baseUrl)
  expect(state.current).toBe(current)
  expect(state).not.toHaveProperty('effort')
})

it('reopens the tab preview for manual confirmation after failure and clears effort on every model change', async () => {
  vi.mocked(ai.classifyAi).mockRejectedValueOnce('timeout')
  const panel = await openTabs()
  await panel.get('.ai-titles').setValue(true)
  const model = panel.get('.ai-model')
  await model.setValue('1')
  await panel.get('.ai-effort').setValue('low')
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(panel.get('[role=alert]').text()).toContain('超时')
  expect(panel.find('.ai-confirm').exists()).toBe(false)
  await model.setValue('2')
  expect(panel.find('.ai-effort').exists()).toBe(false)
  expect(panel.find('.duration').exists()).toBe(false)
  expect(panel.get('.recipient').text()).toContain('临时工作目录')
  expect(panel.get('.recipient').text()).toContain('Chat Completions')
  expect(panel.text()).toContain('重试可能重复计费')
  expect(panel.get<HTMLInputElement>('.ai-titles').element.checked).toBe(true)
  await model.setValue('1')
  expect(panel.get<HTMLSelectElement>('.ai-effort').element.selectedIndex).toBe(0)
  await model.setValue('2')
  expect(ai.classifyAi).toHaveBeenCalledTimes(1)
  expect(ai.readAi).toHaveBeenCalledTimes(1)
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  const calls = vi.mocked(ai.classifyAi).mock.calls
  expect(calls).toHaveLength(2)
  expect(calls[1][0]).toEqual({ ...status, current: pi, effort: undefined })
  expect(calls[1][1]).toEqual(calls[0][1])
})

it.each(['stale', 'network'])('reloads the default and drops all overrides on review after %s', async reason => {
  vi.mocked(ai.classifyAi).mockRejectedValueOnce(reason)
  const panel = await openTabs()
  await panel.get('.ai-model').setValue('1')
  await panel.get('.ai-effort').setValue('high')
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  if (reason === 'stale') expect(panel.find('.ai-model').exists()).toBe(false)
  const next = { ...status, current: reasoning, revision: 12, libraryRevision: 6 }
  vi.mocked(ai.readAi).mockResolvedValue(next)
  await panel.get('button:not(.ai-settings)').trigger('click')
  await flushPromises()
  expect(panel.get<HTMLSelectElement>('.ai-model').element.selectedIndex).toBe(0)
  expect(panel.get<HTMLSelectElement>('.ai-effort').element.selectedIndex).toBe(0)
  expect(ai.classifyAi).toHaveBeenCalledTimes(1)
  await panel.get('.ai-effort').setValue('medium')
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(vi.mocked(ai.classifyAi).mock.calls[1][0]).toEqual({ ...next, effort: 'medium' })
})

it('leaves the global model available when the favorites library cannot be read', async () => {
  const state = { ...status, current: reasoning, libraryUnavailable: true }
  const panel = await openTabs(state)
  expect(panel.find('.ai-model').exists()).toBe(false)
  expect(panel.get('.recipient').text()).toContain(reasoning.baseUrl)
  const effort = panel.get<HTMLSelectElement>('.ai-effort')
  await effort.setValue('high')
  await effort.setValue(effort.element.options[0].value)
  expect(ai.classifyAi).not.toHaveBeenCalled()
  await panel.get('.ai-confirm').trigger('click')
  await flushPromises()
  expect(vi.mocked(ai.classifyAi).mock.calls[0][0]).toBe(state)
})

it('does not offer a Pi favorite whose approved executable is no longer selected', async () => {
  const panel = await openTabs({ ...status, favorites: [pi], inactiveFavorites: [0] })
  expect(panel.find('select').exists()).toBe(false)
  expect(panel.get('.recipient').text()).toContain(chat.model)
})

it('keeps rules-only mode local even with available favorites', async () => {
  const panel = await openTabs({ ...status, current: null })
  expect(panel.text()).toContain('仅用规则')
  expect(panel.find('select').exists()).toBe(false)
  expect(panel.find('.ai-confirm').exists()).toBe(false)
  expect(ai.classifyAi).not.toHaveBeenCalled()
})
