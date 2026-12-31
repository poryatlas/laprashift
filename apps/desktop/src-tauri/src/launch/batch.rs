//! A confirmation is bound to saved entries and, for restart, the exact
//! process groups seen in preflight. The WebView can submit only its number.
use super::{run, validate_environment, Report, Result, Session, State, Target};
use crate::{
    probe, restart,
    settings::{self, Saved},
    windows_snapshot::{sample_many, Sample},
};
use lapra_core::{plan_route, Capability, Route};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
#[cfg(test)]
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewWindow};

#[derive(Default)]
pub(crate) struct Gate(AtomicBool);

pub(crate) fn active(app: &AppHandle) -> bool {
    app.state::<Gate>().0.load(Ordering::Acquire)
}

pub(crate) struct Running<'a>(&'a AtomicBool);

impl Gate {
    pub(crate) fn acquire(&self) -> Result<Running<'_>> {
        self.0
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "busy")?;
        Ok(Running(&self.0))
    }
}
impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn visible(window: &WebviewWindow) -> Result<()> {
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
        Err("hidden")
    } else {
        Ok(())
    }
}

#[derive(Serialize)]
pub(crate) struct Reading {
    key: String,
    sample: Option<Sample>,
    error: Option<&'static str>,
}

enum CachedWatch {
    Verified(settings::Watch),
    Rejected(Instant),
}
#[derive(Default)]
pub(super) struct Watches(std::collections::HashMap<String, (Saved, CachedWatch)>);
impl Watches {
    fn get(&mut self, item: &Saved) -> Result<(std::path::PathBuf, settings::Watch)> {
        if let Some((old, watch)) = self.0.get(&item.key) {
            if old == item {
                match watch {
                    CachedWatch::Verified(watch) => {
                        if let Ok(path) = watch.current() {
                            return Ok((path, watch.clone()));
                        }
                    }
                    CachedWatch::Rejected(at) if at.elapsed() < Duration::from_secs(15) => {
                        return Err("relink_incompatible");
                    }
                    _ => {}
                }
            }
        }
        self.0.remove(&item.key);
        // Bound repeated signature checks when a vendor update is incomplete.
        // This cache is for polling only. Selection and launch always recheck.
        let watch = item.watch().inspect_err(|&error| {
            if error == "relink_incompatible" {
                self.0.insert(
                    item.key.clone(),
                    (item.clone(), CachedWatch::Rejected(Instant::now())),
                );
            }
        })?;
        let path = watch.current()?;
        self.0.insert(
            item.key.clone(),
            (item.clone(), CachedWatch::Verified(watch.clone())),
        );
        Ok((path, watch))
    }
}

#[cfg(test)]
fn read(entries: Vec<Saved>) -> Vec<Reading> {
    read_selected(&entries, None, &mut Watches::default()).unwrap()
}

fn read_selected(
    entries: &[Saved],
    key: Option<&str>,
    cache: &mut Watches,
) -> Result<Vec<Reading>> {
    cache
        .0
        .retain(|key, _| entries.iter().any(|e| e.key == *key));
    let mut paths = Vec::new();
    let mut watches = Vec::new();
    let mut rows: Vec<_> = entries
        .iter()
        .filter(|e| key.is_none_or(|key| key == e.key))
        .map(|item| {
            let error = match item.unambiguous(entries).and_then(|_| cache.get(item)) {
                Ok((path, watch)) => {
                    watches.push(watch);
                    paths.push(path);
                    None
                }
                Err(err) => Some(err),
            };
            Reading {
                key: item.key.clone(),
                sample: None,
                error,
            }
        })
        .collect();
    if !paths.is_empty() {
        let mut samples = sample_many(&paths).into_iter();
        for (row, watch) in rows
            .iter_mut()
            .filter(|row| row.error.is_none())
            .zip(watches)
        {
            match samples
                .next()
                .unwrap_or(Err("check_failed"))
                .and_then(|sample| {
                    watch.current()?;
                    Ok(sample)
                }) {
                Ok(sample) => row.sample = Some(sample),
                Err(error) => row.error = Some(error),
            }
        }
    }
    if key.is_some() && rows.is_empty() {
        return Err("saved_changed");
    }
    Ok(rows)
}

#[tauri::command]
pub(crate) async fn sample_saved(
    window: WebviewWindow,
    state: tauri::State<'_, State>,
    key: Option<String>,
) -> Result<Vec<Reading>> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = state.try_lock().map_err(|_| "busy")?;
        visible(&window)?;
        let entries = settings::entries(window.app_handle())?;
        read_selected(&entries, key.as_deref(), &mut session.watches)
    })
    .await
    .map_err(|_| "check_failed")?
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    Start,
    Restart,
}

#[derive(Clone, Serialize)]
pub(crate) struct Row {
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    key: String,
    pids: Vec<u32>,
    port: Option<u16>,
    skydive: bool,
    adapter: &'static str,
    status: &'static str,
    error: Option<&'static str>,
}

struct Item {
    physical: Option<String>,
    entry: Saved,
    group: Option<restart::Group>,
    row: Row,
}

pub(crate) struct Pending {
    plan: u32,
    created: Instant,
    action: Action,
    items: Vec<Item>,
}

#[derive(Serialize)]
pub(crate) struct Preview {
    plan: u32,
    rows: Vec<Row>,
}

fn check_route(target: &Target, port: Option<u16>) -> Result<Route> {
    let route = plan_route(target.capability, false, port)?;
    validate_environment(target.capability, route)?;
    if let Some(port) = port {
        if !probe::check(port)? {
            return Err("port_closed");
        }
    }
    Ok(route)
}

impl Item {
    fn new(entry: Saved) -> Self {
        let row = Row {
            path: None,
            key: entry.key.clone(),
            skydive: entry.skydive,
            port: entry.port,
            pids: Vec::new(),
            adapter: "inherit",
            status: "skipped",
            error: None,
        };
        Self {
            physical: None,
            entry,
            row,
            group: None,
        }
    }

    fn prepare(&mut self, action: Action, images: &mut HashSet<(u32, (u32, u32))>) -> Result<()> {
        let target = self.entry.resolve()?;
        self.physical = target.binding();
        self.row.path = Some(
            target
                .path
                .to_str()
                .ok_or("invalid_target")?
                .trim_start_matches(r"\\?\")
                .to_owned(),
        );
        if !images.insert(target.image_id()?) {
            return Err("duplicate_image");
        }
        if target.capability == Capability::CodexDesktop {
            self.row.adapter = "codex";
        } else if self.entry.port.is_some() {
            self.row.adapter = match target.capability {
                Capability::DiscordStable => "discord",
                Capability::T3Code => "t3",
                _ => return Err("unsupported_proxy"),
            };
        }
        match action {
            Action::Start if target.launch_blocked_by_instance()? => return Err("already_running"),
            Action::Start => {}
            Action::Restart => {
                let group = restart::capture(&target)?;
                self.row.pids = group.pids();
                self.group = Some(group);
            }
        }
        check_route(&target, self.entry.port)?;
        self.row.status = "ready";
        Ok(())
    }

    fn execute(&mut self, current: &[Saved], action: Action) -> Result<()> {
        if !current.contains(&self.entry) {
            return Err("saved_changed");
        }
        self.entry.unambiguous(current)?;
        let target = self.entry.resolve()?;
        if self.physical.is_none() || self.physical != target.binding() {
            return Err("target_changed");
        }
        let route = plan_route(target.capability, false, self.entry.port)?;
        if action == Action::Restart {
            let group = self.group.as_ref().ok_or("stale_plan")?;
            check_route(&target, self.entry.port)?;
            // After this point a normal exit may have happened, even on error.
            let mut requested = false;
            if let Err(error) = restart::close(&target, group, &mut requested) {
                if requested {
                    self.row.status = "unconfirmed";
                }
                return Err(error);
            }
            self.row.status = "closed";
        }
        let report = Report::submit(&target, route, self.entry.skydive);
        if report.request == "submitted" || action == Action::Start {
            self.row.status = report.request;
        }
        self.row.error = report.error;
        Ok(())
    }
}

impl Pending {
    fn confirm(&self, window: &WebviewWindow) -> Result<()> {
        if self.action == Action::Start {
            return Ok(());
        }
        let mut text = String::from(
            "确认正常退出并重新打开以下应用？\n请先保存工作，结束通话、直播和远端任务。\n",
        );
        for item in self.items.iter().filter(|item| item.row.status == "ready") {
            let group = item.group.as_ref().ok_or("stale_plan")?;
            let route = item
                .entry
                .port
                .map(|port| format!("HTTP 127.0.0.1:{port}"))
                .unwrap_or_else(|| "沿用原设置".to_owned());
            text.push_str(&format!(
                "\n{}\n主进程 {} · 共 {} 个进程 · {}\n",
                item.row.path.as_deref().ok_or("stale_plan")?,
                group.main_pid(),
                item.row.pids.len(),
                route
            ));
        }
        text.push_str("\n未确认退出时不会重开。退出后若启动失败，需手动打开。");
        if !crate::tray::confirm(window, "LapraShift · 正常重启", &text) {
            return Err("restart_cancelled");
        }
        if self.created.elapsed() >= Duration::from_secs(120) {
            return Err("stale_plan");
        }
        visible(window)
    }

    #[cfg(test)]
    fn execute(self, current: &[Saved]) -> Vec<Row> {
        self.execute_recorded(current, |_| {})
    }

    fn execute_recorded(self, current: &[Saved], mut record: impl FnMut(&Row)) -> Vec<Row> {
        self.items
            .into_iter()
            .map(|mut item| {
                if item.row.status == "ready" {
                    item.row.status = "skipped";
                    if let Err(err) = item.execute(current, self.action) {
                        item.row.error = Some(err);
                    }
                }
                record(&item.row);
                item.row
            })
            .collect()
    }
}

impl Session {
    fn preflight(
        &mut self,
        entries: &[Saved],
        keys: Vec<String>,
        action: Action,
    ) -> Result<Preview> {
        self.batch = None;
        let selected: HashSet<_> = keys.iter().collect();
        if keys.is_empty() || keys.len() > 64 || selected.len() != keys.len() {
            return Err("invalid_selection");
        }
        let mut items: Vec<_> = entries
            .iter()
            .filter(|entry| selected.contains(&entry.key))
            .cloned()
            .map(Item::new)
            .collect();
        if items.len() != keys.len() {
            return Err("saved_changed");
        }
        let mut images = HashSet::new();
        for item in &mut items {
            if let Err(err) = item
                .entry
                .unambiguous(entries)
                .and_then(|_| item.prepare(action, &mut images))
            {
                item.row.error = Some(err);
            }
        }
        self.serial = self.serial.checked_add(1).ok_or("stale_plan")?;
        let plan = self.serial;
        let rows = items.iter().map(|item| item.row.clone()).collect();
        self.batch = Some(Pending {
            plan,
            created: Instant::now(),
            action,
            items,
        });
        Ok(Preview { plan, rows })
    }

    fn take_batch(&mut self, plan: u32) -> Result<Pending> {
        if self.batch.as_ref().is_none_or(|p| p.plan != plan) {
            return Err("stale_plan");
        }
        let pending = self.batch.take().ok_or("stale_plan")?;
        if pending.created.elapsed() >= Duration::from_secs(120) {
            return Err("stale_plan");
        }
        Ok(pending)
    }
}

#[tauri::command]
pub(crate) async fn prepare_batch(
    window: WebviewWindow,
    state: tauri::State<'_, State>,
    keys: Vec<String>,
    action: Action,
) -> Result<Preview> {
    run(state, move |session| {
        visible(&window)?;
        session.preflight(&settings::entries(window.app_handle())?, keys, action)
    })
    .await
}

#[tauri::command]
pub(crate) async fn cancel_batch(state: tauri::State<'_, State>, plan: u32) -> Result<()> {
    run(state, move |session| {
        if session.batch.as_ref().is_some_and(|p| p.plan == plan) {
            session.batch = None;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub(crate) async fn submit_batch(
    window: WebviewWindow,
    state: tauri::State<'_, State>,
    plan: u32,
) -> Result<Vec<Row>> {
    run(state, move |session| {
        let pending = session.take_batch(plan)?;
        let app = window.app_handle();
        let gate = app.state::<Gate>();
        let _running = gate.acquire()?;
        visible(&window)?;
        if !pending.items.iter().any(|item| item.row.status == "ready") {
            return Err("invalid_selection");
        }
        pending.confirm(&window)?;
        session.plan = None;
        let restart = pending.action == Action::Restart;
        let journal = app.state::<crate::journal::Journal>();
        let rows = pending.execute_recorded(&settings::entries(app)?, |row| {
            journal.launch(
                Some(row.key.clone()),
                row.port,
                restart,
                row.skydive,
                row.status,
                row.error,
            );
        });
        crate::tray::refresh_shortcuts(app);
        Ok(rows)
    })
    .await
}

// Only a native menu click can enter this path. Never accept an action,
// path, route or command line from the WebView for a tray launch.
pub(crate) fn quick_start(
    app: &AppHandle,
    expected: &[Saved],
    group: Option<&settings::groups::Group>,
) -> Result<(usize, usize)> {
    let state = app.state::<State>();
    let _session = state.try_lock().map_err(|_| "busy")?;
    let gate = app.state::<Gate>();
    let _guard = gate.acquire()?;
    let (entries, groups) = settings::groups::shortcuts(app)?;
    if group.is_some_and(|g| !groups.contains(g)) || !expected.iter().all(|e| entries.contains(e)) {
        return Err("saved_changed");
    }
    let mut session = Session::default();
    let preview = session.preflight(
        &entries,
        expected.iter().map(|e| e.key.clone()).collect(),
        Action::Start,
    )?;
    let pending = session.take_batch(preview.plan)?;
    let journal = app.state::<crate::journal::Journal>();
    let rows = pending.execute_recorded(&entries, |r| {
        journal.launch(
            Some(r.key.clone()),
            r.port,
            false,
            r.skydive,
            r.status,
            r.error,
        )
    });
    Ok((
        rows.iter().filter(|r| r.status == "submitted").count(),
        rows.iter().filter(|r| r.error.is_some()).count(),
    ))
}

#[cfg(test)]
mod tests;
