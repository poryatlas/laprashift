// @vitest-environment jsdom
import { spawn } from 'node:child_process'
import { createInterface } from 'node:readline'
import { it, vi, expect } from 'vitest'
import { exerciseAiSwitching } from './aiAcceptance.scenario'

const invoke = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke }))

// Keep the ordinary regression independent of any installed application, key or service.
it('switches defaults and per-request choices and reconciles reported usage in Vue', async () => {
  const current = { source: 'custom', provider: 'custom', baseUrl: 'https://api.openai.com/v1',
    auth: 'bearer', proxyPort: 10808, api: 'responses', model: 'gpt-6.2-sol' }
  const state = { current, effortRevision: 1, savedBases: [current.baseUrl], revision: 2, favorites: [], libraryRevision: 1 }
  const report = { inputTokens: 0, outputTokens: 0 }
  const steps = []
  invoke.mockImplementation(async (cmd, args) => {
    switch (cmd) {
      case 'ai_status': return structuredClone(state)
      case 'ai_effort_save':
        expect(args.effortRevision).toBe(state.effortRevision)
        state.effortRevision++
        state.effortRules = args.mode === 'auto' ? [] : [{ config: { ...args.config }, mode: args.mode, levels: [...args.levels] }]
        return structuredClone(state)
      case 'ai_favorite':
        state.favorites = [args.config]
        state.libraryRevision++
        return structuredClone(state)
      case 'ai_save':
        state.previous = state.current
        state.current = { ...args.config }
        state.revision++
        return structuredClone(state)
      case 'ai_exchange': {
        const { config, task, effort } = args.request
        if (task === 'models') return [current.model, 'gpt-5.4-mini']
        steps.push([config.model, task, effort])
        const inputTokens = steps.length + 1
        const outputTokens = steps.length * 3
        report.inputTokens += inputTokens
        report.outputTokens += outputTokens
        if (task === 'monitor') {
          expect(args.request.input).toEqual({ scope: 'chrome', minutes: 60, startMiB: 2961, endMiB: 4507,
            peakMiB: 5633, processes: 17, cpuPercent: null, samples: 61, missing: 0 })
          return { text: '{"observations":["样例"],"uncertainties":["样例"],"suggestions":["样例"]}', inputTokens, outputTokens }
        }
        return { text: task === 'connection' ? 'OK' : '{"groups":[{"name":"文档","ids":[1,2]}]}', inputTokens, outputTokens }
      }
      default: throw new Error('unexpected command')
    }
  })
  await exerciseAiSwitching('full', report)
  const a = current.model, b = 'gpt-5.4-mini'
  expect(steps).toEqual([[a, 'connection', undefined], [b, 'connection', undefined],
    ...['low', 'medium', 'high'].map(level => [a, 'tabs', level]), [b, 'tabs', undefined], [a, 'tabs', undefined]])
  steps.length = report.inputTokens = report.outputTokens = 0
  await exerciseAiSwitching('monitor', report)
  expect(steps).toEqual(['low', 'medium', 'high'].map(level => [a, 'monitor', level]))
  steps.length = report.inputTokens = report.outputTokens = 0
  state.favorites = []
  await exerciseAiSwitching('dynamic', report)
  expect(steps).toEqual([[a, 'tabs', 'low'], [a, 'tabs', undefined], [b, 'tabs', 'none'],
    [b, 'tabs', 'xhigh'], [a, 'tabs', 'high']])
  expect(state.effortRules).toEqual([])
})

const mode = process.env.LAPRASHIFT_TEST_SWITCH
const approved = process.env.LAPRASHIFT_APPROVED_SWITCH === 'openai-synthetic-only'
it.skipIf(!approved || !mode)('reconciles live synthetic model switches and usage', async () => {
  expect(['full', 'effort', 'switch', 'monitor', 'dynamic']).toContain(mode)
  const test = spawn(process.env.LAPRASHIFT_TEST_EXE,
    ['--ignored', '--exact', 'ai::favorites::tests::live::approved_switching', '--nocapture', '--test-threads=1'],
    { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] })
  const report = { inputTokens: 0, outputTokens: 0 }
  const queue = []
  let stopped = false
  const exit = new Promise(resolve => {
    const finish = code => {
      stopped = true
      for (const item of queue.splice(0)) item.reject('protocol')
      resolve(code)
    }
    test.on('error', () => finish(-1))
    test.on('close', finish)
  })
  test.stdin.on('error', () => {})
  // Never forward general stdout, the response body, or Rust debug assertions.
  test.stderr.resume()
  createInterface({ input: test.stdout }).on('line', raw => {
    const marker = raw.indexOf('QA ')
    if (marker < 0) {
      const metric = raw.match(/(?:CALL |EVIDENCE )[a-zA-Z0-9=(). _-]+$/)
      if (metric) console.log(metric[0])
      return
    }
    const { value, error } = JSON.parse(raw.slice(marker + 3))
    const item = queue.shift()
    if (error) {
      console.log('ERROR', error)
      item.reject(error)
    } else {
      if (Number.isSafeInteger(value?.inputTokens) && Number.isSafeInteger(value?.outputTokens)) {
        report.inputTokens += value.inputTokens
        report.outputTokens += value.outputTokens
        if (value.truncated) console.log('OUTPUT_LIMIT')
      }
      item.resolve(value)
    }
  })
  invoke.mockImplementation((cmd, args) => new Promise((resolve, reject) => {
    if (stopped) return reject('protocol')
    queue.push({ resolve, reject })
    test.stdin.write(JSON.stringify({ cmd, args }) + '\n')
  }))
  try {
    await exerciseAiSwitching(mode, report)
    console.log('UI MATCH', report)
  } finally {
    if (!stopped) test.stdin.end('{"cmd":"done"}\n')
    const code = await exit
    if (code !== 0) console.log('DRIVER EXIT', code)
  }
  expect(await exit).toBe(0)
}, 360000)
