//! Derived, bounded telemetry. Never serialize raw socket or connection identities.
mod resources;
#[cfg(test)]
mod tests;

use super::{
    meter::{Bucket, MAX_ROUTES, OTHER},
    report::valid_key,
    Result,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const MAX_EVENTS: usize = 192;
const MAX_NODES: usize = 256;
const FRESH: u64 = 600_000;
const REFRESH: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Baseline,
    Gap,
    SourceLost,
    SourceRestored,
    Exited,
    Resumed,
    Replaced,
    Delay,
    DelayExpired,
    Normal,
    Drift,
    Aligned,
    Watch,
    Unwatch,
    MemoryGrowth,
    MemoryStable,
    CpuHigh,
    CpuNormal,
    ProcessGrowth,
    ProcessNormal,
    NodeChanged,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Event {
    pub at: u64,
    pub kind: Kind,
    pub app: Option<String>,
    pub node: Option<String>,
    pub port: u16,
    pub value: Option<u32>,
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Latency {
    pub at: u64,
    pub ms: u32,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Detail {
    pub app: String,
    pub node: String,
    pub oldest_ms: Option<u64>,
    pub replacements: u32,
    pub latency: Option<Latency>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Diagnostics {
    pub details: Vec<Detail>,
    pub events: Vec<Event>,
    pub overflow: bool,
}

impl Diagnostics {
    pub fn is_empty(&self) -> bool {
        self.details.is_empty() && self.events.is_empty() && !self.overflow
    }

    pub fn valid(&self, first: u64, last: u64, mut node_ok: impl FnMut(&str) -> bool) -> bool {
        self.events.len() <= MAX_EVENTS
            && self.details.len() <= MAX_ROUTES
            && self.details.iter().all(|d| {
                (d.app == OTHER || valid_key(&d.app))
                    && node_ok(&d.node)
                    && d.oldest_ms.is_none_or(|age| age <= last)
                    && d.latency.is_none_or(|l| {
                        l.at <= last && first.saturating_sub(l.at) <= FRESH && l.ms > 0
                    })
            })
            && self.events.iter().all(|e| {
                (first..=last).contains(&e.at)
                    && e.port != 0
                    && e.app.as_deref().is_none_or(valid_key)
                    && e.node.as_deref().is_none_or(&mut node_ok)
            })
    }

    fn record(&mut self, event: Event) {
        if self.events.len() == MAX_EVENTS {
            self.overflow = true;
            if let Some(index) = self
                .events
                .iter()
                .position(|item| matches!(item.kind, Kind::Replaced | Kind::NodeChanged))
            {
                self.events.remove(index);
            } else if matches!(event.kind, Kind::Replaced | Kind::NodeChanged) {
                return;
            } else {
                // A busy minute must not evict the only evidence of an
                // outage. Keep the latest instance of every category.
                let mut kinds = BTreeSet::from([event.kind]);
                let mut oldest_duplicate = 0;
                for (index, item) in self.events.iter().enumerate().rev() {
                    if !kinds.insert(item.kind) {
                        oldest_duplicate = index;
                    }
                }
                self.events.remove(oldest_duplicate);
            }
        }
        self.events.push(event);
    }

    pub fn append(&mut self, next: &Self) {
        self.overflow |= next.overflow;
        for item in &next.events {
            self.record(item.clone());
        }
        for detail in &next.details {
            if let Some(d) = self
                .details
                .iter_mut()
                .find(|d| d.app == detail.app && d.node == detail.node)
            {
                d.oldest_ms = d.oldest_ms.max(detail.oldest_ms);
                d.replacements = d.replacements.saturating_add(detail.replacements);
                if detail.latency.is_some() {
                    d.latency = detail.latency;
                }
            } else if self.details.len() < MAX_ROUTES {
                self.details.push(detail.clone());
            } else {
                self.overflow = true;
            }
        }
    }
}

type Delays = BTreeMap<String, (u64, u32)>;

#[derive(Default)]
pub(super) struct Cache {
    server: Option<u64>,
    last_sample: Option<u64>,
    last_read: Option<Instant>,
    samples: Delays,
    error: Option<&'static str>,
}

impl Cache {
    pub fn discard(&mut self) {
        *self = Self {
            last_read: self.last_read,
            ..Self::default()
        };
    }

    pub fn fill(
        &mut self,
        b: &mut Bucket,
        server: Option<u64>,
        read: impl FnOnce(u64, &[String]) -> Result<super::source::Delays>,
    ) {
        self.fill_at(b, server, Instant::now(), read);
    }

    pub(super) fn fill_at(
        &mut self,
        b: &mut Bucket,
        server: Option<u64>,
        now: Instant,
        read: impl FnOnce(u64, &[String]) -> Result<super::source::Delays>,
    ) {
        let at = b.last;
        if self.last_sample.is_some_and(|last| at < last) {
            self.discard();
        }
        self.last_sample = Some(at);
        if self.server != server {
            // Invalidate observations on a gap, but preserve the read budget.
            self.samples.clear();
            self.error = None;
            self.server = server;
        }
        let Some(id) = server else { return };
        let nodes = b
            .routes
            .iter()
            .filter(|r| !r.node.is_empty() && r.node != "DIRECT")
            .map(|r| r.node.clone())
            .collect::<BTreeSet<_>>();
        if nodes.is_empty() {
            return;
        }
        // Process enumeration may span sleep. Budget from the actual lookup,
        // independently of the earlier frame timestamp and wall-clock changes.
        if self
            .last_read
            .is_none_or(|last| now.saturating_duration_since(last) >= REFRESH)
        {
            self.last_read = Some(now);
            self.samples.clear();
            match read(id, &nodes.into_iter().collect::<Vec<_>>()) {
                Ok(values) => {
                    self.error = None;
                    self.samples = values
                        .iter()
                        .filter_map(|(node, points)| points.last().map(|p| (node.clone(), *p)))
                        .collect();
                    b.measurements = values;
                }
                Err(err) => self.error = Some(err),
            }
        }
        b.delay_error = self.error;
        for d in &mut b.diagnostics.details {
            d.latency = self.samples.get(&d.node).and_then(|&(when, ms)| {
                (ms > 0 && when <= at && at - when <= FRESH).then_some(Latency { at: when, ms })
            });
        }
    }
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Health {
    pub apps: Vec<String>,
    pub nodes: BTreeSet<String>,
    pub rules: BTreeMap<String, Rule>,
    pub alerts: Vec<Event>,
    pub details: Vec<Detail>,
    pub limit: u32,
    pub delay_error: Option<&'static str>,
    pub sampling_ms: u64,
    pub writing_ms: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Rule {
    pub node: String,
    pub direct: bool,
    pub status: &'static str,
    pub streak: u8,
}

#[derive(Default)]
struct DelayState {
    at: u64,
    streak: u8,
}

#[derive(Default)]
pub(super) struct Tracker {
    pub health: Health,
    previous: Option<u64>,
    failed: u8,
    gap: bool,
    running: BTreeMap<String, u8>,
    resources: BTreeMap<String, resources::State>,
    delays: BTreeMap<String, DelayState>,
    pub generation: u64,
    pending: BTreeMap<String, (u64, Option<String>)>,
}

fn event(
    b: &Bucket,
    kind: Kind,
    app: Option<&str>,
    node: Option<&str>,
    value: Option<u32>,
) -> Event {
    Event {
        at: b.last,
        port: b.port,
        kind,
        app: app.map(str::to_owned),
        node: node.map(str::to_owned),
        value,
    }
}

fn alert(active: &mut Vec<Event>, log: &mut Diagnostics, evt: Event) {
    if active.iter().any(|e| {
        e.kind == evt.kind && e.app == evt.app && (e.kind != Kind::Delay || e.node == evt.node)
    }) {
        return;
    }
    log.record(evt.clone());
    active.push(evt);
}

fn recover(active: &mut Vec<Event>, log: &mut Diagnostics, kind: Kind, evt: Event) {
    if let Some(index) = active.iter().position(|e| {
        e.kind == kind && e.app == evt.app && (kind != Kind::Delay || e.node == evt.node)
    }) {
        active.remove(index);
        log.record(evt);
    }
}

impl Tracker {
    pub fn interrupt(&mut self) {
        // After a rollback the next timestamp may still look adjacent.
        self.failed = 0;
        self.running.clear();
        self.resources.clear();
        self.health.details.clear();
        for rule in self.health.rules.values_mut() {
            rule.streak = 0;
            rule.status = "waiting";
        }
    }

    pub fn new(apps: Vec<String>, limit: u32) -> Self {
        Self {
            health: Health {
                apps,
                limit,
                ..Health::default()
            },
            ..Self::default()
        }
    }

    pub fn watch(&mut self, app: String, node: Option<String>, direct: bool) -> Result<()> {
        let h = &mut self.health;
        if !h.apps.contains(&app) {
            return Err("traffic_changed");
        }
        if let Some(n) = &node {
            if n.is_empty() || !h.nodes.contains(n) {
                return Err("traffic_changed");
            }
            h.rules.insert(
                app.clone(),
                Rule {
                    node: n.clone(),
                    direct: direct || n == "DIRECT",
                    status: "waiting",
                    streak: 0,
                },
            );
        } else {
            h.rules.remove(&app);
        }
        self.generation += 1;
        self.pending.insert(app.clone(), (self.generation, node));
        h.alerts
            .retain(|e| e.kind != Kind::Drift || e.app.as_ref() != Some(&app));
        Ok(())
    }

    pub fn update(
        &mut self,
        b: &mut Bucket,
        error: Option<&'static str>,
        period: u64,
        generation: u64,
    ) {
        let interrupted = self
            .previous
            .is_some_and(|p| b.last <= p || b.last - p >= period * 2);
        let first = self.previous.replace(b.last).is_none();
        let mut log = std::mem::take(&mut b.diagnostics);
        if let Some(saved) = &b.registered {
            let h = &mut self.health;
            h.apps.retain(|app| saved.contains(app));
            h.rules.retain(|app, _| saved.contains(app));
            h.alerts
                .retain(|e| e.app.as_ref().is_none_or(|app| saved.contains(app)));
            self.running.retain(|app, _| saved.contains(app));
            self.resources.retain(|app, _| saved.contains(app));
            self.pending.retain(|app, _| saved.contains(app));
        }
        for (app, (version, node)) in std::mem::take(&mut self.pending) {
            if version > generation {
                self.pending.insert(app, (version, node));
                continue;
            }
            log.record(event(
                b,
                if node.is_some() {
                    Kind::Watch
                } else {
                    Kind::Unwatch
                },
                Some(&app),
                node.as_deref(),
                None,
            ));
        }
        if interrupted {
            self.failed = 0;
            self.running.clear();
        }
        if b.valid == 0 {
            if (!first || error.is_some()) && !self.gap {
                log.record(event(b, Kind::Gap, None, None, None));
            }
            if error.is_none() {
                log.record(event(b, Kind::Baseline, None, None, None));
            }
            self.gap = error.is_some();
            for state in self.delays.values_mut() {
                state.streak = 0;
            }
        } else {
            self.gap = false;
        }
        if error.is_some() {
            self.failed = self.failed.saturating_add(1);
            if self.failed >= 3 {
                alert(
                    &mut self.health.alerts,
                    &mut log,
                    event(b, Kind::SourceLost, None, None, None),
                );
            }
        } else {
            self.failed = 0;
            recover(
                &mut self.health.alerts,
                &mut log,
                Kind::SourceLost,
                event(b, Kind::SourceRestored, None, None, None),
            );
        }
        self.applications(b, &mut log);
        self.check_resources(b, &mut log, period, interrupted);
        self.check_routes(b, &mut log);
        self.check_delays(b, &mut log);
        self.health.details.clone_from(&log.details);
        self.health.delay_error = b.delay_error;
        b.diagnostics = log;
    }

    fn applications(&mut self, b: &Bucket, log: &mut Diagnostics) {
        let h = &mut self.health;
        for app in &h.apps {
            match b.running.get(app) {
                Some(true) => {
                    self.running.insert(app.clone(), 0);
                    recover(
                        &mut h.alerts,
                        log,
                        Kind::Exited,
                        event(b, Kind::Resumed, Some(app), None, None),
                    );
                }
                Some(false) => {
                    if let Some(count) = self.running.get_mut(app) {
                        *count = count.saturating_add(1);
                        if *count == 3 {
                            alert(
                                &mut h.alerts,
                                log,
                                event(b, Kind::Exited, Some(app), None, None),
                            );
                        }
                    }
                }
                None => {
                    self.running.remove(app);
                }
            }
        }
    }

    fn check_routes(&mut self, b: &Bucket, log: &mut Diagnostics) {
        let h = &mut self.health;
        for r in &b.routes {
            if !r.node.is_empty() && h.nodes.len() < MAX_NODES {
                h.nodes.insert(r.node.clone());
            }
        }
        for (app, rule) in &mut h.rules {
            if self.pending.contains_key(app) {
                continue;
            }
            let mut nodes = BTreeSet::new();
            let mut unknown = b.valid == 0
                || b.truncated
                || b.uncertain.contains(app)
                || !b.apps.get(app).is_some_and(|a| a.matched != 0);
            for r in b.routes.iter().filter(|r| r.app == *app) {
                if r.node.is_empty() {
                    unknown = true;
                } else if rule.direct || r.node != "DIRECT" {
                    nodes.insert(r.node.as_str());
                }
            }
            let matched = nodes.contains(rule.node.as_str());
            if unknown || nodes.is_empty() {
                rule.streak = 0;
                rule.status = "waiting";
            } else if matched {
                rule.streak = 0;
                rule.status = if nodes.len() == 1 { "aligned" } else { "mixed" };
                if nodes.len() == 1 {
                    recover(
                        &mut h.alerts,
                        log,
                        Kind::Drift,
                        event(b, Kind::Aligned, Some(app), Some(&rule.node), None),
                    );
                }
            } else {
                rule.streak = (rule.streak + 1).min(3);
                rule.status = "different";
                if rule.streak == 3 {
                    alert(
                        &mut h.alerts,
                        log,
                        event(b, Kind::Drift, Some(app), nodes.first().copied(), None),
                    );
                }
            }
        }
    }

    fn check_delays(&mut self, b: &Bucket, log: &mut Diagnostics) {
        let h = &mut self.health;
        if h.limit == 0 {
            return;
        }
        let mut fresh = BTreeMap::new();
        for d in &log.details {
            if let Some(sample) = d.latency {
                fresh.insert(d.node.clone(), sample);
            }
        }
        // A missing reading breaks a streak. Keep an outstanding warning until
        // a fresh recovery or explicit expiry, never infer success from a gap.
        h.alerts.retain(|e| {
            if e.kind != Kind::Delay {
                return true;
            }
            if let Some(s) = e.node.as_ref().and_then(|n| self.delays.get(n)) {
                if b.last >= s.at && b.last - s.at <= FRESH {
                    return true;
                }
            }
            log.record(event(b, Kind::DelayExpired, None, e.node.as_deref(), None));
            false
        });
        self.delays.retain(|node, s| {
            if !fresh.contains_key(node) {
                s.streak = 0;
                return h
                    .alerts
                    .iter()
                    .any(|e| e.kind == Kind::Delay && e.node.as_ref() == Some(node));
            }
            b.last >= s.at && b.last - s.at <= FRESH
        });
        for (node, sample) in fresh {
            if self.delays.len() >= MAX_NODES && !self.delays.contains_key(&node) {
                log.overflow = true;
                continue;
            }
            let s = self.delays.entry(node.clone()).or_default();
            // Use the latest value as the initial observation. Later refreshes
            // must include intermediate readings, even if the latest is high.
            let first = [(sample.at, sample.ms)];
            let points = if s.at == 0 {
                &first[..]
            } else {
                b.measurements.get(&node).map_or(&first[..], Vec::as_slice)
            };
            for &(at, ms) in points {
                let sample = Latency { at, ms };
                if sample.at <= s.at {
                    continue;
                }
                if sample.at - s.at > FRESH {
                    s.streak = 0;
                }
                s.at = sample.at;
                if sample.ms == 0 {
                    s.streak = 0;
                    continue;
                }
                if sample.ms >= h.limit {
                    s.streak = (s.streak + 1).min(3);
                    if s.streak == 3 {
                        alert(
                            &mut h.alerts,
                            log,
                            event(b, Kind::Delay, None, Some(&node), Some(sample.ms)),
                        );
                    }
                } else {
                    s.streak = 0;
                    recover(
                        &mut h.alerts,
                        log,
                        Kind::Delay,
                        event(b, Kind::Normal, None, Some(&node), Some(sample.ms)),
                    );
                }
            }
        }
    }
}

pub(super) fn detail(b: &mut Bucket, row: &super::meter::Route, age: Option<u64>, replaced: bool) {
    let mut d = Detail {
        app: row.app.clone(),
        node: row.node.clone(),
        oldest_ms: age,
        ..Detail::default()
    };
    if replaced && row.app != OTHER && !row.node.is_empty() {
        d.replacements = 1;
        b.diagnostics.record(event(
            b,
            Kind::Replaced,
            Some(&row.app),
            Some(&row.node),
            Some(row.connections),
        ));
    }
    b.diagnostics.details.push(d);
}
