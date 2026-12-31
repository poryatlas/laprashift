use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

const T: u64 = 1_750_000_000_000;
struct Fixture(PathBuf, Service);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "lapra-chrome-{}-{}-{}",
            std::process::id(),
            now(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        let service = Service::new(Some(path.join("private.sqlite3")));
        Self(path, service)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Ok(mut state) = self.1.lock() {
            state.stop();
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn reading(at: u64, session: &str) -> Sample {
    Sample {
        at,
        session: session.into(),
        identity: "private-identity".into(),
        processes: 7,
        private_working_set: Some(512_000_000),
        unverified: 0,
        cpu_ticks: Some("1234".into()),
        logical_cpus: 4,
    }
}
#[test]
fn idle_reads_are_lazy_and_never_adopt_a_foreign_database() {
    let f = Fixture::new();
    let mut state = f.1.lock().unwrap();
    let path = state.path.clone().unwrap();
    assert!(state.view(168, T).unwrap().points.is_empty());
    assert_eq!(state.view(5, T).unwrap_err(), "invalid");
    state.clear().unwrap();
    assert!(!path.exists());
    let foreign = Connection::open(path).unwrap();
    foreign
        .execute_batch("CREATE TABLE other(a); INSERT INTO other VALUES (42)")
        .unwrap();
    assert_eq!(state.append(None, T), Err(STORAGE));
    assert_eq!(state.clear(), Err(STORAGE));
    assert_eq!(
        foreign
            .query_row("SELECT a FROM other", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        42
    );
}
#[test]
fn archive_excludes_identifiers_and_never_compares_across_missing_data_or_a_restart() {
    let f = Fixture::new();
    let mut state = f.1.lock().unwrap();
    for i in [0, 1, 2, 3, 4, 5, 8, 9, 10] {
        let at = T + i * 60_000;
        let mut point = reading(at, if i < 5 { "private-1" } else { "private-2" });
        if i == 2 {
            point.unverified = 1;
        }
        if i == 9 {
            state.stop()
        }
        state.append(Some(point), at).unwrap()
    }
    let view = state.view(1, T + 10 * 60_000).unwrap();
    assert_eq!(
        view.points.iter().map(|p| p.gap).collect::<Vec<_>>(),
        [true, false, true, true, false, true, true, true, false]
    );
    assert_eq!(view.points[2].bytes, None);
    assert!(view.points[2].processes == 7);
    let bytes = std::fs::read(state.path.as_ref().unwrap()).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("private-"));
    let again = Service::new(state.path.clone());
    let mut reopened = again.lock().unwrap();
    let time = T + 11 * 60_000;
    reopened
        .append(Some(reading(time, "private-2")), time)
        .unwrap();
    let view = reopened.view(1, time).unwrap();
    assert!(view.points.last().unwrap().gap && !view.running);
    reopened.clear().unwrap();
    assert!(state.view(168, time).unwrap().points.is_empty());
}
#[test]
fn seven_days_are_bounded_and_clock_rollback_discards_future_points() {
    let f = Fixture::new();
    let mut state = f.1.lock().unwrap();
    let db = state.open(true).unwrap().unwrap();
    db.execute(
        "WITH RECURSIVE seq(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM seq WHERE i < 10500)
                INSERT INTO samples SELECT ?1 - i*50000,512,2,0 FROM seq",
        [T],
    )
    .unwrap();
    drop(db);
    state.append(None, T + 60_000).unwrap();
    assert_eq!(state.view(168, T + 60_000).unwrap().points.len(), LIMIT);
    state.append(None, T - 60_000).unwrap();
    assert_eq!(
        state.view(1, T).unwrap().points.last().unwrap().at,
        T - 60_000
    );
    state.prune(T + WEEK).unwrap();
    assert_eq!(
        state
            .open(false)
            .unwrap()
            .unwrap()
            .query_row("SELECT count(*) FROM samples", [], |r| r.get::<_, u64>(0))
            .unwrap(),
        0
    );
}
#[test]
#[ignore = "one full recording interval using only synthetic readings and a private database"]
fn recording_cadence_and_persistence() {
    let f = Fixture::new();
    f.1.begin(|| Some(reading(now(), "fixture")), || {})
        .unwrap();
    let start = std::time::Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let mut state = f.1.lock().unwrap();
        let view = state.view(1, now()).unwrap();
        assert!(view.running && !view.failed && start.elapsed().as_secs() < 80);
        if view.points.len() == 2 {
            let elapsed = view.points[1].at - view.points[0].at;
            assert!((59_000..=75_000).contains(&elapsed));
            assert!(view.points[0].gap && !view.points[1].gap);
            state.stop();
            let reopened = Service::new(state.path.clone());
            let mut archive = reopened.lock().unwrap();
            let after = archive.view(1, now()).unwrap();
            assert!(!after.running);
            assert_eq!(after.points, view.points);
            archive.clear().unwrap();
            assert!(archive.view(1, now()).unwrap().points.is_empty());
            break;
        }
    }
}
#[test]
fn stopping_during_a_read_invalidates_the_worker_and_allows_immediate_clear() {
    let f = Fixture::new();
    let (started, ready) = mpsc::channel();
    let (release, proceed) = mpsc::channel();
    let (done, finished) = mpsc::channel::<()>();
    f.1.begin(
        move || {
            let _ = started.send(());
            let _ = proceed.recv_timeout(Duration::from_secs(4));
            Some(reading(T, "session"))
        },
        move || drop(done),
    )
    .unwrap();
    ready.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(f.1.begin(|| None, || {}), Err("busy"));
    assert_eq!(f.1.lock().unwrap().clear(), Err("busy"));
    f.1.lock().unwrap().stop();
    f.1.lock().unwrap().clear().unwrap();
    release.send(()).unwrap();
    assert_eq!(
        finished.recv_timeout(Duration::from_secs(3)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    assert!(f.1.lock().unwrap().view(1, T).unwrap().points.is_empty());
}
#[test]
fn an_unwritable_archive_stops_the_recorder_and_reports_failure() {
    let f = Fixture::new();
    let db = f.1.lock().unwrap().open(true).unwrap().unwrap();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (err, rx) = mpsc::channel();
    f.1.begin(
        || Some(reading(T, "session")),
        move || err.send(()).unwrap(),
    )
    .unwrap();
    rx.recv_timeout(Duration::from_secs(4)).unwrap();
    db.execute_batch("ROLLBACK").unwrap();
    let state = f.1.lock().unwrap();
    assert!(state.failed && state.cancel.is_none());
}
