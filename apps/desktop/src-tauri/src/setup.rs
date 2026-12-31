//! Optional first-run hints. No launch selection, file picker or saved binding
//! is created. Paths and process details never leave these local checks.
#[cfg(test)]
mod tests;

use crate::{codex, discord, t3, target::local_exe, telegram};
use serde::Serialize;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use tauri::WebviewWindow;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Installation {
    Found,
    Missing,
    Updated,
    Ambiguous,
    Unknown,
}

fn installation(result: Result<(), &'static str>) -> Installation {
    match result {
        Ok(()) => Installation::Found,
        Err("discord_missing" | "t3_missing" | "telegram_missing" | "codex_missing") => {
            Installation::Missing
        }
        Err("codex_updated") => Installation::Updated,
        Err("ambiguous_target") => Installation::Ambiguous,
        Err(_) => Installation::Unknown,
    }
}

// Check only the known filename beside the portable executable and at most
// two levels above it. No directory listing or history database access.
fn legacy(folder: &Path, mut file: impl FnMut(&Path) -> Option<bool>) -> Option<bool> {
    for dir in folder.ancestors().take(3) {
        if file(&dir.join("10808 应用启动台.exe"))? {
            return Some(true);
        }
    }
    Some(false)
}

fn legacy_launcher() -> Option<bool> {
    let exe = std::env::current_exe().ok()?;
    local_exe(&exe).ok()?;
    let folder = exe.parent()?;
    // Check each directory from the fixed drive down before using a child.
    let parents = folder.ancestors().collect::<Vec<_>>();
    for dir in parents.into_iter().rev() {
        let info = std::fs::symlink_metadata(dir).ok()?;
        if !info.is_dir() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return None;
        }
    }
    legacy(folder, |path| match std::fs::symlink_metadata(path) {
        Ok(info) => {
            Some(info.is_file() && info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    })
}

#[derive(Serialize)]
pub(crate) struct Discovery {
    discord: Installation,
    t3: Installation,
    telegram: Installation,
    codex: Installation,
    legacy: Option<bool>,
}

#[tauri::command]
pub(crate) async fn setup_discover(window: WebviewWindow) -> Result<Discovery, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
            return Err("hidden");
        }
        // Reuse the installed-image locators only. Compatibility and launch
        // eligibility are checked separately when the user selects an app.
        Ok(Discovery {
            discord: installation(discord::locate().and_then(|path| local_exe(&path))),
            t3: installation(t3::locate().and_then(|path| local_exe(&path))),
            telegram: installation(telegram::locate().and_then(|path| local_exe(&path))),
            codex: installation(codex::installed().and_then(|path| local_exe(&path))),
            legacy: legacy_launcher(),
        })
    })
    .await
    .map_err(|_| "check_failed")?
}
