//! One-shot, read-only Windows observations. No command lines or remote addresses
//! enter IPC. A process name is only a filter for the full image path.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::{offset_of, size_of};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER,
    ERROR_NO_MORE_FILES, FILETIME, INVALID_HANDLE_VALUE, NO_ERROR, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, MIB_TCP_STATE_ESTAB, TCP_TABLE_CLASS, TCP_TABLE_OWNER_PID_ALL,
    TCP_TABLE_OWNER_PID_CONNECTIONS,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{
    GetActiveProcessorCount, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW,
    WaitForSingleObject, ALL_PROCESSOR_GROUPS, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE,
};

#[derive(serde::Serialize, Debug, Clone)]
pub(crate) struct Snapshot {
    pub processes: Vec<Instance>,
    pub tcp: bool,
    #[serde(skip)]
    pub tcp_error: Option<&'static str>,
}

#[derive(serde::Serialize, Debug, Clone)]
pub(crate) struct Instance {
    pub pid: u32,
    pub started: String,
    pub ports: Vec<u16>,
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Sample {
    pub at: u64,
    pub processes: usize,
    pub working_set: Option<u64>,
    // Decimal 100 ns ticks keep the cumulative counter exact across IPC.
    pub cpu_ticks: Option<String>,
    pub logical_cpus: u32,
    pub identity: String,
    pub tcp_connections: Option<usize>,
    pub ports: Vec<u16>,
    pub port_counts: Vec<(u16, usize)>,
}

/// Keep client source ports in the native correlator, outside the IPC sample.
#[derive(Clone)]
pub(crate) struct TrafficSample {
    pub sample: Sample,
    pub clients: Option<Vec<(bool, u16)>>,
}

impl TrafficSample {
    fn new(sample: Sample, clients: Vec<(bool, u16)>) -> Self {
        // An absent image has no clients, even if another image's TCP read failed.
        let available = sample.processes == 0 || sample.tcp_connections.is_some();
        Self {
            sample,
            clients: available.then_some(clients),
        }
    }
}

type Result<T> = std::result::Result<T, &'static str>;

pub(crate) fn discover(kind: &str) -> Result<PathBuf> {
    let names: &[&OsStr] = match kind {
        "codex" => &[OsStr::new("Codex.exe"), OsStr::new("ChatGPT.exe")],
        "discord" => &[OsStr::new("Discord.exe")],
        _ => return Err("invalid_target"),
    };
    unique_host(kind, candidates(names)?.into_iter().map(|(path, _)| path))
}

fn unique_host(kind: &str, paths: impl IntoIterator<Item = PathBuf>) -> Result<PathBuf> {
    let mut found: Option<PathBuf> = None;
    for path in paths {
        if desktop_host(kind, &path) {
            match &found {
                Some(first) if !same_path(first, &path)? => return Err("ambiguous_target"),
                _ => found = Some(path),
            }
        }
    }
    found.ok_or("not_running")
}

// Discovery is deliberately narrow. In particular the packaged resources\codex.exe
// and independent CLI installs cannot stand in for a shared ChatGPT desktop host.
pub(crate) fn desktop_host(kind: &str, path: &Path) -> bool {
    let mut parts = path.iter().rev().map(|part| part.to_ascii_lowercase());
    let Some(file) = parts.next() else {
        return false;
    };
    let Some(parent) = parts.next() else {
        return false;
    };
    let Some(package) = parts.next() else {
        return false;
    };
    match kind {
        "codex" => {
            (file == "chatgpt.exe" || file == "codex.exe")
                && parent == "app"
                && package.to_str().is_some_and(|s| {
                    s.starts_with("openai.codex_") && s.ends_with("__2p2nqsd0c76g0")
                })
                && parts.next().is_some_and(|dir| dir == "windowsapps")
        }
        "discord" => {
            file == "discord.exe"
                && package == "discord"
                && parent.to_str().is_some_and(|s| s.starts_with("app-"))
        }
        _ => false,
    }
}

fn image_name(exe: &Path) -> Result<&OsStr> {
    exe.file_name()
        .filter(|_| exe.is_absolute())
        .ok_or("invalid_target")
}

/// Preflight needs no system connection table.
pub(crate) fn instances(exe: &Path) -> Result<Vec<Instance>> {
    let name = image_name(exe)?;
    let mut instances = Vec::new();
    for (path, instance) in candidates(&[name])? {
        if same_path(exe, &path)? {
            instances.push(instance);
        }
    }
    instances.sort_unstable_by_key(|instance| instance.pid);
    Ok(instances)
}

pub(crate) fn snapshot(exe: &Path) -> Result<Snapshot> {
    let mut processes = instances(exe)?;
    let tcp_error = if processes.is_empty() {
        None
    } else {
        read_tcp_tables(TCP_TABLE_OWNER_PID_CONNECTIONS, |ipv4, ipv6| {
            collect_ports(ipv4, ipv6, None, |pid, port, _| {
                if let Ok(index) = processes.binary_search_by_key(&pid, |process| process.pid) {
                    processes[index].ports.push(port);
                }
            });
        })
        .err()
    };
    for before in &mut processes {
        recheck_owner(exe, before)?;
        before.ports.sort_unstable();
        before.ports.dedup();
    }
    Ok(Snapshot {
        tcp: !processes.is_empty() && tcp_error.is_none(),
        processes,
        tcp_error,
    })
}

pub(crate) fn sample(path: &Path) -> Result<Sample> {
    sample_many(&[path.to_owned()])
        .pop()
        .ok_or("check_failed")?
}

struct SampleTarget<'a> {
    exe: &'a Path,
    normalized: Vec<u16>,
    name: Vec<u16>,
    tracks_updates: bool,
    alternate_name: Vec<u16>,
    processes: Result<Vec<Instance>>,
    ports: BTreeMap<u16, usize>,
    clients: Vec<(bool, u16)>,
    index: usize,
    duplicates: Vec<usize>,
}

impl<'a> SampleTarget<'a> {
    fn register(targets: &mut Vec<Self>, exe: &'a Path, index: usize) -> Result<()> {
        let name = image_name(exe)?;
        let normalized = path_units(exe);
        for target in targets.iter_mut() {
            if wide_eq(&target.normalized, &normalized)? {
                target.duplicates.push(index);
                return Ok(());
            }
        }
        let tracks_updates = crate::settings::upgrade::tracks_updates(exe);
        let alternate_name = if tracks_updates && name.eq_ignore_ascii_case("ChatGPT.exe") {
            "Codex.exe"
        } else if tracks_updates && crate::t3::named(exe) {
            "T3 Code.exe"
        } else {
            ""
        };
        targets.push(Self {
            exe,
            normalized,
            name: name.encode_wide().collect(),
            tracks_updates,
            alternate_name: alternate_name.encode_utf16().collect(),
            processes: Ok(Vec::new()),
            ports: BTreeMap::new(),
            clients: Vec::new(),
            index,
            duplicates: Vec::new(),
        });
        Ok(())
    }

    fn finish(self, tcp_error: Option<&'static str>, at: u64, logical_cpus: u32) -> Result<Sample> {
        let mut processes = self.processes?;
        processes.sort_unstable_by_key(|owner| owner.pid);
        let mut cpu = Some(0u64);
        let mut memory = Some(0u64);
        for before in &processes {
            let owner = recheck_owner(self.exe, before)?;
            cpu = cpu.and_then(|sum| sum.checked_add(owner.cpu_ticks?));
            // A partial total would make a denied read look like a drop in usage.
            memory = memory.and_then(|sum| sum.checked_add(owner.working_set()?));
        }
        let snapshot = Snapshot {
            tcp: !processes.is_empty() && tcp_error.is_none(),
            processes,
            tcp_error,
        };
        Ok(summarize(
            snapshot,
            cpu,
            memory,
            self.ports,
            at,
            logical_cpus,
        ))
    }
}

fn collect_process(
    targets: &mut [SampleTarget<'_>],
    name: &[u16],
    mut read: impl FnMut() -> Result<(PathBuf, Instance)>,
) -> Result<()> {
    let mut candidate = None;
    for target in targets {
        let Ok(processes) = &mut target.processes else {
            continue;
        };
        let same_name = wide_eq(&target.name, name)?;
        if !same_name
            && (target.alternate_name.is_empty() || !wide_eq(&target.alternate_name, name)?)
        {
            continue;
        }
        // A selected image may also conflict with another target in the batch.
        // Check both in either order, opening the candidate only once.
        let inspected = candidate
            .get_or_insert_with(|| read().map(|(path, owner)| (path_units(&path), path, owner)));
        match inspected {
            Err(error) => target.processes = Err(*error),
            Ok((normalized, _, instance)) if wide_eq(&target.normalized, normalized)? => {
                processes.push(instance.clone());
            }
            Ok((_, path, _))
                if target.tracks_updates
                    && (same_name
                        || crate::t3::named(target.exe)
                        || desktop_host("codex", path)) =>
            {
                // A prior build may own the single instance. An independent or
                // embedded codex.exe is not evidence of a desktop host.
                target.processes = Err("ambiguous_target");
            }
            _ => {}
        }
    }
    Ok(())
}

type TableVisitor<'a> = dyn FnMut(&[MIB_TCPROW_OWNER_PID], &[MIB_TCP6ROW_OWNER_PID]) + 'a;

fn sample_ports(
    targets: &mut [SampleTarget<'_>],
    client_port: Option<u16>,
    read: impl FnOnce(&mut TableVisitor<'_>) -> Result<()>,
) -> Result<()> {
    let mut owners = BTreeMap::new();
    for (index, target) in targets.iter().enumerate() {
        if let Ok(processes) = &target.processes {
            for process in processes {
                owners.insert(process.pid, index);
            }
        }
    }
    if owners.is_empty() {
        return Ok(());
    }
    read(&mut |ipv4, ipv6| {
        collect_ports(ipv4, ipv6, client_port, |pid, port, client| {
            if let Some(&index) = owners.get(&pid) {
                let target = &mut targets[index];
                *target.ports.entry(port).or_default() += 1;
                if let Some(client) = client {
                    // Preserve duplicate rows so the caller can reject ambiguous matches.
                    target.clients.push(client);
                }
            }
        });
    })
}

pub(crate) fn sample_many(paths: &[PathBuf]) -> Vec<Result<Sample>> {
    sample_batch(paths, None, |sample, _| sample)
}

pub(crate) fn traffic_samples(paths: &[PathBuf], port: u16) -> Vec<Result<TrafficSample>> {
    sample_batch(paths, Some(port), TrafficSample::new)
}

/// Take one process snapshot, then at most one pair of TCP tables for the batch.
/// Keep the original positions even for invalid paths and repeated selections.
fn sample_batch<T: Clone>(
    paths: &[PathBuf],
    client_port: Option<u16>,
    project: impl Fn(Sample, Vec<(bool, u16)>) -> T,
) -> Vec<Result<T>> {
    let mut targets = Vec::new();
    let mut results = vec![Err("check_failed"); paths.len()];
    for (index, path) in paths.iter().enumerate() {
        if let Err(error) = SampleTarget::register(&mut targets, path, index) {
            results[index] = Err(error);
        }
    }
    if targets.is_empty() {
        return results;
    }
    let scan = visit_processes(|name, pid| {
        collect_process(&mut targets, name, || inspect_candidate(name, pid))
    });
    let tcp_error = scan
        .and_then(|_| {
            sample_ports(&mut targets, client_port, |visit| {
                read_tcp_tables(TCP_TABLE_OWNER_PID_CONNECTIONS, visit)
            })
        })
        .err();
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "check_failed")
        .map(|time| time.as_millis() as u64);
    let logical_cpus = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    for mut target in targets {
        let index = target.index;
        let duplicates = std::mem::take(&mut target.duplicates);
        let clients = std::mem::take(&mut target.clients);
        results[index] = scan
            .and(at)
            .and_then(|at| target.finish(tcp_error, at, logical_cpus))
            .map(|sample| project(sample, clients));
        for duplicate in duplicates {
            results[duplicate] = results[index].clone();
        }
    }
    results
}

fn summarize(
    snapshot: Snapshot,
    cpu: Option<u64>,
    memory: Option<u64>,
    mut ports: BTreeMap<u16, usize>,
    at: u64,
    logical_cpus: u32,
) -> Sample {
    let processes = snapshot.processes.len();
    let identity = if processes == 0 {
        String::new()
    } else {
        // Owners are sorted by PID. Only compare this token within a UI session.
        let mut hash = DefaultHasher::new();
        for instance in &snapshot.processes {
            (instance.pid, &instance.started).hash(&mut hash);
        }
        format!("{:016x}", hash.finish())
    };
    if !snapshot.tcp {
        ports.clear();
    }
    Sample {
        at,
        processes,
        working_set: memory.filter(|_| processes > 0),
        cpu_ticks: cpu
            .filter(|_| processes > 0 && logical_cpus > 0)
            .map(|ticks| ticks.to_string()),
        logical_cpus,
        identity,
        tcp_connections: snapshot.tcp.then(|| ports.values().sum()),
        ports: ports.keys().copied().collect(),
        port_counts: ports.into_iter().collect(),
    }
}

// TCP tables carry PIDs only. Reject this image's entire observation if any
// owner exited or changed identities between process and socket reads.
fn recheck_owner(exe: &Path, before: &Instance) -> Result<Inspected> {
    let after = inspect(before.pid)?;
    verify_owner(exe, before, &after.path, &after.instance)?;
    Ok(after)
}

fn verify_owner(exe: &Path, before: &Instance, path: &Path, after: &Instance) -> Result<()> {
    if before.pid != after.pid || before.started != after.started || !same_path(exe, path)? {
        return Err("instance_changed");
    }
    Ok(())
}

fn wide_eq(left: &[u16], right: &[u16]) -> Result<bool> {
    if left.is_empty() || right.is_empty() {
        return Ok(left == right);
    }
    let len = |units: &[u16]| i32::try_from(units.len()).map_err(|_| "instance_unknown");
    // The slices are live for the call and lengths are in UTF-16 code units.
    match unsafe { CompareStringOrdinal(left.as_ptr(), len(left)?, right.as_ptr(), len(right)?, 1) }
    {
        0 => Err("instance_unknown"),
        value => Ok(value == CSTR_EQUAL),
    }
}

pub(crate) fn same_path(left: &Path, right: &Path) -> Result<bool> {
    wide_eq(&path_units(left), &path_units(right))
}

fn path_units(path: &Path) -> Vec<u16> {
    // canonicalize() returns verbatim disk paths, while the Win32 process API
    // normally omits that prefix. Never collapse a UNC or device path to a disk path.
    let verbatim = matches!(path.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::VerbatimDisk(_)));
    path.as_os_str()
        .encode_wide()
        .skip(if verbatim { 4 } else { 0 })
        .map(|unit| {
            if unit == b'/' as u16 {
                b'\\' as u16
            } else {
                unit
            }
        })
        .collect()
}

fn process_error(error: u32) -> &'static str {
    match error {
        ERROR_ACCESS_DENIED => "access_denied",
        ERROR_INVALID_PARAMETER => "instance_changed",
        _ => "instance_unknown",
    }
}

pub(crate) fn candidates(names: &[&OsStr]) -> Result<Vec<(PathBuf, Instance)>> {
    let names: Vec<Vec<u16>> = names
        .iter()
        .map(|name| name.encode_wide().collect())
        .collect();
    let mut matches = Vec::new();
    visit_processes(|name, pid| {
        for wanted in &names {
            if wide_eq(name, wanted)? {
                matches.push(inspect_candidate(name, pid)?);
                break;
            }
        }
        Ok(())
    })?;
    Ok(matches)
}

fn inspect_candidate(name: &[u16], pid: u32) -> Result<(PathBuf, Instance)> {
    let Inspected { path, instance, .. } = inspect(pid)?;
    let actual = path.file_name().ok_or("instance_unknown")?;
    if !wide_eq(&actual.encode_wide().collect::<Vec<_>>(), name)? {
        return Err("instance_changed");
    }
    Ok((path, instance))
}

pub(crate) fn visit_processes(mut visit: impl FnMut(&[u16], u32) -> Result<()>) -> Result<()> {
    visit_process_tree(|name, pid, _| visit(name, pid))
}

pub(crate) fn visit_process_tree(
    mut visit: impl FnMut(&[u16], u32, u32) -> Result<()>,
) -> Result<()> {
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(process_error(unsafe { GetLastError() }));
    }
    // Successful Toolhelp and OpenProcess handles transfer ownership to us.
    let list = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(list.as_raw_handle(), &mut entry) } == 0 {
        return Err(process_error(unsafe { GetLastError() }));
    }
    loop {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .ok_or("instance_unknown")?;
        visit(
            &entry.szExeFile[..len],
            entry.th32ProcessID,
            entry.th32ParentProcessID,
        )?;
        if unsafe { Process32NextW(list.as_raw_handle(), &mut entry) } == 0 {
            return match unsafe { GetLastError() } {
                ERROR_NO_MORE_FILES => Ok(()),
                error => Err(process_error(error)),
            };
        }
    }
}

pub(crate) struct Inspected {
    pub(crate) path: PathBuf,
    pub(crate) instance: Instance,
    pub(crate) handle: OwnedHandle,
    pub(crate) cpu_ticks: Option<u64>,
}

impl Inspected {
    fn working_set(&self) -> Option<u64> {
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: size,
            ..Default::default()
        };
        // Reuse the verified process handle and its limited query rights.
        let ok =
            unsafe { K32GetProcessMemoryInfo(self.handle.as_raw_handle(), &mut counters, size) };
        (ok != 0).then_some(counters.WorkingSetSize as u64)
    }
}

fn ticks(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

pub(crate) fn inspect(pid: u32) -> Result<Inspected> {
    let raw = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if raw.is_null() {
        return Err(process_error(unsafe { GetLastError() }));
    }
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut buffer = vec![0u16; 32768];
    let mut len = buffer.len() as u32;
    let mut created = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // All output pointers are distinct. The image name length excludes its NUL.
    unsafe {
        if QueryFullProcessImageNameW(raw, 0, buffer.as_mut_ptr(), &mut len) == 0
            || GetProcessTimes(raw, &mut created, &mut exit, &mut kernel, &mut user) == 0
        {
            return Err(process_error(GetLastError()));
        }
        match WaitForSingleObject(process.as_raw_handle(), 0) {
            WAIT_TIMEOUT => {}
            WAIT_OBJECT_0 => return Err("instance_changed"),
            _ => return Err(process_error(GetLastError())),
        }
    }
    let path = PathBuf::from(OsString::from_wide(&buffer[..len as usize]));
    let started = ticks(created);
    if !path.is_absolute() || started == 0 {
        return Err("instance_unknown");
    }
    Ok(Inspected {
        path,
        instance: Instance {
            pid,
            started: started.to_string(),
            ports: Vec::new(),
        },
        handle: process,
        cpu_ticks: ticks(kernel).checked_add(ticks(user)),
    })
}

// Fetch just the owner-PID connection tables. A resizing race, denied read,
// or invalid table makes TCP unavailable, never a successful empty sample.
fn tcp_table(family: u16, class: TCP_TABLE_CLASS) -> Result<Vec<u32>> {
    let mut size = 0u32;
    let read = |buffer, len: &mut u32| unsafe {
        GetExtendedTcpTable(buffer, len, 0, family.into(), class, 0)
    };
    let status = read(std::ptr::null_mut(), &mut size);
    if status != ERROR_INSUFFICIENT_BUFFER || !(4..=16 * 1024 * 1024).contains(&size) {
        return Err(table_error(status));
    }
    // A little headroom avoids a retry if connections appear between calls.
    size += 4096;
    let mut words = vec![0u32; (size as usize).div_ceil(size_of::<u32>())];
    let status = read(words.as_mut_ptr().cast(), &mut size);
    if status != NO_ERROR {
        return Err(table_error(status));
    }
    words.truncate(size as usize / size_of::<u32>());
    Ok(words)
}

fn table_error(status: u32) -> &'static str {
    if status == ERROR_ACCESS_DENIED {
        "access_denied"
    } else {
        "check_failed"
    }
}

/// # Safety
/// Row must be a plain C record valid for every bit pattern, including zeros.
unsafe fn rows<Row>(table: &[u32], offset: usize) -> Option<&[Row]> {
    let count = *table.first()? as usize;
    let body = table.get(offset / size_of::<u32>()..)?;
    let (prefix, entries, _) = unsafe { body.align_to::<Row>() };
    if !prefix.is_empty() || !offset.is_multiple_of(size_of::<u32>()) {
        return None;
    }
    entries.get(..count)
}

pub(crate) fn read_tcp_tables(
    class: TCP_TABLE_CLASS,
    read: impl FnOnce(&[MIB_TCPROW_OWNER_PID], &[MIB_TCP6ROW_OWNER_PID]),
) -> Result<()> {
    // Accept just the two OWNER_PID queries needed by the native readers.
    if !matches!(
        class,
        TCP_TABLE_OWNER_PID_CONNECTIONS | TCP_TABLE_OWNER_PID_ALL
    ) {
        return Err("check_failed");
    }
    let v4 = tcp_table(AF_INET, class)?;
    let v6 = tcp_table(AF_INET6, class)?;
    // Both OWNER_PID row types contain only unsigned integers and byte arrays.
    let (ipv4, ipv6) = unsafe {
        (
            rows::<MIB_TCPROW_OWNER_PID>(&v4, offset_of!(MIB_TCPTABLE_OWNER_PID, table))
                .ok_or("check_failed")?,
            rows::<MIB_TCP6ROW_OWNER_PID>(&v6, offset_of!(MIB_TCP6TABLE_OWNER_PID, table))
                .ok_or("check_failed")?,
        )
    };
    read(ipv4, ipv6);
    Ok(())
}

fn collect_ports(
    ipv4: &[MIB_TCPROW_OWNER_PID],
    ipv6: &[MIB_TCP6ROW_OWNER_PID],
    client_port: Option<u16>,
    mut on_connection: impl FnMut(u32, u16, Option<(bool, u16)>),
) {
    let mut record = |pid, state, remote: IpAddr, port: u32, local: IpAddr, source: u32| {
        let port = u16::from_be(port as u16);
        if state != MIB_TCP_STATE_ESTAB as u32 || port == 0 {
            return;
        }
        let remote = remote.to_canonical();
        if !remote.is_loopback() {
            return;
        }
        // Ordinary port counts include all loopback addresses. Correlation only
        // has a family and a source port, so restrict both ends to the same host.
        let client = if client_port == Some(port) {
            let source = u16::from_be(source as u16);
            let localhost = matches!(
                remote,
                IpAddr::V4(Ipv4Addr::LOCALHOST) | IpAddr::V6(Ipv6Addr::LOCALHOST)
            );
            (source != 0 && localhost && local.to_canonical() == remote)
                .then_some((remote.is_ipv6(), source))
        } else {
            None
        };
        on_connection(pid, port, client);
    };
    for row in ipv4 {
        record(
            row.dwOwningPid,
            row.dwState,
            Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes()).into(),
            row.dwRemotePort,
            Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).into(),
            row.dwLocalPort,
        );
    }
    for row in ipv6 {
        record(
            row.dwOwningPid,
            row.dwState,
            Ipv6Addr::from(row.ucRemoteAddr).into(),
            row.dwRemotePort,
            Ipv6Addr::from(row.ucLocalAddr).into(),
            row.dwLocalPort,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, started: &str) -> Instance {
        Instance {
            pid,
            started: started.into(),
            ports: vec![],
        }
    }

    #[test]
    fn discovers_the_packaged_host_and_excludes_cli_processes() {
        let package =
            Path::new(r"C:\Program Files\WindowsApps\OpenAI.Codex_1.2.3.4_x64__2p2nqsd0c76g0\app");
        let host = package.join("ChatGPT.exe");
        let embedded = package.join(r"resources\codex.exe");
        let standalone = PathBuf::from(r"C:\tools\Codex.exe");
        assert_eq!(
            unique_host(
                "codex",
                [standalone.clone(), embedded.clone(), host.clone()]
            ),
            Ok(host.clone())
        );
        assert_eq!(
            unique_host("codex", [standalone, embedded]),
            Err("not_running")
        );
        assert_eq!(
            unique_host("codex", [package.join("CODEX.EXE"), host]),
            Err("ambiguous_target")
        );
        assert!(!desktop_host(
            "codex",
            Path::new(r"C:\other\app\ChatGPT.exe")
        ));
    }

    #[test]
    fn discovery_deduplicates_paths_but_never_picks_a_version() {
        let file = PathBuf::from(r"C:\应用\Discord\app-1.0.1\Discord.exe");
        let other = PathBuf::from(r"C:\应用\Discord\app-1.0.2\Discord.exe");
        assert_eq!(
            unique_host(
                "discord",
                [file.with_file_name("DISCORD.EXE"), file.clone()]
            ),
            Ok(file.clone())
        );
        assert_eq!(
            unique_host("discord", [file, other]),
            Err("ambiguous_target")
        );
    }

    #[test]
    fn rechecks_path_pid_and_start_time() {
        let exe = Path::new(r"\\?\C:\测试 目录\app.exe");
        let path = Path::new(r"c:\测试 目录\APP.exe");
        let original = process(51, "100");
        assert_eq!(verify_owner(exe, &original, path, &original), Ok(()));
        for (image, current) in [
            (Path::new(r"C:\copy\app.exe"), original.clone()),
            (path, process(51, "101")),
            (path, process(52, "100")),
        ] {
            assert_eq!(
                verify_owner(exe, &original, image, &current),
                Err("instance_changed")
            );
        }
    }

    #[test]
    fn batch_samples_only_the_selected_images() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let _stream = TcpStream::connect(address).unwrap();
        let exe = std::env::current_exe().unwrap();
        let other = exe.join(exe.file_name().unwrap());
        let alias = exe.canonicalize().unwrap();
        let samples = sample_many(&[other, exe, "relative.exe".into(), alias]);
        assert_eq!(samples.len(), 4);
        let absent = samples[0].as_ref().unwrap();
        assert_eq!(absent.processes, 0);
        assert_eq!(absent.tcp_connections, None);
        assert!(absent.working_set.is_none() && absent.cpu_ticks.is_none());
        let live = samples[1].as_ref().unwrap();
        assert_eq!(live.at, absent.at);
        assert!(live.processes > 0);
        assert!(live.working_set.is_some_and(|n| n > 0));
        assert!(live.cpu_ticks.is_some());
        assert!(live.port_counts.contains(&(address.port(), 1)));
        assert!(matches!(samples[2], Err("invalid_target")));
        let repeated = samples[3].as_ref().unwrap();
        assert_eq!(repeated.identity, live.identity);
        assert_eq!(repeated.cpu_ticks, live.cpu_ticks);
        assert_eq!(repeated.port_counts, live.port_counts);
        assert!(sample_many(&[]).is_empty());
    }

    #[test]
    fn traffic_samples_match_the_client_side_of_a_loopback_socket() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let stream = TcpStream::connect(address).unwrap();
        let (_server, peer) = listener.accept().unwrap();
        assert_eq!(peer, stream.local_addr().unwrap());

        // Use the same Win32 path spelling as the owner check on shared drives.
        let exe = inspect(std::process::id()).unwrap().path;
        let other = exe.join(exe.file_name().unwrap());
        let paths = [other, exe.clone(), "relative.exe".into(), exe];
        let samples = traffic_samples(&paths, address.port());
        assert_eq!(samples.len(), paths.len());
        let absent = samples[0].as_ref().unwrap();
        assert_eq!(absent.sample.processes, 0);
        assert_eq!(absent.clients, Some(vec![]));
        let live = samples[1].as_ref().unwrap();
        assert_eq!(live.clients, Some(vec![(false, peer.port())]));
        assert!(live.sample.port_counts.contains(&(address.port(), 1)));
        assert_eq!(live.sample.at, absent.sample.at);
        assert!(matches!(samples[2], Err("invalid_target")));
        let repeated = samples[3].as_ref().unwrap();
        assert_eq!(repeated.clients, live.clients);
        assert_eq!(repeated.sample.identity, live.sample.identity);
        assert!(traffic_samples(&[], address.port()).is_empty());
    }

    #[test]
    fn older_running_build_is_neither_idle_nor_attributed_to_an_update() {
        let mut targets = Vec::new();
        let host = Path::new(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.14179.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
        );
        SampleTarget::register(&mut targets, host, 0).unwrap();
        let name = "ChatGPT.exe".encode_utf16().collect::<Vec<_>>();
        collect_process(&mut targets, &name, || {
            Ok((
                host.to_str().unwrap().replace("14179", "6710").into(),
                process(51, "200"),
            ))
        })
        .unwrap();
        assert!(matches!(targets[0].processes, Err("ambiguous_target")));
    }

    #[test]
    fn alternate_hosts_block_an_idle_sample_even_when_selected_first() {
        let codex = PathBuf::from(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.14179.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
        );
        let old_codex = PathBuf::from(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_1.2.3.4_x64__2p2nqsd0c76g0\app\CODEX.EXE",
        );
        let t3 = crate::t3::installed().unwrap();
        let old_t3 = t3.with_file_name("T3 Code.exe");
        for (current, old) in [(codex, old_codex), (t3, old_t3)] {
            for paths in [[&old, &current], [&current, &old]] {
                let mut targets = Vec::new();
                for (index, path) in paths.into_iter().enumerate() {
                    SampleTarget::register(&mut targets, path, index).unwrap();
                }
                let name = old.file_name().unwrap().encode_wide().collect::<Vec<_>>();
                let mut reads = 0;
                collect_process(&mut targets, &name, || {
                    reads += 1;
                    Ok((old.clone(), process(51, "200")))
                })
                .unwrap();
                assert_eq!(reads, 1);
                for target in targets {
                    if target.exe == old.as_path() {
                        assert_eq!(target.processes.unwrap()[0].pid, 51);
                    } else {
                        assert!(matches!(target.processes, Err("ambiguous_target")));
                    }
                }
            }
        }
    }

    #[test]
    fn codex_alias_requires_a_readable_packaged_host_path() {
        let host = Path::new(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.14179.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
        );
        let mut targets = Vec::new();
        SampleTarget::register(&mut targets, host, 0).unwrap();
        let name = "codex.exe".encode_utf16().collect::<Vec<_>>();
        for cli in [
            PathBuf::from(r"C:\tools\codex.exe"),
            host.with_file_name(r"resources\codex.exe"),
        ] {
            collect_process(&mut targets, &name, || {
                Ok((cli.clone(), process(51, "200")))
            })
            .unwrap();
        }
        assert!(targets[0].processes.as_ref().unwrap().is_empty());
        collect_process(&mut targets, &name, || Err("access_denied")).unwrap();
        assert!(matches!(targets[0].processes, Err("access_denied")));
        sample_ports(&mut targets, Some(10808), |_| panic!("no verified owners")).unwrap();
    }

    #[test]
    fn batch_resolves_paths_once_and_isolates_candidate_failures() {
        let mut targets = Vec::new();
        for (index, path) in [
            r"C:\a\app.exe",
            r"C:\b\APP.exe",
            r"\\?\C:\B\app.exe",
            r"C:\c\denied.exe",
            r"C:\d\exited.exe",
        ]
        .into_iter()
        .enumerate()
        {
            SampleTarget::register(&mut targets, Path::new(path), index).unwrap();
        }
        assert_eq!(targets.len(), 4);
        assert_eq!(targets[1].duplicates, [2]);
        let name = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        sample_ports(&mut targets, None, |_| panic!("no owners")).unwrap();
        collect_process(&mut targets, &name("other.exe"), || panic!("unselected")).unwrap();
        let mut reads = 0;
        collect_process(&mut targets, &name("app.exe"), || {
            reads += 1;
            Ok((r"C:\b\app.exe".into(), process(51, "200")))
        })
        .unwrap();
        assert_eq!(reads, 1);
        for (file, error) in [
            ("denied.exe", "access_denied"),
            ("exited.exe", "instance_changed"),
        ] {
            collect_process(&mut targets, &name(file), || Err(error)).unwrap();
        }
        assert!(targets[0].processes.as_ref().unwrap().is_empty());
        assert_eq!(targets[1].processes.as_ref().unwrap()[0].pid, 51);
        assert!(matches!(targets[2].processes, Err("access_denied")));
        assert!(matches!(targets[3].processes, Err("instance_changed")));
        collect_process(&mut targets, &name("APP.exe"), || Err("access_denied")).unwrap();
        assert!(matches!(targets[0].processes, Err("access_denied")));
        assert!(matches!(targets[1].processes, Err("access_denied")));
        sample_ports(&mut targets, None, |_| {
            panic!("failed groups have no owners")
        })
        .unwrap();
    }

    #[test]
    fn collects_established_remote_loopback_ports_only_for_selected_owners() {
        let mut targets = Vec::new();
        SampleTarget::register(&mut targets, Path::new(r"C:\a.exe"), 0).unwrap();
        SampleTarget::register(&mut targets, Path::new(r"C:\b.exe"), 1).unwrap();
        targets[0].processes = Ok(vec![process(40, "100")]);
        targets[1].processes = Ok(vec![process(51, "200"), process(52, "201")]);
        let connected = MIB_TCPROW_OWNER_PID {
            dwState: MIB_TCP_STATE_ESTAB as u32,
            dwOwningPid: 51,
            dwLocalPort: 4567u16.to_be().into(),
            dwRemoteAddr: u32::from_ne_bytes([127, 0, 0, 1]),
            dwRemotePort: 10808u16.to_be().into(),
            ..Default::default()
        };
        let v4 = [
            connected,
            MIB_TCPROW_OWNER_PID {
                dwOwningPid: 99,
                dwRemotePort: 80u16.to_be().into(),
                ..connected
            },
            MIB_TCPROW_OWNER_PID {
                dwState: 3,
                dwRemotePort: 81u16.to_be().into(),
                ..connected
            },
            MIB_TCPROW_OWNER_PID {
                dwRemoteAddr: u32::from_ne_bytes([192, 0, 2, 127]),
                dwRemotePort: 82u16.to_be().into(),
                ..connected
            },
            MIB_TCPROW_OWNER_PID {
                dwRemotePort: 0,
                ..connected
            },
        ];
        let local = MIB_TCP6ROW_OWNER_PID {
            dwState: MIB_TCP_STATE_ESTAB as u32,
            dwOwningPid: 51,
            ucRemoteAddr: Ipv6Addr::LOCALHOST.octets(),
            dwRemotePort: 7890u16.to_be().into(),
            ..Default::default()
        };
        let v6 = [
            local,
            MIB_TCP6ROW_OWNER_PID {
                ucRemoteAddr: Ipv4Addr::LOCALHOST.to_ipv6_mapped().octets(),
                dwRemotePort: connected.dwRemotePort,
                ..local
            },
            MIB_TCP6ROW_OWNER_PID {
                dwOwningPid: 40,
                ..local
            },
            MIB_TCP6ROW_OWNER_PID {
                dwOwningPid: 52,
                ..local
            },
        ];
        sample_ports(&mut targets, None, |record| {
            record(&v4, &v6);
            Ok(())
        })
        .unwrap();
        assert!(targets.iter().all(|target| target.clients.is_empty()));
        assert_eq!(targets[0].ports, BTreeMap::from([(7890, 1)]));
        let counts = std::mem::take(&mut targets[1].ports);
        assert_eq!(counts, BTreeMap::from([(7890, 2), (10808, 2)]));

        let snapshot = Snapshot {
            processes: targets.pop().unwrap().processes.unwrap(),
            tcp: true,
            tcp_error: None,
        };
        let sample = summarize(snapshot, Some((1 << 53) + 1), Some(4096), counts, 123, 8);
        assert_eq!(sample.processes, 2);
        assert_eq!(sample.cpu_ticks.as_deref(), Some("9007199254740993"));
        assert_eq!(sample.working_set, Some(4096));
        assert_eq!(sample.tcp_connections, Some(4));
        assert_eq!(sample.ports, [7890, 10808]);
        assert_eq!(sample.port_counts, [(7890, 2), (10808, 2)]);
    }

    #[test]
    fn traffic_preserves_ambiguity_and_requires_matching_loopback_endpoints() {
        let mut targets = Vec::new();
        SampleTarget::register(&mut targets, Path::new(r"C:\a.exe"), 0).unwrap();
        SampleTarget::register(&mut targets, Path::new(r"C:\b.exe"), 1).unwrap();
        targets[0].processes = Ok(vec![process(40, "100")]);
        targets[1].processes = Ok(vec![process(51, "200"), process(52, "201")]);
        let port = 10808u16;
        let localhost = u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets());
        let other = u32::from_ne_bytes([127, 0, 0, 2]);
        let v4 = MIB_TCPROW_OWNER_PID {
            dwState: MIB_TCP_STATE_ESTAB as u32,
            dwOwningPid: 51,
            dwRemoteAddr: localhost,
            dwRemotePort: port.to_be().into(),
            dwLocalAddr: localhost,
            dwLocalPort: 4567u16.to_be().into(),
        };
        let v6 = MIB_TCP6ROW_OWNER_PID {
            dwState: v4.dwState,
            dwOwningPid: 52,
            ucRemoteAddr: Ipv6Addr::LOCALHOST.octets(),
            dwRemotePort: v4.dwRemotePort,
            ucLocalAddr: Ipv6Addr::LOCALHOST.octets(),
            dwLocalPort: v4.dwLocalPort,
            ..Default::default()
        };
        let mapped = Ipv4Addr::LOCALHOST.to_ipv6_mapped().octets();
        let ipv4 = [
            v4,
            v4,
            MIB_TCPROW_OWNER_PID {
                dwOwningPid: 40,
                ..v4
            },
            MIB_TCPROW_OWNER_PID {
                dwOwningPid: 99,
                ..v4
            },
            MIB_TCPROW_OWNER_PID { dwState: 3, ..v4 },
            MIB_TCPROW_OWNER_PID {
                dwLocalPort: 0,
                ..v4
            },
            MIB_TCPROW_OWNER_PID {
                dwLocalAddr: other,
                ..v4
            },
            MIB_TCPROW_OWNER_PID {
                dwRemoteAddr: other,
                dwLocalAddr: other,
                ..v4
            },
            MIB_TCPROW_OWNER_PID {
                dwRemotePort: 7890u16.to_be().into(),
                ..v4
            },
        ];
        let ipv6 = [
            v6,
            MIB_TCP6ROW_OWNER_PID {
                ucLocalAddr: mapped,
                ..v6
            },
            MIB_TCP6ROW_OWNER_PID {
                ucLocalAddr: mapped,
                ucRemoteAddr: mapped,
                dwLocalPort: 4568u16.to_be().into(),
                ..v6
            },
        ];
        sample_ports(&mut targets, Some(port), |record| {
            record(&ipv4, &ipv6);
            Ok(())
        })
        .unwrap();
        assert_eq!(targets[0].clients, [(false, 4567)]);
        assert_eq!(
            targets[1].clients,
            [(false, 4567), (false, 4567), (true, 4567), (false, 4568)]
        );
        // The regular sample still covers other ports and the full loopback range.
        assert_eq!(targets[1].ports, BTreeMap::from([(7890, 1), (port, 8)]));
    }

    #[test]
    fn distinguishes_missing_readings_from_zero_and_detects_pid_reuse() {
        let mut snapshot = Snapshot {
            processes: Vec::new(),
            tcp: false,
            tcp_error: None,
        };
        let empty = summarize(snapshot.clone(), Some(0), Some(0), BTreeMap::new(), 100, 4);
        assert!(empty.identity.is_empty());
        assert_eq!(empty.cpu_ticks, None);
        assert_eq!(empty.working_set, None);
        assert_eq!(empty.tcp_connections, None);
        assert_eq!(TrafficSample::new(empty, vec![]).clients, Some(vec![]));

        snapshot.processes.push(process(7, "12"));
        snapshot.tcp_error = Some("access_denied");
        let denied = summarize(snapshot.clone(), Some(0), None, BTreeMap::new(), 200, 4);
        assert_eq!(denied.cpu_ticks.as_deref(), Some("0"));
        assert_eq!(denied.working_set, None);
        assert_eq!(denied.tcp_connections, None);
        assert!(denied.ports.is_empty() && denied.port_counts.is_empty());

        snapshot.tcp = true;
        snapshot.tcp_error = None;
        let idle = summarize(snapshot.clone(), Some(1), Some(0), BTreeMap::new(), 300, 4);
        assert_eq!(idle.identity, denied.identity);
        assert_eq!(
            TrafficSample::new(denied, vec![(false, 1234)]).clients,
            None
        );
        assert_eq!(idle.working_set, Some(0));
        assert_eq!(idle.tcp_connections, Some(0));

        snapshot.processes[0] = process(7, "13");
        let replaced = summarize(snapshot, Some(0), Some(1), BTreeMap::new(), 400, 4);
        assert_ne!(idle.identity, replaced.identity);
        assert_eq!(TrafficSample::new(idle, vec![]).clients, Some(vec![]));
    }

    #[test]
    fn rejects_an_incomplete_table() {
        assert_eq!(
            read_tcp_tables(-1, |_, _| panic!("unexpected table class")),
            Err("check_failed")
        );
        // Same integer-only layout as the production table reads.
        unsafe {
            assert!(rows::<MIB_TCPROW_OWNER_PID>(&[1, 0, 0], 4).is_none());
            assert!(rows::<MIB_TCP6ROW_OWNER_PID>(&[u32::MAX], 4).is_none());
            assert!(rows::<MIB_TCP6ROW_OWNER_PID>(&[0], 4).unwrap().is_empty());
        }
        assert_eq!(process_error(ERROR_ACCESS_DENIED), "access_denied");
        assert_eq!(table_error(ERROR_ACCESS_DENIED), "access_denied");
        assert_eq!(table_error(ERROR_INSUFFICIENT_BUFFER), "check_failed");
    }
}
