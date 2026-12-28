// @vitest-environment jsdom
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import type { QualityState } from './quality'
import QualityReport from './QualityReport.vue'
import { advice, formatMs, statistics, summary } from './qualityReport'

const at = 1700000000000
const ok = { at, tcpMs: 0, elapsedMs: 14, status: 204, error: null }
const timeout = { ...ok, status: null, error: 'timeout', elapsedMs: 5000 }
const gap = { at, tcpMs: null, elapsedMs: null, status: null, error: 'missing' }

function state(readings: QualityState['readings'], options: Partial<QualityState> = {}): QualityState {
  return {
    id: 1, target: 'microsoft', port: 10808, interval: 30, running: true, probing: false, alert: false,
    startedAt: at, readings, events: [], ...options,
  }
}

enableAutoUnmount(afterEach)
afterEach(() => { vi.unstubAllGlobals() })

it('counts completed probes separately and uses only successful HTTPS latencies for median and nearest-rank P95', () => {
  const samples = Array.from({ length: 20 }, (_, i) => ({ ...ok, elapsedMs: 20 - i }))
  const report = state([...samples, timeout, gap, { ...gap, error: 'probe_unavailable' }])
  expect(statistics(report)).toEqual({
    completed: 21, successful: 20, missing: 2, rate: '95.2%', median: 10.5, p95: 19, peak: 20,
  })
  expect(report.readings[0].elapsedMs).toBe(20)
  expect(statistics(state([ok], { target: 'local' }))).toMatchObject({ median: 0, p95: 0, rate: '100.0%' })
})

it('distinguishes no completed probes from completed failures and does not substitute TCP for missing HTTPS timings', () => {
  expect(statistics(state([gap]))).toMatchObject({ rate: '—', completed: 0, median: null, p95: null })
  expect(statistics(state([timeout]))).toMatchObject({ rate: '0.0%', completed: 1, median: null })
  expect(statistics(state([{ ...ok, elapsedMs: null }]))).toMatchObject({ rate: '100.0%', p95: null })
  expect(formatMs(4.06789999)).toBe('4.07 ms')
  expect(formatMs(0.0001)).toBe('<0.01 ms')
  expect(formatMs(null)).toBe('—')
})

it('reports consecutive failures and recovery based on evidence, keeping gaps separate', () => {
  const failures = [0, 1, 2].map(i => ({ ...timeout, at: at + i * 30000 }))
  expect(advice(state(failures))).toContain('连续失败 3 次')
  expect(advice(state([failures[0], failures[1], timeout]))).not.toContain('连续失败')
  expect(advice(state([failures[0], { ...gap, at: at + 30000 }, failures[2]]))).not.toContain('连续失败')
  expect(advice(state([{ ...timeout, error: 'port_closed' }]))).toContain('监听端口')
  expect(advice(state([ok], { events: [{ kind: 'recovered', error: null, at }] }))).toContain('检测已恢复')
  expect(advice(state([ok], { target: 'local' }))).toContain('尚未验证代理协议')
})

it('shows the measured target, separate probe durations, sample details and filterable events', async () => {
  const report = state([timeout, gap, ok], { events: [
    { at, kind: 'started', error: null }, { at, kind: 'gap', error: 'missing' },
  ] })
  const panel = mount(QualityReport, { props: { state: report } })
  expect(panel.get('h2').text()).toContain('Microsoft')
  expect(panel.get('h2').text()).toContain('10808')
  expect(panel.get('.latest').text()).toContain('本机 TCP 0 ms')
  expect(panel.get('.latest').text()).toContain('代理 HTTPS 14 ms')
  expect(panel.get('.latest').text()).toContain('HTTP 204')
  expect(panel.get('.latest').text()).toContain('不能证明')
  expect(panel.findAll('.bars i').map(bar => bar.classes()[0])).toEqual(['failure', 'gap', 'success'])
  expect(panel.findAll('tbody tr')).toHaveLength(3)
  expect(panel.get('tbody tr').text()).toContain('成功')
  await panel.get('select').setValue('gap')
  expect(panel.findAll('li')).toHaveLength(1)
  expect(panel.get('li').text()).toContain('采样中断')
  await panel.get('select').setValue('failed')
  expect(panel.text()).toContain('没有匹配的事件')
  await panel.findAll('button').find(b => b.text() === '清除筛选')!.trigger('click')
  expect(panel.findAll('li')).toHaveLength(2)
})

it('uses only fixed categories and statistics even when unexpected error text contains user data', () => {
  const error = 'https://user.example/private'
  const report = state([ok, { ...timeout, error }, { ...timeout, error: '__proto__' }], {
    events: [{ at, kind: 'failed', error }],
  })
  expect(summary(report)).toBe([
    '代理 HTTPS', '完成 3 次 · 成功 1 次 · 缺测 0 次', '成功率 33.3%',
    '成功耗时中位数 14 ms · P95 14 ms', '检测失败 2 次',
  ].join('\n'))
})

it('labels the rolling sample window on screen and in the reviewed copy', async () => {
  const writeText = vi.fn().mockResolvedValue(undefined)
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  const samples = Array.from({ length: 120 }, (_, i) => ({ ...ok, at: at + i * 30000 }))
  const panel = mount(QualityReport, { props: { state: state(samples) } })
  const notice = '本次摘要仅含最近 120 条记录，较早记录已省略。'
  expect(panel.text()).not.toContain(notice)
  await panel.setProps({ state: state(samples, { readingsTrimmed: true }) })
  expect(panel.text()).toContain(notice)
  await panel.get('[aria-expanded]').trigger('click')
  const preview = panel.get('pre').text()
  expect(preview).toContain(notice)
  expect(preview).not.toContain('10808')
  await panel.get('.snapshot button').trigger('click')
  await flushPromises()
  expect(writeText).toHaveBeenCalledExactlyOnceWith(preview)
})

it('only copies the reviewed snapshot, allows refresh and discards it when a new run starts', async () => {
  const writeText = vi.fn().mockResolvedValue(undefined)
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  const panel = mount(QualityReport, { props: { state: state([ok]) } })
  expect(panel.text()).not.toContain('复制摘要')
  await panel.get('[aria-expanded]').trigger('click')
  const preview = panel.get('pre').text()
  expect(writeText).not.toHaveBeenCalled()
  await panel.setProps({ state: state([ok, timeout]) })
  expect(panel.get('pre').text()).toBe(preview)
  await panel.get('.snapshot button').trigger('click')
  await flushPromises()
  expect(writeText).toHaveBeenCalledExactlyOnceWith(preview)
  expect(panel.text()).toContain('已复制预览内容')
  await panel.findAll('.snapshot button')[1].trigger('click')
  expect(panel.get('pre').text()).toContain('检测超时')
  await panel.setProps({ state: state([ok], { id: 2, target: 'local' }) })
  expect(panel.find('pre').exists()).toBe(false)
  expect(panel.text()).not.toContain('HTTPS')
})

it('offers manual copying without displaying clipboard errors', async () => {
  const writeText = vi.fn().mockRejectedValue(new Error('private error'))
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  const panel = mount(QualityReport, { props: { state: state([gap]) } })
  await panel.get('[aria-expanded]').trigger('click')
  await panel.get('.snapshot button').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('手动复制')
  expect(panel.text()).not.toContain('private error')
})
