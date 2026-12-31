import { expect, it } from 'vitest'
import { buildInfo } from './buildInfo'

it('shows the bundle stamp regardless of the time and timezone of launch', () => {
  const info = buildInfo('0.4.0-rc.7', '2026-12-30T23:54:01.500Z', false)
  expect(info.label).toBe('候选版 · 0.4.0-rc.7')
  expect(info.details).toContain('构建号 20261230235401')
  expect(info.details).toContain('构建时间')
})

it('distinguishes development, preview and release builds without inventing a timestamp', () => {
  expect(buildInfo('0.4.0-rc.7', undefined, true).details).toBe('开发版 · 0.4.0-rc.7')
  expect(buildInfo('0.4.0-preview.9', '', false).details).toBe('预览版 · 0.4.0-preview.9')
  expect(buildInfo('0.4.0', 'invalid', false).details).toBe('正式版 · 0.4.0')
})
