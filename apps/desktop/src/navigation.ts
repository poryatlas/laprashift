import {
  ArchiveRestore, ChartNoAxesCombined, Compass, House, LayoutGrid, ListChecks, MousePointerClick,
  Network, PanelsTopLeft, Settings, Sparkles, Stethoscope,
} from '@lucide/vue'

export const pages = [
  { key: 'home', id: 'home-page', label: '首页', icon: House, group: '工作区' },
  { key: 'launch', id: 'launch-page', label: '启动与检查', icon: MousePointerClick },
  { key: 'overview', id: 'overview', label: '应用与组合', icon: LayoutGrid },
  { key: 'chrome', id: 'chrome-page', label: 'Chrome 管理', icon: PanelsTopLeft },
  { key: 'traffic', id: 'traffic-page', label: '流量与历史', icon: ChartNoAxesCombined, group: '监控中心' },
  { key: 'quality', id: 'quality-page', label: '质量诊断', icon: Stethoscope },
  { key: 'journal', id: 'journal-page', label: '事件中心', icon: ListChecks },
  { key: 'endpoints', id: 'endpoint-page', label: '代理入口', icon: Network, group: '配置' },
  { key: 'ai', id: 'ai-page', label: 'AI 服务', icon: Sparkles },
  { key: 'transfer', id: 'transfer-page', label: '迁移与备份', icon: ArchiveRestore },
  { key: 'settings', id: 'settings-page', label: '设置', icon: Settings },
  { key: 'setup', id: 'setup-page', label: '使用引导', icon: Compass },
] as const
export type Page = typeof pages[number]['key']
