//! One exit request for the verified main window of a confirmed desktop group.
//! Never register an image path, service, helper, or child with Restart Manager.
use crate::{target::Target, windows_snapshot::instances};
use lapra_core::Capability;
use std::collections::BTreeMap;
use std::fs::File;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ACCESS_DENIED, ERROR_MORE_DATA, ERROR_NO_MORE_FILES, FILETIME, HANDLE,
    INVALID_HANDLE_VALUE, NO_ERROR, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenSessionId, TokenStatistics, TOKEN_QUERY, TOKEN_STATISTICS,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::RestartManager::{
    RmEndSession, RmGetList, RmMainWindow, RmOtherWindow, RmRegisterResources, RmShutdown,
    RmStartSession, RmStatusRunning, CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RM_UNIQUE_PROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessId, GetProcessTimes, OpenProcess, OpenProcessToken,
    TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE,
};

#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, &'static str>;
type Members = BTreeMap<u32, u64>; // PID -> creation FILETIME

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    Normal,
    Kill,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Group {
    binding: String,
    members: Members,
    main: u32,
}

impl Group {
    pub(crate) fn main_pid(&self) -> u32 {
        self.main
    }

    pub(crate) fn pids(&self) -> Vec<u32> {
        self.members.keys().copied().collect()
    }

    #[cfg(test)]
    pub(crate) fn members(&self) -> &BTreeMap<u32, u64> {
        &self.members
    }

    fn application(&self) -> RM_UNIQUE_PROCESS {
        application(self.main, self.members[&self.main])
    }

    // Return the only PID that may be opened with terminate rights, if any.
    // The main window, image binding and every creation time must still match.
    fn terminate_target(&self, expected: Option<&Self>, method: Method) -> Result<Option<u32>> {
        match (expected, method) {
            (Some(confirmed), _) if confirmed != self => Err("instance_changed"),
            (None, Method::Kill) => Err("stale_plan"),
            (Some(_), Method::Kill) => Ok(Some(self.main)),
            (_, Method::Normal) => Ok(None),
        }
    }
}

fn application(pid: u32, started: u64) -> RM_UNIQUE_PROCESS {
    RM_UNIQUE_PROCESS {
        dwProcessId: pid,
        ProcessStartTime: FILETIME {
            dwHighDateTime: (started >> 32) as u32,
            dwLowDateTime: started as u32,
        },
    }
}

fn verified_image(target: &Target) -> Result<File> {
    if !matches!(
        target.capability,
        Capability::T3Code | Capability::DiscordStable
    ) {
        return Err("stop_unsupported");
    }
    target.verify_for_launch()?.ok_or("target_changed")
}

pub(crate) fn capture(target: &Target) -> Result<Group> {
    let _image = verified_image(target)?;
    Ok(prepare(target, None, Method::Normal)?.group)
}

pub(crate) fn close(
    target: &Target,
    expected: &Group,
    method: Method,
    requested: &mut bool,
) -> Result<()> {
    *requested = false;
    let _image = verified_image(target)?;
    request_exit(target, expected, method, requested)
}

fn request_exit(
    target: &Target,
    expected: &Group,
    method: Method,
    requested: &mut bool,
) -> Result<()> {
    let ready = prepare(target, Some(expected), method)?;
    *requested = true;
    match method {
        Method::Normal => ready.session.shutdown()?,
        Method::Kill => {
            // Only the pinned root has terminate access. Even a confirmed
            // helper might host a service. Never chase it or a replacement.
            let main = ready.handles[&expected.main].as_raw_handle();
            if unsafe { TerminateProcess(main, 1) } == 0 {
                return Err("kill_failed");
            }
        }
    }
    // One shared grace period after the synchronous Windows request. Wait on
    // the original handles, then check for replacements and updater activity.
    wait_for_exit(ready.handles.values(), Duration::from_secs(8))?;
    if target.launch_blocked_by_instance()? {
        return Err("instance_changed");
    }
    Ok(())
}

fn wait_for_exit<'a>(
    handles: impl IntoIterator<Item = &'a OwnedHandle>,
    timeout: Duration,
) -> Result<()> {
    let deadline = Instant::now() + timeout;
    for process in handles {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match unsafe { WaitForSingleObject(process.as_raw_handle(), remaining.as_millis() as u32) }
        {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Err("exit_timeout"),
            _ => return Err("instance_unknown"),
        }
    }
    Ok(())
}

struct Ready {
    group: Group,
    session: Session,
    handles: BTreeMap<u32, OwnedHandle>,
}

fn members(target: &Target) -> Result<Members> {
    instances(&target.path)?
        .into_iter()
        .map(|p| Ok((p.pid, p.started.parse().map_err(|_| "instance_unknown")?)))
        .collect()
}

fn prepare(target: &Target, expected: Option<&Group>, method: Method) -> Result<Ready> {
    let current = members(target)?;
    if current.is_empty() {
        return Err("not_running");
    }
    let group = Group {
        binding: target.binding().ok_or("target_changed")?,
        main: unique_root(&current, &parents(&current)?)?,
        members: current,
    };
    let terminate = group.terminate_target(expected, method)?;
    let owner = login(unsafe { GetCurrentProcess() })?;
    let mut handles = BTreeMap::new();
    for (&pid, &started) in &group.members {
        let process = pin(pid, &owner, terminate == Some(pid))?;
        verify_process(process.as_raw_handle(), pid, started)?;
        handles.insert(pid, process);
    }
    let session = Session::register(&group.application(), owner.session)?;
    // Repeat the full path + creation-time lookup with all handles held.
    // The adapter also rejects a second installation or a running updater.
    if !target.launch_blocked_by_instance()? || members(target)? != group.members {
        return Err("instance_changed");
    }
    for process in handles.values() {
        if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } != WAIT_TIMEOUT {
            return Err("instance_changed");
        }
    }
    Ok(Ready {
        group,
        session,
        handles,
    })
}

#[derive(PartialEq, Eq)]
struct Login {
    session: u32,
    authentication: (i32, u32),
}

fn login(process: HANDLE) -> Result<Login> {
    let mut raw = null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut raw) } == 0 {
        return Err("access_denied");
    }
    // Only the new token handle is owned here. AuthenticationId identifies
    // this particular user logon, including when another user runs in the
    // same terminal session via Run As.
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut stats = TOKEN_STATISTICS::default();
    let mut session = 0u32;
    let mut bytes = 0;
    let read = |class, data, length, bytes| unsafe {
        GetTokenInformation(token.as_raw_handle(), class, data, length, bytes)
    };
    if read(
        TokenStatistics,
        (&raw mut stats).cast(),
        size_of::<TOKEN_STATISTICS>() as u32,
        &mut bytes,
    ) == 0
        || read(
            TokenSessionId,
            (&raw mut session).cast(),
            size_of::<u32>() as u32,
            &mut bytes,
        ) == 0
        || session == u32::MAX
    {
        return Err("instance_unknown");
    }
    let id = stats.AuthenticationId;
    Ok(Login {
        session,
        authentication: (id.HighPart, id.LowPart),
    })
}

pub(crate) fn verify_login(process: HANDLE) -> Result<()> {
    if login(process)? != login(unsafe { GetCurrentProcess() })? {
        return Err("access_denied");
    }
    Ok(())
}

fn verify_process(process: HANDLE, pid: u32, started: u64) -> Result<()> {
    let mut created = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if pid == 0
        || pid == std::process::id()
        || started == 0
        || unsafe { GetProcessId(process) } != pid
        || unsafe { GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user) } == 0
        || (u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime)) != started
        || unsafe { WaitForSingleObject(process, 0) } != WAIT_TIMEOUT
    {
        return Err("instance_changed");
    }
    Ok(())
}

// For an independently verified browser profile. The caller retains the
// handle and is responsible for profile ownership and the post-exit check.
pub(crate) fn request_single_exit(pid: u32, started: u64, process: HANDLE) -> Result<()> {
    verify_process(process, pid, started)?;
    verify_login(process)?;
    let owner = login(unsafe { GetCurrentProcess() })?;
    let session = Session::register(&application(pid, started), owner.session)?;
    verify_process(process, pid, started)?;
    session.shutdown()
}

fn pin(pid: u32, owner: &Login, terminate: bool) -> Result<OwnedHandle> {
    let mut rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
    if terminate {
        rights |= PROCESS_TERMINATE;
    }
    let raw = unsafe { OpenProcess(rights, 0, pid) };
    if raw.is_null() {
        return Err(if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
            "access_denied"
        } else {
            "instance_changed"
        });
    }
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    if &login(process.as_raw_handle())? != owner {
        return Err("access_denied");
    }
    Ok(process)
}

fn parents(current: &Members) -> Result<BTreeMap<u32, u32>> {
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err("instance_unknown");
    }
    let list = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut parents = BTreeMap::new();
    let mut more = unsafe { Process32FirstW(list.as_raw_handle(), &mut entry) };
    while more != 0 {
        if current.contains_key(&entry.th32ProcessID) {
            parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
        }
        more = unsafe { Process32NextW(list.as_raw_handle(), &mut entry) };
    }
    if unsafe { GetLastError() } != ERROR_NO_MORE_FILES {
        return Err("instance_unknown");
    }
    Ok(parents)
}

fn unique_root(current: &Members, parents: &BTreeMap<u32, u32>) -> Result<u32> {
    // A surviving Electron helper can own a window after the main process
    // exits. Require a root with at least one child from the same image.
    if current.len() == 1 {
        return Err("instance_unknown");
    }
    let mut root = None;
    for (&pid, started) in current {
        let parent = parents.get(&pid).ok_or("instance_changed")?;
        if let Some(parent_start) = current.get(parent) {
            // A newer PID cannot be this process's original parent. Strict
            // ordering also rejects cycles and indeterminate timestamps.
            if parent_start >= started {
                return Err("instance_changed");
            }
        } else if root.replace(pid).is_some() {
            return Err("ambiguous_target");
        }
    }
    root.ok_or("not_running")
}

struct Session(u32);

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { RmEndSession(self.0) };
    }
}

impl Session {
    fn shutdown(&self) -> Result<()> {
        // Zero flags let the application veto shutdown. No retry or fallback.
        if unsafe { RmShutdown(self.0, 0, None) } != NO_ERROR {
            return Err("exit_failed");
        }
        Ok(())
    }

    fn register(main: &RM_UNIQUE_PROCESS, session: u32) -> Result<Self> {
        let mut id = 0;
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        if unsafe { RmStartSession(&mut id, 0, key.as_mut_ptr()) } != NO_ERROR {
            return Err("instance_unknown");
        }
        let guard = Self(id);
        if unsafe { RmRegisterResources(id, 0, null(), 1, main, 0, null()) } != NO_ERROR {
            return Err("instance_unknown");
        }
        // Deliberately allocate space for exactly one affected application.
        let (mut needed, mut count, mut reboot) = (0, 1, 0);
        let mut info = RM_PROCESS_INFO::default();
        match unsafe { RmGetList(id, &mut needed, &mut count, &mut info, &mut reboot) } {
            ERROR_MORE_DATA => return Err("ambiguous_target"),
            NO_ERROR if count == 1 && reboot == 0 => {}
            _ => return Err("instance_unknown"),
        }
        check_application(main, session, &info)?;
        Ok(guard)
    }
}

fn check_application(main: &RM_UNIQUE_PROCESS, session: u32, info: &RM_PROCESS_INFO) -> Result<()> {
    let actual = info.Process;
    if actual.dwProcessId != main.dwProcessId
        || actual.ProcessStartTime.dwHighDateTime != main.ProcessStartTime.dwHighDateTime
        || actual.ProcessStartTime.dwLowDateTime != main.ProcessStartTime.dwLowDateTime
        || info.TSSessionId != session
    {
        return Err("instance_changed");
    }
    if ![RmMainWindow, RmOtherWindow].contains(&info.ApplicationType)
        || info.AppStatus != RmStatusRunning as u32
    {
        return Err("instance_unknown");
    }
    Ok(())
}
