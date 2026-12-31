import { beforeEach, expect, it, vi } from 'vitest'
import {
  aiChoices, aiError, analyzeAi, cancelAi, classifyAi, listModels, pickPi, readPiInfo, testModel,
  type AiConfig, type AiStatus,
} from './ai'

const call = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke: call }))
const config: AiConfig = { source: 'custom', provider: 'custom', model: 'fixture', api: 'chat', auth: 'none', baseUrl: 'https://example.test/v1' }
const state: AiStatus = { current: config, previous: null, revision: 3, savedBases: [] }
const tabs = [{ id: 1, host: 'one.example' }, { id: 2, host: 'two.example' }]
const metrics = { scope: 'chrome' as const, minutes: 1, startMiB: 25, endMiB: 50, peakMiB: 60, processes: 4, cpuPercent: null, samples: 2, missing: 0 }
const group = { name: '文档', ids: [1, 2] }
beforeEach(() => { call.mockReset().mockResolvedValue(undefined) })

it('uses only explicit synthesis requests without task revisions and checks each response', async () => {
  call.mockResolvedValueOnce('OK').mockResolvedValueOnce(JSON.stringify({ groups: [group] }))
    .mockResolvedValueOnce('{"deltaGB":1.4,"cpuPercent":null,"cause":null}')
  expect((await testModel(config, '', true)).map(t => t.status)).toEqual(['passed', 'passed', 'passed'])
  expect(call.mock.calls.map(([, arg]) => arg.request.task)).toEqual(['connection', 'tabs', 'monitorCheck'])
  for (const [, { request }] of call.mock.calls) expect(request.revision).toBeUndefined()
})

it('does not infer CPU from missing data or accept a fabricated explanation', async () => {
  call.mockResolvedValueOnce('OK').mockResolvedValueOnce('{"groups":[]}').mockResolvedValueOnce('{"deltaGB":1.4,"cpuPercent":0,"cause":"web"}')
  expect((await testModel(config, '', true)).map(t => t.status)).toEqual(['passed', 'failed', 'failed'])
})

it('never echoes wire errors or switches endpoints after an auth failure', async () => {
  call.mockRejectedValue('auth')
  const results = await testModel(config, 'temporary', true)
  expect(results.map(t => t.status)).toEqual(['failed', 'skipped', 'skipped'])
  expect(JSON.stringify(results)).not.toContain('temporary')
  expect(aiError('private server error')).not.toContain('private')
  expect(call).toHaveBeenCalledTimes(1)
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
