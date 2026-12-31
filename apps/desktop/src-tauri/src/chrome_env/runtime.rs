use super::sample::{Baseline, Group, Members};
use super::storage::{DirectoryId, Profile};
use super::{unique_id, Children, Choice, Result, View, UNAVAILABLE};
use crate::publisher::{self, Product};
use crate::windows_snapshot::same_path;
use crate::{probe, restart, target::Target};
use lapra_core::Route;
use std::ffi::OsString;
use std::fs::{self, File};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::core::{w, GUID};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows_sys::Win32::Globalization::lstrlenW;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_ANY,
    RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY,
};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, SHGetKnownFolderPath,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE,
};

#[cfg(test)]
mod smoke;

const CHANGED: &str = "instance_changed";

pub(super) struct Running {
    child: Child,
    path: PathBuf,
    directory: DirectoryId,
    port: Option<u16>,
    baseline: Option<Baseline>,
    confirmation: Option<(String, Members)>,
}

fn installed(folder: &GUID) -> Option<(PathBuf, File)> {
    let mut raw = null_mut();
    // Copy only the Windows known-folder path and release its COM allocation.
    let base = unsafe {
        let hr = SHGetKnownFolderPath(folder, 0, null_mut(), &mut raw);
        let path = (hr >= 0 && !raw.is_null()).then(|| {
            let units = std::slice::from_raw_parts(raw, lstrlenW(raw) as usize);
            PathBuf::from(OsString::from_wide(units))
        });
        CoTaskMemFree(raw.cast());
        path?
    };
    let path = base.join(r"Google\Chrome\Application\chrome.exe");
    let target = Target::file(&path).ok()?;
    if !same_path(&path, &target.path).ok()? {
        return None;
    }
    let image = target.recheck().ok()??;
    publisher::verified(&image, &target.path, Product::Chrome).then_some((target.path, image))
}

fn installation() -> Result<(PathBuf, File)> {
    [
        &FOLDERID_ProgramFiles,
        &FOLDERID_ProgramFilesX86,
        &FOLDERID_LocalAppData,
    ]
    .into_iter()
    .find_map(installed)
    .ok_or("chrome_unavailable")
}

fn check_policy(product: &str) -> Result<()> {
    // UserDataDir takes precedence over the flag. Reject both explicit policy
    // and inaccessible policy keys; never read or expand the configured path.
    let key: Vec<_> = format!(r"SOFTWARE\Policies\Google\{product}")
        .encode_utf16()
        .chain([0])
        .collect();
    for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for view in [RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY] {
            let mut size = 0;
            let status = unsafe {
                RegGetValueW(
                    hive,
                    key.as_ptr(),
                    w!("UserDataDir"),
                    view | RRF_NOEXPAND | RRF_RT_ANY,
                    null_mut(),
                    null_mut(),
                    &mut size,
                )
            };
            if !matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
                return Err("chrome_policy");
            }
        }
    }
    Ok(())
}

// Chrome's Windows ProcessSingleton creates a message-only window named
// after the absolute data directory. No tab, title, or command-line scan.
fn owner(path: &Path) -> Result<Option<u32>> {
    let title: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let find = |after| unsafe {
        FindWindowExW(
            HWND_MESSAGE,
            after,
            w!("Chrome_MessageWindow"),
            title.as_ptr(),
        )
    };
    let hwnd = find(null_mut());
    if hwnd.is_null() {
        return Ok(None);
    }
    let mut pid = 0;
    if unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } == 0 || pid == 0 || !find(hwnd).is_null()
    {
        return Err("instance_unknown");
    }
    Ok(Some(pid))
}

fn idle(path: &Path) -> Result<bool> {
    if owner(path)?.is_some() {
        return Ok(false);
    }
    // A lock alone (e.g. another desktop or a starting browser) does not
    // authorize any process operation, but must still block another launch.
    match fs::symlink_metadata(path.join("lockfile")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
        _ => Err("instance_unknown"),
    }
}

fn reap(children: &mut Children, id: &str) {
    if children
        .get_mut(id)
        .is_some_and(|running| matches!(running.child.try_wait(), Ok(Some(_))))
    {
        children.remove(id);
    }
}

pub(super) fn arguments(path: &Path, route: Route) -> Result<Vec<String>> {
    let path = path.to_str().ok_or(UNAVAILABLE)?;
    if path.contains('"') || path.chars().any(char::is_control) {
        return Err(UNAVAILABLE);
    }
    // Chrome can open a new window when its first-run welcome window receives
    // a shutdown request. Only skip onboarding for these independent profiles.
    let mut args = vec![format!("--user-data-dir={path}"), "--no-first-run".into()];
    args.extend(route.chromium_args());
    Ok(args)
}

pub(super) fn launch(
    children: &mut Children,
    id: String,
    profile: Profile,
    choice: &Choice,
    current: impl FnOnce() -> Result<()>,
) -> Result<()> {
    reap(children, &id);
    if children.contains_key(&id) || !idle(&profile.path)? {
        return Err("already_running");
    }
    let args = arguments(&profile.path, Route::from_port(choice.port)?)?;
    let (path, _image) = installation()?;
    if let Some(port) = choice.port {
        if !probe::check(port)? {
            return Err("proxy_unavailable");
        }
    }
    // Chromium can fall back to its default profile for an unusable supplied
    // directory. Require a pinned, writable, policy-free directory at spawn.
    let _writable = profile.writable()?;
    check_policy("Chrome")?;
    if !idle(&profile.path)? {
        return Err("already_running");
    }
    current()?;
    let child = Command::new(&path)
        .current_dir(path.parent().ok_or(UNAVAILABLE)?)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "launch_failed")?;
    let mut running = Running {
        child,
        path,
        directory: profile.identity,
        port: choice.port,
        baseline: None,
        confirmation: None,
    };
    // A successful CreateProcess is only submission. Give a cold browser a
    // short chance to claim this directory before the first observation.
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        if matches!(running.child.try_wait(), Ok(Some(_))) {
            return Err("launch_failed");
        }
        if !matches!(owner(&profile.path), Ok(None)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    children.insert(id, running);
    Ok(())
}

pub(super) fn observe(children: &mut Children, profile: &Profile, view: &mut View) {
    reap(children, &view.id);
    if let Some(running) = children.get_mut(&view.id) {
        if running.observe(profile, view).is_err() {
            running.confirmation = None;
            running.baseline = None;
        }
    } else if idle(&profile.path) == Ok(true) {
        view.status = "stopped";
    }
}

impl Running {
    pub(super) fn invalidate_confirmation(&mut self) {
        self.confirmation = None;
    }

    fn verify(&mut self, profile: &Profile) -> Result<()> {
        if self.directory != profile.identity
            || owner(&profile.path)? != Some(self.child.id())
            || self.child.try_wait().map_err(|_| CHANGED)?.is_some()
        {
            return Err(CHANGED);
        }
        restart::verify_login(self.child.as_raw_handle())
    }

    fn observe(&mut self, profile: &Profile, view: &mut View) -> Result<()> {
        self.verify(profile)?;
        let group = Group::capture(self.child.id(), &self.path)?;
        let observed = self.port.and_then(|port| group.observed(port));
        group.check()?;
        self.verify(profile)?;
        if self
            .confirmation
            .as_ref()
            .is_none_or(|(_, prior)| *prior != group.members)
        {
            self.confirmation = Some((unique_id()?, group.members.clone()));
        }
        view.status = "running";
        view.started_port = self.port;
        view.end_token = self.confirmation.as_ref().map(|(token, _)| token.clone());
        view.observed = observed;
        group.resources(&mut self.baseline, view);
        Ok(())
    }

    pub(super) fn end(
        &mut self,
        profile: &Profile,
        token: &str,
        force: bool,
        confirm: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let expected = self.confirmation.take().ok_or(CHANGED)?;
        if token.is_empty() || expected.0 != token {
            return Err(CHANGED);
        }
        self.verify(profile)?;
        let requested = Instant::now();
        confirm()?;
        if requested.elapsed() >= Duration::from_secs(120) {
            return Err("stale_plan");
        }
        self.verify(profile)?;
        let group = Group::capture(self.child.id(), &self.path)?;
        if !confirmed(&expected, token, &group.members) {
            return Err(CHANGED);
        }
        group.check()?;
        self.verify(profile)?;
        // The sole target is the original Child handle. Never reopen a PID for
        // termination or ask Windows to kill descendants or a whole image.
        if force {
            self.child.kill().map_err(|_| "exit_failed")?;
        } else {
            restart::request_single_exit(
                self.child.id(),
                group.members[&self.child.id()],
                self.child.as_raw_handle(),
            )?;
        }
        group.wait()?;
        if idle(&profile.path)? {
            Ok(())
        } else {
            Err(CHANGED)
        }
    }
}

pub(super) fn confirmed(expected: &(String, Members), token: &str, actual: &Members) -> bool {
    !token.is_empty() && expected.0 == token && !actual.is_empty() && expected.1 == *actual
}
