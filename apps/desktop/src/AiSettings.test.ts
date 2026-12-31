// @vitest-environment jsdom
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import AiSettings from './AiSettings.vue'
import {
  aiChoices, cancelAi, forgetAi, listModels, pickPi, readAi, readPiInfo, saveAi, testModel,
  type AiCheck, type AiConfig, type AiStatus, type PiInfo,
} from './ai'

vi.mock('./ai', async importOriginal => ({
  ...await importOriginal<typeof import('./ai')>(),
  readAi: vi.fn(), saveAi: vi.fn(), forgetAi: vi.fn(), aiChoices: vi.fn(),
  readPiInfo: vi.fn(), pickPi: vi.fn(),
  testModel: vi.fn(), listModels: vi.fn(), cancelAi: vi.fn(),
}))
const empty: AiStatus = { revision: 5, current: null, previous: null, savedBases: [] }
const custom: AiConfig = {
  source: 'custom', provider: 'custom', baseUrl: 'https://service.example/v1',
  model: 'demo/v2', auth: 'bearer', api: 'chat',
}
const pi: AiConfig = {
  source: 'pi', provider: 'demo', baseUrl: 'https://other.example/v1', model: 'small', auth: 'pi', api: 'responses',
}
const active: AiStatus = {
  ...empty, current: pi, previous: custom, savedBases: [custom.baseUrl],
}
const connection: AiCheck = { kind: 'connection', status: 'passed', ms: 34 }
const portable = { source: 'portable', path: 'C:\\Demo\\pi.exe', version: null } satisfies PiInfo
const saved = { source: 'saved', path: 'D:\\My Pi\\pi.exe', version: null } satisfies PiInfo
enableAutoUnmount(afterEach)
beforeEach(() => {
  vi.resetAllMocks()
  vi.mocked(readPiInfo).mockResolvedValue(portable)
  vi.mocked(testModel).mockResolvedValue([connection])
  vi.mocked(listModels).mockResolvedValue(['other', custom.model])
  vi.mocked(cancelAi).mockResolvedValue()
})
async function panel(status: AiStatus = empty, visible = true) {
  vi.mocked(readAi).mockResolvedValue(status)
  const app = mount(AiSettings, { props: { visible } })
  await flushPromises()
  return app
}

it('defaults to rules and reads only local settings when visible', async () => {
  const app = await panel(empty, false)
  expect(readAi).not.toHaveBeenCalled()
  await app.setProps({ visible: true })
  await flushPromises()
  expect(app.get('#ai-current').text()).toContain('仅用规则')
  expect(app.get('#ai-rules').attributes('aria-pressed')).toBe('true')
  expect(aiChoices).not.toHaveBeenCalled()
  expect(readPiInfo).not.toHaveBeenCalled()
  expect(pickPi).not.toHaveBeenCalled()
  expect(listModels).not.toHaveBeenCalled()
  expect(testModel).not.toHaveBeenCalled()
  expect(saveAi).not.toHaveBeenCalled()
})

it('lists, searches and checks a candidate, keeping changes local through review and cancel', async () => {
  const app = await panel()
  await app.get('#ai-custom').trigger('click')
  expect(app.get<HTMLInputElement>('#ai-base').element.value).toBe('https://api.openai.com/v1')
  await app.get('#ai-base').setValue(custom.baseUrl)
  await app.get('#ai-key').setValue('draft-only')
  expect(listModels).not.toHaveBeenCalled()
  await app.get('#ai-list').trigger('click')
  await flushPromises()
  expect(listModels).toHaveBeenCalledExactlyOnceWith({ ...custom, model: '' }, 'draft-only')
  expect(testModel).not.toHaveBeenCalled()
  await app.get('#ai-search').setValue('V2')
  expect(app.findAll('.models button')).toHaveLength(1)
  await app.get('.models button').trigger('click')
  expect(app.get<HTMLInputElement>('#ai-model').element.value).toBe(custom.model)
  await app.get('#ai-connect').trigger('click')
  await flushPromises()
  expect(testModel).toHaveBeenCalledExactlyOnceWith(custom, 'draft-only', false)
  expect(app.get('.report').text()).toContain('34 毫秒')
  expect(app.get('.report').text().match(/未测试/g)).toHaveLength(2)
  vi.mocked(testModel).mockResolvedValueOnce([
    connection, { kind: 'tabs', status: 'failed', ms: 8, reason: '无法核验' },
    { kind: 'monitor', status: 'skipped', ms: 0 },
  ])
  await app.get('#ai-test').trigger('click')
  await flushPromises()
  expect(testModel).toHaveBeenLastCalledWith(custom, 'draft-only', true)
  for (const text of ['连接与响应', '标签分类', '监控分析', '未通过', '8 毫秒', '无法核验', '未测试']) {
    expect(app.get('.report').text()).toContain(text)
  }
  expect(app.get('#ai-current').text()).toContain('仅用规则')
  await app.get('#ai-apply').trigger('click')
  expect(app.get('#ai-review').text()).toContain(custom.baseUrl)
  expect(app.get('#ai-review').text()).toContain(custom.model)
  expect(app.html()).not.toContain('draft-only')
  await app.get('#ai-back').trigger('click')
  expect(saveAi).not.toHaveBeenCalled()
  vi.mocked(saveAi).mockResolvedValueOnce({ ...empty, revision: 6, current: custom, savedBases: [custom.baseUrl] })
  await app.get('#ai-apply').trigger('click')
  await app.get('#ai-confirm').trigger('click')
  await flushPromises()
  expect(saveAi).toHaveBeenCalledExactlyOnceWith(5, custom, 'draft-only')
  expect(app.emitted('busy')).toEqual([[true], [false]])
  expect(app.get('#ai-current').text()).toContain(custom.model)
  expect(app.get<HTMLInputElement>('#ai-key').element.value).toBe('')
  expect(app.find('.report').exists()).toBe(false)
})

it('discards checks on edits and never reuses a draft token across receivers, sources or auth modes', async () => {
  const app = await panel({ ...empty, current: custom })
  const token = () => app.get<HTMLInputElement>('#ai-key').element.value
  await app.get('#ai-key').setValue('draft-key')
  for (const [field, value] of [
    ['api', 'responses'], ['model', 'edited'], ['key', 'replaced'], ['base', pi.baseUrl],
  ]) {
    await app.get('#ai-connect').trigger('click')
    await flushPromises()
    expect(app.find('.report').exists()).toBe(true)
    await app.get('#ai-' + field).setValue(value)
    expect(app.find('.report').exists()).toBe(false)
  }
  expect(token()).toBe('')
  expect(app.get<HTMLButtonElement>('#ai-test').element.disabled).toBe(true)
  await app.get('#ai-key').setValue('temporary')
  await app.get('#ai-auth').setValue('none')
  await app.get('#ai-connect').trigger('click')
  await flushPromises()
  expect(testModel).toHaveBeenLastCalledWith(expect.objectContaining({ auth: 'none' }), '', false)
  await app.get('#ai-auth').setValue('bearer')
  expect(app.find('.report').exists()).toBe(false)
  expect(token()).toBe('')
  await app.get('#ai-key').setValue('temporary')
  await app.get('#ai-pi').trigger('click')
  await app.get('#ai-custom').trigger('click')
  expect(token()).toBe('')
})

it('invokes Pi only on request, requires an exact choice and leaves authorization to Pi', async () => {
  const app = await panel()
  vi.mocked(aiChoices).mockResolvedValueOnce([
    { ...pi, provider: 'alt', baseUrl: custom.baseUrl }, { ...pi, preferred: true },
  ])
  await app.get('#ai-pi').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('路径可能含用户名')
  expect(aiChoices).not.toHaveBeenCalled()
  await app.get('#ai-refresh').trigger('click')
  await flushPromises()
  expect(aiChoices).toHaveBeenCalledWith('pi')
  expect(app.get<HTMLButtonElement>('#ai-apply').element.disabled).toBe(true)
  for (const field of ['model', 'base', 'auth', 'key', 'list']) {
    expect(app.find('#ai-' + field).exists()).toBe(false)
  }
  expect(app.get('.models').text()).toContain('Pi 默认')
  expect(listModels).not.toHaveBeenCalled()
  expect(testModel).not.toHaveBeenCalled()
  await app.get('#ai-provider').setValue('alt')
  await app.get('.models button').trigger('click')
  expect(app.get('.candidate').text()).toContain(custom.baseUrl)
  await app.get('#ai-provider').setValue(pi.provider)
  expect(app.get<HTMLButtonElement>('#ai-test').element.disabled).toBe(true)
  await app.get('.models button').trigger('click')
  expect(app.get('.candidate').text()).toContain(pi.baseUrl)
  await app.get('#ai-connect').trigger('click')
  await flushPromises()
  expect(testModel).toHaveBeenCalledExactlyOnceWith(pi, '', false)
  vi.mocked(saveAi).mockResolvedValueOnce({ ...empty, current: pi })
  await app.get('#ai-apply').trigger('click')
  await app.get('#ai-confirm').trigger('click')
  await flushPromises()
  expect(saveAi).toHaveBeenCalledExactlyOnceWith(5, pi, '')
})

it('shows the resolved Pi path and checks only the version on explicit request', async () => {
  const app = await panel(active)
  expect(readPiInfo).toHaveBeenCalledExactlyOnceWith(false)
  expect(app.get('#ai-pi-location').text()).toContain(portable.path)
  expect(app.get('#ai-pi-location').text()).toContain('程序目录')
  expect(app.find('#ai-pi-reset').exists()).toBe(false)
  vi.mocked(readPiInfo).mockResolvedValueOnce({ ...portable, version: '0.78.1' })
  await app.get('#ai-pi-probe').trigger('click')
  await flushPromises()
  expect(readPiInfo).toHaveBeenLastCalledWith(true)
  expect(app.get('#ai-pi-location').text()).toContain('0.78.1 · 兼容')
  expect(aiChoices).not.toHaveBeenCalled()
  expect(testModel).not.toHaveBeenCalled()
  expect(pickPi).not.toHaveBeenCalled()
  expect(app.get<HTMLButtonElement>('#ai-apply').element.disabled).toBe(true)
})

it('keeps environment overrides read-only even if the executable is missing', async () => {
  vi.mocked(readPiInfo).mockResolvedValue({ source: 'env', path: null, version: null })
  const app = await panel(active)
  expect(app.text()).toContain('LAPRASHIFT_PI_EXE')
  expect(app.text()).toContain('路径只读')
  expect(app.text()).toContain('找不到可用')
  expect(app.find('#ai-pi-pick').exists()).toBe(false)
  expect(app.find('#ai-pi-reset').exists()).toBe(false)
  expect(pickPi).not.toHaveBeenCalled()
})

it.each([true, false])('waits for a usable Pi path before allowing CLI actions (saved model %s)', async loaded => {
  let locate!: (info: PiInfo) => void
  vi.mocked(readPiInfo).mockReturnValueOnce(new Promise(resolve => { locate = resolve }))
  const app = await panel(loaded ? active : empty)
  if (!loaded) await app.get('#ai-pi').trigger('click')
  const actions = ['#ai-refresh', '#ai-pi-probe']
  async function expectBlocked() {
    for (const selector of actions) {
      const button = app.get<HTMLButtonElement>(selector)
      expect(button.element.disabled).toBe(true)
      await button.trigger('click')
    }
    expect(readPiInfo).toHaveBeenCalledExactlyOnceWith(false)
    expect(aiChoices).not.toHaveBeenCalled()
  }
  await expectBlocked()
  locate({ source: 'missing', path: null, version: null })
  await flushPromises()
  await expectBlocked()
  expect(app.get<HTMLButtonElement>('#ai-pi-pick').element.disabled).toBe(false)
  await app.get('#ai-pi-locate').trigger('click')
  await flushPromises()
  expect(vi.mocked(readPiInfo).mock.calls).toEqual([[false], [false]])
  expect(app.get('#ai-pi-location').text()).toContain(portable.path)
  for (const selector of actions) expect(app.get<HTMLButtonElement>(selector).element.disabled).toBe(false)
  expect(aiChoices).not.toHaveBeenCalled()
})

it('preserves the candidate on picker cancel, then drops it on confirmed change and reset', async () => {
  const app = await panel({ ...active, previous: pi })
  vi.mocked(aiChoices).mockResolvedValue([pi])
  await app.get('#ai-refresh').trigger('click')
  await flushPromises()
  await app.get('#ai-connect').trigger('click')
  await flushPromises()
  vi.mocked(pickPi).mockResolvedValueOnce(null).mockResolvedValueOnce({ ...empty, revision: 6 })
    .mockResolvedValueOnce({ ...empty, revision: 7 })
  await app.get('#ai-pi-pick').trigger('click')
  await flushPromises()
  expect(pickPi).toHaveBeenCalledExactlyOnceWith(5, false)
  expect(app.find('.report').exists()).toBe(true)
  expect(app.get<HTMLButtonElement>('#ai-apply').element.disabled).toBe(false)
  vi.mocked(readPiInfo).mockResolvedValueOnce(saved)
  await app.get('#ai-pi-pick').trigger('click')
  await flushPromises()
  expect(app.get('#ai-current').text()).toContain('仅用规则')
  expect(app.find('#ai-previous').exists()).toBe(false)
  expect(app.get('#ai-pi-location').text()).toContain(saved.path)
  expect(app.find('.report').exists()).toBe(false)
  expect(app.find('.models').exists()).toBe(false)
  expect(app.get<HTMLButtonElement>('#ai-apply').element.disabled).toBe(true)
  expect(app.text()).toContain('重新读取 Pi 模型')
  await app.get('#ai-pi-reset').trigger('click')
  await flushPromises()
  expect(pickPi).toHaveBeenLastCalledWith(6, true)
  expect(app.get('#ai-pi-location').text()).toContain(portable.path)
  expect(app.find('#ai-pi-reset').exists()).toBe(false)
  expect(aiChoices).toHaveBeenCalledTimes(1)
  expect(saveAi).not.toHaveBeenCalled()
  expect(app.emitted('busy')).toEqual([[true], [false], [true], [false], [true], [false]])
})

it.each(['#ai-pi-pick', '#ai-connect', '#ai-test'])('drops a stale candidate after %s and requires a fresh catalog', async selector => {
  const app = await panel(active)
  vi.mocked(aiChoices).mockResolvedValueOnce([pi])
  await app.get('#ai-refresh').trigger('click')
  await flushPromises()
  expect(app.get<HTMLButtonElement>('#ai-apply').element.disabled).toBe(false)
  if (selector === '#ai-pi-pick') vi.mocked(pickPi).mockRejectedValueOnce('stale')
  else vi.mocked(testModel).mockRejectedValueOnce('stale')
  await app.get(selector).trigger('click')
  await flushPromises()
  expect(app.get('[role="alert"]').text()).toContain('重新核对')
  expect(app.find('#ai-apply').exists()).toBe(false)
  expect(app.find('#ai-connect').exists()).toBe(false)
  expect(app.find('.report').exists()).toBe(false)
  expect(app.find('.models').exists()).toBe(false)
  await app.get('#ai-reload').trigger('click')
  await flushPromises()
  expect(app.get<HTMLButtonElement>('#ai-apply').element.disabled).toBe(true)
  expect(app.get<HTMLButtonElement>('#ai-test').element.disabled).toBe(true)
  expect(aiChoices).toHaveBeenCalledTimes(1)
  vi.mocked(aiChoices).mockResolvedValueOnce([pi])
  await app.get('#ai-refresh').trigger('click')
  await flushPromises()
  expect(app.get<HTMLButtonElement>('#ai-apply').element.disabled).toBe(false)
  expect(saveAi).not.toHaveBeenCalled()
})

it.each([
  ['pi_missing', '未找到可用的 Pi CLI'], ['pi_version', '版本不兼容'], ['pi_empty', '兼容模型'],
  ['pi', '运行异常'], ['timeout', '响应超时'],
])('explains %s without a silent fallback or another CLI run', async (reason, message) => {
  const app = await panel(active)
  if (reason === 'pi_empty') {
    vi.mocked(aiChoices).mockRejectedValueOnce(reason)
    await app.get('#ai-refresh').trigger('click')
  } else {
    vi.mocked(readPiInfo).mockRejectedValueOnce(reason)
    await app.get('#ai-pi-probe').trigger('click')
  }
  await flushPromises()
  expect(app.get('[role="alert"]').text()).toContain(message)
  expect(app.text()).not.toContain('服务端可能已收到请求')
  expect(vi.mocked(readPiInfo).mock.calls.filter(([probe]) => probe)).toHaveLength(reason === 'pi_empty' ? 0 : 1)
  expect(aiChoices).toHaveBeenCalledTimes(reason === 'pi_empty' ? 1 : 0)
  expect(app.get<HTMLButtonElement>('#ai-apply').element.disabled).toBe(true)
  expect(saveAi).not.toHaveBeenCalled()
})

it('drops late Pi lookups and version results after cancellation or hiding the page', async () => {
  let locate!: (info: PiInfo) => void
  let probe!: (info: PiInfo) => void
  vi.mocked(readPiInfo).mockReturnValueOnce(new Promise(resolve => { locate = resolve }))
  const app = await panel(active)
  await app.setProps({ visible: false })
  await app.setProps({ visible: true })
  await flushPromises()
  locate(saved)
  await flushPromises()
  expect(app.get('#ai-pi-location').text()).toContain(portable.path)
  vi.mocked(readPiInfo).mockReturnValueOnce(new Promise(resolve => { probe = resolve }))
  await app.get('#ai-pi-probe').trigger('click')
  await app.get('#ai-stop').trigger('click')
  probe({ ...saved, version: '0.99.0' })
  await flushPromises()
  expect(app.text()).not.toContain('0.99.0')
  expect(app.get('#ai-pi-location').text()).toContain(portable.path)
  expect(cancelAi).not.toHaveBeenCalled()
})

it('rechecks Pi before using a saved selection and drops a changed receiver or cancelled list', async () => {
  const app = await panel(active)
  expect(aiChoices).not.toHaveBeenCalled()
  expect(app.get<HTMLButtonElement>('#ai-test').element.disabled).toBe(true)
  vi.mocked(aiChoices).mockResolvedValueOnce([pi]).mockResolvedValueOnce([{ ...pi, baseUrl: custom.baseUrl }])
  await app.get('#ai-refresh').trigger('click')
  await flushPromises()
  expect(app.get<HTMLButtonElement>('#ai-test').element.disabled).toBe(false)
  await app.get('#ai-refresh').trigger('click')
  await flushPromises()
  expect(app.get<HTMLButtonElement>('#ai-test').element.disabled).toBe(true)
  expect(app.get('#ai-current').text()).toContain(pi.baseUrl)
  let finish!: (config: AiConfig[]) => void
  vi.mocked(aiChoices).mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await app.get('#ai-refresh').trigger('click')
  await app.get('#ai-stop').trigger('click')
  expect(cancelAi).toHaveBeenCalledTimes(1)
  finish([pi])
  await flushPromises()
  expect(app.find('.models').exists()).toBe(false)
  expect(saveAi).not.toHaveBeenCalled()
})

it('rejects unsafe URLs and allows manual IDs when remote discovery fails without exposing raw errors', async () => {
  const app = await panel()
  await app.get('#ai-custom').trigger('click')
  await app.get('#ai-auth').setValue('none')
  for (const url of ['http://remote.example', 'https://user@demo.example', 'https://demo.example/v1?key=test', 'https://demo.example/v1/responses']) {
    await app.get('#ai-base').setValue(url)
    expect(app.get<HTMLButtonElement>('#ai-list').element.disabled).toBe(true)
  }
  vi.mocked(listModels).mockRejectedValueOnce('raw service message')
  await app.get('#ai-base').setValue('http://127.0.0.1:8123/v1')
  await app.get('#ai-model').setValue('invalid id')
  expect(app.get<HTMLButtonElement>('#ai-apply').element.disabled).toBe(true)
  await app.get('#ai-list').trigger('click')
  await flushPromises()
  expect(listModels).toHaveBeenCalledWith(expect.objectContaining({ model: '' }), '')
  expect(app.text()).toContain('AI 请求失败')
  expect(app.text()).not.toContain('raw service message')
  await app.get('#ai-model').setValue('manual')
  await app.get('#ai-test').trigger('click')
  await flushPromises()
  expect(testModel).toHaveBeenCalledWith(expect.objectContaining({ model: 'manual' }), '', true)
  expect(saveAi).not.toHaveBeenCalled()
})

it('does not substitute a saved credential on another path and recovers from a stale review', async () => {
  const app = await panel({ ...active, current: custom, previous: null })
  expect(app.get<HTMLButtonElement>('#ai-connect').element.disabled).toBe(false)
  await app.get('#ai-base').setValue(custom.baseUrl + '/other')
  expect(app.get<HTMLButtonElement>('#ai-connect').element.disabled).toBe(true)
  await app.get('#ai-key').setValue('temporary')
  vi.mocked(saveAi).mockRejectedValueOnce('stale')
  await app.get('#ai-apply').trigger('click')
  await app.get('#ai-confirm').trigger('click')
  await flushPromises()
  expect(app.get('[role="alert"]').text()).toContain('重新核对')
  expect(app.get('#ai-current').text()).not.toContain('/other')
  expect(app.emitted('busy')).toEqual([[true], [false]])
  vi.mocked(readAi).mockResolvedValueOnce(empty)
  await app.get('#ai-reload').trigger('click')
  await flushPromises()
  expect(app.find('#ai-review').exists()).toBe(false)
  expect(app.get('#ai-current').text()).toContain('仅用规则')
  expect(saveAi).toHaveBeenCalledTimes(1)
  expect(testModel).not.toHaveBeenCalled()
})

it('reviews a previous choice, rules and removal separately against the latest revision', async () => {
  const app = await panel(active)
  const restored = { ...active, revision: 6, current: custom, previous: pi }
  const disabled = { ...active, revision: 7, current: null }
  vi.mocked(saveAi).mockResolvedValueOnce(restored).mockResolvedValueOnce(disabled)
  await app.get('#ai-restore').trigger('click')
  expect(app.get('#ai-current').text()).toContain(pi.model)
  expect(app.get('.candidate').text()).toContain(custom.model)
  await app.get('#ai-apply').trigger('click')
  expect(saveAi).not.toHaveBeenCalled()
  await app.get('#ai-confirm').trigger('click')
  await flushPromises()
  expect(saveAi).toHaveBeenCalledExactlyOnceWith(5, custom, '')
  await app.get('#ai-disable').trigger('click')
  expect(saveAi).toHaveBeenCalledTimes(1)
  await app.get('#ai-confirm').trigger('click')
  await flushPromises()
  expect(saveAi).toHaveBeenLastCalledWith(6, null, '')
  expect(app.get('#ai-current').text()).toContain('仅用规则')
  await app.get('.forget').trigger('click')
  expect(app.get('#ai-review').text()).toContain(custom.baseUrl)
  expect(forgetAi).not.toHaveBeenCalled()
  vi.mocked(forgetAi).mockResolvedValueOnce({ ...disabled, revision: 8, savedBases: [] })
  await app.get('#ai-confirm').trigger('click')
  await flushPromises()
  expect(forgetAi).toHaveBeenCalledExactlyOnceWith(7, custom.baseUrl)
  expect(app.find('.forget').exists()).toBe(false)
  expect(listModels).not.toHaveBeenCalled()
  expect(testModel).not.toHaveBeenCalled()
})

it('cancels explicit and hidden requests, ignores late responses and clears secrets on hide', async () => {
  const app = await panel({ ...empty, current: custom })
  let complete!: (checks: AiCheck[]) => void
  let finish!: (ids: string[]) => void
  vi.mocked(testModel).mockReturnValueOnce(new Promise(resolve => { complete = resolve }))
  vi.mocked(listModels).mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await app.get('#ai-key').setValue('temporary')
  await app.get('#ai-test').trigger('click')
  expect(app.emitted('busy')).toBeUndefined()
  await app.get('#ai-stop').trigger('click')
  expect(cancelAi).toHaveBeenCalledTimes(1)
  complete([connection])
  await flushPromises()
  expect(app.find('.report').exists()).toBe(false)
  await app.get('#ai-list').trigger('click')
  await app.setProps({ visible: false })
  expect(cancelAi).toHaveBeenCalledTimes(2)
  await app.setProps({ visible: true })
  finish(['late'])
  await flushPromises()
  expect(app.find('.models').exists()).toBe(false)
  expect(app.get<HTMLInputElement>('#ai-key').element.value).toBe('')
  vi.mocked(testModel).mockReturnValueOnce(new Promise(resolve => { complete = resolve }))
  await app.get('#ai-key').setValue('temporary')
  await app.get('#ai-test').trigger('click')
  app.unmount()
  expect(cancelAi).toHaveBeenCalledTimes(3)
  complete([connection])
  await flushPromises()
})
