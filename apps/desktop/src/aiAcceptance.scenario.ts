import { mount, type VueWrapper } from '@vue/test-utils'
import { expect, vi } from 'vitest'
import AiSettings from './AiSettings.vue'
import AiTabs from './AiTabs.vue'
import AiAnalysis from './AiAnalysis.vue'
import type { AiEffort } from './ai'
import { aiUsage, clearAiUsage } from './aiUsage'

const primary = 'gpt-6.2-sol'
const tabs = ['docs.example', 'docs.example', 'news.example'].map((host, index) => ({
  id: index + 1, host, title: '示例页 ' + (index + 1), active: false, pinned: false, audible: false,
  discarded: false, loading: false, grouped: false, canDiscard: true, canClose: true,
}))

// Wait only for DOM updates. Never repeat a click or a native request.
async function until(panel: VueWrapper, selector: string) {
  await vi.waitUntil(() => {
    if (panel.find('[role=alert]').exists()) throw new Error('AI operation failed')
    return panel.find(selector).exists()
  }, { timeout: 60_000, interval: 25 })
}

async function classify(model: string, effort?: AiEffort, disabled = false) {
  const panel = mount(AiTabs, { props: { tabs, initial: [] } })
  try {
    await until(panel, '.recipient')
    const recipient = () => panel.get('.recipient strong bdi:last-child').text()
    expect(recipient()).toBe(primary)
    if (disabled) expect(panel.find('.ai-effort').exists()).toBe(false)
    else expect(panel.get<HTMLSelectElement>('.ai-effort').element.selectedIndex).toBe(0)
    if (model !== primary) {
      const picker = panel.get<HTMLSelectElement>('.ai-model')
      expect(picker.element.selectedIndex).toBe(0)
      expect(picker.element.options).toHaveLength(2)
      await picker.setValue('1')
    }
    expect(recipient()).toBe(model)
    expect(panel.get('.recipient').text()).toContain('127.0.0.1:10808')
    if (effort) {
      const picker = panel.get<HTMLSelectElement>('.ai-effort')
      await picker.setValue(effort)
      expect(picker.element.value).toBe(effort)
    } else if (panel.find('.ai-effort').exists()) {
      expect(panel.get<HTMLSelectElement>('.ai-effort').element.selectedIndex).toBe(0)
    }
    expect(panel.get<HTMLInputElement>('.ai-titles').element.checked).toBe(false)
    expect(panel.findAll('.ai-page:checked')).toHaveLength(3)
    await panel.get('.ai-confirm').trigger('click')
    await until(panel, '.ai-review, .ai-task > p[role=status]')
    expect(panel.findAll('.ai-review')).toHaveLength(1)
    await panel.get('.ai-review').trigger('click')
    expect(panel.emitted('review')?.[0]?.[1]).toEqual([1, 2])
    await panel.get('.ai-cancel').trigger('click')
    expect(panel.emitted('cancel')).toHaveLength(1)
  } finally {
    panel.unmount()
  }
}

async function monitor(effort: AiEffort) {
  const points = Array.from({ length: 61 }, (_, i) => ({
    at: (i + 1) * 60_000, processes: 17, gap: false,
    bytes: (i === 42 ? 5633 : Math.round(2961 + 1546 * i / 60)) * 1048576,
  }))
  const panel = mount(AiAnalysis, { props: { source: 'history', points } })
  try {
    await panel.get('.ai-analysis').trigger('click')
    await until(panel, '.recipient')
    expect(panel.get('.recipient').text()).toContain('127.0.0.1:10808')
    expect(panel.get('.recipient strong bdi:last-child').text()).toBe(primary)
    await panel.get('.ai-effort').setValue(effort)
    await panel.get('.ai-confirm').trigger('click')
    await until(panel, '.ai-result')
    expect(panel.findAll('.ai-result section')).toHaveLength(3)
    for (const section of panel.findAll('.ai-result section')) expect(section.find('li').exists()).toBe(true)
  } finally {
    panel.unmount()
  }
}

async function checkUsage(panel: VueWrapper, calls: number, reported: { inputTokens: number; outputTokens: number }) {
  const { inputTokens, outputTokens, averageMs } = aiUsage.value
  expect(aiUsage.value).toMatchObject({ calls, succeeded: calls, successRate: 100, inputReports: calls, outputReports: calls })
  expect(inputTokens).toBeGreaterThan(0)
  expect(outputTokens).toBeGreaterThan(0)
  const usage = panel.get<HTMLDetailsElement>('#ai-usage')
  await usage.get('summary').trigger('click')
  expect(usage.element.open).toBe(true)
  expect(usage.get('summary').text()).toContain(`本次运行 ${calls} 次`)
  const rows = usage.findAll('dd').map(row => row.text())
  expect(rows[0]).toBe(`100%（成功 ${calls} 次，失败 0 次）`)
  expect(rows.slice(2)).toEqual([inputTokens, outputTokens].map(total =>
    `${total?.toLocaleString('zh-CN')}（已报告 ${calls}/${calls} 次）`))
  expect({ inputTokens, outputTokens }).toEqual(reported)
  expect(averageMs).toBeGreaterThanOrEqual(0)
  await usage.get('button').trigger('click')
  expect(aiUsage.value).toEqual({
    calls: 0, succeeded: 0, successRate: null, averageMs: null,
    inputTokens: null, inputReports: 0, outputTokens: null, outputReports: 0,
  })
  expect(usage.get('summary').text()).toContain('本次运行 0 次')
  expect(usage.find('dl').exists()).toBe(false)
}

export async function exerciseAiSwitching(run: 'full' | 'effort' | 'switch' | 'monitor' | 'dynamic', reported: { inputTokens: number; outputTokens: number }): Promise<void> {
  clearAiUsage()
  let step = '读取默认模型 A'
  const settings = mount(AiSettings, { props: { visible: true } })
  const current = () => settings.get('#ai-current strong').text()
  const draft = () => settings.get<HTMLInputElement>('#ai-model').element.value
  const click = (selector: string) => settings.get(selector).trigger('click')
  async function connect(model: string) {
    step = model === primary ? '测试默认模型 A' : '测试默认模型 B'
    expect(current()).toBe('OpenAI 兼容 · ' + model)
    expect(draft()).toBe(model)
    if (settings.find('#ai-test-effort').exists()) {
      expect(settings.get<HTMLSelectElement>('#ai-test-effort').element.selectedIndex).toBe(0)
    }
    await click('#ai-connect')
    await until(settings, '.report')
    expect(settings.findAll('.report strong').map(row => row.text())).toEqual(['通过', '未测试', '未测试'])
  }
  async function apply(model: string) {
    expect(draft()).toBe(model)
    await click('#ai-apply')
    expect(settings.get('#ai-review strong').text()).toBe('OpenAI 兼容 · ' + model)
    await click('#ai-confirm')
    await until(settings, '#ai-list')
    expect(current()).toBe('OpenAI 兼容 · ' + model)
  }
  try {
    await until(settings, '#ai-current')
    expect(current()).toBe('OpenAI 兼容 · ' + primary)
    expect(settings.get<HTMLInputElement>('#ai-base').element.value).toBe('https://api.openai.com/v1')
    expect(settings.get<HTMLSelectElement>('#ai-api').element.value).toBe('responses')
    expect(settings.get<HTMLSelectElement>('#ai-auth').element.value).toBe('bearer')
    expect(settings.get<HTMLInputElement>('#ai-proxy-port').element.value).toBe('10808')
    if (run === 'monitor') {
      for (const effort of ['low', 'medium', 'high'] as const) {
        step = 'A 监控分析 ' + effort
        await monitor(effort)
      }
      step = '核对监控用量'
      await checkUsage(settings, 3, reported)
      return
    }
    step = '拉取模型列表'
    await click('#ai-list')
    await until(settings, '#ai-search')
    const choices = settings.findAll('.models button')
    expect(choices).toHaveLength(2)
    expect(choices[0].get('bdi').text()).toBe(primary)
    const other = choices[1].get('bdi').text()
    expect(other).toBeTruthy()
    expect(other).not.toBe(primary)
    expect(aiUsage.value.calls).toBe(0)
    if (run === 'dynamic') {
      step = '保存手动档位并重新打开分类'
      expect(['gpt-5.4-mini', 'gpt-5.4-nano']).toContain(other)
      await click('#ai-effort-settings summary')
      await click('#ai-effort-manual')
      await settings.get('input[value=medium]').setValue(false)
      await settings.get('input[value=high]').setValue(false)
      await click('#ai-effort-save')
      await vi.waitUntil(() => settings.findAll('#ai-test-effort option').length === 2)
      await classify(primary, 'low')
      step = '禁用档位参数'
      await click('#ai-effort-disabled')
      await click('#ai-effort-save')
      await vi.waitUntil(() => !settings.find('#ai-test-effort').exists())
      await classify(primary, undefined, true)
      step = '恢复自动并确认临时模型的选项'
      await click('#ai-effort-auto')
      await click('#ai-effort-save')
      await vi.waitUntil(() => settings.findAll('#ai-test-effort option').length === 4)
      await choices[1].trigger('click')
      await click('#ai-add-favorite')
      await until(settings, '#ai-favorites')
      for (const effort of ['none', 'xhigh']) {
        step = 'B 标签分类 ' + effort
        await classify(other, effort)
      }
      step = '验证重开后为 A 的自动档位'
      await classify(primary, 'high')
      await checkUsage(settings, 5, reported)
      return
    }
    if (run !== 'effort') {
      await connect(primary)
      step = '选择 B 并加入常用'
      await choices[1].trigger('click')
      expect(draft()).toBe(other)
      await click('#ai-add-favorite')
      await until(settings, '#ai-favorites')
      expect(settings.get('#ai-favorites strong').text()).toBe('OpenAI 兼容 · ' + other)
      expect(current()).toBe('OpenAI 兼容 · ' + primary)
      step = '将 B 保存为默认模型'
      await apply(other)
      await connect(other)
      step = '选回上一模型 A 并确认'
      await click('#ai-restore')
      await apply(primary)
    }
    if (run !== 'switch') {
      for (const effort of ['low', 'medium', 'high'] as const) {
        step = 'A 标签分类 ' + effort
        await classify(primary, effort)
      }
    }
    if (run !== 'effort') {
      step = '临时切换 B 标签分类'
      await classify(other)
      step = '重开标签分类使用默认模型 A'
      await classify(primary)
    }
    step = '核对并清空调用统计'
    await checkUsage(settings, { full: 7, effort: 3, switch: 4 }[run], reported)
  } catch {
    // Vue Test Utils errors can include the entire DOM, including generated group names.
    throw new Error('AI 验收失败 · ' + step)
  } finally {
    settings.unmount()
    clearAiUsage()
  }
}
