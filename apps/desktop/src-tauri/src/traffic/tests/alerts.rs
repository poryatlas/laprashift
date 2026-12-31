use super::*;
use crate::traffic::diagnostics::{Cache, Event, Kind, Latency};
use std::collections::BTreeMap;

const NODE: &str = "日本 01";

fn has(b: &Bucket, kind: Kind) -> bool {
    b.diagnostics.events.iter().any(|event| event.kind == kind)
}

fn update(tracker: &mut Tracker, b: &mut Bucket) {
    tracker.update(b, None, 5000, tracker.generation);
}

fn route(meter: &mut Meter, tracker: &mut Tracker, i: u64, node: &str) -> Bucket {
    let mut f = data(i);
    f.flows[1].node = node.into();
    let mut b = tick(meter, i, Some(f));
    update(tracker, &mut b);
    b
}

#[test]
fn a_watch_starts_after_the_inflight_sample_and_needs_three_certain_misses() {
    let mut t = Tracker::new(vec![app()], 500);
    let mut m = Meter::default();
    assert!(t.watch(app(), Some(NODE.into()), false).is_err());
    route(&mut m, &mut t, 0, NODE);
    assert!(t.watch("b".repeat(64), Some(NODE.into()), false).is_err());
    let g = t.generation;
    t.watch(app(), Some(NODE.into()), false).unwrap();
    let mut pending = tick(&mut m, 1, Some(data(1)));
    t.update(&mut pending, None, 5000, g);
    assert!(!has(&pending, Kind::Watch));
    assert_eq!(t.health.rules[&app()].status, "waiting");
    assert!(has(&route(&mut m, &mut t, 2, "East"), Kind::Watch));
    route(&mut m, &mut t, 3, "East");
    assert!(t.health.alerts.is_empty());
    for i in 4..8 {
        let at = START + i * 5000;
        let mut observation = obs(at);
        observation.bind((false, 31002), &"b".repeat(64));
        let mut frame = data(i);
        frame.flows[0].node = "East".into();
        let mut b = m.tick(at, PORT, 5000, Some(frame), observation);
        update(&mut t, &mut b);
        assert_eq!(t.health.rules[&app()].status, "waiting");
        assert!(t.health.alerts.is_empty());
    }
    for i in 8..12 {
        let b = route(&mut m, &mut t, i, "East");
        assert_eq!(has(&b, Kind::Drift), i == 10);
    }
    assert_eq!(t.health.alerts.len(), 1);
    let mut mixed = data(12);
    mixed.flows[0].node = "East".into();
    let mut b = tick(&mut m, 12, Some(mixed));
    update(&mut t, &mut b);
    assert_eq!(t.health.rules[&app()].status, "mixed");
    assert!(!has(&b, Kind::Aligned));
    assert!(has(&route(&mut m, &mut t, 13, NODE), Kind::Aligned));
    assert!(t.health.alerts.is_empty());
    t.watch(app(), Some("DIRECT".into()), false).unwrap();
    route(&mut m, &mut t, 14, NODE);
    assert_eq!(t.health.rules[&app()].status, "mixed");
    t.watch(app(), None, false).unwrap();
    assert!(has(&route(&mut m, &mut t, 15, NODE), Kind::Unwatch));
    t.watch(app(), Some(NODE.into()), true).unwrap();
    let mut removed = tick(&mut m, 16, Some(data(16)));
    removed.registered = Some(Default::default());
    update(&mut t, &mut removed);
    assert!(t.health.rules.is_empty() && t.health.apps.is_empty());
    assert!(t.watch(app(), Some(NODE.into()), true).is_err());
}

#[test]
fn missing_process_and_core_recover_independently_and_without_duplicate_events() {
    let mut m = Meter::default();
    let mut t = Tracker::new(vec![app()], 500);
    assert!(has(&route(&mut m, &mut t, 0, NODE), Kind::Baseline));
    for i in 1..=5 {
        let mut b = tick(&mut m, i, None);
        b.running.insert(app(), false);
        t.update(&mut b, Some("traffic_pipe"), 5000, 0);
        assert_eq!(has(&b, Kind::Gap), i == 1);
        assert_eq!(has(&b, Kind::Exited), i == 3);
        assert_eq!(has(&b, Kind::SourceLost), i == 3);
    }
    assert_eq!(t.health.alerts.len(), 2);
    let mut b = tick(&mut m, 6, None);
    t.update(&mut b, Some("traffic_pipe"), 5000, 0);
    assert!(has(&b, Kind::Resumed));
    assert_eq!(t.health.alerts.len(), 1);
    assert!(has(&route(&mut m, &mut t, 7, NODE), Kind::SourceRestored));
    assert!(t.health.alerts.is_empty());
    for i in [8, 9, 13, 14] {
        let mut b = tick(&mut m, i, None);
        b.running.insert(app(), false);
        t.update(&mut b, Some("traffic_pipe"), 5000, 0);
        assert!(t.health.alerts.is_empty());
    }
}

#[test]
fn cache_bounds_optional_reads_across_failures_and_does_not_reuse_another_server() {
    let mut m = Meter::default();
    let mut cache = Cache::default();
    let start = Instant::now();
    let mut t = Tracker::new(vec![app()], 500);
    for i in 0..=25 {
        let mut b = tick(&mut m, i, Some(data(i)));
        let server = match i {
            0..=3 => Some(19),
            4 => None,
            _ => Some(20),
        };
        cache.fill_at(
            &mut b,
            server,
            start + Duration::from_secs(i * 5),
            |id, nodes| {
                assert_eq!(nodes, [NODE]);
                assert_eq!(server, Some(id));
                match i {
                    0 | 24 => Ok(BTreeMap::from([(NODE.into(), vec![(b_time(i), 800)])])),
                    12 => Err("traffic_timeout"),
                    _ => panic!("extra optional read at {i}"),
                }
            },
        );
        assert_eq!(b.delay_error.is_some(), (12..24).contains(&i));
        assert_eq!(
            b.diagnostics.details.iter().any(|d| d.latency.is_some()),
            !(4..24).contains(&i)
        );
        update(&mut t, &mut b);
        assert!(t.health.alerts.is_empty());
    }
}

fn b_time(i: u64) -> u64 {
    START + i * 5000
}

fn delayed(m: &mut Meter, t: &mut Tracker, i: u64, points: &[(u64, u32)]) -> Bucket {
    let mut b = tick(m, i, Some(data(i)));
    if let Some(&(at, ms)) = points.last() {
        let d = b
            .diagnostics
            .details
            .iter_mut()
            .find(|d| d.node == NODE)
            .unwrap();
        d.latency = Some(Latency { at: b_time(at), ms });
        b.measurements.insert(
            NODE.into(),
            points.iter().map(|(j, ms)| (b_time(*j), *ms)).collect(),
        );
    }
    update(t, &mut b);
    b
}

#[test]
fn only_new_measurements_count_and_missing_is_neither_recovery_nor_success() {
    let mut m = Meter::default();
    let mut t = Tracker::new(vec![app()], 500);
    for i in 0..4 {
        delayed(&mut m, &mut t, i, &[(0, 500)]);
    }
    delayed(&mut m, &mut t, 4, &[(1, 500), (2, 12), (3, 500), (4, 500)]);
    delayed(&mut m, &mut t, 5, &[(4, 500)]);
    delayed(&mut m, &mut t, 6, &[(5, 0), (6, 600)]);
    assert!(t.health.alerts.is_empty());
    delayed(&mut m, &mut t, 7, &[(6, 600)]);
    assert!(has(
        &delayed(&mut m, &mut t, 8, &[(7, 500), (8, 500)]),
        Kind::Delay
    ));
    delayed(&mut m, &mut t, 9, &[]);
    assert_eq!(t.health.alerts.len(), 1);
    assert!(has(
        &delayed(&mut m, &mut t, 10, &[(10, 499)]),
        Kind::Normal
    ));
    assert!(t.health.alerts.is_empty());
    for i in 11..14 {
        delayed(&mut m, &mut t, i, &[(i, 501)]);
    }
    assert_eq!(t.health.alerts.len(), 1);
    let expired = delayed(&mut m, &mut t, 134, &[]);
    assert!(has(&expired, Kind::DelayExpired));
    assert!(!has(&expired, Kind::Normal));
    assert!(t.health.alerts.is_empty());
    let mut off = Tracker::new(vec![app()], 0);
    for i in 0..4 {
        delayed(&mut m, &mut off, i, &[(i, 2000)]);
    }
    assert!(off.health.alerts.is_empty());
}

#[test]
fn only_complete_turnover_is_recorded_and_roundtrips_in_the_node_report() {
    let mut m = Meter::default();
    tick(&mut m, 0, Some(data(0)));
    let mut frame = data(1);
    let mut fresh = frame.flows.remove(1);
    fresh.id = "new".into();
    fresh.start = START + 2000;
    fresh.client = 31004;
    frame.flows.push(fresh);
    let mut inputs = obs(b_time(1));
    inputs.bind((false, 31004), &app());
    let b = m.tick(b_time(1), PORT, 5000, Some(frame), inputs);
    assert!(has(&b, Kind::Replaced));
    let mut db = Store::memory();
    db.save(&mut None, &b).unwrap();
    let q = Query {
        app: Some(app()),
        node: Some(NODE.into()),
        ..query()
    };
    let report = db.read(b.last, q).unwrap();
    assert_eq!(report.events.len(), 1);
    assert_eq!(report.nodes[0].replacements, Some(1));
    assert_eq!(report.nodes[0].oldest_ms, Some(3000));

    let mut frame = data(2);
    let mut survivor = data(1).flows.remove(1);
    survivor.id = "new".into();
    survivor.start = START + 2000;
    survivor.client = 31004;
    frame.flows.push(survivor);
    frame.flows[1].start = START + 8000;
    let b = m.tick(b_time(2), PORT, 5000, Some(frame), obs(b_time(2)));
    assert!(!has(&b, Kind::Replaced));
}

fn event_bucket(at: u64, kind: Kind) -> Bucket {
    let mut b = Bucket {
        first: at,
        last: at,
        port: PORT,
        count: 1,
        ..Bucket::default()
    };
    b.diagnostics.events.push(Event {
        at,
        kind,
        app: None,
        node: None,
        port: PORT,
        value: None,
    });
    b
}

#[test]
fn events_are_bounded_newest_first_even_if_saved_out_of_order() {
    let mut report = report::Builder::new(START + 1_000_000, query()).unwrap();
    for i in (0..135).rev() {
        report.push(event_bucket(b_time(i), Kind::Gap));
    }
    let r = report.finish();
    assert_eq!(r.events.len(), 120);
    assert!(r.event_overflow);
    assert_eq!(r.events.front().unwrap().at, b_time(134));
    assert_eq!(r.events.back().unwrap().at, b_time(15));
}

#[test]
fn a_crowded_minute_preserves_the_only_outage_before_report_aggregation() {
    let mut bucket = event_bucket(START, Kind::SourceLost);
    for kind in [Kind::Exited, Kind::Resumed, Kind::Exited] {
        let mut batch = event_bucket(START, kind).diagnostics;
        batch.events.resize(64, batch.events[0].clone());
        bucket.diagnostics.append(&batch);
    }
    assert_eq!(bucket.diagnostics.events.len(), 192);
    let mut builder = report::Builder::new(START, query()).unwrap();
    builder.event_limit = crate::journal::MAX_EVENTS;
    builder.push(bucket);
    let flows = journal::into_flows(builder.finish());
    assert!(flows.lost && flows.exit && flows.partial);
}

#[test]
fn journal_keeps_alerts_before_the_latest_300_events_without_inventing_warnings() {
    use Kind::*;
    for early in [
        SourceLost,
        MemoryGrowth,
        CpuHigh,
        ProcessGrowth,
        Drift,
        Delay,
        Exited,
        Gap,
        Replaced,
        CpuNormal,
    ] {
        let mut builder = report::Builder::new(b_time(300), query()).unwrap();
        builder.event_limit = crate::journal::MAX_EVENTS;
        builder.push(event_bucket(START, early));
        for i in 1..=300 {
            builder.push(event_bucket(b_time(i), Replaced));
        }
        let flows = journal::into_flows(builder.finish());
        assert_eq!(flows.samples, 301);
        assert!(flows.partial);
        assert_eq!(flows.events.len(), 300);
        assert_eq!(flows.events.last().unwrap().at, b_time(1));
        assert!(flows.events.iter().all(|e| e.label == "整组连接替换"));
        assert_eq!(flows.lost, early == SourceLost);
        assert_eq!(
            flows.resource,
            matches!(early, MemoryGrowth | CpuHigh | ProcessGrowth)
        );
        assert_eq!(flows.drift, early == Drift);
        assert_eq!(flows.delay, early == Delay);
        assert_eq!(flows.exit, early == Exited);
        assert_eq!(flows.gap, early == Gap);
    }
}

#[test]
fn journal_ignores_alerts_outside_the_report_filters() {
    let mut builder = report::Builder::new(
        START,
        Query {
            port: Some(PORT),
            app: Some(app()),
            node: Some(NODE.into()),
            ..query()
        },
    )
    .unwrap();
    let mut matching = event_bucket(START, Kind::Drift);
    matching.diagnostics.events[0].app = Some(app());
    matching.diagnostics.events[0].node = Some(NODE.into());
    let mut other = matching.clone();
    other.port += 1;
    other.diagnostics.events[0].port = other.port;
    builder.push(other);
    let mut other = matching.clone();
    other.diagnostics.events[0].app = None;
    builder.push(other);
    let mut other = matching.clone();
    other.diagnostics.events[0].node = None;
    builder.push(other);
    let mut other = matching.clone();
    other.last = builder.since - 1;
    other.first = other.last;
    other.diagnostics.events[0].at = other.last;
    builder.push(other);
    matching.diagnostics.events[0].kind = Kind::Delay;
    builder.push(matching);
    let flows = journal::into_flows(builder.finish());
    assert_eq!(flows.events.len(), 1);
    assert!(flows.delay && !flows.drift && !flows.partial);
}
