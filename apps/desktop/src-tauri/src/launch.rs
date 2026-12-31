use crate::{codex, discord, node_proxy, probe, t3, target::Target, windows_snapshot::Snapshot};
use lapra_core::{plan_route, Capability, Route};
use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{Manager, WebviewWindow};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub(crate) mod batch;
#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Selection {
    id: u32,
    binding: Option<String>,
    name: String,
    path: String,
    running: bool,
    read_only: bool,
    supports_proxy: bool,
    discord_proxy: bool,
    t3_proxy: bool,
    codex_proxy: bool,
    skydive: bool,
    telegram: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview {
    plan: u32,
    args: Vec<String>,
    all_proxy: Option<String>,
    t3_endpoint: Option<String>,
    codex_endpoint: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub(crate) struct Report {
    at: u64,
    request: &'static str,
    probe: &'static str,
    error: Option<&'static str>,
    snapshot: Option<Snapshot>,
}

impl Report {
    fn blank() -> Self {
        Self {
            at: 0,
            request: "skipped",
            probe: "skipped",
            error: None,
            snapshot: None,
        }
    }

    fn finish(mut self, result: Result<()>) -> Self {
        self.error = result.err().or_else(|| self.snapshot.as_ref()?.tcp_error);
        self.at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self
    }

    fn inspect(target: &Target) -> Self {
        let mut report = Self::blank();
        let result = target.observe().map(|s| report.snapshot = Some(s));
        report.finish(result)
    }

    fn submit(target: &Target, route: Route, skydive: bool) -> Self {
        let mut report = Self::blank();
        let result = report.execute(target, route, skydive);
        report.finish(result)
    }

    fn execute(&mut self, target: &Target, route: Route, skydive: bool) -> Result<()> {
        if skydive && target.capability != Capability::CodexDesktop {
            return Err("skydive_unavailable");
        }
        let _image = target.verify_for_launch()?;
        let port = match route {
            Route::Inherit => None,
            Route::Http(port) => Some(port.get()),
        };
        plan_route(
            target.capability,
            target.launch_blocked_by_instance()?,
            port,
        )?;
        let environment = validate_environment(target.capability, route)?;
        if let Some(port) = port {
            if !probe::check(port)? {
                self.probe = "closed";
                return Err("port_closed");
            }
            self.probe = "open";
        }
        if target.capability == Capability::CodexDesktop {
            // Never fall through to a raw WindowsApps image or shell activation.
            let mut child = match codex::spawn(&target.path, environment, skydive) {
                Ok(child) => child,
                Err(error) => {
                    if error == "launch_failed" {
                        self.request = "failed";
                    }
                    return Err(error);
                }
            };
            self.request = "submitted";
            let handoff = codex::check_handoff(&mut child);
            let observed = target.observe().map(|s| self.snapshot = Some(s));
            return handoff.and(observed);
        }
        let mut command = Command::new(&target.path);
        command.current_dir(target.path.parent().ok_or("invalid_target")?);
        if matches!(
            target.capability,
            Capability::T3Code | Capability::DiscordStable | Capability::Telegram
        ) {
            // Desktop apps can outlive us. Do not leave a pipe behind that
            // will start reporting EPIPE when the launcher exits.
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
        }
        if target.capability == Capability::T3Code {
            if !t3::matches_install(&target.path)? {
                return Err("t3_updated");
            }
            if target.launch_blocked_by_instance()? {
                return Err("already_running");
            }
            if let Some(environment) = environment {
                environment.apply(&mut command);
            }
        }
        if target.capability == Capability::DiscordStable {
            if !discord::matches_install(&target.path)? {
                return Err("discord_updated");
            }
            if target.launch_blocked_by_instance()? {
                return Err("already_running");
            }
            discord::configure(&mut command, route);
            #[cfg(test)]
            tests::background_options(&mut command);
        }
        if target.capability == Capability::VerifyArguments {
            // Spawn only our own windowless verifier, without a second WebView.
            command
                .arg(VERIFY)
                .args(route.chromium_args())
                .creation_flags(CREATE_NO_WINDOW);
        }
        self.request = "failed";
        let mut child = command.spawn().map_err(|_| "launch_failed")?;
        self.request = "submitted";
        if target.capability == Capability::VerifyArguments {
            let expected = verifier_code(port.unwrap_or_default());
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if let Some(status) = child.try_wait().map_err(|_| "verification_failed")? {
                    if status.code() == Some(expected) {
                        self.request = "verified";
                        return Ok(());
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            return Err("verification_failed");
        }
        // A launcher may hand off to a different process or exit immediately.
        // A snapshot is independent evidence, not a second launch attempt.
        #[cfg(test)]
        if matches!(
            target.capability,
            Capability::T3Code | Capability::DiscordStable
        ) {
            tests::DESKTOP_CHILD.set(Some(child));
        }
        self.snapshot = Some(target.observe()?);
        Ok(())
    }
}

fn validate_environment(
    capability: Capability,
    route: Route,
) -> Result<Option<node_proxy::Environment>> {
    use node_proxy::Problem;
    match capability {
        Capability::T3Code => {
            return node_proxy::environment(route).map_err(|e| match e {
                Problem::Environment => "t3_environment",
                Problem::Conflict => "t3_conflict",
            })
        }
        Capability::CodexDesktop => {
            codex::preflight()?;
            return node_proxy::environment(route).map_err(|e| match e {
                Problem::Environment => "codex_environment",
                Problem::Conflict => "codex_conflict",
            });
        }
        Capability::DiscordStable => discord::validate_environment(route)?,
        _ => {}
    }
    Ok(None)
}

const VERIFY: &str = "--laprashift-verify-arguments";

fn verifier_code(port: u16) -> i32 {
    0x4c530000 | i32::from(port)
}

/// Only the dedicated internal mode can return a verification code.
/// Its output encodes exactly the optional port received, with no network IO.
pub(crate) fn verifier(args: &[std::ffi::OsString]) -> Option<i32> {
    if args.first()?.as_os_str() != VERIFY {
        return None;
    }
    let port = match &args[1..] {
        [] => 0,
        [arg] => match arg
            .to_str()
            .and_then(|s| s.strip_prefix("--proxy-server=http://127.0.0.1:"))
            .and_then(|v| v.parse::<u16>().ok())
        {
            Some(n) if n > 0 => n,
            _ => return Some(1),
        },
        _ => return Some(1),
    };
    Some(verifier_code(port))
}

enum Plan {
    Ready(u32, Route),
    Used(u32, Report),
}

#[derive(Default)]
pub(crate) struct Session {
    watches: batch::Watches,
    pub(crate) relink: Option<crate::settings::upgrade::PendingRelink>,
    pub(crate) relink_serial: u64,
    serial: u32,
    selected: Option<(u32, Target)>,
    pub(crate) skydive: bool,
    plan: Option<Plan>,
    batch: Option<batch::Pending>,
}

impl Session {
    pub(crate) fn discard_plans(&mut self) {
        self.watches = batch::Watches::default();
        self.selected = None;
        self.plan = None;
        self.batch = None;
        self.relink = None;
    }

    pub(crate) fn select(&mut self, target: Target, kind: &str) -> Result<Selection> {
        self.relink = None;
        let skydive = kind == "skydive";
        if skydive {
            crate::settings::validate_skydive(&target)?;
        }
        let running = target.running()?;
        let id = self.serial.checked_add(1).ok_or("stale_plan")?;
        let selection = Selection {
            id,
            binding: target.preference_key(),
            name: match kind {
                "skydive" => "Skydive".to_owned(),
                "demo" => "内置验证程序".to_owned(),
                _ if target.capability == Capability::CodexDesktop => "ChatGPT / Codex".to_owned(),
                "codex" => "Codex".to_owned(),
                "discord" => "Discord".to_owned(),
                "t3" => "T3 Code".to_owned(),
                "telegram" => "Telegram Desktop".to_owned(),
                _ => target
                    .path
                    .file_name()
                    .ok_or("invalid_target")?
                    .to_string_lossy()
                    .into_owned(),
            },
            path: target
                .path
                .to_string_lossy()
                .trim_start_matches(r"\\?\")
                .to_owned(),
            read_only: target.capability == Capability::InspectOnly,
            supports_proxy: target.capability.supports_proxy(),
            discord_proxy: target.capability == Capability::DiscordStable,
            t3_proxy: target.capability == Capability::T3Code,
            skydive,
            codex_proxy: target.capability == Capability::CodexDesktop,
            telegram: target.capability == Capability::Telegram,
            running,
        };
        self.serial = id;
        self.plan = None;
        self.skydive = skydive;
        self.selected = Some((id, target));
        self.batch = None;
        Ok(selection)
    }

    pub(crate) fn target(&self, id: u32) -> Result<&Target> {
        match &self.selected {
            Some((current, target)) if *current == id => Ok(target),
            _ => Err("stale_plan"),
        }
    }

    fn prepare(&mut self, id: u32, port: Option<u16>) -> Result<Preview> {
        // An old WebView response must not invalidate a newer selection.
        self.target(id)?;
        self.plan = None;
        self.batch = None;
        let target = self.target(id)?;
        if self.skydive {
            crate::settings::validate_skydive(target)?;
        }
        let _image = target.recheck()?;
        let route = plan_route(
            target.capability,
            target.launch_blocked_by_instance()?,
            port,
        )?;
        let environment = validate_environment(target.capability, route)?;
        let endpoint = environment.and_then(|_| route.http_uri());
        let (t3_endpoint, codex_endpoint) = if target.capability == Capability::CodexDesktop {
            (None, endpoint)
        } else {
            (endpoint, None)
        };
        let all_proxy = target.capability.all_proxy(route);
        self.serial = self.serial.checked_add(1).ok_or("stale_plan")?;
        self.plan = Some(Plan::Ready(self.serial, route));
        Ok(Preview {
            plan: self.serial,
            args: {
                let mut args = route.chromium_args();
                if self.skydive {
                    args.push(codex::SKYDIVE_ARG.to_owned());
                }
                args
            },
            all_proxy,
            t3_endpoint,
            codex_endpoint,
        })
    }

    fn submit(&mut self, id: u32) -> Result<Report> {
        let route = match &self.plan {
            Some(Plan::Used(number, report)) if id == *number => return Ok(report.clone()),
            Some(Plan::Ready(number, route)) if id == *number => *route,
            _ => return Err("stale_plan"),
        };
        self.plan = None;
        let (_, target) = self.selected.as_ref().ok_or("stale_plan")?;
        let report = Report::submit(target, route, self.skydive);
        self.plan = Some(Plan::Used(id, report.clone()));
        Ok(report)
    }
}

pub(crate) type State = Arc<Mutex<Session>>;

// No two launch or observation jobs can overlap. File I/O, the native
// dialog, TCP preflight and process enumeration never run on the UI thread.
pub(crate) async fn run<T: Send + 'static>(
    state: tauri::State<'_, State>,
    job: impl FnOnce(&mut Session) -> Result<T> + Send + 'static,
) -> Result<T> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = state.lock().map_err(|_| "check_failed")?;
        job(&mut session)
    })
    .await
    .map_err(|_| "check_failed")?
}

#[tauri::command]
pub(crate) async fn select_target(
    window: WebviewWindow,
    state: tauri::State<'_, State>,
    kind: String,
) -> Result<Option<Selection>> {
    let owner = window.hwnd().map_err(|_| "invalid_target")?.0 as isize;
    run(state, move |session| {
        if kind == "t3" {
            if let Ok(entries) = crate::settings::entries(window.app_handle()) {
                if let Some(target) = crate::settings::upgrade::saved_t3(&entries)? {
                    return session.select(target, &kind).map(Some);
                }
            }
        }
        let Some(mut target) =
            Target::select(if kind == "skydive" { "codex" } else { &kind }, owner)?
        else {
            return Ok(None);
        };
        if target.capability.supports_proxy() && kind != "demo" {
            if let Ok(entries) = crate::settings::entries(window.app_handle()) {
                crate::settings::upgrade::associate(&mut target, &entries)?;
            }
        }
        session.select(target, &kind).map(Some)
    })
    .await
}

#[tauri::command]
pub(crate) async fn prepare_launch(
    state: tauri::State<'_, State>,
    id: u32,
    port: Option<u16>,
) -> Result<Preview> {
    run(state, move |session| session.prepare(id, port)).await
}

#[tauri::command]
pub(crate) async fn submit_launch(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    journal: tauri::State<'_, crate::journal::Journal>,
    plan: u32,
) -> Result<Report> {
    let history = journal.inner().clone();
    run(state, move |session| {
        let fresh = match session.plan {
            Some(Plan::Ready(id, route)) if id == plan => Some(route),
            _ => None,
        };
        let report = session.submit(plan)?;
        // Cached replies for a repeated click must not create new events.
        if let Some(route) = fresh {
            let binding = session
                .selected
                .as_ref()
                .and_then(|(_, target)| target.preference_key());
            let port = match route {
                Route::Inherit => None,
                Route::Http(n) => Some(n.get()),
            };
            history.launch(
                binding,
                port,
                batch::Action::Start,
                session.skydive,
                report.request,
                report.error,
            );
            crate::tray::refresh_shortcuts(&app);
        }
        Ok(report)
    })
    .await
}

#[tauri::command]
pub(crate) async fn inspect_target(state: tauri::State<'_, State>, id: u32) -> Result<Report> {
    run(state, move |session| {
        Ok(Report::inspect(session.target(id)?))
    })
    .await
}

#[tauri::command]
pub(crate) async fn sample_target(
    window: WebviewWindow,
    state: tauri::State<'_, State>,
    id: u32,
) -> Result<crate::windows_snapshot::Sample> {
    // Reject rather than queue work behind a launch or a file dialog.
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let session = state.try_lock().map_err(|_| "busy")?;
        if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
            return Err("hidden");
        }
        let target = session.target(id)?;
        if target.capability == Capability::VerifyArguments {
            return Err("invalid_target");
        }
        let _guard = target.recheck()?;
        crate::windows_snapshot::sample(&target.path)
    })
    .await
    .map_err(|_| "check_failed")?
}
