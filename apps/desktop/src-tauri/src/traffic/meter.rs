//! One-to-one local socket matching. Raw sockets, process identities and
//! connection ids are transient and are never serializable by this module.
use super::diagnostics::{self, Cache, Diagnostics};
use super::source::{Flow, Frame};
use crate::{
    settings::{Saved, Watch},
    windows_snapshot::{traffic_samples, Sample},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) const OTHER: &str = "~";
pub(super) const MAX_ROUTES: usize = 128;
type Socket = (bool, u16);

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Bytes {
    pub up: u64,
    pub down: u64,
}

// Rates are only sent to the UI. Persist and aggregate integer byte counts.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub(super) struct Rate {
    pub up: f64,
    pub down: f64,
}

impl Bytes {
    pub fn add(&mut self, amount: Self) {
        self.up = self.up.saturating_add(amount.up);
        self.down = self.down.saturating_add(amount.down);
    }

    pub fn diff(self, old: Self) -> Option<Self> {
        Some(Self {
            up: self.up.checked_sub(old.up)?,
            down: self.down.checked_sub(old.down)?,
        })
    }

    pub fn rate(self, ms: u64) -> Option<Rate> {
        if ms == 0 {
            return None;
        }
        let rate = |v: u64| v as f64 * 1000.0 / ms as f64;
        Some(Rate {
            up: rate(self.up),
            down: rate(self.down),
        })
    }
}

#[derive(Default)]
pub(super) struct Observations {
    pub(super) samples: HashMap<String, Sample>,
    owners: HashMap<Socket, Option<String>>,
    ambiguous: HashSet<String>,
    failed: bool,
}

impl Observations {
    pub(super) fn bind(&mut self, socket: Socket, key: &str) {
        self.owners
            .entry(socket)
            .and_modify(|owner| {
                if let Some(first) = owner.take() {
                    self.ambiguous.insert(first);
                }
                self.ambiguous.insert(key.to_owned());
            })
            .or_insert_with(|| Some(key.to_owned()));
    }

    #[cfg(test)]
    pub fn read(entries: &[Saved], port: u16) -> Self {
        let watches = entries
            .iter()
            .filter_map(|item| Some((item.key.clone(), item.watch().ok()?)))
            .collect();
        Self::read_pinned(entries, port, &watches)
    }

    pub fn read_pinned(entries: &[Saved], port: u16, watches: &HashMap<String, Watch>) -> Self {
        let mut result = Self::default();
        let mut paths = Vec::new();
        let mut watched = Vec::new();
        for entry in entries {
            if let Some((watch, path)) = watches
                .get(&entry.key)
                .and_then(|watch| Some((watch, watch.verify().ok()?)))
            {
                paths.push(path);
                watched.push((entry, watch));
            } else {
                result.failed = true;
            }
        }
        for ((entry, watch), reading) in watched.into_iter().zip(traffic_samples(&paths, port)) {
            let Ok(row) = reading else {
                result.failed = true;
                continue;
            };
            let key = &entry.key;
            if watch.verify().is_err() {
                result.failed = true;
                continue;
            }
            if let Some(clients) = row.clients {
                for socket in clients {
                    result.bind(socket, key);
                }
            } else {
                result.failed = true;
            }
            result.samples.insert(key.clone(), row.sample);
        }
        result
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Resource {
    pub matched: u32,
    pub ms: u64,
    pub count: u32,
    pub cpu: f64,
    pub cpu_count: u32,
    pub memory: u64,
    pub memory_count: u32,
}

// Only the meter compares the process-set tokens. Neither the tokens nor
// per-tick process observations belong in the v1 minute aggregates.
#[derive(Clone, Copy)]
pub(super) struct LiveSample {
    pub at: u64,
    pub processes: u32,
    pub same_identity: bool,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Route {
    pub app: String,
    pub node: String,
    pub bytes: Bytes,
    pub last: u64,
    pub connections: u32,
}

// A minute of one run at one fixed entry. No process path, host, raw flow,
// source port, server identifier or cumulative counter crosses this boundary.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Bucket {
    #[serde(skip)]
    pub measurements: super::source::Delays,
    #[serde(skip)]
    pub registered: Option<HashSet<String>>,
    #[serde(skip)]
    pub uncertain: HashSet<String>,
    #[serde(skip)]
    pub diagnostics: Diagnostics,
    #[serde(skip)]
    pub running: BTreeMap<String, bool>,
    #[serde(skip)]
    pub live: BTreeMap<String, LiveSample>,
    #[serde(skip)]
    pub delay_error: Option<&'static str>,
    pub first: u64,
    pub last: u64,
    pub port: u16,
    pub count: u32,
    pub valid: u32,
    pub elapsed: u64,
    pub core: Bytes,
    pub apps: BTreeMap<String, Resource>,
    pub routes: Vec<Route>,
    pub truncated: bool,
    pub gap: bool,
}

impl Bucket {
    pub fn append(&mut self, next: &Self) {
        self.diagnostics.append(&next.diagnostics);
        self.last = next.last;
        self.count += next.count;
        self.valid += next.valid;
        self.elapsed += next.elapsed;
        self.core.add(next.core);
        self.gap |= next.gap;
        self.truncated |= next.truncated;
        for (key, row) in &next.apps {
            let app = self.apps.entry(key.clone()).or_default();
            app.matched += row.matched;
            app.ms += row.ms;
            app.count += row.count;
            app.cpu += row.cpu;
            app.cpu_count += row.cpu_count;
            app.memory = app.memory.saturating_add(row.memory);
            app.memory_count += row.memory_count;
        }
        for route in &next.routes {
            if let Some(row) = self
                .routes
                .iter_mut()
                .find(|r| r.app == route.app && r.node == route.node)
            {
                row.bytes.add(route.bytes);
                row.last = route.last;
                row.connections = route.connections;
            } else if self.routes.len() < MAX_ROUTES {
                self.routes.push(route.clone());
            } else {
                self.truncated = true;
            }
        }
    }
}

struct Counters {
    process: u64,
    listener: Option<u64>,
    bytes: Bytes,
}

impl Counters {
    fn delta(&mut self, before: &Self) -> Option<Bytes> {
        if self.process != before.process {
            return None;
        }
        let delta = self.bytes.diff(before.bytes)?;
        // A missed optional lookup does not imply a restart. Remember the
        // last observed listener only here, so a later change still breaks
        // the baseline without ever authorizing a history read.
        match (before.listener, self.listener) {
            (Some(old), Some(new)) if old != new => return None,
            (old, None) => self.listener = old,
            _ => {}
        }
        Some(delta)
    }
}

struct Reading {
    at: u64,
    resources: Observations,
    counters: Option<Counters>,
    flows: HashMap<String, Flow>,
}

#[derive(Default)]
pub(super) struct Meter(Option<Reading>, pub(super) Cache);

fn cpu(previous: &Sample, current: &Sample, interval: u64) -> Option<f64> {
    let ms = current.at.checked_sub(previous.at)?;
    if ms == 0
        || ms >= 2 * interval
        || current.processes == 0
        || previous.identity.is_empty()
        || previous.identity != current.identity
        || previous.logical_cpus != current.logical_cpus
        || current.logical_cpus == 0
    {
        return None;
    }
    let ticks = |s: &Sample| s.cpu_ticks.as_ref()?.parse::<u64>().ok();
    let delta = ticks(current)?.checked_sub(ticks(previous)?)?;
    Some((delta as f64 / (ms as f64 * 100.0 * current.logical_cpus as f64)).min(100.0))
}

fn socket(flow: &Flow) -> Socket {
    (flow.v6, flow.client)
}
fn amount(flow: &Flow) -> Bytes {
    Bytes {
        up: flow.up,
        down: flow.down,
    }
}

impl Meter {
    // A pipe response can predate sleep even when tick gets a post-wake
    // timestamp. Check the whole read, including process and delay lookups,
    // before trusting either the result or its counters as the next baseline.
    pub fn finish(&mut self, started: u64, ended: u64, elapsed: u64, period: u64) -> bool {
        if let Some(reading) = &self.0 {
            if elapsed < 2 * period
                && (started..=ended).contains(&reading.at)
                && ended - started < 2 * period
                && reading
                    .resources
                    .samples
                    .values()
                    .all(|s| (reading.at..=ended).contains(&s.at))
            {
                return true;
            }
        }
        self.0 = None;
        self.1.discard();
        false
    }

    pub fn tick(
        &mut self,
        at: u64,
        port: u16,
        interval: u64,
        frame: Option<Frame>,
        resources: Observations,
    ) -> Bucket {
        let mut out = Bucket {
            first: at,
            last: at,
            port,
            count: 1,
            ..Bucket::default()
        };
        let previous = self.0.as_ref();
        let mut next = Reading {
            at,
            resources,
            counters: None,
            flows: HashMap::new(),
        };
        let old = previous.filter(|p| at > p.at && at - p.at < 2 * interval);
        out.uncertain = std::mem::take(&mut next.resources.ambiguous);
        if let Some(frame) = frame {
            let mut counters = Counters {
                process: frame.identity.process,
                listener: frame.identity.listener,
                bytes: Bytes {
                    up: frame.up,
                    down: frame.down,
                },
            };
            if let Some(p) = old {
                if let Some(delta) = p.counters.as_ref().and_then(|prev| counters.delta(prev)) {
                    out.core = delta;
                    out.elapsed = at - p.at;
                    out.valid = 1;
                }
            }
            next.counters = Some(counters);
            // Ambiguous ids or multiple flow records for one client socket
            // cannot justify assigning bytes or a node to an application.
            let mut sockets = HashSet::new();
            let mut duplicate = HashSet::new();
            for flow in frame.flows {
                if !sockets.insert(socket(&flow)) {
                    if let Some(Some(app)) = next.resources.owners.get(&socket(&flow)) {
                        out.uncertain.insert(app.clone());
                    }
                    next.resources.owners.insert(socket(&flow), None);
                }
                let id = flow.id.clone();
                if let Some(first) = next.flows.insert(id.clone(), flow) {
                    if let Some(Some(app)) = next.resources.owners.get(&socket(&first)) {
                        out.uncertain.insert(app.clone());
                    }
                    duplicate.insert(id);
                }
            }
            for id in duplicate {
                if let Some(last) = next.flows.remove(&id) {
                    if let Some(Some(app)) = next.resources.owners.get(&socket(&last)) {
                        out.uncertain.insert(app.clone());
                    }
                }
                if let Some(p) = old {
                    if let Some(Some(app)) = p
                        .flows
                        .get(&id)
                        .and_then(|f| p.resources.owners.get(&socket(f)))
                    {
                        out.uncertain.insert(app.clone());
                    }
                }
            }
        }
        out.gap = out.valid == 0 || next.resources.failed;
        for (key, sample) in &next.resources.samples {
            out.running.insert(key.clone(), sample.processes > 0);
            let before = old.and_then(|p| p.resources.samples.get(key));
            let resource = out.apps.entry(key.clone()).or_default();
            if sample.processes > 0 {
                if !sample.identity.is_empty() {
                    out.live.insert(
                        key.clone(),
                        LiveSample {
                            at: sample.at,
                            processes: u32::try_from(sample.processes).unwrap_or(u32::MAX),
                            same_identity: before.is_some_and(|s| s.identity == sample.identity),
                        },
                    );
                }
                if let Some(memory) = sample.working_set {
                    resource.memory = memory;
                    resource.memory_count = 1;
                }
                if let Some(value) = before.and_then(|b| cpu(b, sample, interval)) {
                    resource.cpu = value;
                    resource.cpu_count = 1;
                }
                resource.count = resource.cpu_count.max(resource.memory_count);
            }
            let known = |s: &Sample| s.processes == 0 || s.tcp_connections.is_some();
            if out.valid == 1 && known(sample) && before.is_some_and(known) {
                resource.matched = 1;
                resource.ms = out.elapsed;
            }
        }
        collect_routes(&next, old, &mut out);
        self.0 = Some(next);
        out
    }
}

fn collect_routes(next: &Reading, old: Option<&Reading>, out: &mut Bucket) {
    let mut groups = BTreeMap::<(&str, &str), (Route, Option<u64>, bool)>::new();
    let mut previous = HashSet::new();
    let mut survivors = HashSet::new();
    if let Some(p) = old.filter(|_| out.valid == 1) {
        for flow in p.flows.values() {
            if let Some(Some(key)) = p.resources.owners.get(&socket(flow)) {
                let label = (key.as_str(), flow.node.as_str());
                previous.insert(label);
                if next.flows.contains_key(&flow.id) {
                    survivors.insert(label);
                    if next
                        .resources
                        .owners
                        .get(&socket(flow))
                        .and_then(Option::as_ref)
                        != Some(key)
                    {
                        out.uncertain.insert(key.clone());
                    }
                }
            }
        }
    }
    for (id, flow) in &next.flows {
        let client = socket(flow);
        let owner = next
            .resources
            .owners
            .get(&client)
            .and_then(Option::as_deref);
        let before = old.and_then(|p| p.flows.get(id));
        let mut bytes = Bytes::default();
        let mut key = owner.unwrap_or(OTHER);
        if let Some(p) = old.filter(|_| out.valid == 1) {
            if let Some(prior) = before {
                if prior.start == flow.start && socket(prior) == client && prior.node == flow.node {
                    bytes = amount(flow).diff(amount(prior)).unwrap_or_default();
                    if p.resources.owners.get(&client).and_then(Option::as_deref) != owner {
                        if let Some(app) = owner {
                            out.uncertain.insert(app.to_owned());
                        }
                        key = OTHER;
                    }
                }
            } else if flow.start > p.at && flow.start <= next.at {
                bytes = amount(flow);
            }
            if key != OTHER && !out.apps.get(key).is_some_and(|a| a.matched == 1) {
                key = OTHER;
            }
        }
        let label = (key, flow.node.as_str());
        if groups.len() >= MAX_ROUTES && !groups.contains_key(&label) {
            out.truncated = true;
            continue;
        }
        let (row, age, replaced) = groups.entry(label).or_insert_with(|| {
            (
                Route {
                    app: key.to_owned(),
                    node: flow.node.clone(),
                    last: next.at,
                    ..Route::default()
                },
                None,
                previous.contains(&label) && !survivors.contains(&label),
            )
        });
        *age = (*age).max(next.at.checked_sub(flow.start));
        // A changed subset or a freshly observed old flow is not evidence
        // that the entire set turned over between samples.
        *replaced &=
            before.is_none() && old.is_some_and(|p| flow.start > p.at && flow.start <= next.at);
        row.bytes.add(bytes);
        row.connections += 1;
    }
    for (row, age, replaced) in groups.into_values() {
        diagnostics::detail(
            out,
            &row,
            age,
            replaced && !out.truncated && !out.uncertain.contains(&row.app),
        );
        out.routes.push(row);
    }
}
