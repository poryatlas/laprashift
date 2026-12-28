//! Quality results only. Launch and resource histories have different lifetimes.
use super::{Probe, Result, STORAGE};
use rusqlite::{params, Connection, OpenFlags};
use std::path::PathBuf;
use std::time::Duration;

const WEEK: u64 = 7 * 86_400_000;
const LIMIT: usize = 22_000; // 20,160 probes at the shortest continuous interval.
const INVALID: &str = "journal_damaged";

pub(super) struct Archive {
    path: Option<PathBuf>,
    db: Option<Connection>,
}

impl Archive {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self { path, db: None }
    }

    fn open(&mut self, create: bool) -> Result<Option<&mut Connection>> {
        if self.db.is_none() {
            let Some(path) = &self.path else {
                return Err(STORAGE);
            };
            let exists = path.try_exists().map_err(|_| STORAGE)?;
            if !exists && !create {
                return Ok(None);
            }
            let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW
                | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            if create {
                if !exists {
                    std::fs::create_dir_all(path.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
                }
                flags |= OpenFlags::SQLITE_OPEN_CREATE;
            }
            let db = Connection::open_with_flags(path, flags).map_err(|_| STORAGE)?;
            db.busy_timeout(Duration::from_millis(100))
                .map_err(|_| STORAGE)?;
            db.execute_batch(
                "PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON;
                PRAGMA cache_size=-512; PRAGMA max_page_count=8192;",
            )
            .map_err(|_| STORAGE)?;
            let version: u32 = db
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .map_err(|_| INVALID)?;
            if version == 0 && create {
                let count: u32 = db
                    .query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
                    .map_err(|_| INVALID)?;
                if count != 0 {
                    return Err(INVALID);
                }
                db.execute_batch("BEGIN IMMEDIATE;
                    CREATE TABLE probes(id INTEGER PRIMARY KEY,at INTEGER NOT NULL,data BLOB NOT NULL);
                    CREATE INDEX probe_time ON probes(at);
                    CREATE TABLE limits(cut INTEGER NOT NULL);
                    INSERT INTO limits VALUES (0);
                    PRAGMA user_version=1; COMMIT;").map_err(|_|STORAGE)?;
            } else if version != 1 {
                return Err(INVALID);
            }
            self.db = Some(db);
        }
        Ok(self.db.as_mut())
    }

    pub fn write(&mut self, p: &Probe) -> Result<()> {
        if !p.valid() {
            return Err(INVALID);
        }
        let bytes = serde_json::to_vec(p).map_err(|_| STORAGE)?;
        let db = self.open(true)?.ok_or(STORAGE)?;
        let tx = db.transaction().map_err(|_| STORAGE)?;
        purge(&tx, p.at)?;
        tx.execute(
            "INSERT INTO probes(at,data) VALUES(?1,?2)",
            params![p.at, bytes],
        )
        .map_err(|_| STORAGE)?;
        let count: usize = tx
            .query_row("SELECT count(*) FROM probes", [], |r| r.get(0))
            .map_err(|_| STORAGE)?;
        if count > LIMIT {
            tx.execute(
                "UPDATE limits SET cut=max(cut,(SELECT max(at) FROM
                (SELECT at FROM probes ORDER BY at,id LIMIT 512)))",
                [],
            )
            .map_err(|_| STORAGE)?;
            tx.execute(
                "DELETE FROM probes WHERE id IN
                (SELECT id FROM probes ORDER BY at,id LIMIT 512)",
                [],
            )
            .map_err(|_| STORAGE)?;
        }
        tx.commit().map_err(|_| STORAGE)
    }

    pub fn read(&mut self, since: u64, now: u64) -> Result<(Vec<Probe>, bool)> {
        let Some(db) = self.open(false)? else {
            return Ok(Default::default());
        };
        let tx = db.transaction().map_err(|_| STORAGE)?;
        purge(&tx, now)?;
        let cut: u64 = tx
            .query_row("SELECT cut FROM limits", [], |r| r.get(0))
            .map_err(|_| INVALID)?;
        let mut points = Vec::new();
        {
            let mut stmt = tx
                .prepare_cached(
                    "SELECT at,CASE WHEN length(data)<=1024 THEN data END FROM probes
                WHERE at BETWEEN ?1 AND ?2 ORDER BY at,id",
                )
                .map_err(|_| INVALID)?;
            let mut rows = stmt.query(params![since, now]).map_err(|_| STORAGE)?;
            while let Some(row) = rows.next().map_err(|_| INVALID)? {
                let at: u64 = row.get(0).map_err(|_| INVALID)?;
                let bytes = row
                    .get_ref(1)
                    .ok()
                    .and_then(|v| v.as_blob().ok())
                    .ok_or(INVALID)?;
                let p: Probe = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
                if points.len() >= LIMIT || p.at != at || !p.valid() {
                    return Err(INVALID);
                }
                points.push(p);
            }
        }
        tx.commit().map_err(|_| STORAGE)?;
        Ok((points, cut > 0 && cut >= since))
    }

    pub fn clear(&mut self) -> Result<()> {
        if let Some(db) = self.open(false)? {
            let tx = db.transaction().map_err(|_| STORAGE)?;
            tx.execute("DELETE FROM probes", []).map_err(|_| STORAGE)?;
            tx.execute("UPDATE limits SET cut=0", [])
                .map_err(|_| STORAGE)?;
            tx.commit().map_err(|_| STORAGE)?;
        }
        Ok(())
    }
}

fn purge(db: &Connection, at: u64) -> Result<()> {
    let cutoff = at.saturating_sub(WEEK);
    let expired: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM probes WHERE at<?1)
        OR EXISTS(SELECT 1 FROM limits WHERE cut>0 AND cut<?1)",
            [cutoff],
            |r| r.get(0),
        )
        .map_err(|_| INVALID)?;
    if expired {
        db.execute("DELETE FROM probes WHERE at<?1", [cutoff])
            .map_err(|_| STORAGE)?;
        db.execute("UPDATE limits SET cut=0 WHERE cut<?1", [cutoff])
            .map_err(|_| STORAGE)?;
    }
    Ok(())
}
