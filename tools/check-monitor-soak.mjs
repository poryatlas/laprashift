// Read the Windows monitor's counter-only JSONL without touching the writer.
// A partial file is useful for progress, never evidence of a completed run.
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

const samples = 1440
const seconds = 60
const median = values => {
  const ordered = values.toSorted((a, b) => a - b)
  const mid = Math.floor(ordered.length / 2)
  return +((ordered[mid - 1] + ordered[mid]) / 2).toFixed(3)
}

export function checkMonitor(rows, result) {
  if (!rows.length || rows.length > samples) throw new Error('Invalid sample count')
  let elapsed = 0
  let longest = 0
  let changes = 0
  const hours = []
  for (const [index, row] of rows.entries()) {
    const at = row.ElapsedSeconds
    const gap = row.GapSeconds
    const due = (index + 1) * seconds
    if (row.Scenario !== 'monitor' || typeof row.SameTree !== 'boolean'
      || !Number.isInteger(row.Processes) || row.Processes < 2
      || ![at, gap, row.PrivateMB, row.PrivateCommitMB, row.HostPrivateCommitMB]
        .every(n => Number.isFinite(n) && n > 0)
      || row.HostPrivateCommitMB > row.PrivateCommitMB
      || gap > 2 * seconds || at <= elapsed || at < due || at >= due + seconds
      || Math.abs(at - elapsed - gap) > 0.002) {
      throw new Error('Invalid or discontinuous monitor sample ' + (index + 1))
    }
    if (!row.SameTree) changes++
    elapsed = at
    longest = Math.max(gap, longest)
    if ((index + 1) % 60 === 0) {
      const hour = rows.slice(index - 59, index + 1)
      hours.push({
        hour: hours.length + 1,
        privateMB: median(hour.map(r => r.PrivateMB)),
        privateCommitMB: median(hour.map(r => r.PrivateCommitMB)),
        hostPrivateCommitMB: median(hour.map(r => r.HostPrivateCommitMB)),
      })
    }
  }
  if (result !== undefined) {
    if (rows.length !== samples || result.Scenario !== 'monitor'
      || result.Samples !== samples || result.IntervalSeconds !== seconds || result.WarmupSeconds !== 30
      || result.ElapsedSeconds !== elapsed || elapsed < 86400 || result.LongestGapSeconds !== longest
      || !Number.isInteger(result.TrafficTicksIncludingWarmup) || result.TrafficTicksIncludingWarmup < 16935
      || !Number.isInteger(result.LoopbackProbesIncludingWarmup) || result.LoopbackProbesIncludingWarmup < 2823) {
      throw new Error('Incomplete run or mismatched monitor and archive results')
    }
    if (changes || result.StableTree !== true || result.StableSeconds !== elapsed
      || rows.some(row => row.Processes !== result.ProcessesAtStart)) {
      throw new Error('Process turnover or missing CPU coverage requires review')
    }
    const cpu = result.CpuOneCorePercent
    const host = result.HostCpuOneCorePercent
    const web = result.WebView2CpuOneCorePercent
    if (![cpu, host, web].every(n => Number.isFinite(n) && n >= 0)
      || cpu !== result.StableCpuOneCorePercent || host !== result.StableHostCpuOneCorePercent
      || web !== result.StableWebView2CpuOneCorePercent || Math.abs(cpu - host - web) > 0.0002) {
      throw new Error('Missing or inconsistent CPU counters')
    }
    for (const key of ['PrivateMB', 'PrivateCommitMB']) {
      const values = rows.map(row => row[key]).sort((a, b) => a - b)
      if (result['Peak' + key] !== values.at(-1)
        || result['P95' + key] !== values[Math.ceil(samples * 0.95) - 1]) {
        throw new Error('Memory summary does not match samples for ' + key)
      }
    }
    // PowerShell rounds the median of raw counters, whereas JSONL contains
    // counters rounded to hundredths. Only a half-cent midpoint can differ.
    const reported = result.MedianPrivateMB
    const midpoint = median(rows.map(row => row.PrivateMB))
    if (!Number.isFinite(reported) || reported !== +reported.toFixed(2)
      || Math.abs(Math.round(reported * 1000) - Math.round(midpoint * 1000)) > 5) {
      throw new Error('Memory median does not match samples')
    }
  }
  return { complete: result !== undefined, samples: rows.length, elapsed, longest, changes, hours }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [progress, report, ...extra] = process.argv.slice(2)
  if (!progress || !report || extra.length) {
    throw new Error('Usage: node tools/check-monitor-soak.mjs monitor.jsonl <result.json|--progress>')
  }
  const input = readFileSync(progress, 'utf8')
  const partial = report === '--progress'
  if (!partial && !input.endsWith('\n')) throw new Error('Incomplete final sample')
  const rows = input.split('\n').slice(0, -1).map(line => JSON.parse(line))
  const result = partial ? undefined : JSON.parse(readFileSync(report, 'utf8'))
  console.log(JSON.stringify(checkMonitor(rows, result), null, 2))
}
