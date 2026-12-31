import { expect, it } from 'vitest'
import type { ChromeTab, OrganizerEntry } from './chrome'
import { canProtect, idleDurations, organize, proposal, recentHistory } from './chromeOrganizer'

const now = 1_800_000_000_000
const hour = 3_600_000
function page(id: number, updates: Partial<ChromeTab> = {}): ChromeTab {
  return {
    id, title: 'same title', host: 'docs.example', active: false, pinned: false,
    audible: false, discarded: false, grouped: false, loading: false,
    canClose: true, canDiscard: true, ...updates,
  }
}

it('allows overlapping page and host rules but refuses duplicates, unready pages and older extensions', () => {
  const data = { rules: [], history: [] }
  expect(canProtect(page(0), 'page')).toBe(false)
  for (const updates of [{ host: '' }, { loading: true }, { discarded: true }, { protection: 'both' as const }]) {
    expect(canProtect(page(0, updates), 'page', data)).toBe(false)
  }
  expect(canProtect(page(0, { protection: 'page' }), 'page', data)).toBe(false)
  expect(canProtect(page(0, { protection: 'site' }), 'site', data)).toBe(false)
  expect(canProtect(page(0, { protection: 'page' }), 'site', data)).toBe(true)
  expect(canProtect(page(0, { protection: 'site' }), 'page', data)).toBe(true)
})

it('excludes permanent protection from idle, group and duplicate actions even when ordinary flags allow them', () => {
  const tabs = [
    page(1, { protection: 'page', lastAccessed: now - hour }), page(2, { protection: 'site' }),
    page(3, { protection: 'both', duplicateOf: 3 }), page(4, { duplicateOf: 3, lastAccessed: now - 1 }),
    page(5), page(6),
  ]
  const { groups, skipped } = organize(tabs, 30, now, new Set())
  expect(skipped.map(item => item.reason)).toEqual(['页面保护', '站点保护'])
  expect(groups).toHaveLength(2)
  expect(groups[0]).toMatchObject({ kind: 'closeDuplicates', keepTabId: 3 })
  expect(groups[1]).toMatchObject({ kind: 'classifyTabs', selected: [5, 6] })
  const copies = groups[0]
  if (copies.kind !== 'closeDuplicates') throw new Error('Expected duplicates')
  copies.keepTabId = 4
  copies.selected = [3]
  expect(proposal(copies, 1, new Set())).toBeUndefined()
})

it('limits history to the newest 50 records from the last seven days without mutating the snapshot', () => {
  const entries = Array.from({ length: 51 }, (_, index): OrganizerEntry => ({
    id: String(index), kind: 'discardIdle', status: 'done', requested: 1, completed: 1, expiresAt: null, at: now - 50 + index,
  }))
  const result = recentHistory(entries, now)
  expect(result).toHaveLength(50)
  expect(result[0].id).toBe('50')
  expect(entries[0].id).toBe('0')
  expect(recentHistory(entries, now + 168 * hour - 1)).toEqual([entries[50]])
})

it('reserves exact sets before idle and host classification, preserving tab order and the full host boundary', () => {
  const tabs = [
    page(7, { duplicateOf: 0, lastAccessed: now - 3 * hour }), page(0, { duplicateOf: 0 }),
    page(6), page(3, { lastAccessed: now - 2 * hour }), page(2, { host: 'example' }),
    page(1, { canDiscard: false, lastAccessed: now - 3 * hour }),
    page(4, { duplicateOf: null }), page(5, { duplicateOf: 5 }),
  ]
  const { groups, skipped } = organize(tabs, 120, now, new Set())
  expect(groups.map(group => [group.kind, group.members.map(row => row.tab.id)])).toEqual([
    ['closeDuplicates', [7, 0]], ['discardIdle', [3]], ['classifyTabs', [6, 1, 4]],
  ])
  expect(skipped.map(row => row.tab.id).sort()).toEqual([2, 5])
  expect(groups[0]).toMatchObject({ keepTabId: 7, selected: [] })
  expect(groups[1].selected).toEqual([])
  expect(groups[2].selected).toEqual([6, 1, 4])
})

it('keeps a stable, protected or active copy even if a more recent unprotected page exists', () => {
  const copy = (id: number, extra: Partial<ChromeTab> = {}) => page(id, { duplicateOf: 1, ...extra })
  const tabs = [copy(1, { lastAccessed: now - 1 }), copy(2)]
  for (const flag of ['active', 'pinned', 'audible', 'grouped', 'discarded']) {
    const { groups: [group] } = organize([...tabs, copy(3, { [flag]: true })], 30, now, new Set())
    expect(group).toMatchObject({ keepTabId: 3 })
    expect(group.members[2].reason).toBeTruthy()
  }
  const protectedIds = new Set([2])
  const { groups: [group] } = organize([...tabs, copy(3, { loading: true })], 30, now, protectedIds)
  expect(group).toMatchObject({ keepTabId: 2 })
  group.selected = [1]
  expect(proposal(group, 4, protectedIds)).toEqual({ kind: 'closeDuplicates', tabIds: [1], windowId: 4, keepTabId: 2 })
  if (group.kind !== 'closeDuplicates') throw new Error('Expected duplicate group')
  for (const invalid of [1, 3, 900, undefined]) {
    group.keepTabId = invalid
    expect(proposal(group, 4, protectedIds)).toBeUndefined()
  }
})

it('explains protected states, permits no idle time guess and recalculates the exact minute boundary', () => {
  const flags = ['active', 'pinned', 'audible', 'grouped', 'discarded', 'loading']
  const tabs = [
    ...flags.map((flag, id) => page(id, { [flag]: true, lastAccessed: now - 10 * hour })),
    page(10, { host: '' }), page(11, { lastAccessed: null }), page(12, { lastAccessed: now + 1 }),
    page(13, { lastAccessed: 0 }), page(14, { lastAccessed: now - hour - 0.5 }),
    page(15, { lastAccessed: now - hour + 1 }),
  ]
  const { groups, skipped } = organize(tabs, 60, now, new Set())
  expect(skipped).toHaveLength(7)
  expect(skipped.every(row => !!row.reason)).toBe(true)
  expect(groups).toHaveLength(1)
  expect(groups[0].kind).toBe('classifyTabs')
  expect(groups[0].members.map(row => row.minutes)).toEqual([null, null, null, null, 59])
  expect(organize(tabs, 60, now + 1, new Set()).groups[0]).toMatchObject({
    kind: 'discardIdle', members: [{ tab: { id: 15 }, minutes: 60 }],
  })
})

it('bounds every command and rejects excluded, invalid or repeated choices', () => {
  const tabs = Array.from({ length: 51 }, (_, id) => page(id, { lastAccessed: now - 8 * 24 * hour }))
  const protectedIds = new Set<number>()
  const { groups: [site] } = organize(tabs, 0, now, protectedIds)
  expect(site.selected).toEqual([])
  site.selected = tabs.map(tab => tab.id)
  expect(proposal(site, 6, protectedIds)).toBeUndefined()
  site.selected.pop()
  expect(proposal(site, 6, protectedIds)?.tabIds).toHaveLength(50)
  for (const selection of [[0, 0], [1], [0, 89], [0, 1, 2]]) {
    site.selected = selection
    expect(proposal(site, 6, new Set([2]))).toBeUndefined()
  }
  expect(idleDurations.map(([value]) => value)).toEqual([30, 60, 120, 360, 720, 1440, 4320, 10080])
  const { groups: [idle] } = organize(tabs, 10080, now, protectedIds)
  const { groups: [copies] } = organize(tabs.map(tab => ({ ...tab, duplicateOf: 0 })), 120, now, protectedIds)
  for (const group of [idle, copies]) {
    group.selected = tabs.slice(1, 22).map(tab => tab.id)
    expect(proposal(group, 6, protectedIds)).toBeUndefined()
    group.selected.pop()
    expect(proposal(group, 6, protectedIds)?.tabIds).toHaveLength(20)
  }
})
