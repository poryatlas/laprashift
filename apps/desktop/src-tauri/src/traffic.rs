//! Opt-in, local-only traffic history. A stopped recorder has no polling task.
mod diagnostics;
mod journal;
pub(crate) use journal::events;
mod meter;
mod report;
mod source;
mod store;
#[cfg(test)]
pub(crate) mod tests;

use crate::{launch, settings, tray};
use diagnostics::{Health, Tracker};
use meter::{Bucket, Meter, Observations, Rate, Route};
use report::{Query, Report};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use store::Store;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

type Result<T> = std::result::Result<T, &'static str>;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    port: u16,
    interval: u16,
    keys: Vec<String>,
    #[serde(default)]
    limit: u32,
}

impl Config {
    fn validate(&self) -> Result<()> {
        if self.port == 0 {
            return Err("invalid_port");
        }
        if !matches!(self.interval, 5 | 10 | 30)
            || !matches!(self.limit, 0 | 300 | 500 | 1000)
            || self.keys.len() > 64
            || self
                .keys
                .iter()
                .enumerate()
                .any(|(index, key)| !report::valid_key(key) || self.keys[..index].contains(key))
        {
            return Err("traffic_filter");
        }
        Ok(())
    }
    fn confirm(&self) -> String {
        format!("每 {} 秒读取 Clash Verge 内核总量及端口 {} 的活动连接，按需读取已有测速记录。收起到托盘后继续，不切换代理或发起外网检测。\n\n{}\n\n本机保存流量、过滤后的节点标签、延迟和诊断事件，最多可回看 7 天。读取或记录时清理过期汇总，容量不足时提前清理旧记录。停止后保留历史。确认开启？",
            self.interval, self.port, if self.keys.is_empty() {
                "不读取已保存应用的进程资源。".to_owned()
            } else { format!("同时对照 {} 个已保存应用的本机连接、CPU 和内存。",self.keys.len()) })
    }
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    revision: u64,
    id: u32,
    pub running: bool,
    pub stopping: bool,
    port: u16,
    interval: u16,
    apps: usize,
    unavailable_apps: Vec<String>,
    started_at: u64,
    at: u64,
    pub error: Option<&'static str>,
    partial: bool,
    elapsed: u64,
    core_rate: Option<Rate>,
    routes: Vec<Route>,
    health: Health,
}

impl View {
    pub(crate) fn alerts(&self) -> usize {
        self.health.alerts.len()
    }
}

#[derive(Default)]
struct State {
    tracker: Tracker,
    view: View,
    exiting: bool,
    writing: bool,
}

#[derive(Clone)]
pub(crate) struct Service(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    history: Mutex<Store>,
}

pub(crate) fn install(app: &tauri::App, hidden: bool) {
    let path = if hidden {
        None
    } else {
        app.path()
            .app_local_data_dir()
            .ok()
            .map(|dir| dir.join("traffic-v1.sqlite3"))
    };
    app.manage(Service::new(Store::new(path)));
}

impl Service {
    fn new(history: Store) -> Self {
        Self(Arc::new(Shared {
            state: Mutex::default(),
            wake: Condvar::new(),
            history: Mutex::new(history),
        }))
    }
    fn lock(&self) -> Result<MutexGuard<'_, State>> {
        self.0.state.lock().map_err(|_| "check_failed")
    }
    fn history(&self) -> Result<MutexGuard<'_, Store>> {
        self.0.history.lock().map_err(|_| "traffic_storage")
    }
    fn view(&self) -> Result<View> {
        Ok(self.lock()?.view.clone())
    }
    pub(crate) fn writing(&self) -> bool {
        self.lock().is_ok_and(|s| s.writing)
    }
    fn check(&self, revision: u64) -> Result<()> {
        let s = self.lock()?;
        if s.exiting || s.view.running || s.view.stopping {
            return Err("traffic_busy");
        }
        if s.view.revision != revision {
            return Err("traffic_changed");
        }
        Ok(())
    }
    fn start(
        &self,
        config: Config,
        revision: u64,
        unavailable_apps: Vec<String>,
        publish: impl Fn() + Send + 'static,
        sample: impl Fn(&mut Meter) -> (Bucket, Option<&'static str>) + Send + 'static,
    ) -> Result<View> {
        config.validate()?;
        self.check(revision)?;
        self.history()?.prepare(now())?;
        let mut state = self.lock()?;
        if state.exiting || state.view.revision != revision {
            return Err("traffic_changed");
        }
        let id = state.view.id.checked_add(1).ok_or("traffic_changed")?;
        let service = self.clone();
        let period = Duration::from_secs(u64::from(config.interval));
        std::thread::Builder::new()
            .name("traffic-history".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    service.run(period, &publish, sample)
                }))
                .unwrap_or(Err("check_failed"));
                if let Ok(mut s) = service.lock() {
                    s.writing = false;
                    s.view.running = false;
                    s.view.stopping = false;
                    s.view.routes.clear();
                    s.view.unavailable_apps.clear();
                    s.view.health = Health::default();
                    s.tracker = Tracker::default();
                    s.view.core_rate = None;
                    s.view.error = result.err();
                    s.view.revision += 1;
                    let exiting = s.exiting;
                    drop(s);
                    if !exiting {
                        publish();
                    }
                }
            })
            .map_err(|_| "traffic_unavailable")?;
        state.tracker = Tracker::new(config.keys.clone(), config.limit);
        state.view = View {
            health: state.tracker.health.clone(),
            id,
            revision: revision + 1,
            running: true,
            port: config.port,
            interval: config.interval,
            apps: config.keys.len(),
            unavailable_apps,
            started_at: now(),
            ..View::default()
        };
        Ok(state.view.clone())
    }

    fn run(
        &self,
        period: Duration,
        publish: &impl Fn(),
        sample: impl Fn(&mut Meter) -> (Bucket, Option<&'static str>),
    ) -> Result<()> {
        let mut draft = None;
        let mut meter = Meter::default();
        loop {
            let begin = Instant::now();
            if !self.collect_sample(&mut meter, &mut draft, &sample, now)? {
                return Ok(());
            }
            publish();
            let delay = period
                .checked_sub(begin.elapsed())
                .filter(|t| !t.is_zero())
                .unwrap_or(period);
            let (s, _) = self
                .0
                .wake
                .wait_timeout_while(self.lock()?, delay, |s| s.view.running)
                .map_err(|_| "check_failed")?;
            if !s.view.running {
                return Ok(());
            }
        }
    }

    fn collect_sample(
        &self,
        meter: &mut Meter,
        draft: &mut store::Draft,
        sample: impl FnOnce(&mut Meter) -> (Bucket, Option<&'static str>),
        clock: impl Fn() -> u64,
    ) -> Result<bool> {
        let (generation, period) = {
            let s = self.lock()?;
            if !s.view.running {
                return Ok(false);
            }
            (s.tracker.generation, u64::from(s.view.interval) * 1000)
        };
        let begin = Instant::now();
        let started = clock();
        let (point, error) = sample(meter);
        let ended = clock();
        let sampling_ms = begin.elapsed().as_millis() as u64;
        if !meter.finish(started, ended, sampling_ms, period) {
            let mut s = self.lock()?;
            if !s.view.running {
                return Ok(false);
            }
            // The next complete sample will record the gap and new baseline.
            // A discarded read says nothing about source health or saved apps.
            s.tracker.interrupt();
            s.view.health = s.tracker.health.clone();
            s.view.elapsed = 0;
            s.view.core_rate = None;
            s.view.routes.clear();
            s.view.partial = true;
            s.view.revision += 1;
            return Ok(true);
        }
        // Acquire the database before state. A long range query must
        // never block Stop or a tray status refresh on the UI thread.
        let mut db = self.history()?;
        self.commit_sample(point, error, generation, sampling_ms, |point| {
            db.save(draft, point)
        })
    }

    fn commit_sample(
        &self,
        mut point: Bucket,
        error: Option<&'static str>,
        generation: u64,
        sampling_ms: u64,
        save: impl FnOnce(&Bucket) -> Result<()>,
    ) -> Result<bool> {
        {
            let mut s = self.lock()?;
            if !s.view.running {
                return Ok(false);
            }
            let period = u64::from(s.view.interval) * 1000;
            s.tracker.update(&mut point, error, period, generation);
            s.writing = true;
        }
        // The worker still owns the database, but the shell can inspect and
        // stop the recorder while SQLite syncs this already accepted tick.
        let writing = Instant::now();
        save(&point)?;
        let mut s = self.lock()?;
        s.writing = false;
        if !s.view.running {
            return Ok(false);
        }
        s.tracker.health.writing_ms = writing.elapsed().as_millis() as u64;
        s.tracker.health.sampling_ms = sampling_ms;
        s.view.health = s.tracker.health.clone();
        let v = &mut s.view;
        v.at = point.last;
        v.elapsed = point.elapsed;
        v.core_rate = point.core.rate(point.elapsed);
        v.partial = point.truncated || (point.valid != 0 && point.gap) || point.apps.len() < v.apps;
        v.error = error;
        v.routes = point.routes;
        v.revision += 1;
        Ok(true)
    }

    fn stop(&self, id: u32) -> Result<View> {
        let mut s = self.lock()?;
        if id != s.view.id {
            return Err("traffic_changed");
        }
        if s.view.running {
            s.view.running = false;
            s.view.stopping = true;
            s.view.revision += 1;
            self.0.wake.notify_all();
        }
        Ok(s.view.clone())
    }

    fn watch(&self, id: u32, app: String, node: Option<String>, direct: bool) -> Result<View> {
        let mut s = self.lock()?;
        if !s.view.running || s.view.id != id || s.exiting {
            return Err("traffic_changed");
        }
        if s.writing {
            return Err("traffic_busy");
        }
        s.tracker.watch(app, node, direct)?;
        s.view.health = s.tracker.health.clone();
        s.view.revision += 1;
        Ok(s.view.clone())
    }

    fn clear(&self, revision: u64) -> Result<View> {
        self.check(revision)?;
        let mut db = self.history()?;
        self.check(revision)?;
        db.clear()?;
        let mut s = self.lock()?;
        s.view = View {
            id: s.view.id,
            revision: revision + 1,
            ..View::default()
        };
        Ok(s.view.clone())
    }
}

pub(crate) fn status(app: &AppHandle) -> View {
    app.state::<Service>().view().unwrap_or_default()
}

pub(crate) fn shutdown(app: &AppHandle) {
    let service = app.state::<Service>();
    if let Ok(mut s) = service.lock() {
        // Every completed tick is already committed. Do not wait for a
        // blocking pipe read or allow its late result to write after exit.
        s.exiting = true;
        s.view.running = false;
        service.0.wake.notify_all();
    };
}

fn publish(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let view = status(&handle);
        tray::traffic_changed(&handle, &view);
        if tray::visible(&handle) {
            let _ = handle.emit_to("main", "traffic-change", view);
        }
    });
}

pub(crate) fn stop_from_tray(app: &AppHandle) {
    let _ = app.state::<Service>().stop(status(app).id);
    publish(app);
}

#[tauri::command]
pub(crate) fn traffic_status(service: tauri::State<'_, Service>) -> Result<View> {
    service.view()
}

#[tauri::command]
pub(crate) fn traffic_watch(
    window: WebviewWindow,
    id: u32,
    key: String,
    node: Option<String>,
    direct: bool,
) -> Result<View> {
    visible(&window)?;
    let app = window.app_handle();
    if node.is_some() && !settings::entries(app)?.iter().any(|s| s.key == key) {
        return Err("traffic_changed");
    }
    let view = app.state::<Service>().watch(id, key, node, direct)?;
    publish(app);
    Ok(view)
}

#[tauri::command]
pub(crate) fn traffic_stop(app: AppHandle, id: u32) -> Result<View> {
    let view = app.state::<Service>().stop(id)?;
    publish(&app);
    Ok(view)
}

fn visible(window: &WebviewWindow) -> Result<()> {
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
        return Err("hidden");
    }
    Ok(())
}

// A failed check cannot be retried against a different executable mid-session.
// Track the other apps and let the user know which ones need a fresh start.
fn pin_apps(
    config: &mut Config,
    entries: &[settings::Saved],
) -> Result<(HashMap<String, settings::Watch>, Vec<String>)> {
    if entries.iter().map(|item| &item.key).ne(&config.keys) {
        return Err("traffic_changed");
    }
    let mut watches = HashMap::new();
    let mut unavailable = Vec::new();
    for item in entries {
        match item.unambiguous(entries).and_then(|_| item.watch()) {
            Ok(watch) => {
                watches.insert(item.key.clone(), watch);
            }
            Err(_) => unavailable.push(item.key.clone()),
        }
    }
    config.keys.retain(|key| watches.contains_key(key));
    Ok((watches, unavailable))
}

#[tauri::command]
pub(crate) async fn traffic_start(
    window: WebviewWindow,
    config: Config,
    revision: u64,
) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        config.validate()?;
        let app = window.app_handle();
        let gate = app.state::<launch::batch::Gate>();
        let _guard = gate.acquire()?;
        let service = app.state::<Service>();
        service.check(revision)?;
        visible(&window)?;
        if !config.keys.is_empty()
            && settings::entries(app)?
                .iter()
                .map(|s| &s.key)
                .ne(&config.keys)
        {
            return Err("traffic_changed");
        }
        if !tray::confirm(&window, "LapraShift · 开启流量记录", &config.confirm()) {
            return Err("traffic_cancelled");
        }
        visible(&window)?;
        let main = app.clone();
        let handle = app.clone();
        let recorder = service.inner().clone();
        // Authorise a specific image once. A release arriving mid-recording
        // cannot acquire an existing monitor's process access or attribution.
        let mut config = config;
        let entries = if config.keys.is_empty() {
            vec![]
        } else {
            settings::entries(app)?
        };
        let (watches, unavailable) = pin_apps(&mut config, &entries)?;
        let fixed = config.clone();
        let view = service.start(
            config,
            revision,
            unavailable,
            move || publish(&main),
            move |meter| {
                let frame = source::read(fixed.port);
                let at = now();
                let Some(allowed) = recorder
                    .lock()
                    .ok()
                    .filter(|s| s.view.running)
                    .map(|s| s.tracker.health.apps.clone())
                else {
                    return (Bucket::default(), None);
                };
                let mut registered = None;
                let observations = if fixed.keys.is_empty() {
                    Observations::default()
                } else if let Ok(mut entries) = settings::entries(&handle) {
                    entries.retain(|s| allowed.contains(&s.key));
                    registered = Some(entries.iter().map(|s| s.key.clone()).collect());
                    Observations::read_pinned(&entries, fixed.port, &watches)
                } else {
                    Observations::default()
                };
                let error = frame.as_ref().err().copied();
                let server = frame.as_ref().ok().map(|f| f.identity.history_key());
                let mut bucket = meter.tick(
                    at,
                    fixed.port,
                    u64::from(fixed.interval) * 1000,
                    frame.ok(),
                    observations,
                );
                bucket.registered = registered;
                if recorder.lock().is_ok_and(|s| s.view.running) {
                    meter.1.fill(&mut bucket, server, |id, nodes| {
                        source::delays(fixed.port, id, at, nodes)
                    });
                }
                (bucket, error)
            },
        )?;
        publish(app);
        Ok(view)
    })
    .await
    .map_err(|_| "check_failed")?
}

#[tauri::command]
pub(crate) async fn traffic_history(window: WebviewWindow, query: Query) -> Result<Report> {
    tauri::async_runtime::spawn_blocking(move || {
        visible(&window)?;
        let service = window.state::<Service>();
        let mut history = service.0.history.try_lock().map_err(|_| "traffic_busy")?;
        history.read(now(), query)
    })
    .await
    .map_err(|_| "check_failed")?
}

#[tauri::command]
pub(crate) async fn traffic_clear(window: WebviewWindow, revision: u64) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        visible(&window)?;
        let app = window.app_handle();
        let gate = app.state::<launch::batch::Gate>();
        let _guard = gate.acquire()?;
        let service = app.state::<Service>();
        service.check(revision)?;
        if !tray::confirm(
            &window,
            "LapraShift · 清空流量历史",
            "清空全部入口和应用的流量、资源、节点延迟和诊断事件历史？\n\n操作不可撤销。质量检测和启动偏好保持不变。",
        ) {
            return Err("traffic_cancelled");
        }
        visible(&window)?;
        let view = service.clear(revision)?;
        app.state::<crate::journal::Journal>().invalidate();
        publish(app);
        Ok(view)
    })
    .await
    .map_err(|_| "check_failed")?
}

#[cfg(feature = "native-smoke")]
mod perf;
#[cfg(feature = "native-smoke")]
pub use perf::perf_traffic;
