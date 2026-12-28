//! A legacy selection produces a bounded, numeric preview. Only that preview
//! can be saved. Neither paths nor SQL nor archive data are IPC arguments.
mod archive;
mod snapshot;
mod summary;
#[cfg(test)]
mod tests;

use crate::{launch::batch::Gate, tray};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use summary::Report;
use tauri::{Manager, WebviewWindow};

type Result<T> = std::result::Result<T, &'static str>;
const STORAGE: &str = "legacy_storage";
const INVALID: &str = "legacy_invalid";
const CHANGED: &str = "legacy_changed";
const LIMIT: &str = "legacy_limit";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Monitor,
    Quality,
}

impl Kind {
    fn filename(self) -> &'static str {
        match self {
            Self::Monitor => "monitor.sqlite3",
            Self::Quality => "quality.sqlite3",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Monitor => "流量",
            Self::Quality => "质量",
        }
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct Preview {
    token: u64,
    report: Report,
}

#[derive(Serialize)]
pub(crate) struct History {
    revision: u64,
    entries: Vec<Report>,
}

struct State {
    path: Option<PathBuf>,
    revision: u64,
    serial: u64,
    pending: Option<(Instant, Preview)>,
}

impl State {
    fn history(&self) -> Result<History> {
        let path = self.path.as_deref().ok_or(STORAGE)?;
        Ok(History {
            revision: self.revision,
            entries: archive::read(path)?,
        })
    }

    fn stage(&mut self, report: Report) -> Preview {
        self.serial += 1;
        let preview = Preview {
            token: self.serial,
            report,
        };
        self.pending = Some((Instant::now(), preview.clone()));
        preview
    }

    fn pending(&self, token: u64) -> Result<&Report> {
        self.pending
            .as_ref()
            .filter(|(at, p)| p.token == token && at.elapsed() < Duration::from_secs(900))
            .map(|(_, p)| &p.report)
            .ok_or(CHANGED)
    }

    fn change(&mut self, action: Action) -> Result<History> {
        let path = self.path.as_deref().ok_or(STORAGE)?;
        match action {
            Action::Import(token) => {
                let report = self.pending(token)?;
                archive::write(path, report.kind, Some(report))?;
            }
            Action::Remove(kind, rev) if self.revision == rev => archive::write(path, kind, None)?,
            _ => return Err(CHANGED),
        }
        self.pending = None;
        self.revision += 1;
        self.history()
    }
}

pub(crate) fn install(app: &tauri::App, hidden: bool) {
    let path = if hidden {
        None
    } else {
        app.path()
            .app_local_data_dir()
            .ok()
            .map(|dir| dir.join("legacy-v1.sqlite3"))
    };
    app.manage(Mutex::new(State {
        path,
        revision: 0,
        serial: 0,
        pending: None,
    }));
}

fn visible(window: &WebviewWindow) -> Result<()> {
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
        return Err("hidden");
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn legacy_history(window: WebviewWindow) -> Result<History> {
    tauri::async_runtime::spawn_blocking(move || {
        visible(&window)?;
        let state = window.state::<Mutex<State>>();
        let state = state.lock().map_err(|_| STORAGE)?;
        state.history()
    })
    .await
    .map_err(|_| STORAGE)?
}

#[tauri::command]
pub(crate) async fn legacy_preview(window: WebviewWindow) -> Result<Option<Preview>> {
    tauri::async_runtime::spawn_blocking(move || {
        visible(&window)?;
        let gate = window.state::<Gate>();
        let _guard = gate.acquire()?;
        let state = window.state::<Mutex<State>>();
        state.lock().map_err(|_| STORAGE)?.pending = None;
        let owner = window.hwnd().map_err(|_| "hidden")?.0 as isize;
        let Some(path) = snapshot::choose(owner)? else {
            return Ok(None);
        };
        visible(&window)?;
        let report = snapshot::read(&path)?;
        visible(&window)?;
        let preview = state.lock().map_err(|_| STORAGE)?.stage(report);
        Ok(Some(preview))
    })
    .await
    .map_err(|_| STORAGE)?
}

#[derive(Clone, Copy)]
enum Action {
    Import(u64),
    Remove(Kind, u64),
}

async fn confirm(window: WebviewWindow, action: Action) -> Result<History> {
    tauri::async_runtime::spawn_blocking(move || {
        visible(&window)?;
        let gate = window.state::<Gate>();
        let _guard = gate.acquire()?;
        let state = window.state::<Mutex<State>>();
        let message = {
            let state = state.lock().map_err(|_| STORAGE)?;
            let history = state.history()?;
            match action {
                Action::Import(token) => {
                    let report = state.pending(token)?;
                    let replace = if history.entries.iter().any(|r| r.kind == report.kind) {
                        "这会完整替换已有的同类旧版汇总，无法撤销。"
                    } else {
                        "仅保存按 UTC 日汇总的数字。"
                    };
                    format!("导入 {} 的 {} 条记录（{} 天）？\n\n{}不会更改旧文件、其他类别或新版历史。",
                        report.kind.filename(), report.total.rows, report.days.len(), replace)
                }
                Action::Remove(kind, rev) => {
                    if rev != history.revision || !history.entries.iter().any(|r| r.kind == kind) {
                        return Err(CHANGED);
                    }
                    format!("删除本机保存的全部旧版{}汇总？\n\n删除后无法撤销。旧文件、其他类别和新版历史会保留。", kind.label())
                }
            }
        };
        if !tray::confirm(&window, "LapraShift · 旧版历史", &message) {
            return Err("legacy_cancelled");
        }
        visible(&window)?;
        let result = state.lock().map_err(|_| STORAGE)?.change(action);
        result
    })
    .await
    .map_err(|_| STORAGE)?
}

#[tauri::command]
pub(crate) async fn legacy_import(window: WebviewWindow, token: u64) -> Result<History> {
    confirm(window, Action::Import(token)).await
}

#[tauri::command]
pub(crate) async fn legacy_remove(
    window: WebviewWindow,
    kind: Kind,
    revision: u64,
) -> Result<History> {
    confirm(window, Action::Remove(kind, revision)).await
}
