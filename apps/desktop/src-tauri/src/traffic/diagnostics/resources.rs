//! Per-run observations for selected apps only. A missing proxy frame does
//! not invalidate a Windows resource sample, but it breaks node continuity.
use super::{alert, event, recover, Bucket, Diagnostics, Event, Kind, Tracker};
use crate::traffic::meter::LiveSample;
use std::collections::VecDeque;

const MINUTE: u64 = 60_000;
const MIB: u64 = 1024 * 1024;

#[derive(Default)]
pub(super) struct State {
    previous: Option<LiveSample>,
    cpu_since: Option<u64>,
    memory: VecDeque<(u64, u64)>,
    counts: Counts,
    node: Option<String>,
}

#[derive(Default)]
struct Counts {
    stable_since: u64,
    baseline: Option<u32>,
    since: Option<u64>,
}

// A duration always starts at an observed instant. CPU values cover the
// preceding interval, while process counts are point observations.
fn sustained(since: &mut Option<u64>, condition: bool, start: u64, at: u64, ms: u64) -> bool {
    if !condition {
        *since = None;
        return false;
    }
    if at - *since.get_or_insert(start) < ms {
        return false;
    }
    *since = None;
    true
}

impl Counts {
    fn observe(&mut self, point: LiveSample, changed: bool, active: bool) -> Option<u32> {
        let LiveSample { at, processes, .. } = point;
        if changed {
            self.stable_since = at;
        }
        // Establish a one-minute plateau before comparing counts. Follow new
        // ordinary plateaus, but freeze the baseline during a rise or alert.
        let high = self
            .baseline
            .is_some_and(|base| processes.saturating_sub(base) >= 5.max(base.div_ceil(2)));
        if !active && !high && at - self.stable_since >= MINUTE {
            self.baseline = Some(processes);
        }
        let base = self.baseline?;
        let (condition, duration) = if active {
            (processes <= base.saturating_add(2), MINUTE)
        } else {
            (high, 2 * MINUTE)
        };
        sustained(&mut self.since, condition, at, at, duration).then_some(processes)
    }
}

impl State {
    fn working_set(&mut self, at: u64, bytes: Option<u64>, active: bool) -> Option<u32> {
        let window = &mut self.memory;
        let Some(bytes) = bytes else {
            window.clear();
            return None;
        };
        let duration = if active { 2 * MINUTE } else { 5 * MINUTE };
        // Keep just one observation at or before the window edge. Even a
        // misbehaving clock cannot accumulate more than 64 points per app.
        while window.len() >= 64 || window.get(1).is_some_and(|(t, _)| at - t >= duration) {
            window.pop_front();
        }
        window.push_back((at, bytes));
        let &(first, base) = window.front()?;
        if at - first < duration {
            return None;
        }
        let changed = if active {
            // Allow drops, but no rebound over 32 MiB from any prior low.
            let mut low = base;
            window.iter().all(|&(_, value)| {
                low = low.min(value);
                value - low <= 32 * MIB
            })
        } else {
            // A single step is insufficient. Require growth in both halves,
            // at least 256 MiB overall, and at least 25% of the initial size.
            let &(_, middle) = window.iter().find(|(t, _)| t - first >= duration / 2)?;
            let growth = bytes.saturating_sub(base);
            growth >= 256 * MIB
                && growth >= base.div_ceil(4)
                && middle.saturating_sub(base) >= 64 * MIB
                && bytes.saturating_sub(middle) >= 64 * MIB
        };
        if !changed {
            return None;
        }
        window.clear();
        window.push_back((at, bytes));
        Some(u32::try_from(bytes / MIB).unwrap_or(u32::MAX))
    }
}

fn single_node<'a>(b: &'a Bucket, app: &str) -> Option<&'a str> {
    if b.valid == 0
        || b.gap
        || b.truncated
        || b.uncertain.contains(app)
        || b.apps.get(app)?.matched == 0
    {
        return None;
    }
    // Routes are grouped by (app, node). Even a second DIRECT or unknown
    // group makes a change ambiguous, independent of the user's watch rule.
    let mut routes = b.routes.iter().filter(|r| r.app == app);
    let node = routes.next()?.node.as_str();
    (!node.is_empty() && node != "DIRECT" && routes.next().is_none()).then_some(node)
}

struct Checks<'a> {
    b: &'a Bucket,
    app: &'a str,
    alerts: &'a mut Vec<Event>,
    log: &'a mut Diagnostics,
}

impl Checks<'_> {
    fn reset(&mut self, keep_count: bool) {
        // Losing the observation is not evidence of recovery.
        self.alerts.retain(|e| {
            e.app.as_deref() != Some(self.app)
                || match e.kind {
                    Kind::CpuHigh | Kind::MemoryGrowth => false,
                    Kind::ProcessGrowth => keep_count,
                    _ => true,
                }
        });
    }

    fn check(&mut self, high: Kind, normal: Kind, observe: impl FnOnce(bool) -> Option<u32>) {
        let active = self
            .alerts
            .iter()
            .any(|e| e.kind == high && e.app.as_deref() == Some(self.app));
        let Some(value) = observe(active) else {
            return;
        };
        let kind = if active { normal } else { high };
        let evt = event(self.b, kind, Some(self.app), None, Some(value));
        if active {
            recover(self.alerts, self.log, high, evt);
        } else {
            alert(self.alerts, self.log, evt);
        }
    }
}

impl Tracker {
    pub(super) fn check_resources(
        &mut self,
        b: &Bucket,
        log: &mut Diagnostics,
        period: u64,
        interrupted: bool,
    ) {
        for app in &self.health.apps {
            let mut checks = Checks {
                b,
                app,
                alerts: &mut self.health.alerts,
                log,
            };
            let (Some(&point), Some(row), Some(true)) =
                (b.live.get(app), b.apps.get(app), b.running.get(app))
            else {
                self.resources.remove(app);
                checks.reset(false);
                continue;
            };
            let state = self.resources.entry(app.clone()).or_default();
            let at = point.at;
            let previous = state
                .previous
                .replace(point)
                .filter(|p| !interrupted && p.at < at && at - p.at < 2 * period);
            // Identity covers the entire process set. A count change must
            // change that token. Only the count can span such a transition.
            let count_changed = previous.is_none_or(|p| p.processes != point.processes);
            let new_set = count_changed || !point.same_identity;
            if new_set {
                let keep_count = previous.is_some() && count_changed;
                checks.reset(keep_count);
                if !keep_count {
                    state.counts = Counts::default();
                }
                state.cpu_since = None;
                state.memory.clear();
                state.node = None;
            } else if let Some(p) = previous {
                // Percent of the whole machine. Each valid CPU delta covers
                // [p.at, at], including the first delta in a streak.
                checks.check(Kind::CpuHigh, Kind::CpuNormal, |active| {
                    let (condition, duration) = if active {
                        (row.cpu <= 60.0, MINUTE)
                    } else {
                        (row.cpu >= 80.0, 2 * MINUTE)
                    };
                    sustained(
                        &mut state.cpu_since,
                        row.cpu_count == 1 && condition,
                        p.at,
                        at,
                        duration,
                    )
                    .then_some(row.cpu.round() as u32)
                });
                let node = single_node(b, app);
                if let (Some(old), Some(new)) = (state.node.as_deref(), node) {
                    if old != new {
                        checks
                            .log
                            .record(event(b, Kind::NodeChanged, Some(app), Some(new), None));
                    }
                }
                state.node = node.map(str::to_owned);
            }
            checks.check(Kind::MemoryGrowth, Kind::MemoryStable, |active| {
                state.working_set(at, (row.memory_count == 1).then_some(row.memory), active)
            });
            checks.check(Kind::ProcessGrowth, Kind::ProcessNormal, |active| {
                state.counts.observe(point, new_set, active)
            });
        }
    }
}
