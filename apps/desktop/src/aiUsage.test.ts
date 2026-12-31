// @vitest-environment jsdom
import { enableAutoUnmount, mount } from '@vue/test-utils'
import { nextTick } from 'vue'
import { afterEach, expect, it } from 'vitest'
import AiUsage from './AiUsage.vue'
import { aiUsage, clearAiUsage, recordAiUsage } from './aiUsage'

enableAutoUnmount(afterEach)
afterEach(clearAiUsage)

it('counts every attempt and keeps only aggregates, including usage on failed responses', () => {
  const call = { ok: true, ms: 100, inputTokens: 20, model: 'private model', text: 'private input' }
  recordAiUsage(call)
  recordAiUsage({ ok: false, ms: 350, inputTokens: 5, outputTokens: 7 })
  recordAiUsage({ ok: true, ms: 0, outputTokens: 0 })
  recordAiUsage({ ok: false, ms: 50 })
  expect(aiUsage.value).toEqual({
    calls: 4, succeeded: 2, successRate: 50, averageMs: 125,
    inputTokens: 25, inputReports: 2, outputTokens: 7, outputReports: 2,
  })
})

it('distinguishes reported zero from missing or invalid counts for each direction', () => {
  recordAiUsage({ ok: false, ms: 0, inputTokens: 0 })
  recordAiUsage({ ok: false, ms: 10, inputTokens: -1, outputTokens: 0.5 })
  recordAiUsage({ ok: false, ms: 20, inputTokens: NaN, outputTokens: Number.MAX_SAFE_INTEGER + 1 })
  expect(aiUsage.value).toEqual({
    calls: 3, succeeded: 0, successRate: 0, averageMs: 10,
    inputTokens: 0, inputReports: 1, outputTokens: null, outputReports: 0,
  })
})

it('updates the collapsed panel, retains totals across visits and clears on request', async () => {
  const first = mount(AiUsage)
  expect(first.get('details').attributes('open')).toBeUndefined()
  expect(first.get('button').attributes('disabled')).toBeDefined()
  expect(first.find('dl').exists()).toBe(false)
  recordAiUsage({ ok: true, ms: 1000, inputTokens: 0 })
  recordAiUsage({ ok: false, ms: 1500 })
  await nextTick()
  expect(first.get('summary').text()).toContain('本次运行 2 次')
  first.unmount()

  const panel = mount(AiUsage)
  await panel.get('summary').trigger('click')
  expect(panel.findAll('dd').map(row => row.text())).toEqual([
    '50%（成功 1 次，失败 1 次）', '1.25 秒', '0（已报告 1/2 次）', '未知（已报告 0/2 次）',
  ])
  await panel.get('button').trigger('click')
  expect(panel.get('summary').text()).toContain('本次运行 0 次')
  expect(aiUsage.value).toEqual({
    calls: 0, succeeded: 0, successRate: null, averageMs: null,
    inputTokens: null, inputReports: 0, outputTokens: null, outputReports: 0,
  })
})
