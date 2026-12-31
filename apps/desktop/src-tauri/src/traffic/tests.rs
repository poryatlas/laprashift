use super::*;
use super::{
    meter::{Bytes, OTHER},
    source::{Flow, Frame, Identity},
};
use crate::windows_snapshot::Sample;
use std::sync::mpsc;
mod alerts;
pub(crate) mod recovery;
mod sampling;

const START: u64 = 1_800_000_000_000;
const PORT: u16 = 10808;

fn app() -> String {
    "a".repeat(64)
}
fn query() -> Query {
    Query {
        hours: 1,
        app: None,
        port: None,
        node: None,
    }
}
fn config() -> Config {
    Config {
        port: PORT,
        interval: 5,
        keys: vec![],
        limit: 500,
    }
}
fn data(n: u64) -> Frame {
    let flow = |id: &str, client: u16, node: &str, bytes: u64| Flow {
        id: id.into(),
        client,
        start: START - 1000,
        v6: false,
        node: node.into(),
        up: bytes,
        down: bytes * 2,
    };
    Frame {
        identity: Identity::new(19),
        up: n * 100,
        down: n * 200,
        flows: vec![
            flow("f1", 31001, "DIRECT", n * 10),
            flow("f2", 31002, "日本 01", n * 20),
            flow("f3", 31003, "", n * 30),
        ],
    }
}

fn obs(at: u64) -> Observations {
    let mut all = Observations::default();
    all.bind((false, 31001), &app());
    all.bind((false, 31002), &app());
    all.samples.insert(
        app(),
        Sample {
            at,
            processes: 1,
            working_set: Some(1024),
            cpu_ticks: Some((at * 1000).to_string()),
            logical_cpus: 2,
            identity: "sample-only".into(),
            tcp_connections: Some(2),
            ports: vec![PORT],
            port_counts: vec![(PORT, 2)],
        },
    );
    all
}

fn tick(meter: &mut Meter, index: u64, frame: Option<Frame>) -> Bucket {
    let at = START + index * 5000;
    meter.tick(at, PORT, 5000, frame, obs(at))
}

// Drive both real stores on the same synthetic timeline, without changing
// the system clock or starting the normal background recording services.
pub(crate) fn replay_history(
    path: &std::path::Path,
    hours: u64,
    mut on_tick: impl FnMut(u64, u64),
) {
    let ticks = hours * 720;
    let mut store = Store::new(Some(path.to_owned()));
    store.prepare(START).unwrap();
    let mut meter = Meter::default();
    let mut tracker = Tracker::new(vec![app()], 0);
    let mut draft = None;
    for i in 0..ticks {
        let mut row = tick(&mut meter, i, Some(data(i + 1)));
        tracker.update(&mut row, None, 5000, 0);
        store.save(&mut draft, &row).unwrap();
        on_tick(i, row.last);
    }
    drop(store);
    let mut reopened = Store::new(Some(path.to_owned()));
    let end = START + (ticks - 1) * 5000;
    let history = reopened
        .read(
            end,
            Query {
                hours: 168,
                ..query()
            },
        )
        .unwrap();
    assert!(!history.truncated);
    assert_eq!(u64::from(history.count), ticks);
    assert_eq!(history.valid + 1, history.count);
    assert_eq!(history.core.unwrap().up, (ticks - 1) * 100);
    assert_eq!(reopened.read(end, query()).unwrap().count, 720);
}

#[test]
fn aggregate_only_valid_deltas_without_merging_kernel_and_application() {
    let mut recorder = Meter::default();
    let mut db = Store::memory();
    let mut draft = None;
    for i in 0..3 {
        let b = tick(&mut recorder, i, Some(data(i + 10)));
        assert_eq!(b.valid, u32::from(i != 0));
        db.save(&mut draft, &b).unwrap();
    }
    let all = db.read(START + 10000, query()).unwrap();
    assert_eq!(
        (all.count, all.valid, all.matched, all.elapsed),
        (3, 2, 2, 10000)
    );
    assert_eq!(all.core.unwrap().up, 200);
    assert_eq!(all.attributed.unwrap().up, 60);
    assert_eq!(all.direct.unwrap().up, 20);
    assert_eq!(all.unassigned.unwrap().up, 140);
    assert_eq!(all.selected.unwrap().up, 120);
    assert_eq!(all.nodes.len(), 3);
    assert_eq!(all.apps.len(), 2);
    let mut filter = Query {
        app: Some(app()),
        port: Some(PORT),
        node: Some("日本 01".into()),
        ..query()
    };
    let part = db.read(START + 10000, filter.clone()).unwrap();
    assert_eq!(part.selected.unwrap().up, 40);
    assert_eq!(part.core, all.core);
    assert_eq!(part.nodes.len(), 1);
    let last = part.points.last().unwrap();
    assert_eq!(last.cpu, Some(5.0));
    assert_eq!(last.memory, Some(1024));
    assert_eq!(last.selected.unwrap().down, 8.0);
    filter.port = Some(9999);
    let other = db.read(START + 10000, filter).unwrap();
    assert!(other.selected.is_none());
    assert_eq!(other.resources, 3);
    assert_eq!(other.core, all.core);
    let unknown = db
        .read(
            START + 10000,
            Query {
                app: Some(OTHER.into()),
                node: Some("".into()),
                ..query()
            },
        )
        .unwrap();
    assert_eq!(unknown.selected.unwrap().up, 60);
    assert_eq!(unknown.resources, 0);
    let json = serde_json::to_string(&all).unwrap();
    for secret in ["sample-only", "31001", "cpuTicks", "sourceIP", "f1\""] {
        assert!(!json.contains(secret));
    }
}

#[test]
fn rates_keep_one_byte_per_minute_distinct_from_zero_and_missing_time() {
    let mut db = Store::memory();
    let bytes = Bytes { up: 1, down: 0 };
    let bucket = Bucket {
        first: START,
        last: START + 30_000,
        port: PORT,
        count: 2,
        valid: 2,
        elapsed: 60_000,
        core: bytes,
        routes: vec![Route {
            app: OTHER.into(),
            node: "DIRECT".into(),
            bytes,
            last: START + 30_000,
            ..Route::default()
        }],
        ..Bucket::default()
    };
    db.save(&mut None, &bucket).unwrap();
    let report = db.read(bucket.last, query()).unwrap();
    assert_eq!(report.core, Some(bytes));
    assert_eq!(report.selected, Some(bytes));
    let rate = Rate {
        up: 1.0 / 60.0,
        down: 0.0,
    };
    let last = report.points.last().unwrap();
    assert_eq!(last.core, Some(rate));
    assert_eq!(last.selected, Some(rate));
    assert!(report.points[0].core.is_none() && report.points[0].selected.is_none());
    assert!(bytes.rate(0).is_none());
}

#[test]
fn suspend_restart_missing_and_rollback_never_produce_catch_up_bytes() {
    let mut m = Meter::default();
    let mut restarted = data(101);
    restarted.identity = Identity::new(8);
    for (at, frame) in [
        (0, Some(data(10))),
        (1, None),
        (2, Some(data(40))),
        (4, Some(data(60))),
        (5, Some(data(1))),
        (6, Some(restarted)),
        (5, Some(data(103))),
    ] {
        let row = tick(&mut m, at, frame);
        assert_eq!(row.valid, 0);
        assert!(row.gap && row.routes.iter().all(|r| r.bytes == Bytes::default()));
        assert_eq!(row.apps[&app()].memory_count, 1);
    }
    assert_eq!(tick(&mut m, 6, Some(data(104))).core.up, 100);
}

#[test]
fn optional_listener_timeouts_preserve_core_and_route_deltas() {
    let mut m = Meter::default();
    for (i, listener) in [None, Some(41), None, Some(41), None, None, Some(41)]
        .into_iter()
        .enumerate()
    {
        let mut frame = data(i as u64 + 10);
        frame.identity.listener = listener;
        let row = tick(&mut m, i as u64, Some(frame));
        if i == 0 {
            assert_eq!(row.valid, 0);
            continue;
        }
        assert_eq!((row.valid, row.gap, row.elapsed), (1, false, 5000));
        assert_eq!(row.core, Bytes { up: 100, down: 200 });
        assert_eq!(row.apps[&app()].matched, 1);
        let direct = row.routes.iter().find(|r| r.node == "DIRECT").unwrap();
        assert_eq!(direct.bytes, Bytes { up: 10, down: 20 });
    }
}

#[test]
fn changed_listener_or_process_resets_even_with_increasing_counters() {
    let mut m = Meter::default();
    for (i, (process, listener, valid)) in [
        (19, Some(41), 0),
        (19, Some(42), 0),
        (19, None, 1),
        (19, None, 1),
        (19, Some(43), 0),
        (19, Some(43), 1),
        (20, None, 0),
        (20, Some(44), 1),
        ((1u64 << 63) | 7, None, 0),
        ((1u64 << 63) | 8, None, 0),
        (20, None, 0),
    ]
    .into_iter()
    .enumerate()
    {
        let mut frame = data(i as u64 + 10);
        frame.identity = Identity { process, listener };
        let row = tick(&mut m, i as u64, Some(frame));
        assert_eq!(row.valid, valid, "frame {i}");
        if valid == 0 {
            assert!(row.gap);
            assert_eq!(row.core, Bytes::default());
            assert!(row.routes.iter().all(|r| r.bytes == Bytes::default()));
        }
    }
}

#[test]
fn ambiguous_socket_new_connection_and_route_change_are_conservative() {
    let mut m = Meter::default();
    tick(&mut m, 0, Some(data(10)));
    let mut next = data(11);
    next.flows[1].node = "新节点".into();
    next.flows[2].id = "new".into();
    next.flows[2].up = 12;
    next.flows[2].start = START + 1500;
    let mut snapshot = obs(START + 5000);
    snapshot.bind((false, 31001), "second");
    let row = m.tick(START + 5000, PORT, 5000, Some(next), snapshot);
    assert!(row
        .routes
        .iter()
        .any(|r| r.app == OTHER && r.node == "DIRECT" && r.bytes.up == 10));
    assert!(row
        .routes
        .iter()
        .any(|r| r.node == "新节点" && r.bytes.up == 0));
    assert!(row
        .routes
        .iter()
        .any(|r| r.node.is_empty() && r.bytes.up == 12));
}

#[test]
fn history_survives_reopen_expires_and_clears_independently() {
    let file = std::env::temp_dir().join(format!(
        "laprashift-traffic-{}-{}.sqlite3",
        std::process::id(),
        now()
    ));
    assert!(!file.exists());
    let open = || Store::new(Some(file.clone()));
    assert_eq!(open().read(START, query()).unwrap().count, 0);
    assert!(!file.exists());
    let mut m = Meter::default();
    let row = tick(&mut m, 0, Some(data(10)));
    open().save(&mut None, &row).unwrap();
    assert_eq!(open().read(START, query()).unwrap().count, 1);
    open().prepare(START + 7 * 86400000 + 1).unwrap();
    assert_eq!(open().read(START, query()).unwrap().count, 0);
    open().save(&mut None, &row).unwrap();
    open().clear().unwrap();
    assert_eq!(open().read(START, query()).unwrap().count, 0);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn invalid_options_and_sensitive_node_never_reach_disk() {
    for cfg in [
        Config {
            port: 0,
            ..config()
        },
        Config {
            interval: 1,
            ..config()
        },
        Config {
            keys: vec![app(), app()],
            ..config()
        },
    ] {
        assert!(cfg.validate().is_err());
    }
    let mut db = Store::memory();
    assert!(db
        .read(
            START,
            Query {
                hours: 0,
                ..query()
            }
        )
        .is_err());
    let mut row = tick(&mut Meter::default(), 0, Some(data(10)));
    row.routes[0].node = "http://private.invalid/".into();
    assert_eq!(db.save(&mut None, &row), Err("traffic_damaged"));
    assert_eq!(db.read(START, query()).unwrap().count, 0);
}

#[test]
fn stop_during_commit_keeps_last_view_and_does_not_restart_the_recorder() {
    let svc = Service::new(Store::memory());
    {
        let mut s = svc.lock().unwrap();
        s.view.id = 1;
        s.view.interval = 5;
        s.view.running = true;
    }
    let first = tick(&mut Meter::default(), 0, Some(data(10)));
    let mut db = svc.history().unwrap();
    let running = svc
        .commit_sample(first, None, 0, 10, |bucket| {
            assert!(svc.0.state.try_lock().is_ok());
            assert!(svc.writing());
            assert_eq!(svc.view()?.at, 0);
            assert!(matches!(
                svc.watch(1, app(), None, false),
                Err("traffic_busy")
            ));
            let stopped = svc.stop(1)?;
            assert!(!stopped.running && stopped.stopping);
            assert!(svc.check(stopped.revision).is_err());
            db.save(&mut None, bucket)
        })
        .unwrap();
    assert!(!running);
    assert!(!svc.writing());
    assert_eq!(db.read(START, query()).unwrap().count, 1);
    assert_eq!(svc.view().unwrap().at, 0);
}

#[test]
fn ambiguous_installations_are_reported_and_excluded_from_recording() {
    let saved = |key: char, path: &str| settings::Saved {
        key: key.to_string().repeat(64),
        path: path.into(),
        port: None,
        endpoint: None,
        skydive: false,
    };
    let host = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    let entries = [
        saved('a', r"C:\Example\Client.exe"),
        saved('b', host),
        saved('c', host),
    ];
    let mut reviewed = config();
    reviewed.keys = entries.iter().map(|item| item.key.clone()).collect();
    assert!(matches!(
        pin_apps(&mut reviewed, &entries[..1]),
        Err("traffic_changed")
    ));
    let (watches, unavailable) = pin_apps(&mut reviewed, &entries).unwrap();
    assert_eq!(
        unavailable,
        [entries[1].key.clone(), entries[2].key.clone()]
    );
    assert_eq!(reviewed.keys, [app()]);
    assert_eq!(watches.len(), 1);
    assert!(watches.contains_key(&app()));
}

#[test]
fn stop_during_sampling_drops_late_result_and_blocks_overlap() {
    let svc = Service::new(Store::memory());
    let (started, wait) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let (ended, end) = mpsc::channel();
    let long = Duration::from_secs(4);
    let v = svc
        .start(
            config(),
            0,
            vec![],
            move || ended.send(()).unwrap(),
            move |meter| {
                started.send(()).unwrap();
                held.recv_timeout(long).unwrap();
                (tick(meter, 0, Some(data(10))), None)
            },
        )
        .unwrap();
    wait.recv_timeout(long).unwrap();
    assert!(svc.stop(v.id + 1).is_err());
    let stopped = svc.stop(v.id).unwrap();
    assert!(stopped.stopping && !stopped.running);
    assert!(svc.clear(stopped.revision).is_err());
    release.send(()).unwrap();
    end.recv_timeout(long).unwrap();
    let after = svc.view().unwrap();
    assert!(!after.stopping && !after.running);
    assert_eq!(
        svc.history().unwrap().read(START, query()).unwrap().count,
        0
    );
    assert!(svc.clear(stopped.revision).is_err());
    assert!(svc.clear(after.revision).is_ok());
}

#[test]
fn week_of_minute_rollups_preserves_amounts_and_bounds_the_chart() {
    let mut db = Store::memory();
    let mut m = Meter::default();
    tick(&mut m, 0, Some(data(100)));
    let mut b = tick(&mut m, 1, Some(data(101)));
    for i in 0..10_080 {
        b.last = START + i * 60_000;
        b.first = b.last;
        for row in &mut b.routes {
            row.last = b.last;
        }
        db.save(&mut None, &b).unwrap();
    }
    let started = Instant::now();
    let report = db
        .read(
            b.last,
            Query {
                hours: 168,
                ..query()
            },
        )
        .unwrap();
    println!("synthetic in-memory weekly report: {:?}", started.elapsed());
    assert_eq!(report.count, 10_080);
    assert_eq!(report.points.len(), 120);
    assert_eq!(report.core.unwrap().up, 1_008_000);
    assert_eq!(report.attributed.unwrap().up, 302_400);
    assert_eq!(db.read(b.last, query()).unwrap().count, 60);
}

#[test]
fn unavailable_source_keeps_resource_history_and_rebuilds_flow_baseline() {
    let mut m = Meter::default();
    let mut db = Store::memory();
    let mut draft = None;
    for (i, frame) in [Some(data(100)), None, Some(data(1000)), Some(data(1001))]
        .into_iter()
        .enumerate()
    {
        db.save(&mut draft, &tick(&mut m, i as u64, frame)).unwrap();
    }
    let report = db
        .read(
            START + 15_000,
            Query {
                app: Some(app()),
                ..query()
            },
        )
        .unwrap();
    assert_eq!(
        (report.count, report.valid, report.matched, report.resources),
        (4, 1, 1, 4)
    );
    assert!(report.points.last().unwrap().gap);
    assert_eq!(report.core.unwrap().up, 100);
    assert_eq!(report.selected.unwrap().up, 30);
}

#[test]
#[ignore = "requires Clash Verge Rev and installed Discord, reads only local counters"]
fn installed_read_only_flow_history() {
    let target = crate::target::Target::select("discord", 0)
        .unwrap()
        .unwrap();
    let entry = settings::Saved {
        key: target.binding().unwrap(),
        path: target
            .path
            .to_str()
            .unwrap()
            .trim_start_matches(r"\\?\")
            .into(),
        port: None,
        endpoint: None,
        skydive: false,
    };
    let mut m = Meter::default();
    let mut db = Store::memory();
    let mut draft = None;
    // Cover an idle desktop interval without creating any client traffic.
    let mut tracker = Tracker::new(vec![entry.key.clone()], 500);
    let mut durations = Vec::new();
    let mut aligned = 0;
    for i in 0..11 {
        if i > 0 {
            std::thread::sleep(Duration::from_secs(5));
        }
        let start = Instant::now();
        let frame = source::read(PORT).unwrap();
        let server = frame.identity.history_key();
        let at = now();
        let obs = Observations::read(std::slice::from_ref(&entry), PORT);
        let mut bucket = m.tick(at, PORT, 5000, Some(frame), obs);
        m.1.fill(&mut bucket, Some(server), |id, nodes| {
            source::delays(PORT, id, at, nodes)
        });
        tracker.update(&mut bucket, None, 5000, tracker.generation);
        assert!(bucket.apps.contains_key(&entry.key));
        if let Some(rule) = tracker.health.rules.get(&entry.key) {
            aligned += usize::from(rule.status == "aligned");
        } else if let Some(row) = bucket
            .routes
            .iter()
            .find(|r| r.app == entry.key && !r.node.is_empty())
        {
            tracker
                .watch(entry.key.clone(), Some(row.node.clone()), false)
                .unwrap();
        }
        db.save(&mut draft, &bucket).unwrap();
        durations.push(start.elapsed().as_millis());
    }
    durations.sort_unstable();
    println!(
        "sample+memory_store median={}ms max={}ms aligned={} active_alerts={}",
        durations[5],
        durations[10],
        aligned,
        tracker.health.alerts.len()
    );
    let report = db
        .read(
            now(),
            Query {
                app: Some(entry.key),
                ..query()
            },
        )
        .unwrap();
    assert_eq!((report.count, report.valid, report.matched), (11, 10, 10));
    println!("valid={} resource_samples={} observed_app_node_groups={} kernel_nonzero={} app_delta_nonzero={}",
        report.valid,report.resources,report.nodes.len(),
        report.core.is_some_and(|b| b.up>0 || b.down>0),
        report.selected.is_some_and(|b| b.up>0 || b.down>0));
}
