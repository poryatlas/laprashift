//! Unified read model. Only explicitly archived quality probes go to this DB.
//! Launch and exit attempts are bounded in memory. Flows stay in their own store.
mod report;
mod store;
#[cfg(test)]
mod tests;

use crate::{
    launch::{self, batch::Action},
    quality::{self, Target},
    traffic, tray,
};
use report::View;
pub(crate) use report::{Entry, Flows, Level, Source};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Manager, WebviewWindow};

type Result<T> = std::result::Result<T, &'static str>;
const STORAGE: &str = "journal_storage";
const CHANGED: &str = "journal_changed";
const EXPORT: &str = "journal_export";
pub(crate) const MAX_EVENTS: usize = 300;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Failure {
    Missing,
    Closed,
    LocalTimeout,
    Timeout,
    Tls,
    Connect,
    Http,
    Request,
}

impl From<&str> for Failure {
    fn from(code: &str) -> Self {
        match code {
            "missing" | "probe_unavailable" => Self::Missing,
            "port_closed" => Self::Closed,
            "port_timeout" => Self::LocalTimeout,
            "timeout" => Self::Timeout,
            "tls" => Self::Tls,
            "proxy_connect" => Self::Connect,
            "http_status" | "unexpected_status" => Self::Http,
            _ => Self::Request,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Probe {
    pub at: u64,
    pub port: u16,
    pub target: Target,
    pub ms: Option<f64>,
    pub status: Option<u16>,
    pub failure: Option<Failure>,
    pub first: bool,
    pub gap: bool,
    pub alert: bool,
    pub recovery: bool,
}

impl Probe {
    fn valid(&self) -> bool {
        self.at > 0
            && self.port != 0
            && self
                .ms
                .is_none_or(|v| v.is_finite() && (0.0..=86_400_000.0).contains(&v))
            && (self.failure.is_some() || self.ms.is_some())
            && self
                .status
                .is_none_or(|s| self.target != Target::Local && (100..600).contains(&s))
            && (!self.alert || self.failure.is_some_and(|f| f != Failure::Missing))
            && (!self.recovery || self.failure.is_none())
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

struct State {
    archive: store::Archive,
    launches: VecDeque<Entry>,
    dropped: u64,
    revision: u64,
    epoch: u64,
    serial: u64,
    previews: VecDeque<(u64, String)>,
}

impl State {
    fn invalidate(&mut self) {
        self.epoch += 1;
        self.previews.clear();
    }
    fn preview(&mut self, epoch: u64, text: String) -> Result<u64> {
        if self.epoch != epoch {
            return Err(CHANGED);
        }
        self.serial += 1;
        if self.previews.len() >= 16 {
            self.previews.pop_front();
        }
        self.previews.push_back((self.serial, text));
        Ok(self.serial)
    }
    fn clear(&mut self, revision: u64) -> Result<()> {
        if self.revision != revision {
            return Err(CHANGED);
        }
        self.archive.clear()?;
        self.launches.clear();
        self.dropped = 0;
        self.revision += 1;
        self.invalidate();
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Journal {
    root: Option<PathBuf>,
    state: Arc<Mutex<State>>,
}

pub(crate) fn install(app: &tauri::App, hidden: bool) {
    let root = if hidden {
        None
    } else {
        app.path().app_local_data_dir().ok()
    };
    let journal = Journal::new(root);
    app.manage(quality::Service::with_journal(journal.clone()));
    app.manage(journal);
}

impl Journal {
    #[cfg(feature = "native-smoke")]
    pub(crate) fn perf_archive(&self) -> impl FnOnce() -> usize {
        let read = self.perf_probes();
        move || {
            let points = read();
            assert!(points
                .iter()
                .all(|point| point.failure.is_none() && !point.gap));
            points.len()
        }
    }

    #[cfg(feature = "native-smoke")]
    pub(crate) fn perf_probes(&self) -> impl FnOnce() -> Vec<Probe> {
        // Only the hidden fixture has no user path. Use a new file inside
        // the sampler-owned profile, never the desktop archive.
        assert!(self.root.is_none());
        let folder = PathBuf::from(std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").unwrap());
        let path = folder.join("perf-quality.sqlite3");
        std::fs::File::create_new(&path).expect("expected a fresh performance profile");
        self.lock().unwrap().archive = store::Archive::new(Some(path.clone()));
        move || {
            let (points, truncated) = store::Archive::new(Some(path)).read(0, now()).unwrap();
            assert!(!truncated && !points.is_empty());
            points
        }
    }

    fn new(root: Option<PathBuf>) -> Self {
        let archive =
            store::Archive::new(root.as_ref().map(|path| path.join("quality-v1.sqlite3")));
        Self {
            root,
            state: Arc::new(Mutex::new(State {
                archive,
                launches: VecDeque::new(),
                dropped: 0,
                revision: 0,
                epoch: 0,
                serial: 0,
                previews: VecDeque::new(),
            })),
        }
    }
    fn lock(&self) -> Result<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| STORAGE)
    }
    pub(crate) fn invalidate(&self) {
        if let Ok(mut state) = self.lock() {
            state.invalidate();
        }
    }
    pub(crate) fn record(&self, point: &Probe) -> Result<()> {
        let mut state = self.lock()?;
        state.archive.write(point)?;
        state.revision += 1;
        Ok(())
    }
    pub(crate) fn recent(&self) -> Vec<String> {
        self.state
            .try_lock()
            .map(|s| {
                s.launches
                    .iter()
                    .rev()
                    .filter(|e| e.source == Source::Launch)
                    .filter_map(|e| e.app.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
    pub(crate) fn launch(
        &self,
        app: Option<String>,
        port: Option<u16>,
        action: Action,
        skydive: bool,
        status: &str,
        error: Option<&str>,
    ) {
        // Logging is never a precondition for starting an application.
        if let Ok(mut s) = self.lock() {
            if s.launches.len() == MAX_EVENTS {
                if let Some(old) = s.launches.pop_front() {
                    s.dropped = s.dropped.max(old.at);
                }
            }
            s.launches.push_back(Entry::launch(
                now(),
                app,
                port,
                action,
                skydive,
                status,
                error,
            ));
            s.revision += 1;
        }
    }
    fn export(&self, token: u64) -> Result<String> {
        // Validate and copy the exact preview before starting file I/O.
        // A slow sync must not block unrelated recording or status reads.
        let text = self
            .lock()?
            .previews
            .iter()
            .find(|(id, _)| *id == token)
            .ok_or(CHANGED)?
            .1
            .clone();
        let root = self.root.as_deref().ok_or(EXPORT)?;
        write_report(root, &text, now(), token)
    }
}

// The WebView only supplies a short-lived snapshot id. It cannot supply file
// contents, a directory, a filename or an overwrite option.
fn write_report(root: &Path, text: &str, at: u64, token: u64) -> Result<String> {
    let folder = root.join("Reports");
    std::fs::create_dir_all(&folder).map_err(|_| EXPORT)?;
    let metadata = std::fs::symlink_metadata(&folder).map_err(|_| EXPORT)?;
    use std::os::windows::fs::MetadataExt;
    if !metadata.is_dir()
        || metadata.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
    {
        return Err(EXPORT);
    }
    let path = folder.join(format!("LapraShift-{at}-{token}.txt"));
    let mut file = std::fs::File::create_new(&path).map_err(|_| EXPORT)?;
    if file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
        .is_err()
    {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(EXPORT);
    }
    Ok(path.to_string_lossy().into_owned())
}

fn visible(window: &WebviewWindow) -> Result<()> {
    if window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true) {
        Ok(())
    } else {
        Err("hidden")
    }
}

impl Journal {
    fn collect(&self, at: u64, hours: u32, recent: quality::Recent) -> Result<(View, Vec<Probe>)> {
        let since = (at / 60_000 * 60_000 + 60_000).saturating_sub(u64::from(hours) * 3_600_000);
        let mut view = View::new(at);
        let mut probes = {
            let mut s = self.lock()?;
            view.revision = s.revision;
            view.truncated = s.dropped >= since && s.dropped != 0;
            view.events.extend(
                s.launches
                    .iter()
                    .filter(|e| (since..=at).contains(&e.at))
                    .rev()
                    .cloned(),
            );
            match s.archive.read(since, at) {
                Ok((list, cut)) => {
                    view.truncated |= cut;
                    if cut {
                        view.issues.push(
                            "所选时段的部分质量归档已超出保存上限。成功率仅按保留的检测结果计算。",
                        );
                    }
                    list
                }
                Err(_) => {
                    view.issues
                        .push("质量历史读取失败，统计可能不完整。请核对本地数据目录。");
                    Vec::new()
                }
            }
        };
        if recent.write_error {
            view.issues
                .push("部分质量检测结果未能保存，已纳入仍在内存的样本。");
        }
        if recent.dropped_through.is_some_and(|cut| cut >= since) {
            view.truncated = true;
            view.issues
                .push("所选时段有较早的未归档样本已移出内存。成功率仅按保留的检测结果计算。");
        }
        // Only failed writes and sessions with archiving off use this ring.
        // Successful writes are counted once, by the archive query above.
        let archived = probes.len();
        probes.extend(
            recent
                .probes
                .into_iter()
                .filter(|p| (since..=at).contains(&p.at)),
        );
        if !probes.is_empty() {
            view.coverage = format!(
                "质量样本共 {} 条 · 本机归档 {} 条 · 本次检测内存 {} 条。成功率排除缺测。",
                probes.len(),
                archived,
                probes.len() - archived
            );
        }
        Ok((view, probes))
    }
}

#[tauri::command]
pub(crate) async fn journal_history(window: WebviewWindow, hours: u32) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        visible(&window)?;
        if !matches!(hours, 1 | 6 | 24 | 168) {
            return Err(CHANGED);
        }
        let journal = window.state::<Journal>();
        // Capture invalidation before reading any source. Never keep the
        // archive locked while calling back into the quality or flow engine.
        let epoch = journal.lock()?.epoch;
        let (at, flows) = traffic::events(window.app_handle(), hours);
        let recent = window.state::<quality::Service>().recent()?;
        let (mut view, probes) = journal.collect(at, hours, recent)?;
        view.build(hours, probes, flows);
        visible(&window)?;
        view.token = journal.lock()?.preview(epoch, view.report.clone())?;
        Ok(view)
    })
    .await
    .map_err(|_| STORAGE)?
}

#[tauri::command]
pub(crate) async fn journal_export(window: WebviewWindow, token: u64) -> Result<String> {
    tauri::async_runtime::spawn_blocking(move || {
        visible(&window)?;
        window.state::<Journal>().export(token)
    })
    .await
    .map_err(|_| EXPORT)?
}

#[tauri::command]
pub(crate) async fn journal_clear(window: WebviewWindow, revision: u64) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move ||{
        visible(&window)?;
        let gate=window.state::<launch::batch::Gate>();
        let _guard=gate.acquire().map_err(|_|"journal_busy")?;
        if window.state::<quality::Service>().archiving(){return Err("journal_busy");}
        let journal=window.state::<Journal>();
        if journal.lock()?.revision!=revision {return Err(CHANGED);}
        if !tray::confirm(&window,"LapraShift · 清空质量历史和应用操作记录",
            "清空所有时段、所有入口的本地质量历史和本次运行的启动与结束记录？\n\n保留流量与资源历史、诊断中心内存记录及已导出的文件。此操作无法撤销。"){
            return Err("journal_cancelled");
        }
        visible(&window)?;
        let result=journal.lock()?.clear(revision);
          if result.is_ok() { tray::refresh_shortcuts(window.app_handle()); }
        result
    }).await.map_err(|_|STORAGE)?
}
