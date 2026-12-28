//! ChatGPT, Codex, and Skydive use a single packaged desktop host. Only the
//! verified App execution alias can be launched, and only from a cold state.
//! The packaged image is used for identity and observation, never as a command.
mod package;

use crate::{
    node_proxy::Environment,
    windows_snapshot::{candidates, desktop_host, same_path},
};
use std::ffi::OsStr;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, &'static str>;

pub(crate) const SKYDIVE_ARG: &str = "--open-skydive";

// app\ChatGPT.exe in the registered x64 Store package 26.1218.6710.0.
pub(crate) const DIGEST: [u8; 32] = [
    0x21, 0x3e, 0x9f, 0x9d, 0x4e, 0xd7, 0xae, 0xf6, 0xbe, 0x06, 0xb2, 0x02, 0xe2, 0x74, 0x49, 0x50,
    0x18, 0x0b, 0x73, 0x8f, 0xc3, 0xe5, 0xd5, 0xf1, 0xf0, 0xe4, 0x63, 0xc3, 0x44, 0xfb, 0xc0, 0x08,
];

pub(crate) fn installed() -> Result<PathBuf> {
    package::host()
}

pub(crate) fn matches_install(path: &Path) -> Result<bool> {
    same_path(path, &installed()?)
}

// Target verifies and holds the host image. For the secondary entry, also
// pin the declaration from the very same package through CreateProcess.
fn verify_entry(path: &Path, skydive: bool) -> Result<Option<File>> {
    let host = installed()?;
    if !same_path(path, &host)? {
        return Err("codex_updated");
    }
    skydive
        .then(|| package::skydive_manifest(&host))
        .transpose()
}

pub(crate) fn check_skydive(path: &Path) -> Result<()> {
    verify_entry(path, true).map(drop)
}

// A different packaged host, an activation in progress, or an ambiguous
// desktop image is a reason to stop. Never treat a CLI as a desktop host.
fn occupied(target: &Path, paths: impl IntoIterator<Item = PathBuf>) -> Result<bool> {
    let mut found = false;
    for path in paths {
        if same_path(target, &path)? {
            found = true;
        } else if desktop_host("codex", &path)
            || path
                .file_name()
                .is_some_and(|name| !name.eq_ignore_ascii_case("codex.exe"))
        {
            return Err("codex_busy");
        }
    }
    Ok(found)
}

pub(crate) fn running(target: &Path) -> Result<bool> {
    let names = [
        "ChatGPT.exe",
        "Codex.exe",
        "Skydive.exe",
        "chatgpt-desktop.exe",
        "openai-skydive-taskbar.exe",
    ];
    let names = names.map(OsStr::new);
    occupied(
        target,
        candidates(&names)?.into_iter().map(|(path, _)| path),
    )
}

// Windows can return from CreateProcess before a desktop process is visible.
// Keep this separate from per-plan replay protection across selection changes.
#[derive(Default)]
struct Handoff(Option<Instant>);
static HANDOFF: Mutex<Handoff> = Mutex::new(Handoff(None));

impl Handoff {
    fn available(&self) -> Result<()> {
        if self
            .0
            .is_some_and(|time| time.elapsed() < Duration::from_secs(30))
        {
            Err("codex_pending")
        } else {
            Ok(())
        }
    }

    fn submit<T>(
        &mut self,
        check: impl FnOnce() -> Result<bool>,
        start: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        self.available()?;
        if check()? {
            return Err("already_running");
        }
        let result = start()?;
        self.0 = Some(Instant::now());
        Ok(result)
    }
}

pub(crate) fn preflight() -> Result<()> {
    HANDOFF.lock().map_err(|_| "check_failed")?.available()?;
    package::alias()?;
    Ok(())
}

fn command(
    alias: &Path,
    directory: &Path,
    environment: Option<Environment>,
    skydive: bool,
) -> Command {
    let mut command = Command::new(alias);
    command
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(environment) = environment {
        environment.apply(&mut command);
    }
    if skydive {
        command.arg(SKYDIVE_ARG);
    }
    command
}

pub(crate) fn spawn(
    target: &Path,
    environment: Option<Environment>,
    skydive: bool,
) -> Result<Child> {
    let (alias, _alias_guard) = package::alias()?;
    let _manifest_guard = verify_entry(target, skydive)?;
    // Alias layout is LocalAppData\Microsoft\WindowsApps\<family>\<alias>.
    let directory = alias.ancestors().nth(4).ok_or("codex_alias")?;
    let mut process = command(&alias, directory, environment, skydive);
    HANDOFF.lock().map_err(|_| "check_failed")?.submit(
        || running(target),
        || process.spawn().map_err(|_| "launch_failed"),
    )
}

// A failed activation must not silently retry through a different entry point.
pub(crate) fn check_handoff(child: &mut Child) -> Result<()> {
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        if let Some(exit) = child.try_wait().map_err(|_| "check_failed")? {
            return if exit.success() {
                Ok(())
            } else {
                Err("codex_early_exit")
            };
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
