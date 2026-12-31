import { expect, it } from 'vitest'
import { environmentRoute, validEnvironmentName, type EnvironmentChoice } from './chrome'

it('distinguishes an invalid manual draft from inheriting Chrome settings', () => {
  const endpoints = [{ id: 3, name: '工作', port: 10808 }]
  for (const text of ['', '0', '-1', ' 80', '1.2', '1e4', '65536']) {
    expect(environmentRoute({ mode: 'manual', text }, endpoints)).toBeNull()
  }
  expect(environmentRoute({ mode: 'manual', text: '10808' }, endpoints)).toEqual({ port: 10808, endpoint: null })
  expect(environmentRoute({ mode: 'inherit' }, endpoints)).toEqual({ port: null, endpoint: null })
})

it('requires a fresh choice after renaming, deleting or repurposing a named endpoint', () => {
  const entry = { id: 3, name: '工作', port: 10808 }
  const choice: EnvironmentChoice = { mode: 'named', entry }
  expect(environmentRoute(choice, [entry])).toEqual({ port: 10808, endpoint: 3 })
  expect(environmentRoute(choice, [])).toBeNull()
  expect(environmentRoute(choice, [{ ...entry, name: '其他' }])).toBeNull()
  expect(environmentRoute(choice, [{ ...entry, port: 10809 }])).toBeNull()
})

it('validates environment names before saving', () => {
  for (const name of ['工作 · 1（临时）', 'Work_2-dev.0', '汉'.repeat(32)]) expect(validEnvironmentName(name)).toBe(true)
  for (const name of [' ', '--', '../test', 'a\u202eb', '字'.repeat(33)]) expect(validEnvironmentName(name)).toBe(false)
})
