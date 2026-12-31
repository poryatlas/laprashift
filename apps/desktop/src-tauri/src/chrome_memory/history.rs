//! The live panel never starts this recorder. Only four aggregate fields reach
//! disk. A session marker stays in memory and is never reused after a pause.
use super::Sample;
use crate::tray;
use rusqlite::{params, Connection, OpenFlags};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, WebviewWindow};

type Result<T> = std::result::Result<T, &'static str>;
const STORAGE: &str = "storage";
const HOUR: u64 = 3_600_000;
const WEEK: u64 = 168 * HOUR;
const PERIOD: Duration = Duration::from_secs(60);
const LIMIT: usize = 10_081;
const FORMAT: i64 = 0x4c53434d;

#[derive(serde::Serialize, Debug)]
pub(crate) struct View {
    running: bool,
    failed: bool,
    points: Vec<Point>,
}
#[derive(serde::Serialize, Debug, PartialEq)]
struct Point {
    at: u64,
    bytes: Option<u64>,
    processes: usize,
    gap: bool,
}
#[derive(Clone)]
struct Service(Arc<Mutex<State>>);
struct State {
    path: Option<PathBuf>,
    generation: u64,
    cancel: Option<mpsc::Sender<()>>,
    previous: Option<(u64, String)>,
    failed: bool,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(crate) fn install(app: &tauri::App, hidden: bool) {
    let path = (!hidden)
        .then(|| {
            app.path()
                .app_local_data_dir()
                .ok()
                .map(|dir| dir.join("chrome-memory-v1.sqlite3"))
        })
        .flatten();
    let service = Service::new(path);
    if !hidden {
        let archive = service.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if let Ok(state) = archive.lock() {
                let _ = state.prune(now());
            }
        });
    }
    app.manage(service);
}
pub(crate) fn running(app: &AppHandle) -> bool {
    app.try_state::<Service>()
        .is_some_and(|s| s.0.lock().is_ok_and(|state| state.cancel.is_some()))
}
pub(crate) fn stop(app: &AppHandle) {
    if let Some(s) = app.try_state::<Service>() {
        if let Ok(mut state) = s.0.lock() {
            state.stop();
        }
    }
}

impl State {
    fn open(&self, create: bool) -> Result<Option<Connection>> {
        let Some(path) = self.path.as_ref() else {
            return if create { Err(STORAGE) } else { Ok(None) };
        };
        let exists = path.try_exists().map_err(|_| STORAGE)?;
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        if !exists {
            if !create {
                return Ok(None);
            }
            std::fs::create_dir_all(path.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        let mut db = Connection::open_with_flags(path, flags).map_err(|_| STORAGE)?;
        db.busy_timeout(Duration::from_millis(120))
            .map_err(|_| STORAGE)?;
        db.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON; PRAGMA cache_size=-256;",
        )
        .map_err(|_| STORAGE)?;
        let tag: i64 = db
            .pragma_query_value(None, "application_id", |r| r.get(0))
            .map_err(|_| STORAGE)?;
        let version: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(|_| STORAGE)?;
        if tag == 0 && version == 0 && create {
            let tx = db.transaction().map_err(|_| STORAGE)?;
            if tx
                .query_row("SELECT count(*) FROM sqlite_schema", [], |r| {
                    r.get::<_, i64>(0)
                })
                .map_err(|_| STORAGE)?
                != 0
            {
                return Err(STORAGE);
            }
            tx.pragma_update(None, "application_id", FORMAT)
                .map_err(|_| STORAGE)?;
            tx.execute_batch(
                "CREATE TABLE samples(at INTEGER PRIMARY KEY, bytes INTEGER,
                 processes INTEGER NOT NULL, gap INTEGER NOT NULL);
                 PRAGMA user_version=1;",
            )
            .map_err(|_| STORAGE)?;
            tx.commit().map_err(|_| STORAGE)?;
        } else if tag != FORMAT || version != 1 {
            return Err(STORAGE);
        }
        Ok(Some(db))
    }
    fn prune(&self, at: u64) -> Result<Option<Connection>> {
        let db = self.open(false)?;
        if let Some(conn) = &db {
            conn.execute(
                "DELETE FROM samples WHERE at < ?1",
                [at.saturating_sub(WEEK)],
            )
            .map_err(|_| STORAGE)?;
        }
        Ok(db)
    }
    fn view(&self, hours: u32, at: u64) -> Result<View> {
        if !matches!(hours, 1 | 6 | 24 | 168) {
            return Err("invalid");
        }
        let mut points = Vec::new();
        if let Some(db) = self.prune(at)? {
            let mut stmt = db
                .prepare(
                    "SELECT at,bytes,processes,gap FROM samples
                 WHERE at BETWEEN ?1 AND ?2 ORDER BY at DESC LIMIT ?3",
                )
                .map_err(|_| STORAGE)?;
            let rows = stmt
                .query_map(
                    params![at.saturating_sub(u64::from(hours) * HOUR), at, LIMIT],
                    |r| {
                        Ok(Point {
                            at: r.get(0)?,
                            bytes: r.get(1)?,
                            processes: r.get(2)?,
                            gap: r.get(3)?,
                        })
                    },
                )
                .map_err(|_| STORAGE)?;
            for row in rows {
                let point = row.map_err(|_| STORAGE)?;
                if point.bytes.is_some_and(|n| n > 9_007_199_254_740_991)
                    || point.processes > u32::MAX as usize
                {
                    return Err(STORAGE);
                }
                points.push(point);
            }
            points.reverse();
            if let Some(first) = points.first_mut() {
                first.gap = true;
            }
        }
        Ok(View {
            running: self.cancel.is_some(),
            failed: self.failed,
            points,
        })
    }
    fn clear(&mut self) -> Result<()> {
        if self.cancel.is_some() {
            return Err("busy");
        }
        if let Some(db) = self.open(false)? {
            db.execute("DELETE FROM samples", []).map_err(|_| STORAGE)?;
        }
        self.previous = None;
        self.failed = false;
        Ok(())
    }
    fn stop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
        self.previous = None;
    }
    fn append(&mut self, observation: Option<Sample>, at: u64) -> Result<()> {
        // Missing or partial observations break the baseline in both directions.
        let processes = observation.as_ref().map_or(0, |s| s.processes);
        let complete = observation.filter(|s| {
            s.unverified == 0
                && s.processes > 0
                && !s.session.is_empty()
                && s.private_working_set.is_some()
        });
        let gap = !matches!((&self.previous,&complete),(Some((ts,id)),Some(s)) if
            &s.session==id && at>*ts && at-*ts<=90_000);
        let mut db = self.open(true)?.ok_or(STORAGE)?;
        let tx = db.transaction().map_err(|_| STORAGE)?;
        tx.execute(
            "DELETE FROM samples WHERE at < ?1 OR at >= ?2",
            params![at.saturating_sub(WEEK), at],
        )
        .map_err(|_| STORAGE)?;
        tx.execute(
            "INSERT INTO samples(at,bytes,processes,gap) VALUES(?1,?2,?3,?4)",
            params![
                at,
                complete.as_ref().and_then(|s| s.private_working_set),
                processes,
                gap
            ],
        )
        .map_err(|_| STORAGE)?;
        tx.execute(
            "DELETE FROM samples WHERE at <=
             (SELECT at FROM samples ORDER BY at DESC LIMIT 1 OFFSET ?1)",
            [LIMIT],
        )
        .map_err(|_| STORAGE)?;
        tx.commit().map_err(|_| STORAGE)?;
        self.previous = complete.map(|s| (at, s.session));
        Ok(())
    }
}
impl Service {
    fn new(path: Option<PathBuf>) -> Self {
        Self(Arc::new(Mutex::new(State {
            path,
            cancel: None,
            generation: 0,
            previous: None,
            failed: false,
        })))
    }
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        self.0.lock().map_err(|_| "failed")
    }
    fn begin(
        &self,
        read: impl Fn() -> Option<Sample> + Send + 'static,
        failed: impl FnOnce() + Send + 'static,
    ) -> Result<()> {
        let mut state = self.lock()?;
        if state.cancel.is_some() {
            return Err("busy");
        }
        state.open(true)?;
        state.generation = state.generation.checked_add(1).ok_or("failed")?;
        let epoch = state.generation;
        let owner = Arc::downgrade(&self.0);
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("chrome-memory".into())
            .spawn(move || loop {
                let Some(inner) = owner.upgrade() else { return };
                let active = || {
                    inner
                        .lock()
                        .is_ok_and(|s| s.generation == epoch && s.cancel.is_some())
                };
                if !active() {
                    return;
                }
                let sample = read();
                let at = sample.as_ref().map_or_else(now, |s| s.at);
                {
                    let Ok(mut state) = inner.lock() else { return };
                    if state.generation != epoch || state.cancel.is_none() {
                        return;
                    }
                    if state.append(sample, at).is_err() {
                        state.failed = true;
                        state.stop();
                        drop(state);
                        failed();
                        return;
                    }
                }
                drop(inner);
                if !matches!(
                    rx.recv_timeout(PERIOD),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    return;
                }
            })
            .map_err(|_| "failed")?;
        state.cancel = Some(tx);
        state.failed = false;
        state.previous = None;
        Ok(())
    }
}
fn visible(window: &WebviewWindow) -> bool {
    window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true)
}
#[tauri::command]
pub(crate) async fn chrome_history(window: WebviewWindow, hours: u32) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        if !visible(&window) {
            return Err("hidden");
        }
        let result = window.state::<Service>().lock()?.view(hours, now());
        if !visible(&window) {
            return Err("hidden");
        }
        result
    })
    .await
    .map_err(|_| "failed")?
}
#[tauri::command]
pub(crate) async fn chrome_history_control(window: WebviewWindow, operation: String) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || control(window, operation))
        .await
        .map_err(|_| "failed")?
}
fn control(window: WebviewWindow, operation: String) -> Result<()> {
    let app = window.app_handle();
    if !visible(&window) {
        return Err("hidden");
    }
    let service = window.state::<Service>();
    if operation == "stop" {
        service.lock()?.stop();
    } else {
        let gate = window.state::<crate::launch::batch::Gate>();
        let _guard = gate.acquire()?;
        let msg = match operation.as_str() {
            "start" => concat!(
                "每分钟在本机记录一次 Chrome 整体专用工作集和进程数？\n\n",
                "启动桌面端、查看或写入历史时清理 7 天前的记录。不会保存网页标题、地址或账号。",
                "收起后继续记录，可从托盘停止，退出后下次不自动开启。"
            ),
            "clear" => {
                "清空全部 Chrome 内存历史？其他应用的设置和诊断记录不会受影响。此操作无法撤销。"
            }
            _ => return Err("invalid"),
        };
        if service.lock()?.cancel.is_some() {
            return Err("busy");
        }
        if !tray::confirm(&window, "LapraShift · Chrome 长期分析", msg) {
            return Err("cancelled");
        }
        if !visible(&window) {
            return Err("hidden");
        }
        if operation == "clear" {
            service.lock()?.clear()?
        } else {
            let handle = app.clone();
            service.begin(
                || super::sample(|| true).ok(),
                move || tray::chrome_history_changed(&handle),
            )?;
        }
    }
    tray::chrome_history_changed(app);
    Ok(())
}

#[cfg(test)]
mod tests;
