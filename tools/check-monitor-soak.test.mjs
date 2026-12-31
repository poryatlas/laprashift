import test from 'node:test'
import assert from 'node:assert/strict'
import { checkMonitor } from './check-monitor-soak.mjs'

const rows = Array.from({ length: 1440 }, (_, i) => ({
  Scenario: 'monitor', ElapsedSeconds: 60 * (i + 1), GapSeconds: 60,
  Processes: 7, SameTree: true, PrivateMB: 10 + i, PrivateCommitMB: 155,
  HostPrivateCommitMB: 8,
}))
const report = {
  Scenario: 'monitor', Samples: 1440, WarmupSeconds: 30, IntervalSeconds: 60,
  ElapsedSeconds: 86400, LongestGapSeconds: 60, StableTree: true, ProcessesAtStart: 7,
  StableSeconds: 86400, CpuOneCorePercent: 0.06, StableCpuOneCorePercent: 0.06,
  HostCpuOneCorePercent: 0.05, StableHostCpuOneCorePercent: 0.05,
  WebView2CpuOneCorePercent: 0.01, StableWebView2CpuOneCorePercent: 0.01,
  MedianPrivateMB: 729.5, PeakPrivateMB: 1449, P95PrivateMB: 1377, PeakPrivateCommitMB: 155, P95PrivateCommitMB: 155,
  TrafficTicksIncludingWarmup: 16935, LoopbackProbesIncludingWarmup: 2823,
}

test('even a full set of snapshots needs the final archive readback', () => {
  assert.equal(checkMonitor(rows).complete, false)
  assert.equal(checkMonitor(rows.slice(0, 59)).hours.length, 0)
  const result = checkMonitor(rows, report)
  assert.equal(result.complete, true)
  assert.equal(result.hours.length, 24)
  assert.equal(result.hours[0].privateMB, 39.5)
  for (const override of [
    { TrafficTicksIncludingWarmup: 16934 }, { LoopbackProbesIncludingWarmup: 2822 },
    { StableTree: false }, { ElapsedSeconds: 86401 }, { LongestGapSeconds: 62 },
    { StableSeconds: 30 }, { CpuOneCorePercent: null }, { HostCpuOneCorePercent: -1 },
    { PeakPrivateMB: 2 }, { P95PrivateCommitMB: 3 }, { StableWebView2CpuOneCorePercent: 0.3 },
    { MedianPrivateMB: 729.51 }, { MedianPrivateMB: null },
  ]) assert.throws(() => checkMonitor(rows, { ...report, ...override }))
})

test('each sample occupies a distinct minute even within the gap rounding tolerance', () => {
  const timeline = (first, second) => [
    { ...rows[0], ElapsedSeconds: first, GapSeconds: first },
    { ...rows[1], ElapsedSeconds: second, GapSeconds: Math.max(0.001, second - first) },
    { ...rows[2], GapSeconds: 180 - second }, ...rows.slice(3),
  ]
  for (const second of [119.995, 119.999]) {
    const repeated = timeline(119.995, second)
    assert.throws(() => checkMonitor(repeated, { ...report, LongestGapSeconds: 119.995 }), /sample 2/)
  }
  assert.equal(checkMonitor(timeline(119.999, 120), { ...report, LongestGapSeconds: 119.999 }).complete, true)
})

test('the raw sample median can round to either side of the midpoint of logged values', () => {
  const data = rows.with(720, { ...rows[720], PrivateMB: 729.01 })
  for (const MedianPrivateMB of [729, 729.01]) {
    assert.equal(checkMonitor(data, { ...report, MedianPrivateMB }).complete, true)
  }
})

test('interruption, backfill, process turnover and unrelated snapshots never pass', () => {
  assert.throws(() => checkMonitor(rows.slice(0, -1), report))
  for (const override of [
    { ElapsedSeconds: 120 }, { GapSeconds: 121 }, { GapSeconds: 61 }, { Processes: 6 },
    { SameTree: false }, { PrivateMB: null }, { Scenario: 'tray' },
  ]) assert.throws(() => checkMonitor(rows.with(0, { ...rows[0], ...override }), report))
})
