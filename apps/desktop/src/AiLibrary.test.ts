// @vitest-environment jsdom
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import AiSettings from './AiSettings.vue'
import {
  aiChoices, forgetAi, listModels, readAi, readPiInfo, saveAi, saveAiConnection, saveFavorite, testModel,
  type AiConfig, type AiStatus,
} from './ai'

vi.mock('./ai', async importOriginal => ({
  ...await importOriginal<typeof import('./ai')>(),
  readAi: vi.fn(), readPiInfo: vi.fn(), aiChoices: vi.fn(), listModels: vi.fn(), testModel: vi.fn(),
  saveAi: vi.fn(), saveAiConnection: vi.fn(), saveFavorite: vi.fn(), forgetAi: vi.fn(),
}))

const active: AiConfig = {
  source: 'custom', provider: 'custom', baseUrl: 'https://service.example/v1',
  api: 'chat', model: 'original', auth: 'bearer', proxyPort: 7890,
}
const other: AiConfig = { ...active, model: 'other' }
const pi: AiConfig = {
  source: 'pi', provider: 'demo', baseUrl: 'https://pi.example/v1', api: 'responses', model: 'small', auth: 'pi',
}
enableAutoUnmount(afterEach)
beforeEach(() => {
  vi.resetAllMocks()
  vi.mocked(readPiInfo).mockResolvedValue({ source: 'portable', path: 'C:\\Demo\\pi.exe', version: null })
  vi.mocked(testModel).mockResolvedValue([{ kind: 'connection', status: 'passed', ms: 15 }])
})
async function panel(overrides: Partial<AiStatus> = {}) {
  const status: AiStatus = {
    revision: 4, current: active, previous: null, savedBases: [active.baseUrl],
    libraryRevision: 7, favorites: [], ...overrides,
  }
  vi.mocked(readAi).mockResolvedValue(status)
  const app = mount(AiSettings, { props: { visible: true } })
  await flushPromises()
  const disabled = (selector: string) => app.get<HTMLButtonElement>(selector).element.disabled
  return { status, app, disabled }
}

it('bookmarks a listed model without applying it and distinguishes endpoints, protocols and routes', async () => {
  const { status, app, disabled } = await panel()
  vi.mocked(listModels).mockResolvedValueOnce([other.model])
  const saved = { ...status, libraryRevision: 8, favorites: [other] }
  vi.mocked(saveFavorite).mockResolvedValueOnce(saved)
  await app.get('#ai-list').trigger('click')
  await flushPromises()
  await app.get('.models button').trigger('click')
  await app.get('#ai-connect').trigger('click')
  await flushPromises()
  await app.get('#ai-add-favorite').trigger('click')
  await flushPromises()
  expect(saveFavorite).toHaveBeenCalledExactlyOnceWith(status, other, false)
  expect(app.emitted('busy')).toEqual([[true], [false]])
  expect(app.get('#ai-current').text()).toContain(active.model)
  expect(app.get('#ai-favorites').text()).toContain(other.model)
  expect(app.get('#ai-favorites').text()).toContain('127.0.0.1:7890')
  expect(app.find('.report').exists()).toBe(true)
  expect(app.find('.models').exists()).toBe(true)
  expect(disabled('#ai-add-favorite')).toBe(true)
  await app.get('#ai-api').setValue('responses')
  expect(disabled('#ai-add-favorite')).toBe(false)
  await app.get('#ai-api').setValue('chat')
  await app.get('#ai-direct').trigger('click')
  const direct = { ...other, proxyPort: null }
  vi.mocked(saveFavorite).mockResolvedValueOnce({ ...saved, libraryRevision: 9, favorites: [other, direct] })
  await app.get('#ai-add-favorite').trigger('click')
  await flushPromises()
  expect(saveFavorite).toHaveBeenLastCalledWith(saved, direct, false)
  expect(app.findAll('.load-favorite')).toHaveLength(2)
  expect(saveAi).not.toHaveBeenCalled()
  expect(saveAiConnection).not.toHaveBeenCalled()
  await app.get('.load-favorite').trigger('click')
  expect(app.get<HTMLInputElement>('#ai-proxy-port').element.value).toBe('7890')
  await app.get('#ai-apply').trigger('click')
  expect(app.get('#ai-review').text()).toContain(other.model)
  expect(app.get('#ai-review').text()).toContain('127.0.0.1:7890')
  expect(saveAi).not.toHaveBeenCalled()
  vi.mocked(saveAi).mockResolvedValueOnce({ ...saved, current: other, revision: 5 })
  await app.get('#ai-confirm').trigger('click')
  await flushPromises()
  expect(saveAi).toHaveBeenCalledExactlyOnceWith(status.revision, other, '')
})

it('requires a saved key for the exact address and keeps a new key local while removing a favorite', async () => {
  const { status, app, disabled } = await panel({ favorites: [other] })
  await app.get('#ai-key').setValue('unsaved')
  expect(app.get('.candidate').text()).toContain('请先保存连接')
  expect(disabled('#ai-add-favorite')).toBe(true)
  expect(disabled('.load-favorite')).toBe(true)
  await app.get('#ai-add-favorite').trigger('click')
  expect(saveFavorite).not.toHaveBeenCalled()
  const removed = { ...status, libraryRevision: 8, favorites: [] }
  vi.mocked(saveFavorite).mockResolvedValueOnce(removed)
  await app.get('.remove-favorite').trigger('click')
  await flushPromises()
  expect(saveFavorite).toHaveBeenCalledExactlyOnceWith(status, other, true)
  expect(app.get<HTMLInputElement>('#ai-key').element.value).toBe('unsaved')
  expect(app.get('#ai-current').text()).toContain(active.model)
  expect(app.find('#ai-favorites').exists()).toBe(false)
  expect(forgetAi).not.toHaveBeenCalled()
  const connection = { ...active, baseUrl: active.baseUrl + '/other', model: '' }
  await app.get('#ai-base').setValue(connection.baseUrl)
  await app.get('#ai-model').setValue('')
  expect(disabled('#ai-add-favorite')).toBe(true)
  await app.get('#ai-key').setValue('replacement')
  expect(disabled('#ai-add-favorite')).toBe(true)
  const linked = { ...removed, connection, revision: 5, savedBases: [active.baseUrl, connection.baseUrl] }
  vi.mocked(saveAiConnection).mockResolvedValueOnce(linked)
  await app.get('#ai-save-connection').trigger('click')
  await app.get('#ai-confirm').trigger('click')
  await flushPromises()
  expect(app.get('#ai-add-favorite').text()).toContain('加入常用连接')
  vi.mocked(saveFavorite).mockResolvedValueOnce({ ...linked, libraryRevision: 9, favorites: [connection] })
  await app.get('#ai-add-favorite').trigger('click')
  await flushPromises()
  expect(saveFavorite).toHaveBeenLastCalledWith(linked, connection, false)
  expect(app.get('#ai-favorites').text()).toContain('未选模型')
  expect(app.get('#ai-current').text()).toContain(active.model)
  expect(disabled('#ai-apply')).toBe(true)
  expect(saveAi).not.toHaveBeenCalled()
  expect(testModel).not.toHaveBeenCalled()
  expect(listModels).not.toHaveBeenCalled()
})

it('loads a connection without activating it and accepts a second unauthenticated receiver', async () => {
  const first: AiConfig = { ...active, auth: 'none', proxyPort: null, model: '', api: 'responses' }
  const { status, app, disabled } = await panel({ current: null, favorites: [first] })
  await app.get('.load-favorite').trigger('click')
  expect(app.get('#ai-current').text()).toContain('仅用规则')
  expect(app.get<HTMLSelectElement>('#ai-api').element.value).toBe('responses')
  expect(app.get('#ai-direct').attributes('aria-pressed')).toBe('true')
  expect(app.find('#ai-key').exists()).toBe(false)
  expect(disabled('#ai-add-favorite')).toBe(true)
  const second = { ...first, baseUrl: 'https://elsewhere.example/v1' }
  await app.get('#ai-base').setValue(second.baseUrl)
  vi.mocked(saveFavorite).mockResolvedValueOnce({ ...status, libraryRevision: 8, favorites: [first, second] })
  await app.get('#ai-add-favorite').trigger('click')
  await flushPromises()
  expect(saveFavorite).toHaveBeenCalledExactlyOnceWith(status, second, false)
  expect(app.findAll('.load-favorite')).toHaveLength(2)
  expect(saveAi).not.toHaveBeenCalled()
  expect(listModels).not.toHaveBeenCalled()
})

it('allows an inactive Pi favorite to be verified again after changing the program', async () => {
  const { status, app, disabled } = await panel({ current: pi, favorites: [pi], inactiveFavorites: [0] })
  expect(app.get('#ai-favorites').text()).toContain('原 Pi 程序')
  expect(disabled('#ai-add-favorite')).toBe(true)
  vi.mocked(aiChoices).mockResolvedValueOnce([pi])
  await app.get('#ai-refresh').trigger('click')
  await flushPromises()
  expect(app.get('#ai-add-favorite').text()).toContain('更新常用项')
  expect(disabled('#ai-add-favorite')).toBe(false)
  vi.mocked(saveFavorite).mockResolvedValueOnce({ ...status, libraryRevision: 8, inactiveFavorites: [] })
  await app.get('#ai-add-favorite').trigger('click')
  await flushPromises()
  expect(saveFavorite).toHaveBeenCalledExactlyOnceWith(status, pi, false)
  expect(disabled('#ai-add-favorite')).toBe(true)
})

it('requires a fresh exact Pi listing before bookmarking and after loading a favorite', async () => {
  const { status, app, disabled } = await panel({ current: pi })
  expect(disabled('#ai-add-favorite')).toBe(true)
  vi.mocked(aiChoices).mockResolvedValueOnce([{ ...pi, preferred: true }])
    .mockResolvedValueOnce([{ ...pi, baseUrl: active.baseUrl }])
  await app.get('#ai-refresh').trigger('click')
  await flushPromises()
  vi.mocked(saveFavorite).mockResolvedValueOnce({ ...status, libraryRevision: 8, favorites: [pi] })
  await app.get('#ai-add-favorite').trigger('click')
  await flushPromises()
  expect(saveFavorite).toHaveBeenCalledExactlyOnceWith(status, pi, false)
  await app.get('.load-favorite').trigger('click')
  expect(aiChoices).toHaveBeenCalledTimes(1)
  expect(disabled('#ai-apply')).toBe(true)
  expect(disabled('#ai-test')).toBe(true)
  await app.get('#ai-refresh').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('原模型或地址已变更')
  expect(disabled('#ai-apply')).toBe(true)
  expect(disabled('#ai-add-favorite')).toBe(true)
  expect(testModel).not.toHaveBeenCalled()
  expect(saveAi).not.toHaveBeenCalled()
})

it('allows removal at capacity, including when the saved key is missing', async () => {
  const favorites = Array.from({ length: 20 }, (_, i) => ({ ...active, model: 'model-' + i }))
  const { status, app, disabled } = await panel({ favorites })
  expect(disabled('#ai-add-favorite')).toBe(true)
  expect(app.get('.candidate').text()).toContain('已满')
  vi.mocked(testModel).mockRejectedValueOnce('missing_key')
  await app.get('#ai-connect').trigger('click')
  await flushPromises()
  expect(app.get('#ai-favorites').text()).toContain('未找到密钥')
  const reduced = { ...status, favorites: favorites.slice(1), libraryRevision: 8 }
  vi.mocked(saveFavorite).mockResolvedValueOnce(reduced)
  await app.get('.remove-favorite').trigger('click')
  await flushPromises()
  expect(saveFavorite).toHaveBeenCalledExactlyOnceWith(status, favorites[0], true)
  expect(disabled('#ai-add-favorite')).toBe(true)
  expect(app.get('.candidate').text()).toContain('请先保存连接')
  await app.get('#ai-auth').setValue('none')
  expect(disabled('#ai-add-favorite')).toBe(false)
})

it('keeps regular settings usable when the library cannot be read or written', async () => {
  const { status, app, disabled } = await panel()
  vi.mocked(saveFavorite).mockRejectedValueOnce('storage')
  await app.get('#ai-add-favorite').trigger('click')
  await flushPromises()
  expect(app.get('[role="alert"]').text()).toContain('本机设置不可用')
  expect(app.find('#ai-favorites').exists()).toBe(false)
  expect(app.get('#ai-current').text()).toContain(active.model)
  vi.mocked(readAi).mockResolvedValueOnce({ ...status, libraryUnavailable: true })
  await app.get('#ai-reload').trigger('click')
  await flushPromises()
  expect(app.get('[role="alert"]').text()).toContain('常用模型与连接暂不可用')
  expect(disabled('#ai-add-favorite')).toBe(true)
  expect(disabled('#ai-save-connection')).toBe(false)
  expect(disabled('#ai-apply')).toBe(false)
  expect(disabled('#ai-test')).toBe(false)
})

it('applies effort only to explicit tests and clears the previous result when effort or model changes', async () => {
  const config: AiConfig = { ...active, baseUrl: 'https://api.openai.com/v1', api: 'responses', model: 'gpt-5' }
  const { status, app } = await panel({ current: config, savedBases: [config.baseUrl] })
  const effort = () => app.get<HTMLSelectElement>('#ai-test-effort')
  expect(effort().element.selectedIndex).toBe(0)
  expect(effort().findAll('option').map(option => option.text())).toEqual(['服务默认', '低', '中', '高'])
  await app.get('#ai-connect').trigger('click')
  await flushPromises()
  expect(testModel).toHaveBeenCalledExactlyOnceWith(config, '', false)
  expect(app.find('.report').exists()).toBe(true)
  await effort().setValue('low')
  expect(app.find('.report').exists()).toBe(false)
  await app.get('#ai-connect').trigger('click')
  await flushPromises()
  expect(testModel).toHaveBeenLastCalledWith(config, '', false, 'low', status)
  await effort().setValue('high')
  await app.get('#ai-test').trigger('click')
  await flushPromises()
  expect(testModel).toHaveBeenLastCalledWith(config, '', true, 'high', status)
  vi.mocked(saveFavorite).mockResolvedValueOnce({ ...status, libraryRevision: 8, favorites: [config] })
  await app.get('#ai-add-favorite').trigger('click')
  await flushPromises()
  expect(saveFavorite).toHaveBeenCalledExactlyOnceWith(status, config, false)
  await app.get('#ai-apply').trigger('click')
  expect(app.get('#ai-review').text()).toContain('不会随模型保存')
  await app.get('#ai-back').trigger('click')
  await app.get('#ai-model').setValue('gpt-5-mini')
  expect(effort().element.selectedIndex).toBe(0)
  expect(app.find('.report').exists()).toBe(false)
  await effort().setValue('medium')
  await app.get('#ai-base').setValue(active.baseUrl)
  expect(app.find('#ai-test-effort').exists()).toBe(false)
  await app.get('#ai-base').setValue(config.baseUrl)
  expect(effort().element.selectedIndex).toBe(0)
  await app.get('#ai-model').setValue('unknown')
  expect(app.find('#ai-test-effort').exists()).toBe(false)
})
