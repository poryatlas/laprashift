// @vitest-environment jsdom
import { enableAutoUnmount, mount } from '@vue/test-utils'
import { afterEach, expect, it } from 'vitest'
import TrafficReport from './TrafficReport.vue'
import { historyDate, rate, size, trend, type TrafficPoint, type TrafficQuery, type TrafficReportData } from './trafficReport'

enableAutoUnmount(afterEach)

const at = 1700000000000
const key = 'a'.repeat(64)
const removed = 'b'.repeat(64)
const entries = [{ path: 'C:\\Private\\Editor.exe', port: 7890, key }]
const query: TrafficQuery = { hours: 1, port: null, app: null, node: null }
const zero = { down: 0, up: 0 }
const point: TrafficPoint = {
  at, selected: { down: 3072, up: 1024 }, core: { down: 8192, up: 0 }, cpu: null, memory: null, gap: false,
}
const report: TrafficReportData = {
  at, first: at - 130000, last: at, count: 4, valid: 2, matched: 1, resources: 0,
  selected: { down: 6144, up: 2048 }, core: { down: 32768, up: 4096 },
  attributed: { down: 8192, up: 2048 }, direct: { down: 1024, up: 0 },
  unassigned: { down: 24576, up: 2048 }, elapsed: 4000, selectedMs: 2000,
  points: [
    { ...point, at: at - 120000, selected: zero },
    { ...point, at: at - 60000, selected: null, core: null, gap: true },
    point,
  ],
  apps: [{ key, last: at, down: 6144, up: 2048 }, { key: '~', last: at, ...zero }],
  nodes: [{ node: 'DIRECT', last: at, down: 1024, up: 0 }, { node: '', last: at, ...zero }],
  options: { apps: [key, removed, '~'], nodes: ['DIRECT', ''], ports: [10808, 10809] },
  truncated: false,
}

function mountReport(changes: Partial<TrafficQuery> = {}, data: Partial<TrafficReportData> = {}) {
  return mount(TrafficReport, {
    props: { report: { ...report, ...data }, query: { ...query, ...changes }, entries, loading: false },
  })
}

it('keeps missing readings distinct from measured zeros and uses only covered time for averages', () => {
  expect(size(null)).toBe('—')
  expect(size(0)).toBe('0 B')
  expect(size(1.5 * 1024 ** 3)).toBe('1.5 GiB')
  expect(rate(2048, 500)).toBe('4 KiB/s')
  expect(rate(0, 500)).toBe('0 B/s')
  expect(rate(1, 60000)).toBe('<0.1 B/s')
  expect(rate(undefined, 500)).toBe('—')
  expect(rate(100, 0)).toBe('—')
  expect(rate(NaN)).toBe('—')
})

it('treats point traffic as rates, preserves gaps and keeps partially sampled buckets', () => {
  const chart = trend(report.points, 'selected')
  expect(chart.peak).toBe('4 KiB/s')
  expect(chart.bars.map(b => b.value)).toEqual([0, null, 4096])
  expect(chart.bars[2].upload).toBe(25)
  expect(trend([{ ...point, gap: true }], 'core').bars[0]).toMatchObject({ value: 8192, gap: true })
  expect(trend(report.points, 'cpu').peak).toBeNull()
  expect(trend([{ ...point, cpu: 0 }], 'cpu').peak).toBe('0.0%')
})

it('distinguishes one byte per minute from zero and missing rates in averages, bars and peaks', async () => {
  const bytes = { up: 1, down: 0 }
  const slow = { up: 1 / 60, down: 0 }
  const points = [
    { ...point, at: at - 120000, selected: zero, core: zero },
    { ...point, at: at - 60000, selected: null, core: null },
    { ...point, selected: slow, core: slow },
  ]
  for (const metric of ['selected', 'core'] as const) {
    const chart = trend(points, metric)
    expect(chart.bars.map(bar => bar.value)).toEqual([0, null, 1 / 60])
    expect(chart.peak).toBe('<0.1 B/s')
    expect(trend([points[0]], metric).peak).toBe('0 B/s')
    expect(trend([points[1]], metric).peak).toBeNull()
  }
  const panel = mountReport({}, { points, selected: bytes, core: bytes, elapsed: 60000, selectedMs: 60000 })
  expect(panel.get('.metrics').text()).toContain('平均 <0.1 B/s')
  expect(panel.text()).toMatch(/内核平均速率\s+↓ 0 B\/s\s+↑ <0.1 B\/s/)
  expect(panel.get('.trend').text()).toContain('上下行合计峰值 <0.1 B/s')
  const plot = panel.get('[role=slider]')
  expect(plot.attributes('aria-valuetext')).toContain('↑ <0.1 B/s')
  const bars = plot.findAll('span')
  expect(bars[2].get('i').attributes('style')).toContain('height: 100%')
  expect(bars[0].find('i').exists()).toBe(false)
  expect(bars[0].classes()).not.toContain('gap')
  expect(bars[1].classes()).toContain('gap')
  await plot.trigger('keydown', { key: 'ArrowLeft' })
  expect(plot.attributes('aria-valuetext')).toContain('无数据')
  await plot.trigger('keydown', { key: 'ArrowLeft' })
  expect(plot.attributes('aria-valuetext')).toContain('↑ 0 B/s')
})

it('emits typed filters without confusing the unknown node with all nodes, or history with launch preferences', async () => {
  const panel = mountReport({ app: key })
  const applied = () => panel.emitted('filter')?.at(-1)?.[0]
  const port = panel.get('#traffic-port')
  expect(port.text()).not.toContain('7890')
  await port.setValue('10808')
  expect(applied()).toEqual({ ...query, app: key, port: 10808 })
  await panel.get('#traffic-hours').setValue('168')
  expect(applied()).toEqual({ ...query, app: key, hours: 168 })
  await panel.get('#traffic-app').setValue('~')
  expect(applied()).toEqual({ ...query, app: '~' })
  const options = panel.findAll('#traffic-node option')
  await options[2].setValue()
  expect(applied()).toEqual({ ...query, app: key, node: '' })
  await panel.setProps({ query: { ...query, app: key, node: '' } })
  await options[0].setValue()
  expect(applied()).toEqual({ ...query, app: key, node: null })
  await panel.get('#traffic-node').setValue('DIRECT')
  expect(applied()).toEqual({ ...query, app: key, node: 'DIRECT' })
})

it('keeps stale selections visible and the period changeable when a time range has no samples', async () => {
  const panel = mountReport({ app: removed, port: 10808, node: '', hours: 6 }, {
    count: 0, options: { apps: [], ports: [], nodes: [] }, points: [],
  })
  expect(panel.text()).toContain('所选时段没有记录')
  expect(panel.get('#traffic-app').text()).toContain('已移除 · bbbbbb')
  expect(panel.get('#traffic-node').text()).toContain('未知节点')
  expect(panel.findAll('#traffic-hours option')).toHaveLength(4)
  expect(panel.find('.metrics').exists()).toBe(false)
  await panel.get('.filters button').trigger('click')
  expect(panel.emitted('filter')).toEqual([[{ ...query, hours: 6 }]])
  await panel.setProps({ loading: true })
  expect(panel.get('#traffic-hours').attributes('disabled')).toBeDefined()
  expect(panel.get('[role=status]').text()).toContain('正在读取')
})

it('preserves a literal node name even when it spells null', () => {
  const panel = mountReport({ node: 'null' }, { options: { ...report.options, nodes: ['null', ''] } })
  expect(panel.get<HTMLSelectElement>('#traffic-node').element.selectedIndex).toBe(1)
})

it('distinguishes same-name installations without exposing either path', async () => {
  const panel = mountReport()
  await panel.setProps({ entries: [...entries, { path: 'C:\\Other\\Editor.exe', port: null, key: removed }] })
  expect(panel.get('#traffic-app').text()).toContain('Editor · aaaaaa')
  expect(panel.get('#traffic-app').text()).toContain('Editor · bbbbbb')
  expect(panel.html()).not.toContain('Other')
})

it('separates period totals from filtered estimates, presents rankings without paths and marks partial history', () => {
  const panel = mountReport({ port: 10808 }, { truncated: true })
  expect(panel.findAll('.metrics strong').map(item => item.text())).toEqual(['8 KiB', '6 KiB', '2 KiB'])
  expect(panel.get('.metrics').text()).toContain('平均 4 KiB/s')
  expect(panel.findAll('.overview strong').map(item => item.text())).toEqual(['36 KiB', '10 KiB', '1 KiB', '26 KiB'])
  expect(panel.text()).toMatch(/内核平均速率\s+↓ 8 KiB\/s/)
  expect(panel.text()).toContain('内核 2 次')
  expect(panel.text()).toContain('所选入口和应用 1 次')
  expect(panel.text()).toContain('部分历史或分组可能未显示')
  const [apps, nodes] = panel.findAll('ol')
  expect(apps.text()).toContain('Editor')
  expect(apps.text()).toContain('未匹配应用')
  expect(nodes.text()).toContain('DIRECT（直连）')
  expect(nodes.text()).toContain('未知节点')
  expect(nodes.text()).toContain('0 B')
  expect(panel.text()).not.toContain(removed)
  expect(panel.html()).not.toContain('Private')
})

it('shows independent resource trends only for a specific application and supports keyboard inspection', async () => {
  const panel = mountReport({ app: key, node: 'DIRECT' }, {
    points: [...report.points, { ...point, cpu: 9.5, memory: 1048576 }], resources: 1,
  })
  const plot = panel.get('[role=slider]')
  await plot.trigger('keydown', { key: 'Home' })
  expect(plot.attributes('aria-valuetext')).toContain('0 B/s')
  await plot.trigger('keydown', { key: 'ArrowRight' })
  expect(plot.attributes('aria-valuetext')).toContain('含缺测')
  const switches = panel.findAll('.switches button')
  await switches[1].trigger('click')
  expect(panel.get('.trend').text()).toContain('8 KiB/s')
  await switches[2].trigger('click')
  expect(panel.get('.trend').text()).toContain('9.5%')
  expect(panel.get('.trend').text()).toContain('只按应用和时段')
  await switches[3].trigger('click')
  expect(panel.get('.trend').text()).toContain('1 MiB')
  await panel.setProps({ query: { ...query, app: '~' } })
  expect(panel.findAll('.switches button')).toHaveLength(2)
  expect(panel.get('[aria-pressed=true]').text()).toBe('连接速率')
})

it('does not invent traffic when only a baseline or unaffected global data is available', async () => {
  const panel = mountReport({}, {
    selected: null, selectedMs: 0, matched: 0, unassigned: null, nodes: [], apps: [],
    points: [{ ...point, selected: null }],
  })
  expect(panel.get('.metrics').text()).not.toContain('0 B')
  expect(panel.text()).toContain('当前范围暂无连接估算')
  expect(panel.text()).toContain('暂无连接速率趋势')
  expect(panel.get('.overview').text()).toContain('36 KiB')
  expect(panel.findAll('.overview strong').at(-1)?.text()).toBe('—')
  await panel.findAll('.switches button')[1].trigger('click')
  expect(panel.get('.trend').text()).toContain('8 KiB/s')
})

it('keeps kernel measurement time distinct from connection activity and missing observations distinct from zero', () => {
  const measured = at - 35_000
  const panel = mountReport({}, { nodes: [
    { node: '测试节点', last: at, ...zero, latency: { at: measured, ms: 137 }, oldestMs: 91_000, replacements: 2 },
    { node: 'DIRECT', last: at, ...zero, latency: null, oldestMs: 0, replacements: 0 },
    { node: '', last: at, ...zero },
  ] })
  const [measuredNode, direct, legacy] = panel.findAll('[aria-label="节点用量排行"] li')
  expect(measuredNode.text()).toContain('参考延迟 137 ms · 测量于 ' + historyDate.format(measured))
  expect(measuredNode.get('time').text()).toBe(historyDate.format(at))
  expect(measuredNode.text()).toContain('最长连接 1 分 31 秒')
  expect(measuredNode.text()).toContain('整组替换 2 批')
  expect(direct.text()).toContain('暂无参考延迟')
  expect(direct.text()).toContain('最长连接 0 秒')
  expect(direct.text()).toContain('整组替换 0 批')
  expect(legacy.text()).toContain('最长连接 —')
  expect(legacy.text()).toContain('整组替换 —')
  expect(panel.text()).toContain('不代表应用往返延迟')
  expect(panel.get('[aria-label="应用用量排行"]').text()).not.toContain('参考延迟')
  expect(panel.text()).toContain('当前范围暂无事件记录')
})

it('can show events alone and resolve application labels without adding paths to the history', () => {
  const event = { at, app: key, port: 10808, node: '', kind: 'watch', value: null }
  const panel = mountReport({}, { count: 0, events: [event, { ...event, app: removed }, { ...event, app: '~' }] })
  expect(panel.find('.metrics').exists()).toBe(false)
  const list = panel.get('[aria-label="事件时间线"]')
  expect(list.text()).toContain('Editor')
  expect(list.text()).toContain('已移除 · bbbbbb')
  expect(list.text()).toContain('未匹配应用')
  expect(list.text()).toContain('未知节点')
  expect(list.html()).not.toContain('Private')
})
