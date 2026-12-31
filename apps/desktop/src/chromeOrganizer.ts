import {
  tabState, validGroup, type ChromeTab, type ChromeWindow, type OrganizerCommand, type OrganizerData,
  type OrganizerEntry, type ProtectionRule,
} from './chrome'

export const ruleLimit = 100
export const historyLifetime = 7 * 24 * 60 * 60_000
export const recordTime = new Intl.DateTimeFormat('zh-CN', { dateStyle: 'short', timeStyle: 'medium', hourCycle: 'h23' })
export const entryKinds = {
  groupTabs: '手动分组', classifyTabs: '按站点分类', closeTab: '关闭标签', closeDuplicates: '关闭重复页',
  discardTab: '休眠标签', discardIdle: '休眠闲置页',
}
export const entryResults = {
  done: '已完成', partial: '部分完成', failed: '整理失败', unknown: '结果未知',
  restored: '已恢复', restorePartial: '部分恢复', restoreFailed: '恢复失败',
}

export function canProtect(tab: ChromeTab, scope: ProtectionRule['scope'], data?: OrganizerData | null) {
  return !!data && data.rules.length < ruleLimit && !!tab.host && !tab.loading && !tab.discarded
    && tab.protection !== 'both' && tab.protection !== scope
}

export function ruleMatches(rule: ProtectionRule, windows: ChromeWindow[]) {
  const matches: string[] = []
  windows.forEach((win, w) => win.tabs.forEach((tab, t) => {
    if (rule.scope === 'page' ? tab.pageRuleId === rule.id : tab.host === rule.host) {
      matches.push('窗口 ' + (w + 1) + ' 第 ' + (t + 1) + ' 页')
    }
  }))
  if (!matches.length) return '当前没有匹配的标签页'
  return matches.slice(0, 3).join('、') + (matches.length > 3 ? ' 等 ' + matches.length + ' 页' : '')
}

export function recentHistory(history: OrganizerEntry[], now: number) {
  return history.filter(entry => entry.at <= now && entry.at + historyLifetime > now)
    .sort((a, b) => b.at - a.at).slice(0, 50)
}

export const idleDurations = [
  [30, '30 分钟'], [60, '1 小时'], [120, '2 小时'], [360, '6 小时'],
  [720, '12 小时'], [1440, '1 天'], [4320, '3 天'], [10080, '7 天'],
] as const

export interface Member {
  tab: ChromeTab
  position: number
  minutes: number | null
  reason: string
}

export type Suggestion = { members: Member[], selected: number[] } & (
  | { kind: 'closeDuplicates', id: number, keepTabId?: number }
  | { kind: 'discardIdle', idleMinutes: number }
  | { kind: 'classifyTabs', host: string, name: string }
)

function append<K>(groups: Map<K, Member[]>, key: K, page: Member) {
  const group = groups.get(key)
  if (group) group.push(page)
  else groups.set(key, [page])
}

function elapsed(tab: ChromeTab, now: number) {
  const last = tab.lastAccessed
  if (tab.active || last == null || !Number.isSafeInteger(last) || last <= 0 || last > now) return null
  return Math.floor((now - last) / 60_000)
}

export function canKeep({ tab }: Member) {
  return !!tab.host && !tab.loading
}

export function defaultKeep(members: Member[], protectedIds: Set<number>) {
  let best: Member | undefined
  function priority(page: Member) {
    if (page.tab.active) return 2
    return page.reason || protectedIds.has(page.tab.id) ? 1 : 0
  }
  function lastUsed(page: Member) {
    return page.minutes === null ? 0 : page.tab.lastAccessed!
  }
  for (const page of members) {
    if (!canKeep(page)) continue
    if (!best || priority(page) > priority(best)
      || (priority(page) === priority(best) && lastUsed(page) > lastUsed(best))) best = page
  }
  return best?.tab.id
}

// The extension compares the full URLs. Each pass handles one window, in tab order.
export function organize(tabs: ChromeTab[], idleMinutes: number, now: number, protectedIds: Set<number>) {
  const duplicates = new Map<number, Member[]>()
  const sites = new Map<string, Member[]>()
  const idle: Member[] = []
  const skipped: Member[] = []
  const groups: Suggestion[] = []
  tabs.forEach((tab, index) => {
    const page = {
      tab, position: index + 1, minutes: elapsed(tab, now),
      reason: tab.host ? tabState(tab) : '非普通网页',
    }
    // Reserve the entire duplicate set, including the keeper and unchecked copies.
    if (tab.duplicateOf != null) {
      if (!tab.canClose && !page.reason) page.reason = '不可关闭'
      append(duplicates, tab.duplicateOf, page)
    } else if (page.reason) skipped.push(page)
    else if (idleMinutes && tab.canDiscard && page.minutes !== null && page.minutes >= idleMinutes) idle.push(page)
    else append(sites, tab.host, page)
  })
  for (const [id, members] of duplicates) {
    if (members.length < 2 || !members.some(page => page.tab.id === id)
      || members.some(page => page.tab.host !== members[0].tab.host)) {
      for (const page of members) skipped.push({ ...page, reason: '重复页信息不完整' })
      continue
    }
    groups.push({ kind: 'closeDuplicates', id, members, selected: [], keepTabId: defaultKeep(members, protectedIds) })
  }
  if (idle.length) groups.push({ kind: 'discardIdle', idleMinutes, members: idle, selected: [] })
  for (const [host, members] of sites) {
    if (members.length < 2) {
      const page = members[0]
      page.reason = '同站点可分组页不足 2 页'
      if (idleMinutes && !page.tab.canDiscard) page.reason += ' · 不可休眠'
      skipped.push(page)
      continue
    }
    const ids = members.map(page => page.tab.id).filter(id => !protectedIds.has(id))
    groups.push({ kind: 'classifyTabs', host, members, selected: ids.length <= 50 ? ids : [],
      name: host.length <= 24 ? host : host.slice(0, 23) + '…' })
  }
  return { groups, skipped }
}

export function proposal(group: Suggestion, windowId: number, protectedIds: Set<number>): OrganizerCommand | undefined {
  const tabIds = group.members.filter(page => group.selected.includes(page.tab.id)
    && !page.reason && !page.tab.protection && !protectedIds.has(page.tab.id)).map(page => page.tab.id)
  if (!tabIds.length || tabIds.length !== group.selected.length) return
  if (group.kind === 'classifyTabs') {
    if (tabIds.length < 2 || tabIds.length > 50 || !validGroup(group.name)) return
    return { kind: group.kind, windowId, tabIds, name: group.name.trim() }
  }
  if (tabIds.length > 20) return
  if (group.kind === 'discardIdle') {
    if (!idleDurations.some(([value]) => value === group.idleMinutes)) return
    return { kind: group.kind, windowId, tabIds, idleMinutes: group.idleMinutes }
  }
  const keepTabId = group.keepTabId
  if (keepTabId == null || tabIds.includes(keepTabId)
    || !group.members.some(page => page.tab.id === keepTabId && canKeep(page))) return
  return { kind: group.kind, windowId, tabIds, keepTabId }
}
