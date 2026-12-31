export function buildInfo(version: string, timestamp: unknown, development: boolean) {
  const channel = development ? '开发版' : version.includes('-rc.') ? '候选版'
    : version.includes('-') ? '预览版' : '正式版'
  // Stamp the bundle once. Starting a new session must not change its identity.
  const at = typeof timestamp === 'string' ? new Date(timestamp) : undefined
  const label = channel + ' · ' + version
  if (!at || Number.isNaN(at.getTime())) return { label, details: label }
  const number = at.toISOString().slice(0, 19).replace(/\D/g, '')
  const date = at.toLocaleString('zh-CN', { hour12: false })
  return { label, details: label + ' · 构建号 ' + number + ' · 构建时间 ' + date }
}
