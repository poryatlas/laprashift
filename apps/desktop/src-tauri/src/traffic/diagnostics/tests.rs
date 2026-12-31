use super::{Bucket, Kind, Tracker};
use crate::{
    traffic::{
        source::{Frame, Identity},
        Meter, Observations, Query, Route, Store,
    },
    windows_snapshot::Sample,
};

const START: u64 = 1_800_000_000_000;
const PERIOD: u64 = 30_000;
const MIB: u64 = 1024 * 1024;

fn key() -> String {
    "a".repeat(64)
}

fn tick(m: &mut Meter, seconds: u64, count: usize, work: u64) -> Bucket {
    let at = START + seconds * 1000;
    let mut obs = Observations::default();
    obs.samples.insert(
        key(),
        Sample {
            at,
            processes: count,
            identity: format!("private-{count}"),
            working_set: Some((600 + seconds) * MIB),
            logical_cpus: 2,
            cpu_ticks: Some((work * 200_000).to_string()),
            tcp_connections: Some(1),
            ports: vec![],
            port_counts: vec![],
        },
    );
    let frame = Frame {
        identity: Identity::new(1),
        up: 0,
        down: 0,
        flows: vec![],
    };
    m.tick(at, 10808, PERIOD, Some(frame), obs)
}

fn update(t: &mut Tracker, b: &mut Bucket) -> Vec<(Kind, Option<u32>)> {
    t.update(b, None, PERIOD, 0);
    b.diagnostics
        .events
        .iter()
        .filter(|e| e.app.is_some())
        .map(|e| (e.kind, e.value))
        .collect()
}

#[test]
fn whole_machine_cpu_uses_elapsed_intervals_and_hysteresis() {
    let mut m = Meter::default();
    let mut t = Tracker::new(vec![key()], 0);
    let mut work = 0;
    let mut last = 0;
    let mut events = vec![];
    for (sec, pct) in [
        (0, 0),
        (20, 80),
        (40, 80),
        (60, 80),
        (90, 80),
        (119, 80),
        (120, 80),
        (150, 95),
        (180, 60),
        (210, 61),
        (240, 60),
        (270, 60),
    ] {
        work += (sec - last) * pct;
        last = sec;
        let mut b = tick(&mut m, sec, 3, work);
        events.extend(update(&mut t, &mut b));
        assert_eq!(
            t.health.alerts.len(),
            usize::from((120..270).contains(&sec))
        );
    }
    assert_eq!(
        events,
        [(Kind::CpuHigh, Some(80)), (Kind::CpuNormal, Some(60))]
    );
}

#[test]
fn growth_then_stability_roundtrip_with_no_process_identity_or_node() {
    let mut m = Meter::default();
    let mut t = Tracker::new(vec![key()], 0);
    let mut db = Store::memory();
    let mut draft = None;
    for sec in (0..=450).step_by(30) {
        let mut b = tick(&mut m, sec, 2, 0);
        b.apps.get_mut(&key()).unwrap().memory = (600 + sec.min(300)) * MIB;
        update(&mut t, &mut b);
        assert_eq!(
            t.health.alerts.len(),
            usize::from((300..420).contains(&sec))
        );
        let data = serde_json::to_string(&b).unwrap();
        assert!(
            !data.contains("live") && !data.contains("processes") && !data.contains("private-")
        );
        db.save(&mut draft, &b).unwrap();
    }
    let q = Query {
        hours: 1,
        port: None,
        app: Some(key()),
        node: None,
    };
    let report = db.read(START + 450_000, q.clone()).unwrap();
    let rows: Vec<_> = report.events.iter().map(|e| (e.kind, e.value)).collect();
    assert_eq!(
        rows,
        [
            (Kind::MemoryStable, Some(900)),
            (Kind::MemoryGrowth, Some(900))
        ]
    );
    let filtered = db
        .read(
            START + 450_000,
            Query {
                node: Some("East".into()),
                ..q
            },
        )
        .unwrap();
    assert!(filtered.events.is_empty());
}

#[test]
fn a_step_a_small_relative_rise_or_missing_samples_do_not_confirm_growth() {
    for case in 0..4 {
        let mut m = Meter::default();
        let mut t = Tracker::new(vec![key()], 0);
        for sec in (0..=360).step_by(30) {
            let mut b = tick(&mut m, sec, 1, 0);
            let r = b.apps.get_mut(&key()).unwrap();
            match case {
                0 => r.memory = if sec < 180 { 600 * MIB } else { 1200 * MIB },
                1 => r.memory += 2000 * MIB,
                2 if sec == 150 => r.memory_count = 0,
                3 if sec == 150 => b.live.get_mut(&key()).unwrap().same_identity = false,
                _ => {}
            }
            assert!(update(&mut t, &mut b).is_empty());
        }
    }
}

#[test]
fn process_growth_requires_a_stable_base_and_both_absolute_and_relative_changes() {
    for (base, peak) in [(2, 6), (12, 17), (10, 15)] {
        let mut m = Meter::default();
        let mut t = Tracker::new(vec![key()], 0);
        let mut events = vec![];
        for sec in (0..=330).step_by(30) {
            let count = match sec {
                0..=60 => base,
                90..=240 => peak,
                _ => base + 2,
            };
            let mut b = tick(&mut m, sec, count, 0);
            events.extend(update(&mut t, &mut b));
            assert_eq!(
                t.health.alerts.len(),
                usize::from(base == 10 && (210..330).contains(&sec))
            );
        }
        if base == 10 {
            assert_eq!(
                events,
                [
                    (Kind::ProcessGrowth, Some(15)),
                    (Kind::ProcessNormal, Some(12))
                ]
            );
        } else {
            assert!(events.is_empty());
        }
    }
}

#[test]
fn interruptions_do_not_join_cpu_streaks_or_invent_recovery() {
    for case in 0..7 {
        let mut m = Meter::default();
        let mut t = Tracker::new(vec![key()], 0);
        for sec in (0..=240).step_by(30) {
            let mut b = tick(&mut m, sec, 2, sec * 90);
            if sec == 90 || sec == 240 {
                match case {
                    0 => b.live.clear(),
                    1 => b.live.get_mut(&key()).unwrap().same_identity = false,
                    2 => b.live.get_mut(&key()).unwrap().at -= PERIOD,
                    3 => b.last += PERIOD,
                    4 => b.apps.get_mut(&key()).unwrap().cpu_count = 0,
                    5 => {
                        b.running.insert(key(), false);
                    }
                    _ => b.registered = Some(Default::default()),
                }
            }
            let events = update(&mut t, &mut b);
            assert!(!events.iter().any(|(k, _)| *k == Kind::CpuNormal));
            if sec < 210 || case == 6 {
                assert!(!events.iter().any(|(k, _)| *k == Kind::CpuHigh));
            }
        }
        // One missing CPU delta interrupts a streak but cannot prove that an
        // already active alert has cleared. Lost app continuity retires it.
        assert_eq!(t.health.alerts.len(), usize::from(case == 4));
        if case == 6 {
            assert!(t.health.apps.is_empty() && t.resources.is_empty());
        }
    }
}

#[test]
fn no_count_baseline_during_startup_and_no_dependency_on_proxy_availability() {
    let mut m = Meter::default();
    let mut t = Tracker::new(vec![key()], 0);
    for sec in (0..=210).step_by(30) {
        let mut b = tick(&mut m, sec, if sec < 60 { 1 } else { 15 }, sec * 85);
        b.valid = 0;
        b.gap = true;
        t.update(&mut b, Some("traffic_pipe"), PERIOD, 0);
    }
    let alerts: Vec<_> = t.health.alerts.iter().map(|e| e.kind).collect();
    assert_eq!(alerts, [Kind::SourceLost, Kind::CpuHigh]);
}

#[test]
fn changed_node_requires_two_adjacent_unambiguous_single_node_intervals() {
    let mut m = Meter::default();
    let mut t = Tracker::new(vec![key()], 0);
    for i in 0..=20 {
        let mut b = tick(&mut m, i * 30, 1, 0);
        // The shared fixture grows by 1 MiB/s, enough to trigger a genuine
        // memory warning during this ten-minute route-only scenario.
        b.apps.get_mut(&key()).unwrap().memory = 600 * MIB;
        let route = |node: &str| Route {
            app: key(),
            node: node.into(),
            connections: 1,
            last: b.last,
            ..Route::default()
        };
        b.routes
            .push(route(if i.is_multiple_of(2) { "East" } else { "West" }));
        match i {
            3 => b.routes.push(route("Other")),
            5 => b.routes.push(route("DIRECT")),
            7 => b.routes[0].node.clear(),
            9 => b.routes[0].node = "DIRECT".into(),
            11 => b.truncated = true,
            13 => {
                b.uncertain.insert(key());
            }
            15 => b.valid = 0,
            17 => b.apps.get_mut(&key()).unwrap().matched = 0,
            19 => b.routes.clear(),
            _ => {}
        }
        let events = update(&mut t, &mut b);
        if i == 2 {
            assert_eq!(events, [(Kind::NodeChanged, None)]);
            assert_eq!(b.diagnostics.events[0].node.as_deref(), Some("East"));
        } else {
            assert!(events.is_empty());
        }
        assert!(t.health.alerts.is_empty());
    }
}
