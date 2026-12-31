import { beforeEach, expect, it, vi } from 'vitest'
import { aiUsage, clearAiUsage } from './aiUsage'
import {
  aiChoices, aiError, analyzeAi, cancelAi, classifyAi, listModels, pickPi, readPiInfo, saveAi, saveAiConnection, testModel,
  effortOptions, saveFavorite, type AiConfig, type AiStatus,
} from './ai'

const call = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke: call }))
const config: AiConfig = { source: 'custom', provider: 'custom', model: 'fixture', api: 'chat', auth: 'none', baseUrl: 'https://example.test/v1' }
const state: AiStatus = { current: config, previous: null, revision: 3, savedBases: [] }
const tabs = [{ id: 1, host: 'one.example' }, { id: 2, host: 'two.example' }]
const metrics = { scope: 'chrome' as const, minutes: 1, startMiB: 25, endMiB: 50, peakMiB: 60, processes: 4, cpuPercent: null, samples: 2, missing: 0 }
const group = { name: '文档', ids: [1, 2] }
const monitorAnswer = { deltaGB: 1.4, cpuPercent: null, cause: null }
beforeEach(() => { call.mockReset().mockResolvedValue(undefined) })

it('explicitly binds one-off tasks to the selected model and library version without changing settings', async () => {
  const choice: AiConfig = { ...config, baseUrl: 'https://api.openai.com/v1', model: 'gpt-5', proxyPort: 10808 }
  const saved = { ...state, libraryRevision: 8, favorites: [choice] }
  const selected = { ...saved, current: choice, effort: 'medium' as const }
  const draft = { ...choice, key: 'excluded', preferred: true }
  call.mockResolvedValueOnce(saved).mockResolvedValueOnce({ text: JSON.stringify({ groups: [group] }), inputTokens: 10 })
  await saveFavorite(saved, draft, false)
  expect(call.mock.calls[0]).toEqual(['ai_favorite', { config: choice, revision: 3, libraryRevision: 8, remove: false }])
  await classifyAi(selected, tabs)
  expect(call.mock.calls[1][1].request).toMatchObject({
    config: choice, task: 'tabs', revision: 3, libraryRevision: 8, effort: 'medium', key: '',
  })
  expect(saved.current).toBe(config)
  for (const c of [{ ...choice, baseUrl: config.baseUrl }, { ...choice, model: 'gpt-5-pro' }]) {
    expect(effortOptions(c)).toEqual([])
    await expect(classifyAi({ ...selected, current: c }, tabs)).rejects.toBe('invalid')
  }
  expect(call).toHaveBeenCalledTimes(2)
})

it('counts validated replies, tracks partial usage and excludes local rejections and model lists', async () => {
  clearAiUsage()
  call.mockResolvedValueOnce(['test'])
  await listModels(config, '')
  for (const problem of ['busy', 'stale', 'hidden', 'vault', 'missing_key', 'pi_start']) {
    call.mockRejectedValueOnce(problem)
    await expect(classifyAi(state, tabs)).rejects.toBe(problem)
  }
  expect(aiUsage.value.calls).toBe(0)
  call.mockResolvedValueOnce({ text: null, inputTokens: 13 })
    .mockResolvedValueOnce({ text: '{}', outputTokens: 2 })
    .mockResolvedValueOnce({ text: JSON.stringify({ groups: [group] }), inputTokens: 15, outputTokens: 7 })
  await expect(classifyAi(state, tabs)).rejects.toBe('protocol')
  await expect(classifyAi(state, tabs)).rejects.toBe('protocol')
  expect(await classifyAi(state, tabs)).toEqual([group])
  expect(aiUsage.value).toMatchObject({ calls: 3, succeeded: 1, inputTokens: 28, outputTokens: 9, inputReports: 2, outputReports: 2 })
})

it('retains counts for a truncated reply and stops subsequent checks', async () => {
  clearAiUsage()
  call.mockResolvedValueOnce({ text: 'OK', truncated: true, inputTokens: 12, outputTokens: 256 })
  const result = await testModel(config, '', true)
  expect(result.map(row => row.status)).toEqual(['failed', 'skipped', 'skipped'])
  expect(result[0].reason).toContain('输出上限')
  expect(call).toHaveBeenCalledTimes(1)
  expect(aiUsage.value).toMatchObject({ calls: 1, succeeded: 0, inputTokens: 12, outputTokens: 256 })
  for (const error of ['provider_invalid', 'pi_mismatch']) {
    call.mockRejectedValueOnce(error)
    await expect(classifyAi(state, tabs)).rejects.toBe(error)
  }
  expect(aiUsage.value).toMatchObject({ calls: 3, succeeded: 0, inputReports: 1, outputReports: 1 })
})

it('separates connection storage from model activation and passes the selected proxy through every exchange', async () => {
  const model = { ...config, proxyPort: 10808 }
  const connection = { ...model, model: '' }
  const saved = { ...state, revision: 4, connection }
  const applied = { ...state, revision: 5, current: model, connection: { ...connection, proxyPort: 7890 } }
  call.mockResolvedValueOnce(saved).mockResolvedValueOnce(applied)
  expect(await saveAiConnection(3, connection, '')).toBe(saved)
  expect(await saveAi(4, model, '')).toBe(applied)
  expect(call.mock.calls).toEqual([
    ['ai_save_connection', { revision: 3, config: connection, key: '' }],
    ['ai_save', { revision: 4, config: model, key: '' }],
  ])
  call.mockClear().mockResolvedValueOnce(['fixture']).mockResolvedValueOnce('OK')
    .mockResolvedValueOnce(JSON.stringify({ groups: [group] })).mockResolvedValueOnce(JSON.stringify(monitorAnswer))
    .mockResolvedValueOnce(JSON.stringify({ groups: [group] }))
    .mockResolvedValueOnce(JSON.stringify({ observations: ['上升'], uncertainties: ['缺测'], suggestions: ['复查'] }))
  await listModels(connection, '')
  await testModel(model, '', true)
  await classifyAi(applied, tabs)
  await analyzeAi(applied, metrics)
  expect(call.mock.calls.map(([, arg]) => arg.request.task)).toEqual(['models', 'connection', 'tabs', 'monitorCheck', 'tabs', 'monitor'])
  for (const [command, { request }] of call.mock.calls) {
    expect(command).toBe('ai_exchange')
    expect(request.config.proxyPort).toBe(10808)
  }
})

it('stops on proxy failure without attempting a direct request', async () => {
  call.mockRejectedValueOnce('proxy')
  const results = await testModel({ ...config, proxyPort: 7890 }, '', true)
  expect(results.map(c => c.status)).toEqual(['failed', 'skipped', 'skipped'])
  expect(results[0].reason).toContain('不会回退到直连')
  expect(call).toHaveBeenCalledTimes(1)
})

it('uses only explicit synthesis requests without task revisions and checks each response', async () => {
  call.mockResolvedValueOnce('OK').mockResolvedValueOnce(JSON.stringify({ groups: [group] }))
    .mockResolvedValueOnce(JSON.stringify(monitorAnswer))
  expect((await testModel(config, '', true)).map(t => t.status)).toEqual(['passed', 'passed', 'passed'])
  expect(call.mock.calls.map(([, arg]) => arg.request.task)).toEqual(['connection', 'tabs', 'monitorCheck'])
  for (const [, { request }] of call.mock.calls) expect(request.revision).toBeUndefined()
})

it('allows either order for the two API pages and floating point rounding of the growth', async () => {
  call.mockResolvedValueOnce('OK').mockResolvedValueOnce(JSON.stringify({ groups: [{ ...group, ids: [2, 1] }] }))
    .mockResolvedValueOnce(JSON.stringify({ ...monitorAnswer, deltaGB: 4.6 - 3.2 }))
  expect((await testModel(config, '', true)).map(t => t.status)).toEqual(['passed', 'passed', 'passed'])
})

it.each([
  { groups: [] },
  { groups: [{ ...group, ids: [1, 3] }] },
  { groups: [{ ...group, ids: [3, 2] }] },
  { groups: [{ ...group, ids: [1, 2, 3] }] },
])('fails an incorrect sample grouping %j and still checks monitoring', async answer => {
  call.mockResolvedValueOnce('OK').mockResolvedValueOnce(JSON.stringify(answer))
    .mockResolvedValueOnce(JSON.stringify(monitorAnswer))
  const checks = await testModel(config, '', true)
  expect(checks.map(t => t.status)).toEqual(['passed', 'failed', 'passed'])
  expect(checks[1].reason).toBe(aiError('protocol'))
})

it.each([
  { deltaGB: 1.400001 },
  { deltaGB: '1.4' },
  { cpuPercent: 0 },
  { cause: 'web' },
  { cause: undefined },
  { extra: true },
])('rejects incorrect or invented sample metrics %j', async fields => {
  call.mockResolvedValueOnce('OK').mockResolvedValueOnce(JSON.stringify({ groups: [group] }))
    .mockResolvedValueOnce(JSON.stringify({ ...monitorAnswer, ...fields }))
  expect((await testModel(config, '', true)).map(t => t.status)).toEqual(['passed', 'passed', 'failed'])
})

it('never echoes wire errors or switches endpoints after an auth failure', async () => {
  call.mockRejectedValue('auth')
  const results = await testModel(config, 'temporary', true)
  expect(results.map(t => t.status)).toEqual(['failed', 'skipped', 'skipped'])
  expect(JSON.stringify(results)).not.toContain('temporary')
  expect(aiError('private server error')).not.toContain('private')
  expect(call).toHaveBeenCalledTimes(1)
})

it.each(['missing_key', 'vault'])('reports %s to settings and stops even after a successful check', async code => {
  call.mockResolvedValueOnce('OK').mockRejectedValueOnce(code)
  await expect(testModel({ ...config, auth: 'bearer' }, '', true)).rejects.toBe(code)
  expect(call.mock.calls.map(([, arg]) => arg.request.task)).toEqual(['connection', 'tabs'])
})

it('distinguishes missing credentials, temporary vault errors and incomplete rollback without echoing details', () => {
  expect(aiError('missing_key')).toContain('重新填写')
  expect(aiError('vault')).toContain('重试')
  expect(aiError('vault')).not.toContain('未找到')
  expect(aiError('rollback_failed')).toContain('原选择未变')
  expect(aiError('rollback_failed')).toContain('先核对密钥是否仍在使用')
  expect(aiError('vault: private details')).not.toContain('private')
})

it.each([
  ['pi_auth', '401', '在 Pi 中'],
  ['invalid', '配置', '接口类型'],
  ['not_found', '404', '模型 ID'],
  ['rate', '429', '额度'],
  ['network', '网络', '证书'],
  ['timeout', '超时', '计费'],
])('explains %s and stops the remaining Pi tests without retrying', async (code, category, advice) => {
  const pi = { ...config, source: 'pi', provider: 'example', auth: 'pi' } as const
  call.mockRejectedValueOnce(code)
  const checks = await testModel(pi, '', true)
  expect(call).toHaveBeenCalledTimes(1)
  expect(call.mock.calls[0][1].request).toMatchObject({ config: pi, key: '', task: 'connection' })
  expect(checks.map(c => c.status)).toEqual(['failed', 'skipped', 'skipped'])
  expect(checks[0].reason).toContain(category)
  expect(checks[0].reason).toContain(advice)
  expect(aiError('auth')).not.toContain('Pi')
})

it('propagates stale configuration instead of reporting a partial test result', async () => {
  call.mockResolvedValueOnce('OK').mockRejectedValueOnce('stale')
  await expect(testModel(config, '', true)).rejects.toBe('stale')
  expect(call.mock.calls.map(([, arg]) => arg.request.task)).toEqual(['connection', 'tabs'])
})

it('only serializes fresh ordinal IDs and whitelisted fields', async () => {
  call.mockResolvedValueOnce(JSON.stringify({ groups: [group] }))
  const result = await classifyAi(state, tabs.map(t => ({ ...t, url: 'sensitive', windowId: 45 })))
  expect(result).toEqual([group])
  expect(call.mock.calls[0][1].request).toMatchObject({ revision: 3, task: 'tabs', input: tabs, key: '' })
  expect(JSON.stringify(call.mock.calls)).not.toMatch(/sensitive|windowId/)
  await expect(classifyAi(state, [{ id: 45, host: 'test' }, tabs[1]])).rejects.toBe('invalid')
  await expect(classifyAi(state, [{ ...tabs[0], title: 'https://example.test/path' }, tabs[1]])).rejects.toBe('invalid')
  await expect(classifyAi({ ...state, current: null }, tabs)).rejects.toBe('stale')
  expect(call).toHaveBeenCalledTimes(1)
})

it('keeps sample expectations separate from real tab selections', async () => {
  const otherGroup = { ...group, ids: [1, 3] }
  call.mockResolvedValueOnce(JSON.stringify({ groups: [otherGroup] }))
  expect(await classifyAi(state, [...tabs, { id: 3, host: 'three.example' }])).toEqual([otherGroup])
})

it.each([
  { groups: [group, group] },
  { groups: [{ name: '重复', ids: [1, 1] }] },
  { groups: [{ name: '越界', ids: [1, 3] }] },
  { groups: [{ ...group, close: true }] },
  { groups: [group], actions: ['close'] },
  { groups: [{ ...group, name: 'https://example.test' }] },
])('rejects untrusted groups %j', async bad => {
  call.mockResolvedValue(JSON.stringify(bad))
  await expect(classifyAi(state, tabs)).rejects.toBe('protocol')
})

it('sends only the reviewed metrics and validates structured analysis', async () => {
  const data = { observations: ['上升'], uncertainties: ['缺测'], suggestions: ['复查'] }
  const sample = { ...metrics, title: 'hidden', log: 'private' }
  call.mockResolvedValueOnce(JSON.stringify(data)).mockResolvedValueOnce(JSON.stringify({ ...data, actions: true }))
  expect(await analyzeAi(state, sample)).toEqual(data)
  expect(call.mock.calls[0][1].request.input).toEqual(metrics)
  await expect(analyzeAi(state, sample)).rejects.toBe('protocol')
  await expect(analyzeAi(state, { ...metrics, minutes: NaN })).rejects.toBe('invalid')
})

it('cancels the exact ticket, rejects concurrent work and never sends the next test', async () => {
  let resolve!: (text: string) => void
  const wait = { promise: new Promise<string>(yes => { resolve = yes }) }
  call.mockReturnValueOnce(wait.promise)
  const result = testModel(config, '', true)
  await expect(listModels(config, '')).rejects.toBe('busy')
  await cancelAi()
  expect(call.mock.calls[1]).toEqual(['ai_cancel', { ticket: call.mock.calls[0][1].request.ticket }])
  resolve('OK')
  await expect(result).rejects.toBe('cancelled')
  expect(call).toHaveBeenCalledTimes(2)
})
it('uses a separate opt-in Pi discovery command', async () => {
  call.mockResolvedValue([])
  await aiChoices('pi')
  expect(call).toHaveBeenCalledWith('ai_choices', { source: 'pi', ticket: expect.any(String) })
})

it('separates passive Pi lookup, manual version checks and native picker writes', async () => {
  await readPiInfo(false)
  await readPiInfo(true)
  call.mockResolvedValueOnce(null).mockResolvedValueOnce(state)
  expect(await pickPi(2, false)).toBeNull()
  expect(await pickPi(2, true)).toBe(state)
  expect(call.mock.calls).toEqual([
    ['ai_pi_info', { probe: false }], ['ai_pi_info', { probe: true }],
    ['ai_pi_pick', { revision: 2, reset: false }], ['ai_pi_pick', { revision: 2, reset: true }],
  ])
})
