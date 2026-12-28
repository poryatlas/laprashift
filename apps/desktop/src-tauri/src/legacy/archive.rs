//! Two independently replaceable snapshots. A single transaction replaces the
//! entire selected category, so overlapping imports can never accumulate.
use super::summary::{Report, Stats};
use super::{Kind, Result, STORAGE};
use rusqlite::{params, Connection, OpenFlags};
use std::path::Path;

fn open(path: &Path, create: bool) -> Result<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NOFOLLOW
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if create {
        std::fs::create_dir_all(path.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let db = Connection::open_with_flags(path, flags).map_err(|_| STORAGE)?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON; PRAGMA max_page_count=1024;",
    )
    .map_err(|_| STORAGE)?;
    let version: u32 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|_| STORAGE)?;
    let empty: bool = db
        .query_row("SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
            r.get(0)
        })
        .map_err(|_| STORAGE)?;
    if version == 0 && empty && create {
        db.execute_batch(
            "BEGIN IMMEDIATE;
            CREATE TABLE legacy(kind TEXT PRIMARY KEY NOT NULL,days BLOB NOT NULL);
            PRAGMA user_version=1; COMMIT;",
        )
        .map_err(|_| STORAGE)?;
    } else if version != 1 {
        return Err(STORAGE);
    }
    Ok(db)
}

pub(super) fn read(path: &Path) -> Result<Vec<Report>> {
    if !path.try_exists().map_err(|_| STORAGE)? {
        return Ok(Vec::new());
    }
    let db = open(path, false)?;
    let mut stmt = db
        .prepare("SELECT kind,days FROM legacy ORDER BY kind LIMIT 3")
        .map_err(|_| STORAGE)?;
    let mut rows = stmt.query([]).map_err(|_| STORAGE)?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next().map_err(|_| STORAGE)? {
        let name: String = row.get(0).map_err(|_| STORAGE)?;
        let kind = [Kind::Monitor, Kind::Quality]
            .into_iter()
            .find(|k| k.filename() == name)
            .ok_or(STORAGE)?;
        let bytes = row
            .get_ref(1)
            .map_err(|_| STORAGE)?
            .as_blob()
            .map_err(|_| STORAGE)?;
        if bytes.len() > 256 * 1024 || entries.iter().any(|r: &Report| r.kind == kind) {
            return Err(STORAGE);
        }
        let days: Vec<Stats> = serde_json::from_slice(bytes).map_err(|_| STORAGE)?;
        entries.push(Report::new(kind, days).map_err(|_| STORAGE)?);
    }
    Ok(entries)
}

pub(super) fn write(path: &Path, kind: Kind, report: Option<&Report>) -> Result<()> {
    let mut db = open(path, report.is_some())?;
    let tx = db.transaction().map_err(|_| STORAGE)?;
    if let Some(report) = report {
        let bytes = serde_json::to_vec(&report.days).map_err(|_| STORAGE)?;
        tx.execute(
            "INSERT OR REPLACE INTO legacy(kind,days) VALUES (?1,?2)",
            params![kind.filename(), bytes],
        )
        .map_err(|_| STORAGE)?;
    } else if tx
        .execute("DELETE FROM legacy WHERE kind=?1", [kind.filename()])
        .map_err(|_| STORAGE)?
        != 1
    {
        return Err(STORAGE);
    }
    tx.commit().map_err(|_| STORAGE)
}
