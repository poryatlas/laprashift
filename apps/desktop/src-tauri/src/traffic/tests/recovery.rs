use super::*;
use crate::traffic::diagnostics::Kind;
use rusqlite::Connection;
use std::path::Path;

// Called in the journal recovery test's child process. Start with a populated
// v1 file, before either the diagnostics table or its triggers existed.
pub(crate) fn record(path: &Path, midnight: u64) {
    let old = midnight - 70_000;
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE minutes (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, data BLOB NOT NULL);
         CREATE INDEX minutes_time ON minutes(at);
         CREATE TABLE limits(cut INTEGER NOT NULL);
         INSERT INTO limits VALUES(0);
         PRAGMA user_version=1;",
    )
    .unwrap();
    let data_v1 = serde_json::json!({
        "first": old, "last": old, "port": PORT, "count": 1, "valid": 1, "elapsed": 5000,
        "core": {"up": 7, "down": 8}, "apps": {}, "gap": false, "truncated": false,
        "routes": [{"app":"~", "node":"DIRECT", "bytes":{"up":3,"down":4},
                    "last":old, "connections":1}]
    });
    db.execute(
        "INSERT INTO minutes(at,data) VALUES(?1,?2)",
        rusqlite::params![old, serde_json::to_vec(&data_v1).unwrap()],
    )
    .unwrap();
    drop(db);

    let mut store = Store::new(Some(path.to_owned()));
    let legacy = store.read(old, query()).unwrap();
    assert_eq!(legacy.selected.unwrap().up, 3);
    assert!(legacy.events.is_empty() && legacy.nodes[0].oldest_ms.is_none());
    store.prepare(midnight - 10_000).unwrap();
    let mut meter = Meter::default();
    let mut tracker = Tracker::new(vec![app()], 0);
    let mut draft = None;
    for (i, n) in [Some(10), Some(11), None, None, None, Some(1000), Some(1001)]
        .into_iter()
        .enumerate()
    {
        let at = midnight - 10_000 + i as u64 * 5000;
        let mut row = meter.tick(at, PORT, 5000, n.map(data), obs(at));
        tracker.update(&mut row, n.is_none().then_some("traffic_pipe"), 5000, 0);
        store.save(&mut draft, &row).unwrap();
    }
}

pub(crate) fn verify_and_clear(path: &Path, midnight: u64) {
    let mut store = Store::new(Some(path.to_owned()));
    let filter = Query {
        app: Some(app()),
        ..query()
    };
    let report = store.read(midnight + 20_000, filter).unwrap();
    assert_eq!((report.count, report.valid, report.matched), (8, 3, 2));
    assert_eq!((report.resources, report.selected_ms), (7, 10_000));
    assert_eq!(report.core.unwrap().up, 207);
    assert_eq!(report.selected.unwrap().up, 60);
    assert_eq!(report.points.last().unwrap().memory, Some(1024));
    let events = store.read(midnight + 20_000, query()).unwrap().events;
    for kind in [Kind::Gap, Kind::SourceLost, Kind::SourceRestored] {
        assert_eq!(events.iter().filter(|e| e.kind == kind).count(), 1);
    }

    // A fresh run in the same minute starts a new row and a new baseline.
    let mut meter = Meter::default();
    let mut draft = None;
    for (at, n) in [(midnight + 25_000, 4000), (midnight + 30_000, 4001)] {
        let row = meter.tick(at, PORT, 5000, Some(data(n)), obs(at));
        store.save(&mut draft, &row).unwrap();
    }
    let week = 7 * 86_400_000;
    store.prepare(midnight + 20_000 + week).unwrap();
    let retained = store.read(midnight + 30_000, query()).unwrap();
    assert_eq!((retained.count, retained.valid), (7, 2));
    assert_eq!(retained.core.unwrap().up, 200);
    assert!(retained.event_kinds.contains(&Kind::SourceRestored));
    store.prepare(midnight + 20_001 + week).unwrap();
    let recent = store.read(midnight + 30_000, query()).unwrap();
    assert_eq!((recent.count, recent.core.unwrap().up), (2, 100));
    assert!(recent.events.is_empty());
    store.clear().unwrap();
    assert_eq!(store.read(midnight + 30_000, query()).unwrap().count, 0);
}
