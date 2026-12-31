//! One explicitly started check at a time. Optional local history, no client
//! inspection, proxy configuration changes or polling thread while idle.
mod https;
#[cfg(feature = "native-smoke")]
pub(crate) mod recovery;
#[cfg(test)]
pub(crate) mod tests;

use crate::{
    journal::{Journal, Probe},
    launch, probe, tray,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

type Result<T> = std::result::Result<T, &'static str>;
const MAX_READINGS: usize = 120;
const MAX_EVENTS: usize = 60;
const THRESHOLD: u8 = 3;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Target {
    Local,
    Microsoft,
    Cloudflare,
}

impl Target {
    // The IPC boundary never accepts a hostname, path, proxy URL or headers.
    fn remote(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Local => None,
            Self::Microsoft => Some(("www.microsoft.com", "/robots.txt")),
            Self::Cloudflare => Some(("www.cloudflare.com", "/robots.txt")),
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    #[serde(default)]
    archive: bool,
    target: Target,
    port: u16,
    interval: u16,
}

impl Config {
    fn validate(self) -> Result<()> {
        if self.port == 0 {
            return Err("invalid_port");
        }
        if !matches!(self.interval, 0 | 30 | 60 | 300) {
            return Err("quality_interval");
        }
        Ok(())
    }

    fn confirmation(self) -> Option<String> {
        let (host, path) = self.target.remote()?;
        let cadence = if self.interval == 0 {
            "仅检查一次。".to_owned()
        } else {
            format!(
                "每 {} 秒检查一次。切换页面或收起到托盘后仍会继续，可随时停止。",
                self.interval
            )
        };
        let cadence = if self.archive {
            format!("{cadence}质量记录保存在本机，最多回看 7 天，读写时清理过期记录。")
        } else {
            cadence
        };
        Some(format!(
            "经 127.0.0.1:{} 向以下目标发送 HTTPS HEAD 请求？\n\nhttps://{host}{path}\n\n{cadence}\n代理和目标服务可能记录请求。不会携带登录信息、读取正文或在失败时改用直连。",
            self.port
        ))
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Reading {
    at: u64,
    tcp_ms: Option<f64>,
    elapsed_ms: Option<f64>,
    status: Option<u16>,
    error: Option<&'static str>,
}

impl Reading {
    fn empty(at: u64, error: Option<&'static str>) -> Self {
        Self {
            at,
            tcp_ms: None,
            elapsed_ms: None,
            status: None,
            error,
        }
    }

    fn missing(&self) -> bool {
        matches!(self.error, Some("missing" | "probe_unavailable"))
    }

    fn stale_at(&self, at: u64) -> bool {
        // A probe may span suspend or a wall-clock adjustment. Beyond the
        // shortest supported cadence, the result cannot describe this slot.
        at < self.at || at - self.at >= 30_000
    }

    fn at_completion(self, completed: u64) -> Self {
        if self.stale_at(completed) {
            return Self::empty(completed, Some("missing"));
        }
        self
    }
}

fn tcp_error(kind: std::io::ErrorKind) -> &'static str {
    use std::io::ErrorKind::*;
    match kind {
        ConnectionRefused | ConnectionReset | ConnectionAborted | HostUnreachable
        | NetworkUnreachable => "port_closed",
        TimedOut | WouldBlock => "port_timeout",
        // A local socket or permission error tells us nothing about the listener.
        _ => "probe_unavailable",
    }
}

fn measure(
    config: Config,
    active: impl Fn() -> bool,
    remote: impl FnOnce(u16, Target, &dyn Fn() -> bool) -> Result<u16>,
) -> Reading {
    measure_with(config, active, now, probe::connect, remote)
}

fn measure_with(
    config: Config,
    active: impl Fn() -> bool,
    clock: impl Fn() -> u64,
    connect: impl FnOnce(u16) -> std::io::Result<()>,
    remote: impl FnOnce(u16, Target, &dyn Fn() -> bool) -> Result<u16>,
) -> Reading {
    let mut reading = Reading::empty(clock(), None);
    if !active() {
        return reading;
    }
    let started = Instant::now();
    let tcp = connect(config.port);
    reading.tcp_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
    match tcp {
        Err(err) => reading.error = Some(tcp_error(err.kind())),
        Ok(()) if config.target != Target::Local && active() => {
            // Reject a stale TCP result before opening WinHTTP. The machine
            // can also sleep during setup, so check again just before send.
            let at = clock();
            if reading.stale_at(at) {
                return Reading::empty(at, Some("missing"));
            }
            let may_send = || active() && !reading.stale_at(clock());
            let start = Instant::now();
            let result = remote(config.port, config.target, &may_send);
            reading.elapsed_ms = Some(start.elapsed().as_secs_f64() * 1000.0);
            match result {
                Ok(code) => {
                    reading.status = Some(code);
                    reading.error = match code {
                        200..=299 => None,
                        400..=599 => Some("http_status"),
                        _ => Some("unexpected_status"),
                    };
                }
                // With the session still running, only expiry could have
                // cancelled the send. Stop discards the whole sample instead.
                Err("quality_cancelled") if active() => {
                    return Reading::empty(clock(), Some("missing"));
                }
                Err(error) => reading.error = Some(error),
            }
        }
        Ok(()) => {}
    }
    reading
}

#[derive(Clone, Serialize)]
struct Event {
    at: u64,
    kind: &'static str,
    error: Option<&'static str>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    archive_error: bool,
    // The chart can also roll off synthetic gaps. Track its limit separately
    // from the real, unarchived observations used by the event center.
    readings_trimmed: bool,
    #[serde(skip)]
    dropped_through: Option<u64>,
    #[serde(skip)]
    recent: VecDeque<Probe>,
    id: u32,
    #[serde(flatten)]
    config: Config,
    running: bool,
    probing: bool,
    started_at: u64,
    readings: VecDeque<Reading>,
    events: VecDeque<Event>,
    alert: bool,
    #[serde(skip)]
    failures: u8,
}

impl Session {
    fn new(id: u32, config: Config) -> Self {
        let mut session = Self {
            archive_error: false,
            readings_trimmed: false,
            dropped_through: None,
            recent: VecDeque::new(),
            id,
            config,
            running: true,
            probing: true,
            started_at: now(),
            readings: VecDeque::new(),
            events: VecDeque::new(),
            alert: false,
            failures: 0,
        };
        session.event(session.started_at, "started", None);
        session
    }

    fn event(&mut self, at: u64, kind: &'static str, error: Option<&'static str>) {
        if self.events.len() == MAX_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(Event { at, kind, error });
    }

    fn push(&mut self, reading: Reading) {
        if self.readings.len() == MAX_READINGS {
            self.readings.pop_front();
            self.readings_trimmed = true;
        }
        self.readings.push_back(reading);
    }

    // Return a real point only if it still needs a durable write. While that
    // write is pending, probing prevents a clear or a replacement session.
    fn accept(&mut self, reading: Reading) -> Option<Probe> {
        if !self.running {
            self.finish(reading);
            return None;
        }
        let prior = self.readings.back().map(|r| r.at);
        let old_alert = self.alert;
        let period = u64::from(self.config.interval) * 1000;
        let gap = prior.is_some_and(|last| {
            reading.at <= last || (period > 0 && reading.at - last >= period * 2)
        });
        self.finish(reading);
        // Only completed probes belong to history. The current chart can
        // additionally contain synthetic placeholders after a sleep interval.
        let r = self.readings.back()?;
        let point = Probe {
            at: r.at,
            port: self.config.port,
            target: self.config.target,
            ms: if self.config.target == Target::Local {
                r.tcp_ms
            } else {
                r.elapsed_ms
            },
            failure: r.error.map(Into::into),
            status: r.status,
            first: prior.is_none(),
            gap,
            alert: !old_alert && self.alert,
            recovery: old_alert && !self.alert,
        };
        if self.config.archive {
            self.probing = true;
            return Some(point);
        }
        self.remember(point);
        None
    }

    fn archived(&mut self, point: Probe, saved: bool) {
        self.probing = false;
        if !saved {
            self.archive_error = true;
            self.remember(point);
        }
    }

    fn remember(&mut self, point: Probe) {
        if self.recent.len() == MAX_READINGS {
            if let Some(old) = self.recent.pop_front() {
                self.dropped_through = Some(old.at.max(self.dropped_through.unwrap_or_default()));
            }
        }
        self.recent.push_back(point);
    }

    fn finish(&mut self, reading: Reading) {
        self.probing = false;
        if !self.running {
            // Cancelled results must not count as success, failure or missing.
            return;
        }
        let at = reading.at;
        let period = u64::from(self.config.interval) * 1000;
        let mut gap_reported = false;
        if let Some(last) = self.readings.back().map(|r| r.at) {
            // A sleeping machine must not issue catch-up probes. Cap work even
            // when the clock jumps by months. A rollback breaks the streak.
            if at <= last || (period > 0 && at - last >= period * 2) {
                self.failures = 0;
                self.event(at, "gap", Some("missing"));
                gap_reported = true;
                if at > last && period > 0 {
                    let count = ((at - last) / period - 1).min(MAX_READINGS as u64 - 1);
                    for i in (1..=count).rev() {
                        self.push(Reading::empty(at - i * period, Some("missing")));
                    }
                }
            }
        }
        if reading.missing() {
            if !gap_reported && !self.readings.back().is_some_and(Reading::missing) {
                self.event(at, "gap", reading.error);
            }
            self.failures = 0;
        } else if reading.error.is_some() {
            self.failures = self.failures.saturating_add(1);
            if self.failures >= THRESHOLD && !self.alert {
                self.alert = true;
                self.event(at, "failed", reading.error);
            }
        } else {
            self.failures = 0;
            if self.alert {
                self.alert = false;
                self.event(at, "recovered", None);
            }
        }
        self.push(reading);
        if self.config.interval == 0 {
            self.running = false;
        }
    }
}

#[derive(Default, Clone, Serialize)]
pub(crate) struct View {
    revision: u64,
    current: Option<Session>,
}

impl View {
    pub(crate) fn running(&self) -> bool {
        self.current.as_ref().is_some_and(|s| s.running)
    }

    pub(crate) fn tooltip(&self) -> &'static str {
        match self.current.as_ref() {
            Some(s) if s.running && s.alert => "LapraShift · 质量检测连续失败",
            Some(s) if s.running && s.config.target == Target::Local => {
                "LapraShift · 本机端口检测中"
            }
            Some(s) if s.running => "LapraShift · 代理 HTTPS 检测中",
            _ => "LapraShift",
        }
    }
}

#[derive(Default)]
struct Inner {
    view: View,
    last_id: u32,
    exiting: bool,
    writing: bool,
}

impl Inner {
    fn check(&self, previous: Option<u32>) -> Result<()> {
        if self.exiting
            || self
                .view
                .current
                .as_ref()
                .is_some_and(|s| s.running || s.probing)
        {
            return Err("quality_busy");
        }
        if self.view.current.as_ref().map(|s| s.id) != previous {
            return Err("quality_changed");
        }
        Ok(())
    }

    fn match_active(&self, id: u32) -> bool {
        self.view
            .current
            .as_ref()
            .is_some_and(|s| s.id == id && s.running)
    }

    fn stop(&mut self, id: u32) -> Result<()> {
        let session = self
            .view
            .current
            .as_mut()
            .filter(|s| s.id == id)
            .ok_or("quality_changed")?;
        if session.running {
            session.running = false;
            session.event(now(), "stopped", None);
            self.view.revision += 1;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Engine {
    journal: Option<Journal>,
    inner: Mutex<Inner>,
    wake: Condvar,
}

#[derive(Clone, Default)]
pub(crate) struct Service(Arc<Engine>);

#[derive(Default)]
pub(crate) struct Recent {
    pub probes: Vec<Probe>,
    pub write_error: bool,
    pub dropped_through: Option<u64>,
}

impl Service {
    pub(crate) fn with_journal(journal: Journal) -> Self {
        Self(Arc::new(Engine {
            journal: Some(journal),
            ..Engine::default()
        }))
    }

    pub(crate) fn recent(&self) -> Result<Recent> {
        let inner = self.lock()?;
        Ok(inner
            .view
            .current
            .as_ref()
            .map_or_else(Default::default, |s| Recent {
                probes: s.recent.iter().cloned().collect(),
                write_error: s.archive_error,
                dropped_through: s.dropped_through,
            }))
    }

    pub(crate) fn archiving(&self) -> bool {
        self.lock().map_or(true, |i| {
            i.view
                .current
                .as_ref()
                .is_some_and(|s| s.config.archive && (s.running || s.probing))
        })
    }
    fn lock(&self) -> Result<MutexGuard<'_, Inner>> {
        self.0.inner.lock().map_err(|_| "check_failed")
    }

    pub(crate) fn writing(&self) -> bool {
        self.lock().is_ok_and(|s| s.writing)
    }

    fn view(&self) -> Result<View> {
        Ok(self.lock()?.view.clone())
    }

    fn complete(
        &self,
        id: u32,
        reading: Reading,
        record: impl FnOnce(&Probe) -> bool,
    ) -> Result<bool> {
        let mut inner = self.lock()?;
        let session = inner
            .view
            .current
            .as_mut()
            .filter(|s| s.id == id)
            .ok_or("quality_changed")?;
        let point = session.accept(reading.at_completion(now()));
        inner.view.revision += 1;
        if let Some(point) = point {
            // A slow export, archive read or SQLite sync must not block tray
            // status, Stop or Exit. Once accepted, this sample may finish.
            inner.writing = true;
            drop(inner);
            let saved = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| record(&point)))
                .unwrap_or(false);
            inner = self.lock()?;
            inner.writing = false;
            let session = inner
                .view
                .current
                .as_mut()
                .filter(|s| s.id == id)
                .ok_or("quality_changed")?;
            session.archived(point, saved);
            inner.view.revision += 1;
        }
        Ok(inner.match_active(id))
    }

    fn start(
        &self,
        config: Config,
        previous: Option<u32>,
        publish: impl Fn() + Send + 'static,
        sample: impl Fn(Config, &dyn Fn() -> bool) -> Reading + Send + 'static,
    ) -> Result<View> {
        config.validate()?;
        let mut inner = self.lock()?;
        inner.check(previous)?;
        let id = inner.last_id.checked_add(1).ok_or("quality_changed")?;
        let service = self.clone();
        // The new thread waits for this lock. A failed spawn leaves the prior
        // session intact. An idle or stopped session owns no polling thread.
        std::thread::Builder::new()
            .name("quality".to_owned())
            .spawn(move || {
                service.run(id, config, publish, sample);
            })
            .map_err(|_| "quality_unavailable")?;
        inner.last_id = id;
        inner.view.current = Some(Session::new(id, config));
        inner.view.revision += 1;
        Ok(inner.view.clone())
    }

    fn run(
        &self,
        id: u32,
        config: Config,
        publish: impl Fn(),
        sample: impl Fn(Config, &dyn Fn() -> bool) -> Reading,
    ) {
        let active = || self.lock().is_ok_and(|inner| inner.match_active(id));
        loop {
            let start = Instant::now();
            let result = if active() {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sample(config, &active)))
                    .unwrap_or_else(|_| Reading::empty(now(), Some("probe_unavailable")))
            } else {
                Reading::empty(now(), None)
            };
            let Ok(running) = self.complete(id, result, |point| {
                self.0
                    .journal
                    .as_ref()
                    .is_some_and(|journal| journal.record(point).is_ok())
            }) else {
                return;
            };
            publish();
            if !running {
                return;
            }
            let period = Duration::from_secs(u64::from(config.interval));
            let wait = period
                .checked_sub(start.elapsed())
                .filter(|d| !d.is_zero())
                .unwrap_or(period);
            let Ok(inner) = self.lock() else { return };
            let Ok((mut inner, _)) = self
                .0
                .wake
                .wait_timeout_while(inner, wait, |state| state.match_active(id))
            else {
                return;
            };
            if !inner.match_active(id) {
                return;
            }
            if let Some(session) = &mut inner.view.current {
                session.probing = true;
            }
            inner.view.revision += 1;
            drop(inner);
            publish();
        }
    }

    fn stop(&self, id: u32) -> Result<View> {
        let mut inner = self.lock()?;
        inner.stop(id)?;
        self.0.wake.notify_all();
        Ok(inner.view.clone())
    }

    fn clear(&self, id: u32) -> Result<View> {
        let mut inner = self.lock()?;
        inner.check(Some(id))?;
        inner.view.current = None;
        inner.view.revision += 1;
        Ok(inner.view.clone())
    }

    fn shutdown(&self) {
        if let Ok(mut inner) = self.lock() {
            inner.exiting = true;
            if let Some(id) = inner.view.current.as_ref().map(|s| s.id) {
                let _ = inner.stop(id);
            }
            self.0.wake.notify_all();
        }
    }
}

fn publish(app: &AppHandle) {
    let handle = app.clone();
    // Never hold a service lock while calling the UI or shell. Read the latest
    // revision on the UI thread so a late refresh cannot re-enable a stopped job.
    let _ = app.run_on_main_thread(move || {
        if let Ok(view) = handle.state::<Service>().view() {
            tray::quality_changed(&handle, &view);
            if tray::visible(&handle) {
                let _ = handle.emit_to("main", "quality-change", view);
            }
        }
    });
}

pub(crate) fn stop_from_tray(app: &AppHandle) {
    let service = app.state::<Service>();
    if let Ok(view) = service.view() {
        if let Some(session) = view.current {
            let _ = service.stop(session.id);
            publish(app);
        }
    }
}

pub(crate) fn tooltip(app: &AppHandle) -> &'static str {
    app.state::<Service>()
        .view()
        .map_or("LapraShift", |view| view.tooltip())
}

pub(crate) fn shutdown(app: &AppHandle) {
    app.state::<Service>().shutdown();
}

#[tauri::command]
pub(crate) fn quality_status(service: tauri::State<'_, Service>) -> Result<View> {
    service.view()
}

#[tauri::command]
pub(crate) async fn quality_start(
    window: WebviewWindow,
    config: Config,
    previous: Option<u32>,
) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        config.validate()?;
        let app = window.app_handle();
        let gate = app.state::<launch::batch::Gate>();
        let _guard = gate.acquire()?;
        let service = app.state::<Service>();
        service.lock()?.check(previous)?;
        let visible =
            || window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true);
        if !visible() {
            return Err("hidden");
        }
        if let Some(message) = config.confirmation() {
            if !tray::confirm(&window, "LapraShift · 确认远端检测", &message) {
                return Err("quality_cancelled");
            }
        }
        if !visible() {
            return Err("hidden");
        }
        let handle = app.clone();
        let view = service.start(
            config,
            previous,
            move || publish(&handle),
            |config, active| measure(config, active, https::check),
        )?;
        publish(app);
        Ok(view)
    })
    .await
    .map_err(|_| "check_failed")?
}

#[tauri::command]
pub(crate) fn quality_stop(app: AppHandle, id: u32) -> Result<View> {
    let view = app.state::<Service>().stop(id)?;
    publish(&app);
    Ok(view)
}

#[tauri::command]
pub(crate) async fn quality_clear(app: AppHandle, id: u32) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        let view = app.state::<Service>().clear(id)?;
        app.state::<Journal>().invalidate();
        publish(&app);
        Ok(view)
    })
    .await
    .map_err(|_| "check_failed")?
}

#[cfg(feature = "native-smoke")]
pub fn perf_quality(app: &AppHandle) -> impl FnOnce() -> usize {
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    // The rolling window only retains 120 readings, shorter than a soak run.
    let total = Arc::new(AtomicUsize::new(0));
    let accepted = total.clone();
    let failed = Arc::new(AtomicBool::new(false));
    let seen_error = failed.clone();
    let verify = app.state::<Journal>().perf_archive();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let config = Config {
        archive: true,
        target: Target::Local,
        port: listener.local_addr().unwrap().port(),
        interval: 30,
    };
    let service = app.state::<Service>().inner().clone();
    let app = app.clone();
    let initial = service
        .start(
            config,
            None,
            move || {
                // Check before an old gap or failed reading can roll out of the window.
                let state = app.state::<Service>();
                if state
                    .lock()
                    .unwrap()
                    .view
                    .current
                    .as_ref()
                    .is_some_and(|s| s.readings.iter().any(|r| r.error.is_some()))
                {
                    seen_error.store(true, Ordering::Relaxed);
                }
                publish(&app);
            },
            move |config, active| {
                let reading = measure(config, active, |_, _, _| unreachable!());
                if reading.tcp_ms.is_some() && reading.error.is_none() {
                    listener.accept().expect("expected our loopback connection");
                    accepted.fetch_add(1, Ordering::Relaxed);
                }
                reading
            },
        )
        .unwrap();
    move || {
        let id = initial.current.unwrap().id;
        let mut session = service.stop(id).unwrap().current.unwrap();
        let stopping_probe = session.probing;
        let deadline = Instant::now() + Duration::from_secs(3);
        while session.probing {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
            session = service.view().unwrap().current.unwrap();
        }
        assert!(!session.archive_error && session.recent.is_empty());
        assert!(!session.readings.is_empty());
        assert!(
            !failed.load(Ordering::Relaxed),
            "loopback probe failure or sampling gap"
        );
        assert!(session.readings.iter().all(|r| r.error.is_none()));
        let persisted = verify();
        let completed = total.load(Ordering::Relaxed);
        // Stop may cancel one in-flight connection just after accept.
        assert!(persisted == completed || (stopping_probe && persisted + 1 == completed));
        persisted
    }
}
