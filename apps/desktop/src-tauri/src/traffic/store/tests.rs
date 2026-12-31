use super::*;

const AT: u64 = 1_800_000_000_000;

fn query() -> Query {
    Query {
        hours: 1,
        port: None,
        app: None,
        node: None,
    }
}

fn minute(at: u64) -> Bucket {
    let mut bucket = Bucket {
        first: at,
        last: at,
        port: 10808,
        count: 1,
        ..Bucket::default()
    };
    bucket.diagnostics.overflow = true;
    bucket
}

fn connection(store: &Store) -> &Connection {
    store.db.as_ref().unwrap()
}

fn counts(store: &Store) -> (u64, u64) {
    connection(store)
        .query_row(
            "SELECT (SELECT count(*) FROM minutes), (SELECT count(*) FROM minute_diagnostics)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

#[test]
fn v1_rows_and_new_minutes_share_the_original_wire_format() {
    let mut store = Store::memory();
    let old = serde_json::json!({
        "first": AT, "last": AT, "port": 10808, "count": 1, "valid": 0, "elapsed": 0,
        "core": {"up": 0, "down": 0}, "apps": {}, "routes": [], "gap": false, "truncated": false,
    });
    let data = serde_json::to_vec(&old).unwrap();
    connection(&store)
        .execute(
            "INSERT INTO minutes(at,data) VALUES (?1,?2)",
            params![AT, data],
        )
        .unwrap();
    let report = store.read(AT, query()).unwrap();
    assert_eq!(report.count, 1);
    assert!(!report.event_overflow);
    assert!(!diagnostics_table(connection(&store), false).unwrap());

    store.prepare(AT).unwrap();
    store.save(&mut None, &minute(AT)).unwrap();
    assert_eq!(counts(&store), (2, 1));
    let db = connection(&store);
    initialize(db).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        1
    );
    let new: Vec<u8> = db
        .query_row(
            "SELECT data FROM minutes ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&new).unwrap(),
        old
    );
    let report = store.read(AT, query()).unwrap();
    assert_eq!(report.count, 2);
    assert!(report.event_overflow);
}

#[test]
fn legacy_edits_do_not_reuse_or_revive_diagnostics() {
    let mut store = Store::memory();
    for mutation in [
        "UPDATE minutes SET data=data",
        "INSERT OR REPLACE INTO minutes SELECT * FROM minutes",
        "DELETE FROM minutes",
    ] {
        let mut draft = None;
        store.save(&mut draft, &minute(AT)).unwrap();
        store.save(&mut draft, &minute(AT + 5000)).unwrap();
        assert_eq!(counts(&store), (1, 1));
        assert_eq!(store.read(AT + 5000, query()).unwrap().count, 2);
        connection(&store).execute(mutation, []).unwrap();
        assert_eq!(counts(&store).1, 0);
        assert!(!store.read(AT + 5000, query()).unwrap().event_overflow);
        assert_eq!(store.save(&mut draft, &minute(AT + 10000)), Err(INVALID));
        store.clear().unwrap();
        assert_eq!(counts(&store), (0, 0));
    }
}

#[test]
fn expiry_and_clear_remove_both_tables_but_fresh_reports_need_no_writes() {
    let mut store = Store::memory();
    store.save(&mut None, &minute(AT)).unwrap();
    store.save(&mut None, &minute(AT + 60_000)).unwrap();
    connection(&store)
        .execute_batch("PRAGMA query_only=ON")
        .unwrap();
    for _ in 0..2 {
        let report = store.read(AT + 60_000, query()).unwrap();
        assert_eq!(report.count, 2);
        assert!(report.event_overflow);
    }
    connection(&store)
        .execute_batch("PRAGMA query_only=OFF")
        .unwrap();
    store.read(AT + WEEK + 1, query()).unwrap();
    assert_eq!(counts(&store), (1, 1));
    store.clear().unwrap();
    assert_eq!(counts(&store), (0, 0));
    store.save(&mut None, &minute(AT)).unwrap();
    store.prepare(AT + WEEK + 1).unwrap();
    assert_eq!(counts(&store), (0, 0));
}

#[test]
fn full_database_rolls_back_the_updated_minute_and_draft_before_retry() {
    let file = std::env::temp_dir().join(format!(
        "laprashift-traffic-full-{}-{}.sqlite3",
        std::process::id(),
        crate::traffic::now()
    ));
    assert!(!file.exists());
    let mut store = Store::new(Some(file.clone()));
    let mut draft = None;
    store.save(&mut draft, &minute(AT)).unwrap();
    // Require an extra page after the minute was updated. SQLite clamps
    // max_page_count to the current size and returns SQLITE_FULL on growth.
    connection(&store)
        .execute_batch(
            "CREATE TABLE pressure(data BLOB);
             CREATE TRIGGER fill_disk AFTER INSERT ON minute_diagnostics
             BEGIN INSERT INTO pressure VALUES(zeroblob(131072)); END;
             PRAGMA max_page_count=1;",
        )
        .unwrap();
    assert_eq!(store.save(&mut draft, &minute(AT + 5000)), Err(HISTORY));
    assert_eq!(draft.as_ref().unwrap().1.last, AT);
    let report = store.read(AT + 5000, query()).unwrap();
    assert_eq!((report.last, report.count), (Some(AT), 1));
    assert!(report.event_overflow);
    connection(&store)
        .execute("DROP TRIGGER fill_disk", [])
        .unwrap();
    store.save(&mut draft, &minute(AT + 5000)).unwrap();
    drop(store);
    let mut reopened = Store::new(Some(file.clone()));
    let report = reopened.read(AT + 5000, query()).unwrap();
    assert_eq!((report.last, report.count), (Some(AT + 5000), 2));
    assert_eq!(counts(&reopened), (1, 1));
    drop(reopened);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn mismatched_oversize_or_incompatible_diagnostics_are_never_silently_skipped() {
    let mut store = Store::memory();
    store.save(&mut None, &minute(AT)).unwrap();
    connection(&store)
        .execute("UPDATE minute_diagnostics SET at=at+1", [])
        .unwrap();
    assert!(matches!(store.read(AT, query()), Err(INVALID)));
    assert_eq!(initialize(connection(&store)), Err(INVALID));
    let mut padded = encode_diagnostics(&minute(AT)).unwrap().unwrap();
    padded.resize(DIAGNOSTIC_LIMIT + 1, b' ');
    connection(&store)
        .execute(
            "UPDATE minute_diagnostics SET at=?1,data=?2",
            params![AT, padded],
        )
        .unwrap();
    assert!(matches!(store.read(AT, query()), Err(INVALID)));
    connection(&store)
        .execute("DROP TRIGGER minute_diagnostics_delete", [])
        .unwrap();
    assert_eq!(store.prepare(AT + WEEK + 1), Err(INVALID));
    assert_eq!(store.clear(), Err(INVALID));
    assert_eq!(counts(&store), (1, 1));
}

#[test]
fn node_validation_keeps_only_bounded_approved_values() {
    let mut checked = HashSet::new();
    for _ in 0..2 {
        assert!(valid_node("日本 01", &mut checked));
        assert!(!valid_node("https://private.invalid", &mut checked));
    }
    assert_eq!(checked.len(), 1);
    for index in 0..520 {
        assert!(valid_node(&format!("Node {index}"), &mut checked));
    }
    assert_eq!(checked.len(), 512);
    assert!(!valid_node("https://private.invalid", &mut checked));
}
