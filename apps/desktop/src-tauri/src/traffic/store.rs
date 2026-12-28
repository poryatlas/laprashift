//! One minute per row, updated transactionally on each tick. A new run always
//! inserts a fresh row, even if another session stopped during the same minute.
use super::{
    meter::{Bucket, MAX_ROUTES, OTHER},
    report::{valid_key, Builder, Query, Report},
    source, Result,
};
use rusqlite::{params, Connection, OpenFlags, Row};
use std::collections::HashSet;
use std::path::PathBuf;

const HISTORY: &str = "traffic_storage";
const INVALID: &str = "traffic_damaged";
const WEEK: u64 = 7 * 86_400_000;
const MAX_ROWS: i64 = 12_000;
const LIMIT: usize = 160 * 1024;
const DIAGNOSTIC_LIMIT: usize = 256 * 1024;

// Keep the v1 JSON and user_version intact. A v1 writer knows only minutes,
// so its DELETE, UPDATE and even INSERT OR REPLACE must invalidate our extra
// data. INSERT also covers SQLite's implicit REPLACE deletion with triggers
// for recursive operations disabled.
const DIAGNOSTICS_SCHEMA: [&str; 4] = [
    "CREATE TABLE minute_diagnostics (minute_id INTEGER PRIMARY KEY, at INTEGER NOT NULL, data BLOB NOT NULL)",
    "CREATE TRIGGER minute_diagnostics_delete AFTER DELETE ON minutes
     BEGIN DELETE FROM minute_diagnostics WHERE minute_id=OLD.id; END",
    "CREATE TRIGGER minute_diagnostics_update AFTER UPDATE ON minutes
     BEGIN DELETE FROM minute_diagnostics WHERE minute_id=OLD.id OR minute_id=NEW.id; END",
    "CREATE TRIGGER minute_diagnostics_insert AFTER INSERT ON minutes
     BEGIN DELETE FROM minute_diagnostics WHERE minute_id=NEW.id; END",
];

// For damaged databases, check blob lengths in SQLite before loading the
// payload. A NULL payload with a timestamp remains a validation error.
const LEGACY_QUERY: &str = "SELECT at,CASE WHEN length(data)<=?3 THEN data END,NULL,NULL
     FROM minutes WHERE at BETWEEN ?1 AND ?2 ORDER BY at,id";
const HISTORY_QUERY: &str = "SELECT m.at,CASE WHEN length(m.data)<=?3 THEN m.data END,
     d.at,CASE WHEN length(d.data)<=?4 THEN d.data END FROM minutes m
     LEFT JOIN minute_diagnostics d ON d.minute_id=m.id
     WHERE m.at BETWEEN ?1 AND ?2 ORDER BY m.at,m.id";

pub(super) struct Store {
    path: Option<PathBuf>,
    db: Option<Connection>,
}

pub(super) type Draft = Option<(i64, Bucket)>;

// Only approved labels, bounded to the report's option budget, for this scan.
// The same node can occur in thousands of minutes and across many apps.
fn valid_node(node: &str, checked: &mut HashSet<String>) -> bool {
    if checked.contains(node) {
        return true;
    }
    if source::safe_node(node) != node {
        return false;
    }
    if checked.len() < 512 {
        checked.insert(node.to_owned());
    }
    true
}

fn validate(bucket: &Bucket, checked: &mut HashSet<String>) -> Result<()> {
    let b = bucket;
    if b.port == 0
        || !(1..=20).contains(&b.count)
        || b.valid > b.count
        || b.first > b.last
        || b.first / 60_000 != b.last / 60_000
        || b.elapsed > 180_000
        || b.routes.len() > MAX_ROUTES
        || b.apps.len() > 64
        || !b
            .diagnostics
            .valid(b.first, b.last, |node| valid_node(node, checked))
        || b.diagnostics.events.iter().any(|e| e.port != b.port)
        || b.apps.iter().any(|(k, a)| {
            !valid_key(k)
                || a.count > b.count
                || a.matched > b.valid
                || a.ms > b.elapsed
                || a.memory_count > a.count
                || a.cpu_count > a.count
                || !(0.0..=100.0 * f64::from(a.cpu_count)).contains(&a.cpu)
        })
        || b.routes.iter().any(|r| {
            (r.app != OTHER && !b.apps.contains_key(&r.app))
                || r.last < b.first
                || r.last > b.last
                || !valid_node(&r.node, checked)
        })
    {
        return Err(INVALID);
    }
    Ok(())
}

fn encode_diagnostics(bucket: &Bucket) -> Result<Option<Vec<u8>>> {
    if bucket.diagnostics.is_empty() {
        return Ok(None);
    }
    let data = serde_json::to_vec(&bucket.diagnostics).map_err(|_| HISTORY)?;
    if data.len() > DIAGNOSTIC_LIMIT {
        return Err(HISTORY);
    }
    Ok(Some(data))
}

fn decode(row: &Row<'_>) -> Result<Bucket> {
    let blob = |column: usize, limit: usize| {
        row.get_ref(column)
            .ok()
            .and_then(|v| v.as_blob().ok())
            .filter(|bytes| bytes.len() <= limit)
            .ok_or(INVALID)
    };
    let mut bucket: Bucket = serde_json::from_slice(blob(1, LIMIT)?).map_err(|_| INVALID)?;
    if row.get::<_, u64>(0).map_err(|_| INVALID)? != bucket.last {
        return Err(INVALID);
    }
    // Join by id alone, then verify the timestamp. Joining on both would turn
    // an inconsistent pair into an apparently ordinary legacy minute.
    if let Some(at) = row.get::<_, Option<u64>>(2).map_err(|_| INVALID)? {
        if bucket.last != at {
            return Err(INVALID);
        }
        bucket.diagnostics =
            serde_json::from_slice(blob(3, DIAGNOSTIC_LIMIT)?).map_err(|_| INVALID)?;
    }
    Ok(bucket)
}

// An absent extension is a normal v1 database. Reject a partial or unknown
// extension instead of changing its schema, deleting data or hiding it.
fn diagnostics_table(db: &Connection, create: bool) -> Result<bool> {
    let mut found = 0;
    {
        let mut stmt = db
            .prepare_cached(
                "SELECT sql FROM sqlite_schema WHERE lower(name) GLOB 'minute_diagnostics*'",
            )
            .map_err(|_| INVALID)?;
        let mut rows = stmt.query([]).map_err(|_| INVALID)?;
        while let Some(row) = rows.next().map_err(|_| INVALID)? {
            let sql = row
                .get_ref(0)
                .map_err(|_| INVALID)?
                .as_str()
                .map_err(|_| INVALID)?;
            if !DIAGNOSTICS_SCHEMA.iter().any(|expected| {
                *expected == sql || expected.split_whitespace().eq(sql.split_whitespace())
            }) {
                return Err(INVALID);
            }
            found += 1;
        }
    }
    if found == 0 && create {
        for ddl in DIAGNOSTICS_SCHEMA {
            db.execute(ddl, []).map_err(|_| HISTORY)?;
        }
        return Ok(true);
    }
    if found != 0 && found != DIAGNOSTICS_SCHEMA.len() {
        return Err(INVALID);
    }
    Ok(found != 0)
}

impl Store {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self { path, db: None }
    }

    #[cfg(test)]
    pub fn memory() -> Self {
        let db = Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        Self {
            path: None,
            db: Some(db),
        }
    }

    fn open(&mut self, create: bool) -> Result<Option<&mut Connection>> {
        if self.db.is_none() {
            let path = self.path.as_ref().ok_or(HISTORY)?;
            if !path.try_exists().map_err(|_| HISTORY)? {
                if !create {
                    return Ok(None);
                }
                std::fs::create_dir_all(path.parent().ok_or(HISTORY)?).map_err(|_| HISTORY)?;
            }
            let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW;
            if create {
                flags |= OpenFlags::SQLITE_OPEN_CREATE;
            }
            let db = Connection::open_with_flags(path, flags).map_err(|_| HISTORY)?;
            initialize(&db)?;
            self.db = Some(db);
        }
        Ok(self.db.as_mut())
    }

    pub fn prepare(&mut self, at: u64) -> Result<()> {
        let db = self.open(true)?.ok_or(HISTORY)?;
        let tx = db.transaction().map_err(|_| HISTORY)?;
        diagnostics_table(&tx, true)?;
        purge(&tx, at)?;
        tx.commit().map_err(|_| HISTORY)
    }

    pub fn save(&mut self, draft: &mut Draft, point: &Bucket) -> Result<()> {
        let prior = draft.as_ref().filter(|(_, last)| {
            last.last < point.last
                && last.last / 60_000 == point.last / 60_000
                && last.port == point.port
                && last.count < 20
        });
        let bucket = if let Some((_, last)) = prior {
            let mut bucket = last.clone();
            bucket.append(point);
            bucket
        } else {
            point.clone()
        };
        validate(&bucket, &mut HashSet::new())?;
        let data = serde_json::to_vec(&bucket).map_err(|_| HISTORY)?;
        if data.len() > LIMIT {
            return Err(HISTORY);
        }
        let diagnostics = encode_diagnostics(&bucket)?;
        let db = self.open(true)?.ok_or(HISTORY)?;
        let tx = db.transaction().map_err(|_| HISTORY)?;
        diagnostics_table(&tx, true)?;
        let id = if let Some((id, last)) = prior {
            // A v1 writer may have cleared, replaced or extended the same row.
            // A stale draft must not restore cleared data or overwrite its successor.
            let changed = tx
                .execute(
                    "UPDATE minutes SET at=?1,data=?2 WHERE id=?3 AND at=?4 AND data=?5
                     AND (SELECT data FROM minute_diagnostics WHERE minute_id=?3) IS ?6
                     AND NOT EXISTS(SELECT 1 FROM minute_diagnostics WHERE minute_id=?3 AND at<>?4)",
                    params![
                        bucket.last,
                        data,
                        id,
                        last.last,
                        serde_json::to_vec(last).map_err(|_| HISTORY)?,
                        encode_diagnostics(last)?
                    ],
                )
                .map_err(|_| HISTORY)?;
            if changed != 1 {
                return Err(INVALID);
            }
            *id
        } else {
            purge(&tx, point.last)?;
            make_room(&tx, 29_000)?;
            tx.execute(
                "INSERT INTO minutes(at,data) VALUES (?1,?2)",
                params![bucket.last, data],
            )
            .map_err(|_| HISTORY)?;
            tx.last_insert_rowid()
        };
        if let Some(extra) = diagnostics {
            tx.execute(
                "INSERT INTO minute_diagnostics(minute_id,at,data) VALUES (?1,?2,?3)",
                params![id, bucket.last, extra],
            )
            .map_err(|_| HISTORY)?;
        }
        tx.commit().map_err(|_| HISTORY)?;
        *draft = Some((id, bucket));
        Ok(())
    }

    pub fn read(&mut self, at: u64, query: Query) -> Result<Report> {
        self.read_report(at, Builder::new(at, query)?)
    }

    pub fn read_report(&mut self, at: u64, mut report: Builder) -> Result<Report> {
        let Some(db) = self.open(false)? else {
            return Ok(report.finish());
        };
        let tx = db.transaction().map_err(|_| HISTORY)?;
        let extended = diagnostics_table(&tx, false)?;
        purge(&tx, at)?;
        {
            let sql = if extended {
                HISTORY_QUERY
            } else {
                LEGACY_QUERY
            };
            let mut stmt = tx.prepare_cached(sql).map_err(|_| INVALID)?;
            let mut rows = if extended {
                stmt.query(params![report.since, at, LIMIT, DIAGNOSTIC_LIMIT])
            } else {
                stmt.query(params![report.since, at, LIMIT])
            }
            .map_err(|_| HISTORY)?;
            let mut count = 0;
            let mut checked = HashSet::new();
            while let Some(row) = rows.next().map_err(|_| INVALID)? {
                count += 1;
                if count > MAX_ROWS {
                    return Err(INVALID);
                }
                let bucket = decode(row)?;
                validate(&bucket, &mut checked)?;
                report.push(bucket);
            }
        }
        let cut: u64 = tx
            .query_row("SELECT cut FROM limits", [], |r| r.get(0))
            .map_err(|_| INVALID)?;
        tx.commit().map_err(|_| HISTORY)?;
        let since = report.since;
        let mut summary = report.finish();
        summary.truncated |= cut > 0 && cut >= since;
        Ok(summary)
    }

    pub fn clear(&mut self) -> Result<()> {
        if let Some(db) = self.open(false)? {
            let tx = db.transaction().map_err(|_| HISTORY)?;
            if diagnostics_table(&tx, false)? {
                tx.execute("DELETE FROM minute_diagnostics", [])
                    .map_err(|_| HISTORY)?;
            }
            tx.execute("DELETE FROM minutes", []).map_err(|_| HISTORY)?;
            tx.execute("UPDATE limits SET cut=0", [])
                .map_err(|_| HISTORY)?;
            tx.commit().map_err(|_| HISTORY)?;
            let _ = db.execute_batch("VACUUM");
        }
        Ok(())
    }
}

fn initialize(db: &Connection) -> Result<()> {
    db.busy_timeout(std::time::Duration::from_millis(300))
        .map_err(|_| HISTORY)?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON; PRAGMA cache_size=-1024;
        PRAGMA max_page_count=32768;",
    )
    .map_err(|_| HISTORY)?;
    let version = db
        .query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
        .map_err(|_| INVALID)?;
    if version == 0 {
        let count: u32 = db
            .query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get(0))
            .map_err(|_| INVALID)?;
        if count != 0 {
            return Err(INVALID);
        }
        db.execute_batch(
            "BEGIN IMMEDIATE;
            CREATE TABLE minutes (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, data BLOB NOT NULL);
            CREATE INDEX minutes_time ON minutes(at);
            CREATE TABLE limits(cut INTEGER NOT NULL);
            INSERT INTO limits VALUES(0);
            PRAGMA user_version=1; COMMIT;",
        )
        .map_err(|_| HISTORY)?;
    } else if version != 1 {
        return Err(INVALID);
    } else if diagnostics_table(db, false)? {
        // Do this full integrity check once per open, never per report.
        let orphaned: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM minute_diagnostics d
                 LEFT JOIN minutes m ON d.minute_id=m.id WHERE m.id IS NULL OR m.at<>d.at)",
                [],
                |r| r.get(0),
            )
            .map_err(|_| INVALID)?;
        if orphaned {
            return Err(INVALID);
        }
    }
    Ok(())
}

fn purge(db: &Connection, at: u64) -> Result<()> {
    let cutoff = at.saturating_sub(WEEK);
    // Probe the time index before acquiring a write lock. Small, repeated
    // reports should be read-only unless there is actually something to expire.
    let expired: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM minutes WHERE at < ?1)
             OR EXISTS(SELECT 1 FROM limits WHERE cut>0 AND cut<?1)",
            [cutoff],
            |r| r.get(0),
        )
        .map_err(|_| INVALID)?;
    if !expired {
        return Ok(());
    }
    db.execute("DELETE FROM minutes WHERE at < ?1", [cutoff])
        .map_err(|_| HISTORY)?;
    db.execute("UPDATE limits SET cut=0 WHERE cut>0 AND cut<?1", [cutoff])
        .map_err(|_| HISTORY)?;
    Ok(())
}

// Make room before the SQLite page limit, retaining headroom for the open
// minute to grow. Capacity pruning and insertion share the same transaction.
fn make_room(db: &Connection, pages: i64) -> Result<()> {
    loop {
        let used = db
            .query_row(
                "SELECT page_count - freelist_count FROM pragma_page_count, pragma_freelist_count",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map_err(|_| HISTORY)?;
        let count = db
            .query_row("SELECT count(*) FROM minutes", [], |r| r.get::<_, i64>(0))
            .map_err(|_| HISTORY)?;
        if used < pages && count < MAX_ROWS {
            return Ok(());
        }
        if count == 0 {
            return Err(HISTORY);
        }
        let limit = (count / 20).max(1);
        db.execute("UPDATE limits SET cut=max(cut, (SELECT max(at) FROM (SELECT at FROM minutes ORDER BY at,id LIMIT ?1)))",
            [limit]).map_err(|_| HISTORY)?;
        db.execute(
            "DELETE FROM minutes WHERE id IN (SELECT id FROM minutes ORDER BY at,id LIMIT ?1)",
            [limit],
        )
        .map_err(|_| HISTORY)?;
    }
}

#[test]
fn capacity_reclaims_oldest_pages_before_the_hard_limit() {
    let db = Connection::open_in_memory().unwrap();
    initialize(&db).unwrap();
    diagnostics_table(&db, true).unwrap();
    for stamp in 1..=10 {
        db.execute(
            "INSERT INTO minutes(at,data) VALUES (?1,zeroblob(16384))",
            [stamp],
        )
        .unwrap();
        db.execute(
            "INSERT INTO minute_diagnostics VALUES (?1,?1,zeroblob(8192))",
            [stamp],
        )
        .unwrap();
    }
    make_room(&db, 30).unwrap();
    let (first, last): (u64, u64) = db
        .query_row("SELECT MIN(at),MAX(at) FROM minutes", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert!(first > 1 && last == 10);
    let remaining: (u64, u64) = db
        .query_row("SELECT MIN(at),COUNT(*) FROM minute_diagnostics", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(remaining, (first, last - first + 1));
    assert_eq!(
        db.query_row("SELECT cut FROM limits", [], |r| r.get::<_, u64>(0))
            .unwrap(),
        first - 1
    );
}

#[cfg(test)]
mod tests;
