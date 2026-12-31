//! Opt-in, one global model. No credentials in settings/exports or startup reads.
mod cli;
pub(crate) mod effort;
pub(crate) mod favorites;
mod protocol;
#[cfg(test)]
mod tests;
mod transport;
mod vault;
use lapra_core::credentials::{Cleanup, CredentialStore, Entry};
use protocol::Exchange;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tauri::{Manager, WebviewWindow};

type Result<T> = std::result::Result<T, &'static str>;
const STORAGE: &str = "storage";
fn identifier(s: &str) -> bool {
    (1..=200).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:+/@~".contains(&b))
        && !s.contains("://")
        && !s.starts_with('-')
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Config {
    source: String,
    provider: String,
    base_url: String,
    api: String,
    model: String,
    auth: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proxy_port: Option<u16>,
}
impl Config {
    fn validate(&self, listing: bool) -> Result<()> {
        transport::validate_proxy(&self.base_url, self.proxy_port)?;
        let valid = match self.source.as_str() {
            "pi" => {
                self.auth == "pi"
                    && identifier(&self.provider)
                    && !listing
                    && self.proxy_port.is_none()
            }
            "custom" => {
                self.provider == "custom" && matches!(self.auth.as_str(), "none" | "bearer")
            }
            _ => false,
        };
        if !valid
            || !matches!(self.api.as_str(), "chat" | "responses")
            || !(identifier(&self.model) || listing && self.model.is_empty())
        {
            return Err("invalid");
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Preferences {
    revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pi_exe: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved_pi: Option<PathBuf>,
    current: Option<Config>,
    previous: Option<Config>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connection: Option<Config>,
    credentials: BTreeMap<String, u64>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            revision: 1,
            pi_exe: None,
            approved_pi: None,
            current: None,
            previous: None,
            connection: None,
            credentials: BTreeMap::new(),
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    revision: u64,
    current: Option<Config>,
    previous: Option<Config>,
    connection: Option<Config>,
    saved_bases: Vec<String>,
    favorites: Vec<Config>,
    inactive_favorites: Vec<usize>,
    #[serde(skip)]
    pi_exe: Option<PathBuf>,
    library_revision: Option<u64>,
    library_unavailable: bool,
    #[serde(flatten)]
    effort: effort::Info,
    cleanup_failed: bool,
}
impl Preferences {
    fn switch_pi(&mut self, selected: Option<PathBuf>) {
        self.pi_exe = selected;
        self.approved_pi = None;
        self.current.take_if(|c| c.source == "pi");
        self.previous.take_if(|c| c.source == "pi");
        self.revision += 1;
    }
    fn read(path: &Path) -> Result<Self> {
        let file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            _ => return Err(STORAGE),
        };
        let mut bytes = Vec::new();
        file.take(65537)
            .read_to_end(&mut bytes)
            .map_err(|_| STORAGE)?;
        if bytes.len() > 65536 {
            return Err(STORAGE);
        }
        let p: Self = serde_json::from_slice(&bytes).map_err(|_| STORAGE)?;
        if !(1..9_007_199_254_740_991).contains(&p.revision)
            || p.credentials.len() > 32
            || p.credentials.iter().any(|(base, id)| {
                *id == 0 || *id > p.revision || transport::validate_base(base).is_err()
            })
            || p.connection
                .as_ref()
                .is_some_and(|c| c.source != "custom" || c.validate(true).is_err())
            || p.current
                .iter()
                .chain(p.previous.iter())
                .any(|c| c.validate(false).is_err())
        {
            return Err(STORAGE);
        }
        Ok(p)
    }
    fn status(self) -> Status {
        Status {
            revision: self.revision,
            current: self.current,
            previous: self.previous,
            connection: self.connection,
            saved_bases: self.credentials.into_keys().collect(),
            cleanup_failed: false,
            favorites: Vec::new(),
            inactive_favorites: Vec::new(),
            pi_exe: self.pi_exe,
            library_revision: None,
            library_unavailable: false,
            effort: effort::Info::default(),
        }
    }
    fn check(&self, revision: u64) -> Result<()> {
        if self.revision != revision {
            return Err("stale");
        }
        Ok(())
    }
    fn write(&self, path: &Path) -> Result<()> {
        if self.credentials.len() > 32 || self.revision >= 9_007_199_254_740_991 {
            return Err(STORAGE);
        }
        write_record(path, self)
    }
    fn key<'a>(&self, config: &Config, key: &'a str) -> Result<Option<Cow<'a, str>>> {
        if config.auth != "bearer" {
            if !key.is_empty() {
                return Err("invalid");
            }
            return Ok(None);
        }
        if key.is_empty() {
            let id = *self
                .credentials
                .get(&config.base_url)
                .ok_or("missing_key")?;
            return vault::SystemStore
                .read(Entry {
                    address: &config.base_url,
                    version: id,
                })
                .map(|value| Some(Cow::Owned(value)))
                .map_err(|err| err.code());
        }
        if key.len() > 2048 || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("invalid");
        }
        Ok(Some(Cow::Borrowed(key)))
    }
    fn apply(
        self,
        path: &Path,
        revision: u64,
        config: Option<Config>,
        key: &str,
    ) -> Result<Status> {
        self.persist(path, revision, config, key, true)
    }
    fn persist(
        mut self,
        path: &Path,
        revision: u64,
        config: Option<Config>,
        key: &str,
        activate: bool,
    ) -> Result<Status> {
        self.check(revision)?;
        if !activate && config.as_ref().is_none_or(|c| c.source != "custom") {
            return Err("invalid");
        }
        let mut pending = None;
        self.revision += 1;
        if let Some(c) = &config {
            c.validate(!activate)?;
            self.key(c, key)?;
            if c.source == "custom" {
                self.connection = Some(c.clone());
            }
            if !key.is_empty() {
                let base = c.base_url.clone();
                let old = self.credentials.insert(base.clone(), self.revision);
                if self.credentials.len() > 32 {
                    return Err(STORAGE);
                }
                pending = Some((base, old));
            }
        } else if !key.is_empty() {
            return Err("invalid");
        }
        if activate && self.current != config {
            self.previous = self.current.take();
            self.current = config;
        }
        let cleanup = match pending {
            Some((base, old)) => Entry {
                address: &base,
                version: self.revision,
            }
            .replace(&vault::SystemStore, old, key, || self.write(path))?,
            None => {
                self.write(path)?;
                Cleanup::Complete
            }
        };
        Ok(Status {
            cleanup_failed: cleanup == Cleanup::Failed,
            ..self.status()
        })
    }
    fn forget(mut self, path: &Path, revision: u64, base: &str) -> Result<Status> {
        self.check(revision)?;
        let version = self.credentials.remove(base).ok_or("stale")?;
        self.revision += 1;
        let cleanup = Entry {
            address: base,
            version,
        }
        .forget(&vault::SystemStore, || self.write(path))?;
        Ok(Status {
            cleanup_failed: cleanup == Cleanup::Failed,
            ..self.status()
        })
    }
}
fn write_record(path: &Path, value: &impl Serialize) -> Result<()> {
    let data = serde_json::to_vec(value).map_err(|_| STORAGE)?;
    if data.len() > 65536 {
        return Err(STORAGE);
    }
    std::fs::create_dir_all(path.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(|_| STORAGE)?;
    let result = f.write_all(&data).and_then(|_| f.sync_all());
    drop(f);
    if result.and_then(|_| std::fs::rename(&tmp, path)).is_err() {
        let _ = std::fs::remove_file(tmp);
        return Err(STORAGE);
    }
    Ok(())
}

struct Job {
    ticket: String,
    stopped: Arc<AtomicBool>,
}
// Bind a catalog to the displayed executable. Never authorize another
// installation just because it advertises the same provider and model.
#[derive(Default)]
struct Catalog {
    shown: Option<PathBuf>,
    models: Vec<Config>,
}
impl Catalog {
    fn display(&mut self, exe: Option<&Path>) {
        if self.shown.as_deref() != exe {
            self.models.clear();
            self.shown = exe.map(Path::to_owned);
        }
    }
    fn check(&self, path: &Path) -> Result<()> {
        if self.shown.as_deref() != Some(path) {
            return Err("stale");
        }
        Ok(())
    }
    fn approve(&self, c: &Config, exe: &Path) -> Result<PathBuf> {
        self.check(exe)?;
        if !self.models.contains(c) {
            return Err("stale");
        }
        Ok(exe.to_owned())
    }
}
struct Service {
    path: Option<PathBuf>,
    job: Mutex<Option<Job>>,
    // Only CLI selections explicitly returned during this process may be applied.
    choices: Mutex<Catalog>,
    discovery: Mutex<effort::Discovery>,
    workers: Arc<tokio::sync::Semaphore>,
}
pub(crate) fn install(app: &tauri::App, hidden: bool) {
    let path = (!hidden)
        .then(|| {
            app.path()
                .app_local_data_dir()
                .ok()
                .map(|p| p.join("ai-service-v1.json"))
        })
        .flatten();
    app.manage(Service {
        path,
        job: Mutex::new(None),
        choices: Mutex::new(Catalog::default()),
        discovery: Mutex::new(effort::Discovery::default()),
        workers: Arc::new(tokio::sync::Semaphore::new(2)),
    });
}
fn visible(window: &WebviewWindow) -> bool {
    window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true)
}
fn path(service: &Service) -> Result<&Path> {
    service.path.as_deref().ok_or(STORAGE)
}
fn approve_candidate(service: &Service, prefs: &mut Preferences, c: &Config) -> Result<()> {
    if c.source == "pi" {
        let location = cli::locate(prefs.pi_exe.as_deref());
        prefs.approved_pi = Some(
            service
                .choices
                .lock()
                .map_err(|_| STORAGE)?
                .approve(c, location.exe()?)?,
        );
    }
    Ok(())
}
#[tauri::command]
pub(crate) async fn ai_pi_info(window: WebviewWindow, probe: bool) -> Result<cli::Info> {
    if !visible(&window) {
        return Err("hidden");
    }
    let service = window.state::<Service>();
    let prefs = Preferences::read(path(&service)?)?;
    if !probe {
        let info = cli::locate(prefs.pi_exe.as_deref());
        service
            .choices
            .lock()
            .map_err(|_| STORAGE)?
            .display(info.exe().ok());
        return Ok(info);
    }
    job(
        window,
        "00000000-0000-0000-0000-000000000000".into(),
        move |service, active| {
            Preferences::read(path(service)?)?.check(prefs.revision)?;
            let mut info = cli::locate(prefs.pi_exe.as_deref());
            service
                .choices
                .lock()
                .map_err(|_| STORAGE)?
                .check(info.exe()?)?;
            info.version = Some(cli::version(info.exe()?, active)?);
            Ok(info)
        },
    )
    .await
}

// The webview can only trigger the Windows picker. It cannot supply an
// executable name or cause a new CLI to run before the user trusts it.
#[tauri::command]
pub(crate) fn ai_pi_pick(
    window: WebviewWindow,
    revision: u64,
    reset: bool,
) -> Result<Option<Status>> {
    if !visible(&window) {
        return Err("hidden");
    }
    let service = window.state::<Service>();
    let file = path(&service)?;
    Preferences::read(file)?.check(revision)?;
    if std::env::var_os("LAPRASHIFT_PI_EXE").is_some() {
        return Err("stale");
    }
    let selected = if reset {
        None
    } else {
        let owner = window.hwnd().map_err(|_| "hidden")?.0 as isize;
        let Some(exe) = crate::target::pick_exe(owner).map_err(|_| "invalid")? else {
            return Ok(None);
        };
        if !cli::pi_exe(&exe) || exe.to_str().is_none() {
            return Err("pi_missing");
        }
        Some(exe)
    };
    let label = selected
        .as_ref()
        .map_or_else(|| "恢复自动查找".into(), |p| p.display().to_string());
    let notice=format!("{label}\n\n只使用来源可信的程序。更改后将清除已有 Pi 模型选择，需要重新读取并确认。不会更改 Pi 的配置。");
    if !visible(&window) || !crate::tray::confirm(&window, "更改 Pi 程序", &notice) {
        return Ok(None);
    }
    let slot = service.job.lock().map_err(|_| "busy")?;
    if slot.is_some() {
        return Err("busy");
    }
    let mut prefs = Preferences::read(file)?;
    prefs.check(revision)?;
    prefs.switch_pi(selected);
    let mut choices = service.choices.lock().map_err(|_| STORAGE)?;
    prefs.write(file)?;
    *choices = Catalog::default();
    Ok(Some(prefs.status().with_library(file)))
}

#[tauri::command]
pub(crate) fn ai_status(window: WebviewWindow) -> Result<Status> {
    if !visible(&window) {
        return Err("hidden");
    }
    let service = window.state::<Service>();
    if service.path.is_none() {
        return Ok(Preferences::default().status());
    }
    let file = path(&service)?;
    Ok(Preferences::read(file)?.status().with_library(file))
}
#[tauri::command]
pub(crate) fn ai_save(
    window: WebviewWindow,
    revision: u64,
    config: Option<Config>,
    key: String,
) -> Result<Status> {
    if !visible(&window) {
        return Err("hidden");
    }
    let service = window.state::<Service>();
    let lock = service.job.lock().map_err(|_| "busy")?;
    if lock.is_some() {
        return Err("busy");
    }
    let file = path(&service)?;
    let mut prefs = Preferences::read(file)?;
    if let Some(c) = &config {
        approve_candidate(&service, &mut prefs, c)?
    }
    if !key.is_empty() {
        *service.discovery.lock().map_err(|_| STORAGE)? = effort::Discovery::default();
    }
    Ok(prefs
        .apply(file, revision, config, &key)?
        .with_library(file))
}
// Saving a receiver before model discovery must never require a network
// request or replace the globally selected model or its rollback entry.
#[tauri::command]
pub(crate) fn ai_save_connection(
    window: WebviewWindow,
    revision: u64,
    config: Config,
    key: String,
) -> Result<Status> {
    if !visible(&window) {
        return Err("hidden");
    }
    let service = window.state::<Service>();
    let lock = service.job.lock().map_err(|_| "busy")?;
    if lock.is_some() {
        return Err("busy");
    }
    let file = path(&service)?;
    if !key.is_empty() {
        *service.discovery.lock().map_err(|_| STORAGE)? = effort::Discovery::default();
    }
    Ok(Preferences::read(file)?
        .persist(file, revision, Some(config), &key, false)?
        .with_library(file))
}
#[tauri::command]
pub(crate) fn ai_forget(window: WebviewWindow, revision: u64, base_url: String) -> Result<Status> {
    if !visible(&window) {
        return Err("hidden");
    }
    let service = window.state::<Service>();
    let lock = service.job.lock().map_err(|_| "busy")?;
    if lock.is_some() {
        return Err("busy");
    }
    let file = path(&service)?;
    *service.discovery.lock().map_err(|_| STORAGE)? = effort::Discovery::default();
    Ok(Preferences::read(file)?
        .forget(file, revision, &base_url)?
        .with_library(file))
}
#[tauri::command]
pub(crate) fn ai_cancel(window: WebviewWindow, ticket: String) -> Result<()> {
    let service = window.state::<Service>();
    if let Some(j) = service
        .job
        .lock()
        .map_err(|_| "busy")?
        .as_ref()
        .filter(|j| j.ticket == ticket)
    {
        j.stopped.store(true, Ordering::Release);
    }
    Ok(())
}
async fn job<T: Send + 'static>(
    window: WebviewWindow,
    ticket: String,
    work: impl FnOnce(&Service, &dyn Fn() -> bool) -> Result<T> + Send + 'static,
) -> Result<T> {
    if !visible(&window) {
        return Err("hidden");
    }
    let service = window.state::<Service>();
    path(&service)?;
    if ticket.len() != 36 || !ticket.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Err("invalid");
    }
    let stopped = Arc::new(AtomicBool::new(false));
    // A cancelled synchronous WinHTTP call may still be draining. Allow
    // one replacement without allowing an unbounded queue of workers.
    let permit = service
        .workers
        .clone()
        .try_acquire_owned()
        .map_err(|_| "busy")?;
    {
        let mut slot = service.job.lock().map_err(|_| "busy")?;
        if slot.is_some() {
            return Err("busy");
        }
        *slot = Some(Job {
            ticket,
            stopped: stopped.clone(),
        });
    }
    let target = window.clone();
    let worker = stopped.clone();
    let mut handle = tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        let service = target.state::<Service>();
        let active = || !worker.load(Ordering::Acquire);
        if !active() || !visible(&target) {
            return Err("cancelled");
        }
        work(&service, &active)
    });
    loop {
        if let Ok(result) =
            tokio::time::timeout(std::time::Duration::from_millis(120), &mut handle).await
        {
            *service.job.lock().map_err(|_| "busy")? = None;
            if stopped.load(Ordering::Acquire) || !visible(&window) {
                return Err("cancelled");
            }
            return result.map_err(|_| "protocol")?;
        }
        if !visible(&window) {
            stopped.store(true, Ordering::Release)
        }
        if stopped.load(Ordering::Acquire) {
            *service.job.lock().map_err(|_| "busy")? = None;
            return Err("cancelled");
        }
    }
}
#[tauri::command]
pub(crate) async fn ai_choices(
    window: WebviewWindow,
    source: String,
    ticket: String,
) -> Result<Vec<cli::Choice>> {
    if source != "pi" {
        return Err("invalid");
    }
    job(window, ticket, |service, active| {
        let prefs = Preferences::read(path(service)?)?;
        let location = cli::locate(prefs.pi_exe.as_deref());
        {
            let mut seen = service.choices.lock().map_err(|_| STORAGE)?;
            seen.models.clear();
            seen.check(location.exe()?)?;
        }
        let mut choices = cli::list(location.exe()?, active)?;
        choices.retain(|c| c.config.validate(false).is_ok());
        let mut seen = service.choices.lock().map_err(|_| STORAGE)?;
        if !active() {
            return Err("cancelled");
        }
        seen.check(location.exe()?)?;
        seen.models = choices.iter().map(|c| c.config.clone()).collect();
        if choices.is_empty() {
            return Err("pi_empty");
        }
        Ok(choices)
    })
    .await
}

#[cfg(test)]
fn exchange(prefs: &Preferences, r: &Exchange, active: &dyn Fn() -> bool) -> Result<Value> {
    exchange_observed(prefs, r, active, |_| {})
}

fn exchange_observed(
    prefs: &Preferences,
    r: &Exchange,
    active: &dyn Fn() -> bool,
    observe: impl FnOnce(&Value),
) -> Result<Value> {
    let c = &r.config;
    c.validate(r.task == "models")?;
    if let Some(revision) = r.revision {
        prefs.check(revision)?;
        if prefs.current.as_ref() != Some(c) || !r.key.is_empty() {
            return Err("stale");
        }
    }
    let body = r.payload()?;
    let key = prefs.key(c, &r.key)?;
    if !active() {
        return Err("cancelled");
    }
    if c.source == "pi" {
        let location = cli::locate(prefs.pi_exe.as_deref());
        if prefs.approved_pi.as_deref() != Some(location.exe()?) {
            return Err("stale");
        }
        return cli::complete(
            location.exe()?,
            c,
            r.system()?,
            &r.input.as_ref().ok_or("invalid")?.to_string(),
            r.effort.as_deref(),
            active,
        );
    }
    let api = if body.is_none() { "models" } else { &c.api };
    let response = transport::request(
        &c.base_url,
        api,
        key.as_deref(),
        body.as_ref(),
        c.proxy_port,
        active,
    )?;
    observe(&response);
    if api != "models" {
        return Ok(protocol::reported_completion(api, &response));
    }
    protocol::extract(api, &response)
}
#[tauri::command]
pub(crate) async fn ai_exchange(window: WebviewWindow, request: Exchange) -> Result<Value> {
    job(window, request.ticket.clone(), move |service, active| {
        let mut prefs = Preferences::read(path(service)?)?;
        if request.revision.is_none() {
            approve_candidate(service, &mut prefs, &request.config)?
        } else {
            favorites::authorize(path(service)?, &mut prefs, &request)?;
        }
        let mut request = request;
        let file = path(service)?;
        service
            .discovery
            .lock()
            .map_err(|_| STORAGE)?
            .prepare(file, &mut request)?;
        let mut hints = None;
        let response = exchange_observed(&prefs, &request, active, |reply| {
            if request.task == "models" {
                // A draft credential may belong to another account. Never share
                // its discovery metadata with saved tasks or future requests.
                hints = Some(if request.key.is_empty() {
                    effort::Discovery::from_list(&request.config, reply)
                } else {
                    effort::Discovery::default()
                });
            }
        });
        if let Some(discovery) = hints {
            let result = discovery.listing(response?);
            let mut cache = service.discovery.lock().map_err(|_| STORAGE)?;
            if !active() {
                return Err("cancelled");
            }
            *cache = discovery;
            return Ok(result);
        }
        if request.config.source == "pi"
            && matches!(response, Err("stale" | "pi_mismatch"))
            && active()
        {
            service.choices.lock().map_err(|_| STORAGE)?.models.clear();
        }
        response
    })
    .await
}
