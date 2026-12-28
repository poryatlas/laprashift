// @vitest-environment jsdom
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import TrafficEvents from './TrafficEvents.vue'
import { category, summary } from './trafficEvents'
import { historyDate, type TrafficEvent, type TrafficQuery, type TrafficReportData } from './trafficReport'

enableAutoUnmount(afterEach)
afterEach(() => { vi.unstubAllGlobals() })

const at = 1800000000000
const query: TrafficQuery = { hours: 6, port: 32109, app: 'a'.repeat(64), node: '内部节点' }
const drift: TrafficEvent = { at, kind: 'drift', app: query.app, port: 32109, node: query.node, value: null }
const report: TrafficReportData = {
  at, first: at - 5000, last: at, count: 3, valid: 2, matched: 1, resources: 0,
  core: { up: 1024, down: 4096 }, selected: { up: 1024, down: 2048 },
  direct: null, attributed: null, unassigned: null, elapsed: 4000, selectedMs: 2000,
  points: [], nodes: [], apps: [], options: { apps: [], ports: [], nodes: [] }, truncated: false,
  events: [drift, { ...drift, at: at - 5000, kind: 'watch', node: '私人节点' }],
}

function mountEvents(changes: Partial<TrafficReportData> = {}) {
  return mount(TrafficEvents, {
    props: { report: { ...report, ...changes }, query, appName: () => '私人应用' },
  })
}

it('shows the observed and expected nodes separately and preserves newest-first ordering', () => {
  const panel = mountEvents()
  const [observed, watched] = panel.findAll('li')
  expect(observed.text()).toContain('节点偏离')
  expect(observed.get('time').text()).toBe(historyDate.format(at))
  expect(observed.text()).toContain('入口 32109')
  expect(observed.text()).toContain('私人应用')
  expect(observed.text()).toContain('观察到 内部节点')
  expect(watched.text()).toContain('预期 私人节点')
})

it('filters by category after applying the history limit and shows only relevant units', async () => {
  const panel = mountEvents({ eventOverflow: true, events: [
    { ...drift, kind: 'delay', value: 384 },
    { ...drift, kind: 'normal', value: 49 },
    { ...drift, kind: 'replaced', value: 4 },
    { ...drift, kind: 'source_lost', app: null, node: null },
    { ...drift, kind: 'https://private.example/', value: 6327 },
  ] })
  expect(panel.text()).toContain('最近 120 条')
  const select = panel.get('select')
  await select.setValue('delay')
  expect(panel.findAll('li')).toHaveLength(1)
  expect(panel.get('li').text()).toContain('384 ms')
  await select.setValue('normal')
  expect(panel.get('li').text()).toContain('49 ms')
  await select.setValue('replaced')
  expect(panel.get('li').text()).toContain('新连接 4 条')
  await select.setValue('source_lost')
  expect(panel.get('li').text()).not.toContain('私人应用')
  await select.setValue('other')
  expect(panel.get('li').text()).toContain('其他事件')
  expect(panel.html()).not.toContain('private.example')
  expect(panel.text()).not.toContain('6327')
  await select.setValue('gap')
  expect(panel.text()).toContain('没有匹配的事件')
  await panel.findAll('button').find(button => button.text() === '清除事件筛选')!.trigger('click')
  expect(panel.findAll('li')).toHaveLength(5)
})

it('uses fixed category labels and aggregate numbers only, even with unrecognized event types', () => {
  const kinds = ['__proto__', 'constructor', 'private label', 'delay', 'drift', 'drift'].map(category)
  const text = summary(168, { ...report, eventOverflow: true }, kinds)
  expect(text).toBe([
    '流量历史 · 近 7 天',
    '采样 3 次 · 内核有效区间 2 次',
    '时段内核总量 5 KiB',
    '筛选范围连接估算 · 下载 2 KiB · 上传 1 KiB',
    '连接有效区间 1 次（不限节点）',
    '筛选事件 6 条（仅统计最近保留的事件）',
    '节点偏离 2 次', '参考延迟告警 1 次', '其他事件 3 次',
  ].join('\n'))
  expect(summary(32109, report, [])).not.toContain('32109')
})

it('freezes the reviewed text across live refreshes and only copies the preview on demand', async () => {
  const writeText = vi.fn().mockResolvedValue(undefined)
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  const panel = mountEvents()
  expect(panel.find('pre').exists()).toBe(false)
  await panel.get('[aria-expanded]').trigger('click')
  const frozen = panel.get('pre').text()
  for (const value of [query.app!, '32109', '私人应用', '内部节点', '私人节点', String(at), historyDate.format(at)]) {
    expect(frozen).not.toContain(value)
  }
  await panel.setProps({ query: { ...query }, report: { ...report, count: 5, events: [drift] } })
  expect(panel.get('pre').text()).toBe(frozen)
  expect(writeText).not.toHaveBeenCalled()
  await panel.get('.snapshot button').trigger('click')
  await flushPromises()
  expect(writeText).toHaveBeenCalledExactlyOnceWith(frozen)
  expect(panel.text()).toContain('已复制预览内容')
  await panel.findAll('.snapshot button')[1].trigger('click')
  expect(panel.get('pre').text()).toContain('采样 5 次')
  expect(panel.get('pre').text()).toContain('筛选事件 1 条')
  expect(writeText).toHaveBeenCalledTimes(1)
})

it('discards previews for every filter dimension, including a change to the unknown node', async () => {
  const panel = mountEvents()
  await panel.get('[aria-expanded]').trigger('click')
  await panel.get('select').setValue('drift')
  expect(panel.find('pre').exists()).toBe(false)
  let next = query
  for (const change of [{ app: null }, { node: null }, { node: '' }, { port: null }, { hours: 24 }]) {
    await panel.get('[aria-expanded]').trigger('click')
    expect(panel.get('pre').text()).toContain('筛选事件 1 条')
    expect(panel.get('pre').text()).not.toContain('开始核对节点')
    next = { ...next, ...change }
    await panel.setProps({ query: next })
    expect(panel.find('pre').exists()).toBe(false)
    expect(panel.text()).not.toContain('复制摘要')
  }
})

it('allows manual copying if clipboard access fails without exposing clipboard errors', async () => {
  const writeText = vi.fn().mockRejectedValue(new Error('private error'))
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  const panel = mountEvents()
  await panel.get('[aria-expanded]').trigger('click')
  await panel.get('.snapshot button').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('手动复制')
  expect(panel.text()).not.toContain('private error')
})
