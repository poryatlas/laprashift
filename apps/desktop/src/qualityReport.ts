import type { QualityReading, QualityState } from './quality'

const issues = new Map<string, [label: string, hint: string]>([
  ['missing', ['采样中断', '这段时间没有检测结果。请重新检测后再判断连接情况。']],
  ['probe_unavailable', ['检测未完成', '本次未能取得结果。请重试，缺测不代表网络故障。']],
  ['port_closed', ['本机端口不可达', '检查代理程序是否正在运行，并核对监听端口。']],
  ['port_timeout', ['本机端口连接超时', '请核对监听端口，检查本机代理是否响应。']],
  ['timeout', ['检测超时', '请稍后重试。若仍超时，先单独检查本机端口。']],
  ['tls', ['TLS 握手失败', '请核对系统时间和证书信任设置。']],
  ['proxy_connect', ['代理连接失败', '请确认入口支持 HTTP 代理，并允许连接测试服务。']],
  ['request_failed', ['请求失败', '请复查本机入口和网络连接，再试其他测试目标。']],
  ['http_status', ['HTTP 响应异常', '请核对响应状态，并用其他目标复查。']],
  ['unexpected_status', ['响应状态不符', '请检查是否需要网络登录，或改用其他目标复查。']],
])

export function isGap(error: string | null) {
  return error === 'missing' || error === 'probe_unavailable'
}

export function resultLabel(error: string | null) {
  if (error === null) return '成功'
  return issues.get(error)?.[0] ?? '检测失败'
}

export function advice(state: QualityState) {
  const last = state.readings.at(-1)
  if (!last) return ''
  if (last.error === null) {
    const recovered = state.events.some(e => e.kind === 'recovered' && e.at === last.at)
    const evidence = state.target === 'local'
      ? '本机端口可达，尚未验证代理协议。'
      : '通过代理收到了测试服务的预期响应。'
    return recovered ? '检测已恢复。' + evidence + '若应用仍异常，请复查应用当前连接。' : evidence
  }
  const hint = issues.get(last.error)?.[1] ?? '请稍后重试。'
  if (isGap(last.error)) return hint
  let failures = 0
  for (let i = state.readings.length - 1; i >= 0; i--) {
    const { error, at } = state.readings[i]
    if (error === null || isGap(error)) break
    failures++
    if (i > 0 && at <= state.readings[i - 1].at) break
  }
  return (failures >= 3 ? `连续失败 ${failures} 次。` : '') + hint
}

export function duration(reading: QualityReading, target: QualityState['target']) {
  const ms = target === 'local' ? reading.tcpMs : reading.elapsedMs
  return ms !== null && Number.isFinite(ms) && ms >= 0 ? ms : null
}

export function formatMs(ms: number | null) {
  if (ms === null || !Number.isFinite(ms) || ms < 0) return '—'
  if (ms > 0 && ms < .01) return '<0.01 ms'
  return `${Number(ms.toFixed(2))} ms`
}

export function statistics({ readings, target }: QualityState) {
  const missing = readings.filter(r => isGap(r.error)).length
  const completed = readings.length - missing
  const successes = readings.filter(r => r.error === null)
  const times = successes.map(r => duration(r, target))
    .filter((ms): ms is number => ms !== null).sort((a, b) => a - b)
  const n = times.length
  return {
    completed, missing, successful: successes.length,
    rate: completed ? `${(successes.length * 100 / completed).toFixed(1)}%` : '—',
    median: n ? (times[Math.floor((n - 1) / 2)] + times[Math.floor(n / 2)]) / 2 : null,
    p95: n ? times[Math.ceil(n * .95) - 1] : null,
    peak: times.at(-1) ?? null,
  }
}

export function coverage(state: QualityState) {
  return state.readingsTrimmed
    ? '本次摘要仅含最近 ' + state.readings.length + ' 条记录，较早记录已省略。'
    : ''
}

// Build the clipboard text from fixed categories and aggregates only.
export function summary(state: QualityState) {
  const stats = statistics(state)
  const counts = new Map<string, number>()
  for (const { error } of state.readings) {
    if (error === null) continue
    const label = resultLabel(error)
    counts.set(label, (counts.get(label) ?? 0) + 1)
  }
  return [
    state.target === 'local' ? '本机 TCP' : '代理 HTTPS',
    ...(state.readingsTrimmed ? [coverage(state)] : []),
    `完成 ${stats.completed} 次 · 成功 ${stats.successful} 次 · 缺测 ${stats.missing} 次`,
    `成功率 ${stats.rate}`,
    `成功耗时中位数 ${formatMs(stats.median)} · P95 ${formatMs(stats.p95)}`,
    ...Array.from(counts, ([label, count]) => `${label} ${count} 次`).sort(),
  ].join('\n')
}
