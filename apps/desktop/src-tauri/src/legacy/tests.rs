use super::*;
use rusqlite::Connection;
use std::fs;
use std::path::Path;

const MONITOR: &str = "
    CREATE TABLE samples(
        ts INTEGER NOT NULL, app INTEGER NOT NULL, node TEXT,
        sent INTEGER NOT NULL, received INTEGER NOT NULL,
        latency INTEGER, lagtime INTEGER, cpu REAL, memory INTEGER,
        connections INTEGER, processes INTEGER, mode INTEGER, state INTEGER);
    CREATE INDEX samples_time ON samples(ts, app, node);";
const QUALITY: &str = "
    CREATE TABLE quality(
        ts INTEGER, code INTEGER, ms INTEGER, http INTEGER, links INTEGER,
        age INTEGER, rebuilds INTEGER, flags INTEGER, failures INTEGER, timeouts INTEGER);
    CREATE INDEX quality_time ON quality(ts);";

struct Fixture(snapshot::Scratch);
impl Fixture {
    fn new() -> Self {
        Self(snapshot::Scratch::create(None).unwrap())
    }
    fn path(&self, file: &str) -> PathBuf {
        self.0.path.join(file)
    }
    fn state(&self) -> State {
        State {
            path: Some(self.path("legacy-v1.sqlite3")),
            revision: 0,
            serial: 0,
            pending: None,
        }
    }
    fn database(&self, kind: Kind) -> PathBuf {
        let path = self.path(kind.filename());
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA encoding='UTF-16le';").unwrap();
        db.execute_batch(MONITOR).unwrap();
        match kind {
            Kind::Monitor => db
                .execute_batch(
                    "INSERT INTO samples(ts,app,node,sent,received,state) VALUES
                (86400,3,'',80,40,1), (10,3,'',5,10,1), (20,3,'',0,0,-1), (30,3,'',0,0,0),
                (10,0,'private.example',3,2,NULL), (10,1,'other',1,1,NULL),
                (86400,2,'DIRECT',50,30,NULL), (10,1,NULL,0,0,NULL);",
                )
                .unwrap(),
            Kind::Quality => {
                db.execute_batch(QUALITY).unwrap();
                db.execute_batch(
                    "INSERT INTO quality VALUES (1,-1,-1,0,-1,-1,0,1,0,0),
                    (2,0,30,200,0,-1,0,0,0,0), (3,1,-1,0,-1,-1,0,256,1,1),
                    (86400,-1,-1,0,-1,-1,0,2048,0,0);",
                )
                .unwrap();
            }
        }
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for name in [
            "legacy-v1.sqlite3",
            "monitor.sqlite3",
            "quality.sqlite3",
            "active",
        ] {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let _ = fs::remove_file(self.path(&format!("{name}{suffix}")));
            }
        }
    }
}

#[test]
fn only_numeric_daily_aggregates_leave_the_copy() {
    let fixture = Fixture::new();
    let file = fixture.database(Kind::Monitor);
    let before = fs::read(&file).unwrap();
    let report = snapshot::read(&file).unwrap();
    assert_eq!(before, fs::read(&file).unwrap());
    assert_eq!(report.days.len(), 2);
    assert_eq!((report.total.first, report.total.last), (10, 86400));
    assert_eq!(
        (
            report.total.rows,
            report.total.valid,
            report.total.missing,
            report.total.baseline
        ),
        (8, 2, 1, 1)
    );
    let value = serde_json::to_value(&report).unwrap();
    assert_eq!(
        value["total"]["core"],
        serde_json::json!({"up":85,"down":50})
    );
    assert_eq!(
        value["total"]["apps"],
        serde_json::json!([
            {"up":3,"down":2},{"up":1,"down":1},{"up":50,"down":30}
        ])
    );
    assert!(value["days"][0]["apps"][2].is_null());
    assert!(!value.to_string().contains("private.example"));
    let quality = snapshot::read(&fixture.database(Kind::Quality)).unwrap();
    assert_eq!(
        (
            quality.total.rows,
            quality.total.probes,
            quality.total.success,
            quality.total.missing
        ),
        (4, 2, 1, 2)
    );
    assert_eq!(quality.days[1].probes, 0);
}

#[test]
fn wal_only_commits_are_included_without_creating_source_sidecars() {
    let fixture = Fixture::new();
    let live = fixture.path("active");
    let db = Connection::open(&live).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .unwrap();
    db.execute_batch(MONITOR).unwrap();
    db.execute_batch("INSERT INTO samples(ts,app,node,sent,received,state) VALUES(1,3,'',10,20,1)")
        .unwrap();
    let dest = fixture.path("monitor.sqlite3");
    let wal = fixture.path("monitor.sqlite3-wal");
    fs::copy(live, &dest).unwrap();
    fs::copy(fixture.path("active-wal"), &wal).unwrap();
    drop(db);
    let original = fs::read(&wal).unwrap();
    assert_eq!(snapshot::read(&dest).unwrap().total.rows, 1);
    assert_eq!(fs::read(&wal).unwrap(), original);
    assert!(!fixture.path("monitor.sqlite3-shm").exists());
    fs::write(&wal, &original[..original.len() - 1]).unwrap();
    assert_eq!(snapshot::read(&dest), Err(INVALID));
}

#[test]
fn reused_wal_accepts_stale_tail_but_never_falls_back_to_an_older_valid_database() {
    let fixture = Fixture::new();
    let live = fixture.path("active");
    let db = Connection::open(&live).unwrap();
    db.execute_batch(
        "PRAGMA encoding='UTF-16le'; PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL; PRAGMA wal_autocheckpoint=0;
         PRAGMA journal_size_limit=-1;",
    )
    .unwrap();
    db.execute_batch(MONITOR).unwrap();
    db.execute_batch(
        "INSERT INTO samples(ts,app,node,sent,received,state) VALUES(1,3,'',10,20,1);
         PRAGMA wal_checkpoint(RESTART);",
    )
    .unwrap();
    let previous = fs::read(fixture.path("active-wal")).unwrap();
    db.execute_batch("INSERT INTO samples(ts,app,node,sent,received,state) VALUES(2,3,'',5,8,1)")
        .unwrap();
    let dest = fixture.path("monitor.sqlite3");
    let sidecar = fixture.path("monitor.sqlite3-wal");
    fs::copy(live, &dest).unwrap();
    let wal = fs::read(fixture.path("active-wal")).unwrap();
    drop(db);

    // The base file passes quick_check independently. SQLite reused only
    // the beginning of the old WAL for the second transaction.
    assert_eq!(snapshot::read(&dest).unwrap().total.rows, 1);
    let frame_size = u32::from_be_bytes(wal[8..12].try_into().unwrap()) as usize + 24;
    let tail = wal.len() - frame_size;
    assert_ne!(wal[16..24], previous[16..24]);
    assert_eq!(wal[tail + 8..tail + 16], previous[16..24]);
    fs::write(&sidecar, &wal).unwrap();
    assert_eq!(snapshot::read(&dest).unwrap().total.rows, 2);

    // Alter one byte without changing the file size, including the header
    // checksum, a frame checksum, its page and the final commit checksum.
    let last = wal[32..]
        .chunks_exact(frame_size)
        .rposition(|frame| frame[8..16] == wal[16..24] && frame[4..8] != [0; 4])
        .unwrap();
    let commit = 32 + last * frame_size;
    for offset in [24, 32 + 16, 32 + 24, commit + 20] {
        let mut broken = wal.clone();
        broken[offset] ^= 1;
        fs::write(&sidecar, &broken).unwrap();
        assert_eq!(snapshot::read(&dest), Err(INVALID), "offset {offset}");
        assert_eq!(fs::read(&sidecar).unwrap(), broken);
        assert!(!fixture.path("monitor.sqlite3-shm").exists());
    }
}

#[test]
fn unsupported_busy_or_corrupt_database_never_yields_a_partial_result() {
    let fixture = Fixture::new();
    assert_eq!(
        snapshot::read(Path::new("other.sqlite3")),
        Err("legacy_name")
    );
    assert_eq!(
        snapshot::read(Path::new(r"\\server\share\quality.sqlite3")),
        Err("legacy_source")
    );
    let path = fixture.database(Kind::Monitor);
    let writer = fs::OpenOptions::new().write(true).open(&path).unwrap();
    assert_eq!(snapshot::read(&path), Err("legacy_source"));
    drop(writer);
    Connection::open(&path)
        .unwrap()
        .execute_batch("UPDATE samples SET sent=-1 WHERE ts=10")
        .unwrap();
    assert_eq!(snapshot::read(&path), Err(INVALID));
    Connection::open(&path)
        .unwrap()
        .execute_batch("DELETE FROM samples")
        .unwrap();
    assert_eq!(snapshot::read(&path), Err("legacy_empty"));
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "ALTER TABLE samples RENAME TO original;
        CREATE VIEW samples AS SELECT * FROM original",
        )
        .unwrap();
    assert_eq!(snapshot::read(&path), Err(INVALID));
    fs::write(&path, [0; 4096]).unwrap();
    assert_eq!(snapshot::read(&path), Err(INVALID));
}

#[test]
fn staging_is_ephemeral_and_confirmed_import_replaces_only_its_kind() {
    let fixture = Fixture::new();
    let mut state = fixture.state();
    let report = snapshot::read(&fixture.database(Kind::Monitor)).unwrap();
    let quality = snapshot::read(&fixture.database(Kind::Quality)).unwrap();
    assert!(state.history().unwrap().entries.is_empty());
    let preview = state.stage(report.clone());
    assert!(!state.path.as_ref().unwrap().exists());
    assert!(matches!(
        state.change(Action::Import(preview.token + 1)),
        Err(CHANGED)
    ));
    state.change(Action::Import(preview.token)).unwrap();
    assert!(matches!(
        state.change(Action::Import(preview.token)),
        Err(CHANGED)
    ));
    for report in [quality.clone(), report.clone()] {
        let preview = state.stage(report);
        state.change(Action::Import(preview.token)).unwrap();
    }
    assert_eq!(
        fixture.state().history().unwrap().entries,
        vec![report, quality.clone()]
    );
    assert!(matches!(
        state.change(Action::Remove(Kind::Monitor, 0)),
        Err(CHANGED)
    ));
    state
        .change(Action::Remove(Kind::Monitor, state.revision))
        .unwrap();
    assert_eq!(fixture.state().history().unwrap().entries, vec![quality]);
}

#[test]
fn numeric_limits_and_day_cap_apply_before_a_preview_can_be_staged() {
    let fixture = Fixture::new();
    let path = fixture.database(Kind::Monitor);
    Connection::open(&path)
        .unwrap()
        .execute_batch("UPDATE samples SET received=9007199254740991 WHERE app=0")
        .unwrap();
    assert_eq!(snapshot::read(&path), Err(LIMIT));
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DELETE FROM samples;
        WITH RECURSIVE series(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM series WHERE i<366)
        INSERT INTO samples(ts,app,node,sent,received,state)
        SELECT i*86400,3,'',0,0,1 FROM series;",
        )
        .unwrap();
    assert_eq!(snapshot::read(&path), Err(LIMIT));
    assert!(fixture.state().history().unwrap().entries.is_empty());
}

#[test]
#[ignore = "set LAPRA_LEGACY_COPY to a manually isolated, stopped database copy"]
fn inspect_isolated_copy() {
    let path = std::env::var_os("LAPRA_LEGACY_COPY").expect("LAPRA_LEGACY_COPY required");
    let report = snapshot::read(Path::new(&path)).expect("invalid isolated copy");
    println!("rows={} days={}", report.total.rows, report.days.len());
}
