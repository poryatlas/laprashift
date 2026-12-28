//! Read only fixed numeric fields. Source timestamps are Unix seconds. The
//! original recorder grouped applications 0, 1, 2 as T3, Discord and Codex.
use super::{Kind, Result, INVALID, LIMIT};
use rusqlite::{config::DbConfig, ffi, Connection, OpenFlags, Row};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

const DAY: u64 = 86_400;
const MAX_ROWS: u32 = 10_000_000;
const MAX_DAYS: usize = 366;
const MAX_BYTES: u64 = (1 << 53) - 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bytes {
    up: u64,
    down: u64,
}

impl Bytes {
    fn add(&mut self, b: Self) -> Result<()> {
        self.up = self.up.checked_add(b.up).ok_or(LIMIT)?;
        self.down = self.down.checked_add(b.down).ok_or(LIMIT)?;
        if self.up.saturating_add(self.down) > MAX_BYTES {
            return Err(LIMIT);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stats {
    pub first: u64,
    pub last: u64,
    pub rows: u32,
    pub missing: u32,
    pub baseline: u32,
    pub valid: u32,
    pub probes: u32,
    pub success: u32,
    core: Option<Bytes>,
    apps: [Option<Bytes>; 3],
}

impl Stats {
    fn extend(&mut self, first: u64, last: u64, rows: u32) -> Result<()> {
        if first > last || last >= 253_402_300_800 || rows == 0 {
            return Err(INVALID);
        }
        if rows > MAX_ROWS - self.rows {
            return Err(LIMIT);
        }
        if self.rows == 0 || first < self.first {
            self.first = first;
        }
        self.last = self.last.max(last);
        self.rows += rows;
        Ok(())
    }

    fn monitor(&mut self, row: &Row<'_>) -> Result<()> {
        let app: usize = row.get(1).map_err(|_| INVALID)?;
        let node: bool = row.get(2).map_err(|_| INVALID)?;
        let bytes = Bytes {
            up: row.get(3).map_err(|_| INVALID)?,
            down: row.get(4).map_err(|_| INVALID)?,
        };
        let state: Option<i32> = row.get(5).map_err(|_| INVALID)?;
        match (app, state) {
            (3, Some(1)) => {
                self.valid += 1;
                self.core.get_or_insert_default().add(bytes)?;
            }
            (3, Some(-1) | None) => self.missing += 1,
            (3, Some(0)) => self.baseline += 1,
            // NULL node denotes a resource observation, not a traffic sample.
            (0..=2, None) if node => self.apps[app].get_or_insert_default().add(bytes)?,
            (0..=2, None) => (),
            _ => return Err(INVALID),
        }
        Ok(())
    }

    fn quality(&mut self, row: &Row<'_>) -> Result<()> {
        let code: i32 = row.get(1).map_err(|_| INVALID)?;
        let flags: u32 = row.get(2).map_err(|_| INVALID)?;
        if !(-1..=7).contains(&code) {
            return Err(INVALID);
        }
        // -1 is an event, not a failed probe. A gap can also accompany an
        // actual result. Count records flagged Gap or Missing only once.
        self.probes += u32::from(code >= 0);
        self.success += u32::from(code == 0);
        self.missing += u32::from(flags & (256 | 2048) != 0);
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Report {
    pub kind: Kind,
    pub(super) total: Stats,
    pub(super) days: Vec<Stats>,
}

impl Report {
    // Derive totals from the stored days, including on every reopen. A
    // malformed saved row must never appear as a partial or rounded result.
    pub(super) fn new(kind: Kind, days: Vec<Stats>) -> Result<Self> {
        if days.is_empty() {
            return Err("legacy_empty");
        }
        if days.len() > MAX_DAYS {
            return Err(LIMIT);
        }
        let mut total = Stats::default();
        for day in &days {
            if day.first / DAY != day.last / DAY
                || (total.rows != 0 && day.first / DAY <= total.last / DAY)
                || day.missing > day.rows
                || day.probes > day.rows
                || day.success > day.probes
                || (day.valid > 0) != day.core.is_some()
                || (kind == Kind::Monitor
                    && (day.probes != 0
                        || day
                            .valid
                            .saturating_add(day.missing)
                            .saturating_add(day.baseline)
                            > day.rows))
                || (kind == Kind::Quality
                    && (day.baseline != 0
                        || day.valid != 0
                        || day.apps.iter().any(Option::is_some)))
            {
                return Err(INVALID);
            }
            total.extend(day.first, day.last, day.rows)?;
            total.valid += day.valid;
            total.missing += day.missing;
            total.baseline += day.baseline;
            total.probes += day.probes;
            total.success += day.success;
            if let Some(b) = day.core {
                total.core.get_or_insert_default().add(b)?;
            }
            for (target, source) in total.apps.iter_mut().zip(day.apps) {
                if let Some(b) = source {
                    target.get_or_insert_default().add(b)?;
                }
            }
        }
        let mut combined = Bytes::default();
        for bytes in total.apps.iter().flatten() {
            combined.add(*bytes)?;
        }
        Ok(Self { kind, total, days })
    }
}

fn schema(db: &Connection, kind: Kind) -> rusqlite::Result<bool> {
    let (table, columns) = match kind {
        Kind::Monitor => (
            "samples",
            "ts,app,node,sent,received,latency,lagtime,cpu,memory,connections,processes,mode,state",
        ),
        Kind::Quality => (
            "quality",
            "ts,code,ms,http,links,age,rebuilds,flags,failures,timeouts",
        ),
    };
    // quality.sqlite3 normally also contains the common, empty samples table.
    let ordinary: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_list WHERE schema='main' AND name=?1 AND type='table')
         AND NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE type NOT IN ('table','index'))
         AND NOT EXISTS(SELECT 1 FROM pragma_table_list WHERE schema='main' AND type!='table')",
        [table],
        |row| row.get(0),
    )?;
    if !ordinary {
        return Ok(false);
    }
    let mut stmt =
        db.prepare("SELECT name,upper(type),hidden FROM pragma_table_xinfo(?1) ORDER BY cid")?;
    let mut rows = stmt.query([table])?;
    for column in columns.split(',') {
        let Some(row) = rows.next()? else {
            return Ok(false);
        };
        let expected = match column {
            "node" => "TEXT",
            "cpu" => "REAL",
            _ => "INTEGER",
        };
        if row.get::<_, String>(0)? != column
            || row.get::<_, String>(1)? != expected
            || row.get::<_, i32>(2)? != 0
        {
            return Ok(false);
        }
    }
    Ok(rows.next()?.is_none())
}

pub(super) fn read(copy: &Path, kind: Kind) -> Result<Report> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NOFOLLOW
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(copy, flags).map_err(|_| INVALID)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
        .map_err(|_| INVALID)?;
    // The old format has small fixed-width records and short node names.
    // Restrict individual values before inspecting even the schema. This
    // connection is exclusively owned here and has no active statements.
    unsafe {
        ffi::sqlite3_limit(db.handle(), ffi::SQLITE_LIMIT_LENGTH, 1024 * 1024);
        ffi::sqlite3_limit(db.handle(), ffi::SQLITE_LIMIT_COLUMN, 64);
        ffi::sqlite3_limit(db.handle(), ffi::SQLITE_LIMIT_EXPR_DEPTH, 64);
    }
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;
         PRAGMA cache_size=-2048; PRAGMA temp_store=MEMORY;",
    )
    .map_err(|_| INVALID)?;
    if !schema(&db, kind).map_err(|_| INVALID)?
        || db
            .query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0))
            .map_err(|_| INVALID)?
            != "ok"
    {
        return Err(INVALID);
    }
    let query = match kind {
        Kind::Monitor => {
            "SELECT ts,app,node IS NOT NULL,sent,received,state,
            (node IS NULL OR typeof(node)='text') AND (app<>3 OR node IS '')
            FROM samples NOT INDEXED"
        }
        Kind::Quality => {
            "SELECT ts,code,flags,ms>=-1 AND http>=0 AND links>=-1 AND age>=-1
            AND rebuilds>=0 AND failures>=0 AND timeouts>=0 FROM quality NOT INDEXED"
        }
    };
    let mut stmt = db.prepare(query).map_err(|_| INVALID)?;
    let mut rows = stmt.query([]).map_err(|_| INVALID)?;
    let mut days = BTreeMap::<u64, Stats>::new();
    let mut count = 0;
    while let Some(row) = rows.next().map_err(|_| INVALID)? {
        count += 1;
        if count > MAX_ROWS {
            return Err(LIMIT);
        }
        let ts: u64 = row.get(0).map_err(|_| INVALID)?;
        let stats = days.entry(ts / DAY).or_default();
        stats.extend(ts, ts, 1)?;
        if !row
            .get::<_, bool>(row.as_ref().column_count() - 1)
            .map_err(|_| INVALID)?
        {
            return Err(INVALID);
        }
        match kind {
            Kind::Monitor => stats.monitor(row)?,
            Kind::Quality => stats.quality(row)?,
        }
        if days.len() > MAX_DAYS {
            return Err(LIMIT);
        }
    }
    Report::new(kind, days.into_values().collect())
}
