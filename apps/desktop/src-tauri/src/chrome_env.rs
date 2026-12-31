//! Independent Windows Chrome profiles. Neither a path, an argument list nor
//! a process identifier crosses the WebView boundary. Only children started
//! by this launcher session can ever acquire an exit confirmation.
mod runtime;
mod sample;
mod storage;
#[cfg(test)]
mod tests;

use crate::{launch::batch::Gate, settings, tray};
use lapra_core::Route;
use runtime::Running;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use storage::{DirectoryId, Repository};
use tauri::{AppHandle, Manager};

type Result<T> = std::result::Result<T, &'static str>;
const UNAVAILABLE: &str = "chrome_env_unavailable";
const CHANGED: &str = "chrome_env_changed";
const MAX_ENTRIES: usize = 32;

fn unique_id() -> Result<String> {
    let guid = windows_core::GUID::new().map_err(|_| UNAVAILABLE)?;
    Ok(format!("{:032x}", guid.to_u128()))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    // Both nullable fields must be present. Missing or damaged metadata
    // cannot turn a named proxy into a manual port or an inherited route.
    #[serde(deserialize_with = "Option::deserialize")]
    port: Option<u16>,
    // The settings store can reuse a deleted endpoint's numeric ID. Never
    // follow a changed name or port without a new choice from the user.
    #[serde(deserialize_with = "Option::deserialize")]
    named: Option<(u32, String)>,
}

impl Choice {
    fn resolve(
        port: Option<u16>,
        endpoint: Option<u32>,
        lookup: impl FnOnce(u32) -> Result<(String, u16)>,
    ) -> Result<Self> {
        Route::from_port(port)?;
        let named = if let Some(id) = endpoint {
            let (name, current) = lookup(id).map_err(|_| "endpoint_changed")?;
            if id == 0 || Some(current) != port {
                return Err("endpoint_changed");
            }
            Some((id, name))
        } else {
            None
        };
        Ok(Self { port, named })
    }

    fn endpoint(&self) -> Option<u32> {
        self.named.as_ref().map(|(id, _)| *id)
    }

    fn allow_launch(&self, requested: &Self, once: bool) -> Result<()> {
        if once || requested == self {
            Ok(())
        } else if self.named.is_some() || requested.named.is_some() {
            Err("endpoint_changed")
        } else {
            Err(CHANGED)
        }
    }

    fn current(&self, app: &AppHandle) -> bool {
        Self::resolve(self.port, self.endpoint(), |id| {
            settings::endpoint_binding(app, id)
        })
        .is_ok_and(|choice| choice == *self)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    name: String,
    choice: Choice,
    directory: DirectoryId,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    id: String,
    name: String,
    port: Option<u16>,
    endpoint: Option<u32>,
    endpoint_changed: bool,
    status: &'static str,
    at: u64,
    started_port: Option<u16>,
    processes: Option<usize>,
    private_working_set: Option<u64>,
    cpu_percent: Option<f64>,
    observed: Option<bool>,
    end_token: Option<String>,
}

impl Entry {
    fn view(&self, changed: bool) -> View {
        View {
            id: self.id.clone(),
            name: self.name.clone(),
            port: self.choice.port,
            endpoint: self.choice.endpoint(),
            endpoint_changed: changed,
            status: "unverified",
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            started_port: None,
            processes: None,
            private_working_set: None,
            cpu_percent: None,
            observed: None,
            end_token: None,
        }
    }
}

type Children = BTreeMap<String, Running>;

struct Service {
    base: Option<PathBuf>,
    hidden: bool,
    children: Mutex<Children>,
}

pub(crate) fn install(app: &tauri::App, hidden: bool) {
    app.manage(Service {
        base: (!hidden)
            .then(|| app.path().app_local_data_dir().ok())
            .flatten(),
        hidden,
        children: Mutex::default(),
    });
}

// Serialize edits, launch preflight, confirmation and observations. A second
// request cannot race a slow probe or replace an in-flight process handle.
async fn run(
    app: AppHandle,
    action: impl FnOnce(&AppHandle, &mut Repository, &mut Children) -> Result<()> + Send + 'static,
) -> Result<Vec<View>> {
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.state::<Service>();
        let mut children = service.children.lock().map_err(|_| UNAVAILABLE)?;
        let mut repo = Repository::open(service.base.as_deref().ok_or(UNAVAILABLE)?)?;
        action(&app, &mut repo, &mut children)?;
        let mut views = Vec::new();
        for entry in repo.entries() {
            let mut view = entry.view(!entry.choice.current(&app));
            if let Ok(profile) = repo.profile(entry) {
                runtime::observe(&mut children, &profile, &mut view);
            }
            views.push(view);
        }
        Ok(views)
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}

#[tauri::command]
pub(crate) async fn chrome_env_list(app: AppHandle) -> Result<Vec<View>> {
    if app.state::<Service>().hidden {
        return Ok(Vec::new());
    }
    run(app, |_, _, _| Ok(())).await
}

#[tauri::command]
pub(crate) async fn chrome_env_save(
    app: AppHandle,
    id: Option<String>,
    name: String,
    port: Option<u16>,
    endpoint: Option<u32>,
) -> Result<Vec<View>> {
    run(app, move |app, repo, children| {
        let choice = Choice::resolve(port, endpoint, |id| settings::endpoint_binding(app, id))?;
        repo.save(id.as_deref(), name, choice)?;
        if let Some(running) = id.as_ref().and_then(|key| children.get_mut(key)) {
            running.invalidate_confirmation();
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub(crate) async fn chrome_env_remove(app: AppHandle, id: String) -> Result<Vec<View>> {
    run(app, move |_, repo, children| {
        repo.remove(&id)?;
        // Dropping a Child releases the launcher handle. It does not kill it.
        children.remove(&id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub(crate) async fn chrome_env_launch(
    app: AppHandle,
    window: tauri::WebviewWindow,
    id: String,
    port: Option<u16>,
    endpoint: Option<u32>,
    once: bool,
) -> Result<Vec<View>> {
    run(app, move |app, repo, children| {
        let gate = app.state::<Gate>();
        let _guard = gate.acquire()?;
        visible(&window)?;
        let entry = repo.entry(&id)?;
        let choice = Choice::resolve(port, endpoint, |id| settings::endpoint_binding(app, id))?;
        entry.choice.allow_launch(&choice, once)?;
        let profile = repo.profile(entry)?;
        runtime::launch(children, id, profile, &choice, || {
            visible(&window)?;
            choice.current(app).then_some(()).ok_or("endpoint_changed")
        })
    })
    .await
}

fn visible(window: &tauri::WebviewWindow) -> Result<()> {
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
        return Err("hidden");
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn chrome_env_end(
    app: AppHandle,
    window: tauri::WebviewWindow,
    id: String,
    token: String,
    force: bool,
) -> Result<Vec<View>> {
    run(app, move |app, repo, children| {
        let gate = app.state::<Gate>();
        let _guard = gate.acquire()?;
        visible(&window)?;
        let entry = repo.entry(&id)?;
        let profile = repo.profile(entry)?;
        let running = children.get_mut(&id).ok_or("instance_changed")?;
        running.end(&profile, &token, force, || {
            let method = if force {
                "强制结束"
            } else {
                "正常退出"
            };
            let warning = if force {
                "未保存的内容可能丢失。"
            } else {
                "退出失败不会强制结束。"
            };
            if !tray::confirm(
                &window,
                "LapraShift · 结束独立环境",
                &format!(
                    "确定{method} Chrome 独立环境「{}」的全部窗口？{warning}退出后不会自动启动。",
                    entry.name
                ),
            ) {
                return Err("stop_cancelled");
            }
            visible(&window)
        })
    })
    .await
}
