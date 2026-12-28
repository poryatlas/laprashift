// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import JournalCenter from './JournalCenter.vue'
import { qualityTrend, timeline, type JournalHistory } from './journal'
import { historyDate } from './trafficReport'

const at = 1800000000000
const app = 'a'.repeat(64)
const entries = [{ key: app, path: 'C:\\Private\\Client.exe', port: 9999 }]
it('keeps an earlier Skydive launch searchable when the saved entry changes', () => {
  const rows = timeline([{ ...history.events[3], skydive: true }, history.events[1]], entries)
  expect(rows[0].application).toBe('Skydive')
  expect(rows[0].search).toContain('skydive')
  expect(rows[1].application).toBe('Client')
})

const stats = { port: 9000, count: 5, success: 3, missing: 1, p50: 0.001, p95: 2, alerts: 1, recoveries: 1, last: at }
const history: JournalHistory = {
  at, revision: 0, token: 18, issues: [], advice: ['请复查本机入口。'], truncated: true, report: '近 24 小时\n质量检测完成 4 次',
  events: [
    { at, source: 'traffic', level: 'warning', label: '节点偏离', port: 9000, app, node: '测试节点', detail: '连续 3 次' },
    { at: at - 5, source: 'resource', level: 'recovery', label: '再次发现应用', port: 9000, app, node: null, detail: '' },
    { at: at - 10, source: 'quality', level: 'warning', label: '检测失败', port: 8080, app: null, node: null, detail: 'TCP' },
    { at: at - 20, source: 'launch', level: 'info', label: '启动请求已提交', port: null, app, node: null, detail: '' },
  ],
  quality: [
    { ...stats, target: 'local' },
    { ...stats, target: 'cloudflare', count: 1, missing: 1, success: 0, p50: null, p95: null },
  ],
}
const read = vi.fn()
const clear = vi.fn()
const save = vi.fn()
const copy = vi.fn()

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] })
  read.mockReset().mockResolvedValue(history)
  clear.mockReset().mockResolvedValue(null)
  save.mockReset().mockResolvedValue('C:\\Reports\\report.txt')
  copy.mockReset().mockResolvedValue(undefined)
  vi.stubGlobal('navigator', { clipboard: { writeText: copy } })
  mockIPC((name, args) => {
    if (name === 'journal_history') return read(args)
    if (name === 'journal_export') return save(args)
    if (name === 'journal_clear') return clear(args)
    throw new Error('Unexpected command ' + name)
  })
})
enableAutoUnmount(afterEach)
afterEach(() => {
  clearMocks()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

async function open(visible = true) {
  const panel = mount(JournalCenter, { props: { entries, visible } })
  await flushPromises()
  return panel
}

it.each([[1, 1, 60], [6, 5, 72], [24, 20, 72], [168, 140, 72]])(
  'aligns sparse %i-hour trends to the end of the current minute', (hours, minutes, length) => {
    const start = at + 60_000 - hours * 3_600_000
    const bucket = start + minutes * 60_000
    const chart = qualityTrend([{ at: bucket, ...stats, success: 2 }], at + 32_100, hours)
    expect(chart.start).toBe(start)
    expect(chart.minutes).toBe(minutes)
    expect(chart.bars).toHaveLength(length)
    expect(chart.latest).toBe(1)
    expect(chart.bars[0].empty).toBe(true)
    expect(chart.bars[1]).toMatchObject({ failed: 2, missing: 1, p95: 2 })
    expect(chart.bars.at(-1)?.detail).toContain(historyDate.format(at + 32_100) + ' · 无记录')
  })

it('inspects one group at a time using keyboard, click and hover without connecting gaps', async () => {
  const start = at + 60_000 - 24 * 3_600_000
  const step = 20 * 60_000
  const trend = [
    { at: start, count: 3, success: 1, missing: 1, p50: 20, p95: 30 },
    { at: start + 2 * step, count: 1, success: 0, missing: 0, p50: null, p95: null },
    { at: start + 3 * step, count: 1, success: 0, missing: 1, p50: null, p95: null },
  ]
  read.mockResolvedValueOnce({ ...history, quality: history.quality.map(row => ({ ...row, trend })) })
  const panel = await open()
  const [local, remote] = panel.findAll('td button')
  expect(panel.find('.plot').exists()).toBe(false)
  await local.trigger('click')
  const plot = panel.get('[role="slider"]')
  const bars = plot.findAll('span')
  expect(bars).toHaveLength(72)
  expect(plot.attributes('aria-valuenow')).toBe('3')
  expect(plot.attributes('aria-valuetext')).toContain('成功 0（—） · 失败 0 · 缺测 1')
  expect(plot.findAll('.high')).toHaveLength(1)
  expect(plot.findAll('.median')).toHaveLength(1)
  expect(plot.findAll('.failure')).toHaveLength(2)
  expect(plot.findAll('.missing')).toHaveLength(2)
  await plot.trigger('keydown', { key: 'ArrowLeft' })
  expect(plot.attributes('aria-valuetext')).toContain('失败 1 · 缺测 0')
  await bars[1].trigger('pointerenter')
  expect(plot.attributes('aria-valuetext')).toContain('无记录')
  await bars[0].trigger('click')
  expect(panel.get('#journal-trend p').text()).toContain('成功 1（50.0%） · 失败 1 · 缺测 1 · P50 20 ms · P95 30 ms')
  await plot.trigger('keydown', { key: 'End' })
  expect(plot.attributes('aria-valuenow')).toBe('71')
  await remote.trigger('click')
  expect(local.attributes('aria-expanded')).toBe('false')
  expect(panel.findAll('.plot')).toHaveLength(1)
  expect(panel.get('.plot').attributes('aria-label')).toContain('Cloudflare')
  await panel.get('.plot').trigger('keydown', { key: 'Escape' })
  expect(panel.find('.plot').exists()).toBe(false)
  expect(read).toHaveBeenCalledTimes(1)
})

it('only reads while visible and rejects late successes and errors after hiding or changing periods', async () => {
  const panel = await open(false)
  await vi.advanceTimersByTimeAsync(60_000)
  expect(read).not.toHaveBeenCalled()
  let finish!: (result: JournalHistory) => void
  let fail!: (error: string) => void
  read.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
    .mockReturnValueOnce(new Promise((_, reject) => { fail = reject }))
  await panel.setProps({ visible: true })
  expect(read).toHaveBeenCalledExactlyOnceWith({ hours: 24 })
  await vi.advanceTimersByTimeAsync(60_000)
  expect(read).toHaveBeenCalledTimes(1)
  await panel.setProps({ visible: false })
  await vi.advanceTimersByTimeAsync(120_000)
  expect(read).toHaveBeenCalledTimes(1)
  await panel.setProps({ visible: true })
  await panel.get('#journal-hours').setValue('168')
  await flushPromises()
  expect(read).toHaveBeenCalledTimes(3)
  expect(read).toHaveBeenLastCalledWith({ hours: 168 })
  fail('journal_storage')
  finish({ ...history, events: [] })
  await flushPromises()
  expect(panel.findAll('li')).toHaveLength(4)
  expect(panel.find('[role="alert"]').exists()).toBe(false)
  await vi.advanceTimersByTimeAsync(59_999)
  expect(read).toHaveBeenCalledTimes(3)
  await vi.advanceTimersByTimeAsync(1)
  expect(read).toHaveBeenCalledTimes(4)
  panel.unmount()
  await vi.advanceTimersByTimeAsync(60_000)
  expect(read).toHaveBeenCalledTimes(4)
})

it('combines local filters over visible labels only and keeps full-period advice and quality groups', async () => {
  const panel = await open()
  expect(panel.get('li time').text()).toBe(historyDate.format(at))
  expect(panel.text()).toContain('最多 300 条')
  expect(panel.html()).not.toContain('Private')
  expect(panel.html()).not.toContain(app)
  expect(panel.text()).not.toContain('9999')
  await panel.get('#journal-level').setValue('warning')
  expect(panel.findAll('li')).toHaveLength(2)
  await panel.get('#journal-port').setValue('9000')
  expect(panel.findAll('li')).toHaveLength(1)
  await panel.get('#journal-source').setValue('resource')
  expect(panel.text()).toContain('没有匹配的事件')
  await panel.get('#journal-source').setValue('traffic')
  const search = panel.get('#journal-search')
  await search.setValue('  测试节点 CLIENT ３  ')
  expect(panel.get('li').text()).toContain('节点偏离')
  for (const secret of ['Private', app]) {
    await search.setValue(secret)
    expect(panel.findAll('li')).toHaveLength(0)
  }
  expect(panel.text()).toContain('请复查本机入口')
  const [local, remote] = panel.findAll('tbody tr')
  expect(local.findAll('td').map(td => td.text())).toEqual([
    '9000', '仅本机 TCP', '3 / 4', '1', '75.0%', '<0.01 ms', '2 ms', '1 / 1', historyDate.format(at),
  ])
  expect(remote.findAll('td').slice(1, 7).map(td => td.text())).toEqual(['Cloudflare', '0 / 0', '1', '—', '—', '—'])
  await panel.get('.filters button').trigger('click')
  expect(panel.findAll('li')).toHaveLength(4)
  expect(read).toHaveBeenCalledExactlyOnceWith({ hours: 24 })
})

it('sends only the reviewed report text or its token, even across refreshes and list filtering', async () => {
  const coverage = '质量样本共 120 条 · 本机归档 0 条 · 本次检测内存 120 条。成功率排除缺测。'
  const warning = '所选时段有较早的未归档样本已移出内存。成功率仅按保留的检测结果计算。'
  const report = [warning, coverage, history.report].join('\n')
  read.mockResolvedValueOnce({ ...history, coverage, issues: [warning], report })
  const panel = await open()
  expect(panel.text()).toContain(coverage)
  expect(panel.text()).toContain(warning)
  expect(panel.find('#copy-journal').exists()).toBe(false)
  expect(panel.find('#export-journal').exists()).toBe(false)
  await panel.get('#preview-journal').trigger('click')
  read.mockResolvedValueOnce({ ...history, report: '新报告', token: 19 })
  await vi.advanceTimersByTimeAsync(60_000)
  await panel.get('#journal-search').setValue('Client')
  expect(panel.get('pre').text()).toBe(report)
  expect(save).not.toHaveBeenCalled()
  await panel.get('#export-journal').trigger('click')
  await flushPromises()
  expect(save).toHaveBeenCalledExactlyOnceWith({ token: 18 })
  expect(panel.get('.snapshot').text()).toContain('C:\\Reports\\report.txt')
  expect(copy).not.toHaveBeenCalled()
  await panel.get('#copy-journal').trigger('click')
  await flushPromises()
  expect(copy).toHaveBeenCalledExactlyOnceWith(report)
  await panel.get('#update-journal').trigger('click')
  expect(panel.get('pre').text()).toBe('新报告')
  await panel.get('#journal-hours').setValue('6')
  await flushPromises()
  expect(panel.find('pre').exists()).toBe(false)
  expect(read).toHaveBeenLastCalledWith({ hours: 6 })
})

it('reports partial results, refresh failures, clipboard failures and expired exports without exposing raw errors', async () => {
  read.mockResolvedValueOnce({ ...history, issues: ['流量历史暂不可用。'], events: [] })
  const panel = await open()
  expect(panel.text()).toContain('流量历史暂不可用')
  expect(panel.text()).toContain('75.0%')
  await panel.get('#preview-journal').trigger('click')
  copy.mockRejectedValueOnce(new Error('Private'))
  await panel.get('#copy-journal').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('手动复制')
  save.mockRejectedValueOnce('journal_changed')
  await panel.get('#export-journal').trigger('click')
  await flushPromises()
  expect(panel.get('.snapshot').text()).toContain('重新核对')
  read.mockRejectedValueOnce('journal_storage')
  await panel.get('#refresh-journal').trigger('click')
  await flushPromises()
  expect(panel.text()).toContain('保留上次读取的结果')
  expect(panel.get('#clear-journal').attributes('disabled')).toBeDefined()
  expect(panel.text()).not.toContain('Private')
  expect(panel.get('pre').text()).toBe(history.report)
})

it('invalidates a pending clear on hide and on a changed revision, including revision zero', async () => {
  const panel = await open()
  await panel.get('#clear-journal').trigger('click')
  expect(panel.text()).toContain('所有时段')
  await panel.setProps({ visible: false })
  expect(panel.find('#confirm-clear-journal').exists()).toBe(false)
  await panel.setProps({ visible: true })
  await flushPromises()
  await panel.get('#clear-journal').trigger('click')
  read.mockResolvedValueOnce({ ...history, revision: 1 })
  await vi.advanceTimersByTimeAsync(60_000)
  expect(panel.find('#confirm-clear-journal').exists()).toBe(false)
  expect(panel.text()).toContain('重新核对清空范围')
  expect(clear).not.toHaveBeenCalled()
})

it('keeps the preview on native cancellation, then clears only the reviewed journal and reloads', async () => {
  const panel = await open()
  await panel.get('#preview-journal').trigger('click')
  await panel.get('#clear-journal').trigger('click')
  expect(clear).not.toHaveBeenCalled()
  clear.mockRejectedValueOnce('journal_cancelled')
  await panel.get('#confirm-clear-journal').trigger('click')
  await flushPromises()
  expect(clear).toHaveBeenCalledExactlyOnceWith({ revision: 0 })
  expect(panel.text()).toContain('已取消操作')
  expect(panel.get('pre').text()).toBe(history.report)
  read.mockResolvedValueOnce({ ...history, events: history.events.slice(0, 1), quality: [] })
  await panel.get('#clear-journal').trigger('click')
  await panel.get('#confirm-clear-journal').trigger('click')
  await flushPromises()
  expect(panel.find('pre').exists()).toBe(false)
  expect(panel.text()).toContain('已清空')
  expect(panel.text()).toContain('节点偏离')
  expect(panel.text()).not.toContain('启动请求已提交')
  expect(read).toHaveBeenCalledTimes(2)
})

it('explains a busy archive and does not reload while a native clear is pending or the window is hidden', async () => {
  const panel = await open()
  clear.mockRejectedValueOnce('journal_busy')
  await panel.get('#clear-journal').trigger('click')
  await panel.get('#confirm-clear-journal').trigger('click')
  await flushPromises()
  expect(panel.get('[role="alert"]').text()).toContain('正在保存质量历史')
  expect(panel.findAll('li')).toHaveLength(4)
  let finish!: () => void
  clear.mockReturnValueOnce(new Promise<void>(resolve => { finish = resolve }))
  await panel.get('#clear-journal').trigger('click')
  await panel.get('#confirm-clear-journal').trigger('click')
  await vi.advanceTimersByTimeAsync(60_000)
  expect(panel.get('#clear-journal').attributes('disabled')).toBeDefined()
  await panel.setProps({ visible: false })
  finish()
  await flushPromises()
  expect(read).toHaveBeenCalledTimes(1)
  await panel.setProps({ visible: true })
  await flushPromises()
  expect(read).toHaveBeenCalledTimes(2)
  expect(panel.text()).not.toContain('已清空')
})
