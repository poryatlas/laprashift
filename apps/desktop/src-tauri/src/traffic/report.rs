use super::{
    diagnostics::{Event, Kind, Latency},
    meter::{Bucket, Bytes, Rate, OTHER},
    Result,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Query {
    pub hours: u32,
    pub port: Option<u16>,
    pub app: Option<String>,
    pub node: Option<String>,
}

pub(super) fn valid_key(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Query {
    pub fn validate(&self) -> Result<()> {
        if !matches!(self.hours, 1 | 6 | 24 | 168)
            || self.port == Some(0)
            || self
                .app
                .as_deref()
                .is_some_and(|s| s != OTHER && !valid_key(s))
            || self.node.as_ref().is_some_and(|n| n.len() > 512)
        {
            return Err("traffic_filter");
        }
        Ok(())
    }
}

#[derive(Default, Serialize)]
struct Options {
    apps: BTreeSet<String>,
    ports: BTreeSet<u16>,
    nodes: BTreeSet<String>,
}

#[derive(Serialize, Default)]
pub(super) struct Point {
    pub at: u64,
    pub core: Option<Rate>,
    pub selected: Option<Rate>,
    pub memory: Option<u64>,
    pub cpu: Option<f64>,
    pub gap: bool,
    #[serde(skip)]
    totals: Totals,
}

#[derive(Default)]
struct Totals {
    core: Option<Bytes>,
    selected: Option<Bytes>,
    elapsed: u64,
    selected_ms: u64,
    cpu: f64,
    cpu_count: u32,
    memory: u64,
    memory_count: u32,
}

#[derive(Default, Serialize)]
pub(super) struct Group {
    pub latency: Option<Latency>,
    #[serde(rename = "oldestMs")]
    pub oldest_ms: Option<u64>,
    pub replacements: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    node: Option<String>,
    #[serde(flatten)]
    pub bytes: Bytes,
    pub last: u64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    pub(super) events: VecDeque<Event>,
    #[serde(skip)]
    pub(super) event_kinds: BTreeSet<Kind>,
    pub event_overflow: bool,
    pub at: u64,
    pub first: Option<u64>,
    pub last: Option<u64>,
    pub count: u32,
    pub valid: u32,
    pub matched: u32,
    pub resources: u32,
    pub(super) core: Option<Bytes>,
    pub(super) selected: Option<Bytes>,
    pub(super) attributed: Option<Bytes>,
    pub(super) direct: Option<Bytes>,
    pub(super) unassigned: Option<Bytes>,
    pub elapsed: u64,
    pub selected_ms: u64,
    pub(super) points: Vec<Point>,
    pub(super) nodes: Vec<Group>,
    pub(super) apps: Vec<Group>,
    options: Options,
    pub truncated: bool,
}

pub(super) struct Builder {
    report: Report,
    by_app: BTreeMap<String, Group>,
    by_node: BTreeMap<String, Group>,
    query: Query,
    pub since: u64,
    pub event_limit: usize,
    step: u64,
}

impl Builder {
    pub fn new(at: u64, query: Query) -> Result<Self> {
        query.validate()?;
        let span = u64::from(query.hours) * 3_600_000;
        let step = (span / 120).max(60_000);
        // Use complete wall-clock minute buckets, including the current minute.
        let since = (at / 60_000 * 60_000 + 60_000).saturating_sub(span);
        let points = (0..span / step)
            .map(|n| Point {
                at: since + n * step,
                ..Default::default()
            })
            .collect();
        Ok(Self {
            report: Report {
                at,
                points,
                ..Default::default()
            },
            by_app: BTreeMap::new(),
            by_node: BTreeMap::new(),
            query,
            since,
            event_limit: 120,
            step,
        })
    }

    pub fn push(&mut self, b: Bucket) {
        let r = &mut self.report;
        if b.last < self.since || b.last > r.at {
            return;
        }
        let slot = ((b.last - self.since) / self.step) as usize;
        let Some(point) = r.points.get_mut(slot) else {
            return;
        };
        let t = &mut point.totals;
        r.first = Some(r.first.map_or(b.first, |at| at.min(b.first)));
        r.last = Some(r.last.map_or(b.last, |at| at.max(b.last)));
        r.count += b.count;
        r.valid += b.valid;
        r.elapsed += b.elapsed;
        t.elapsed += b.elapsed;
        r.truncated |= b.truncated;
        point.gap |= b.gap;
        if b.valid != 0 {
            r.core.get_or_insert_default().add(b.core);
            t.core.get_or_insert_default().add(b.core);
            r.attributed.get_or_insert_default();
            r.direct.get_or_insert_default();
        }
        r.options.ports.insert(b.port);
        r.options.apps.extend(b.apps.keys().cloned());
        let q = &self.query;
        let app_key = q.app.as_deref().filter(|k| *k != OTHER);
        let resource = app_key.and_then(|k| b.apps.get(k));
        if let Some(row) = resource {
            r.resources += row.count;
            t.cpu += row.cpu;
            t.cpu_count += row.cpu_count;
            t.memory = t.memory.saturating_add(row.memory);
            t.memory_count += row.memory_count;
        }
        let same_port = q.port.is_none_or(|p| p == b.port);
        if same_port {
            let (matched, ms) = if app_key.is_some() {
                resource.map_or((0, 0), |row| (row.matched, row.ms))
            } else {
                (b.valid, b.elapsed)
            };
            r.matched += matched;
            r.selected_ms += ms;
            t.selected_ms += ms;
            if matched > 0 {
                r.selected.get_or_insert_default();
                t.selected.get_or_insert_default();
            }
        }
        if same_port {
            r.event_overflow |= b.diagnostics.overflow;
        }
        for e in b.diagnostics.events {
            if let Some(n) = &e.node {
                if r.options.nodes.len() < 512 {
                    r.options.nodes.insert(n.clone());
                }
            }
            if let Some(app) = &e.app {
                r.options.apps.insert(app.clone());
            }
            if !same_port {
                continue;
            }
            if e.port != b.port
                || q.app
                    .as_ref()
                    .is_some_and(|key| e.app.as_ref() != Some(key))
                || q.node
                    .as_ref()
                    .is_some_and(|node| e.node.as_ref() != Some(node))
            {
                continue;
            }
            // Advice covers every matching event, even when the timeline is full.
            r.event_kinds.insert(e.kind);
            let position = r.events.partition_point(|item| item.at > e.at);
            if r.events.len() == self.event_limit {
                r.event_overflow = true;
                if position == self.event_limit {
                    continue;
                }
                r.events.pop_back();
            }
            r.events.insert(position, e);
        }
        let details: BTreeMap<_, _> = b
            .diagnostics
            .details
            .iter()
            .map(|d| ((d.app.as_str(), d.node.as_str()), d))
            .collect();
        for row in b.routes {
            if row.app != OTHER && b.valid > 0 {
                r.attributed.get_or_insert_default().add(row.bytes);
                if row.node == "DIRECT" {
                    r.direct.get_or_insert_default().add(row.bytes);
                }
            }
            r.options.apps.insert(row.app.clone());
            if !r.options.nodes.contains(&row.node) && r.options.nodes.len() >= 512 {
                r.truncated = true;
            } else {
                r.options.nodes.insert(row.node.clone());
            }
            if !same_port
                || q.app.as_ref().is_some_and(|k| k != &row.app)
                || q.node.as_ref().is_some_and(|n| n != &row.node)
            {
                continue;
            }
            if let Some(amount) = &mut r.selected {
                amount.add(row.bytes);
            }
            if let Some(amount) = &mut t.selected {
                amount.add(row.bytes);
            }
            let detail = details.get(&(row.app.as_str(), row.node.as_str())).copied();
            for (map, label, is_node) in [
                (&mut self.by_node, row.node, true),
                (&mut self.by_app, row.app, false),
            ] {
                if map.len() >= 512 && !map.contains_key(&label) {
                    r.truncated = true;
                    continue;
                }
                let item = map.entry(label.clone()).or_insert_with(|| {
                    let mut item = Group::default();
                    if is_node {
                        item.node = Some(label);
                    } else {
                        item.key = Some(label);
                    }
                    item
                });
                item.last = item.last.max(row.last);
                item.bytes.add(row.bytes);
                if let Some(d) = detail.filter(|_| is_node) {
                    if d.latency.map(|l| l.at) > item.latency.map(|l| l.at) {
                        item.latency = d.latency;
                    }
                    item.oldest_ms = item.oldest_ms.max(d.oldest_ms);
                    item.replacements = Some(
                        item.replacements
                            .unwrap_or_default()
                            .saturating_add(d.replacements),
                    );
                }
            }
        }
    }

    pub fn finish(mut self) -> Report {
        let r = &mut self.report;
        // Different kernel and connection counter update times can prevent a
        // meaningful subtraction. Don't turn an impossible residual into zero.
        r.unassigned = r
            .core
            .zip(r.attributed)
            .and_then(|(all, known)| all.diff(known));
        for point in &mut r.points {
            let t = &point.totals;
            point.gap |= t.elapsed == 0;
            point.core = t.core.and_then(|b| b.rate(t.elapsed));
            point.selected = t.selected.and_then(|b| b.rate(t.selected_ms));
            if t.cpu_count > 0 {
                point.cpu = Some(t.cpu / f64::from(t.cpu_count));
            }
            if t.memory_count > 0 {
                point.memory = Some(t.memory / u64::from(t.memory_count));
            }
        }
        for (map, list) in [(self.by_node, &mut r.nodes), (self.by_app, &mut r.apps)] {
            list.extend(map.into_values());
            list.sort_by_key(|item| {
                std::cmp::Reverse((item.bytes.up.saturating_add(item.bytes.down), item.last))
            });
            r.truncated |= list.len() > 64;
            list.truncate(64);
        }
        self.report
    }
}
