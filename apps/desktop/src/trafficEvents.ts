import { size, total, type TrafficReportData } from './trafficReport'

export const eventNames = {
  drift: '节点偏离', aligned: '节点恢复一致',
  delay: '参考延迟告警', normal: '参考延迟恢复',
  delay_expired: '测速过期，未确认恢复',
  node_changed: '观察到节点变化',
  memory_growth: '工作集持续增长', memory_stable: '工作集增长趋稳',
  cpu_high: '应用 CPU 持续偏高', cpu_normal: '应用 CPU 回落',
  process_growth: '进程数持续增加', process_normal: '进程数回落',
  source_lost: '内核数据中断', source_restored: '内核数据恢复',
  gap: '采样中断或计数异常', baseline: '建立采样基线',
  exited: '疑似应用退出', resumed: '再次发现应用',
  replaced: '整组连接替换', watch: '开始核对节点', unwatch: '停止核对节点',
  other: '其他事件',
}

export type Category = keyof typeof eventNames

export function eventValue(kind: string, value: number | null) {
  if (value == null) return ''
  switch (kind) {
    case 'delay': case 'normal': return value + ' ms'
    case 'memory_growth': case 'memory_stable': return value + ' MiB'
    case 'cpu_high': case 'cpu_normal': return value + '%'
    case 'process_growth': case 'process_normal': return value + ' 个进程'
    case 'replaced': return '新连接 ' + value + ' 条'
    default: return ''
  }
}

export function category(kind: string): Category {
  return Object.hasOwn(eventNames, kind) ? kind as Category : 'other'
}

const periods = new Map([[1, '近 1 小时'], [6, '近 6 小时'], [24, '近 24 小时'], [168, '近 7 天']])
type Statistics = Pick<TrafficReportData, 'count' | 'valid' | 'matched' | 'core' | 'selected' | 'truncated' | 'eventOverflow'>

function count(value: number) {
  return Number.isSafeInteger(value) && value >= 0 ? value : '—'
}

// Build from aggregates and fixed labels only. Do not interpolate raw events or query fields.
export function summary(hours: number, stats: Statistics, kinds: Category[]) {
  const counts = new Map<Category, number>()
  for (const kind of kinds) counts.set(kind, (counts.get(kind) ?? 0) + 1)
  return [
    '流量历史 · ' + (periods.get(hours) ?? '所选时段'),
    '采样 ' + count(stats.count) + ' 次 · 内核有效区间 ' + count(stats.valid) + ' 次',
    '时段内核总量 ' + size(total(stats.core)),
    '筛选范围连接估算 · 下载 ' + size(stats.selected?.down) + ' · 上传 ' + size(stats.selected?.up),
    '连接有效区间 ' + count(stats.matched) + ' 次（不限节点）',
    ...(stats.truncated ? ['部分历史或分组受限'] : []),
    '筛选事件 ' + kinds.length + ' 条' + (stats.eventOverflow ? '（仅统计最近保留的事件）' : ''),
    ...Object.entries(eventNames).flatMap(([kind, name]) => {
      const n = counts.get(kind as Category)
      return n ? [name + ' ' + n + ' 次'] : []
    }),
  ].join('\n')
}
