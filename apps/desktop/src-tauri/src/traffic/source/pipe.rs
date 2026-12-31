use super::{config, http, Clients, Identity, Result, IDENTITY, OWNER, PIPE, TIMEOUT};
use crate::windows_snapshot::read_tcp_tables;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::{offset_of, size_of};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER,
    ERROR_IO_PENDING, ERROR_PIPE_BUSY, FILETIME, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
    NO_ERROR, WAIT_TIMEOUT,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_MODULE, MIB_TCP6ROW_OWNER_PID,
    MIB_TCP6TABLE_OWNER_MODULE, MIB_TCPROW_OWNER_MODULE, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_MODULE, MIB_TCP_STATE_ESTAB, MIB_TCP_STATE_LISTEN,
    TCP_TABLE_OWNER_MODULE_LISTENER, TCP_TABLE_OWNER_PID_ALL,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, SECURITY_IDENTIFICATION,
    SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
};

fn remaining(deadline: Instant) -> Result<u32> {
    let ms = deadline
        .saturating_duration_since(Instant::now())
        .as_millis() as u32;
    (ms > 0).then_some(ms).ok_or(TIMEOUT)
}

fn connect(name: &str, deadline: Instant) -> Result<Option<OwnedHandle>> {
    let path: Vec<_> = format!("\\\\.\\pipe\\{name}\0").encode_utf16().collect();
    for attempt in 0..2 {
        remaining(deadline)?;
        // Names are validated before reaching this function. The server must
        // never be able to impersonate this client, even before PID validation.
        let raw = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        };
        if raw != INVALID_HANDLE_VALUE {
            return Ok(Some(unsafe { OwnedHandle::from_raw_handle(raw) }));
        }
        match unsafe { GetLastError() } {
            ERROR_FILE_NOT_FOUND => return Ok(None),
            ERROR_PIPE_BUSY if attempt == 0 => {
                let wait = remaining(deadline)?.min(300);
                if unsafe { WaitNamedPipeW(path.as_ptr(), wait) } == 0 {
                    return Err(TIMEOUT);
                }
            }
            _ => return Err(PIPE),
        }
    }
    Err(PIPE)
}

#[derive(Clone, Copy)]
pub(super) enum Request {
    Connections,
    Proxies(u64),
}

impl Request {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Connections => http::CONNECTIONS,
            Self::Proxies(_) => http::PROXIES,
        }
    }

    fn check(self, server: u64) -> Result<()> {
        if let Self::Proxies(expected) = self {
            if !verified(expected) || !verified(server) {
                return Err(IDENTITY);
            }
            if expected != server {
                return Err(OWNER);
            }
        }
        Ok(())
    }
}

pub(super) struct Response {
    pub(super) identity: Identity,
    pub(super) clients: Clients,
    pub(super) body: Vec<u8>,
}

enum Operation<'a> {
    Read(&'a mut [u8]),
    Write(Request),
}

// One outstanding operation on this private pipe, so its handle doubles as
// the completion event. Keep both the buffer and OVERLAPPED alive through
// cancellation. Only the two fixed requests may be written.
fn transfer(pipe: &OwnedHandle, deadline: Instant, operation: Operation<'_>) -> Result<usize> {
    let handle = pipe.as_raw_handle();
    let mut op = OVERLAPPED::default();
    let mut count = 0;
    let reading = matches!(operation, Operation::Read(_));
    let failed = |code| match code {
        ERROR_BROKEN_PIPE if reading => Ok(0),
        WAIT_TIMEOUT => Err(TIMEOUT),
        _ => Err(PIPE),
    };
    let wait = remaining(deadline)?;
    unsafe {
        let started = match operation {
            Operation::Read(buf) => ReadFile(
                handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                null_mut(),
                &raw mut op,
            ),
            Operation::Write(request) => WriteFile(
                handle,
                request.bytes().as_ptr(),
                request.bytes().len() as u32,
                null_mut(),
                &raw mut op,
            ),
        };
        if started == 0 {
            let code = GetLastError();
            if code != ERROR_IO_PENDING {
                return failed(code);
            }
        }
        if GetOverlappedResultEx(handle, &raw const op, &mut count, wait, 0) != 0 {
            return Ok(count as usize);
        }
        let code = GetLastError();
        // Even if the wait itself failed we cannot drop a pending operation.
        CancelIoEx(handle, &raw const op);
        GetOverlappedResult(handle, &raw const op, &mut count, 1);
        failed(code)
    }
}

// A PID alone is sufficient for traffic baselines if an elevated service
// denies process queries. It must never authorize a separate history read.
const VERIFIED: u64 = 1 << 63;
const LISTENER: u64 = 1 << 62;

pub(super) fn verified(server: u64) -> bool {
    server & VERIFIED != 0
}

fn server_key(pid: u32, created: u64) -> u64 {
    if created == 0 {
        return u64::from(pid);
    }
    let mut hash = DefaultHasher::new();
    (pid, created).hash(&mut hash);
    (hash.finish() & !LISTENER) | VERIFIED
}

// OWNER_MODULE rows have an additional timestamp and require 64-bit
// alignment. The shared OWNER_PID reader has a different layout. Never
// resolve module information or inspect the opaque OwningModuleInfo field.
fn listener_table(family: u16) -> Option<Vec<u64>> {
    let read = |buffer, size: &mut u32| unsafe {
        GetExtendedTcpTable(
            buffer,
            size,
            0,
            family.into(),
            TCP_TABLE_OWNER_MODULE_LISTENER,
            0,
        )
    };
    let mut size = 0;
    if read(null_mut(), &mut size) != ERROR_INSUFFICIENT_BUFFER
        || !(4..=16 * 1024 * 1024).contains(&size)
    {
        return None;
    }
    size += 4096;
    let mut words = vec![0u64; (size as usize).div_ceil(size_of::<u64>())];
    if read(words.as_mut_ptr().cast(), &mut size) != NO_ERROR {
        return None;
    }
    words.truncate(size as usize / size_of::<u64>());
    Some(words)
}

/// # Safety
/// Row must be the table's integer-only OWNER_MODULE row type.
unsafe fn listener_rows<Row>(table: &[u64], offset: usize) -> Option<&[Row]> {
    // dwNumEntries occupies the first DWORD, followed by alignment padding.
    let count = *table.first()? as u32 as usize;
    let body = table.get(offset / size_of::<u64>()..)?;
    let (prefix, entries, _) = unsafe { body.align_to::<Row>() };
    if !prefix.is_empty() || !offset.is_multiple_of(size_of::<u64>()) {
        return None;
    }
    entries.get(..count)
}

fn listener_key(
    pid: u32,
    port: u16,
    ipv4: &[MIB_TCPROW_OWNER_MODULE],
    ipv6: &[MIB_TCP6ROW_OWNER_MODULE],
) -> Option<u64> {
    let mut listeners = Vec::new();
    let mut examine = |owner, state, local: IpAddr, local_port: u32, created: i64| {
        let addr = local.to_canonical();
        if owner == pid
            && state == MIB_TCP_STATE_LISTEN as u32
            && u16::from_be(local_port as u16) == port
            && created > 0
            && (addr.is_unspecified() || addr == Ipv4Addr::LOCALHOST || addr == Ipv6Addr::LOCALHOST)
        {
            // Keep the original family even for a mapped IPv4 listener.
            listeners.push((local, created));
        }
    };
    for row in ipv4 {
        examine(
            row.dwOwningPid,
            row.dwState,
            Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).into(),
            row.dwLocalPort,
            row.liCreateTimestamp,
        );
    }
    for row in ipv6 {
        examine(
            row.dwOwningPid,
            row.dwState,
            Ipv6Addr::from(row.ucLocalAddr).into(),
            row.dwLocalPort,
            row.liCreateTimestamp,
        );
    }
    if listeners.is_empty() {
        return None;
    }
    listeners.sort_unstable();
    let mut hash = DefaultHasher::new();
    (pid, port, listeners).hash(&mut hash);
    Some(hash.finish() | VERIFIED | LISTENER)
}

fn listener_identity(pid: u32, port: u16) -> Option<u64> {
    let ipv4 = listener_table(AF_INET).unwrap_or_default();
    let ipv6 = listener_table(AF_INET6).unwrap_or_default();
    // Both native row types consist only of integers and byte arrays. Ignore
    // unavailable families; only actual matching, timestamped rows qualify.
    unsafe {
        listener_key(
            pid,
            port,
            listener_rows(&ipv4, offset_of!(MIB_TCPTABLE_OWNER_MODULE, table)).unwrap_or_default(),
            listener_rows(&ipv6, offset_of!(MIB_TCP6TABLE_OWNER_MODULE, table)).unwrap_or_default(),
        )
    }
}

// OWNER_MODULE is optional. Run it alongside the main pipe request. A slow
// Windows table query must neither use up the pipe budget nor pile up workers.
fn optional_identity(pid: u32, port: u16) -> Option<mpsc::Receiver<Option<u64>>> {
    static ACTIVE: Mutex<()> = Mutex::new(());
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .spawn(move || {
            if let Ok(_guard) = ACTIVE.try_lock() {
                let _ = tx.send(listener_identity(pid, port));
            }
        })
        .ok()?;
    Some(rx)
}

fn incarnation(pid: u32) -> u64 {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return u64::from(pid);
    }
    let process = unsafe { OwnedHandle::from_raw_handle(handle) };
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    let ok = unsafe {
        GetProcessTimes(
            process.as_raw_handle(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return u64::from(pid);
    }
    let ticks = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
    server_key(pid, ticks)
}

fn clients_for_listener(
    pid: u32,
    port: u16,
    ipv4: &[MIB_TCPROW_OWNER_PID],
    ipv6: &[MIB_TCP6ROW_OWNER_PID],
) -> Option<Clients> {
    let mut listener = false;
    let mut clients = Clients::new();
    let mut examine =
        |owner, state, local: IpAddr, local_port: u32, remote: IpAddr, remote_port: u32| {
            if owner != pid || u16::from_be(local_port as u16) != port {
                return;
            }
            let local = local.to_canonical();
            let remote = remote.to_canonical();
            let loopback = local == Ipv4Addr::LOCALHOST || local == Ipv6Addr::LOCALHOST;
            if state == MIB_TCP_STATE_LISTEN as u32 && (loopback || local.is_unspecified()) {
                listener = true;
            } else if state == MIB_TCP_STATE_ESTAB as u32 && loopback && local == remote {
                clients.insert((remote.is_ipv6(), u16::from_be(remote_port as u16)));
            }
        };
    for row in ipv4 {
        examine(
            row.dwOwningPid,
            row.dwState,
            Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).into(),
            row.dwLocalPort,
            Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes()).into(),
            row.dwRemotePort,
        );
    }
    for row in ipv6 {
        examine(
            row.dwOwningPid,
            row.dwState,
            Ipv6Addr::from(row.ucLocalAddr).into(),
            row.dwLocalPort,
            Ipv6Addr::from(row.ucRemoteAddr).into(),
            row.dwRemotePort,
        );
    }
    listener.then_some(clients)
}

pub(super) fn fetch(
    name: &str,
    port: u16,
    request: Request,
    deadline: Instant,
) -> Result<Response> {
    let pipe = match connect(name, deadline)? {
        Some(pipe) => pipe,
        None => {
            let prior = config::prior_name(name).ok_or(PIPE)?;
            connect(&prior, deadline)?.ok_or(PIPE)?
        }
    };
    let mut pid = 0;
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 || pid == 0 {
        return Err(OWNER);
    }
    let mut clients = None;
    read_tcp_tables(TCP_TABLE_OWNER_PID_ALL, |v4, v6| {
        clients = clients_for_listener(pid, port, v4, v6);
    })
    .map_err(|_| OWNER)?;
    let clients = clients.ok_or(OWNER)?;
    let mut identity = Identity::new(incarnation(pid));
    let pending = match request {
        Request::Connections if !verified(identity.process) => optional_identity(pid, port),
        Request::Proxies(_) if !verified(identity.process) => {
            identity.listener = listener_identity(pid, port);
            None
        }
        _ => None,
    };
    request.check(identity.history_key())?;
    if transfer(&pipe, deadline, Operation::Write(request))? != request.bytes().len() {
        return Err(PIPE);
    }
    let body = http::body(|buf| transfer(&pipe, deadline, Operation::Read(buf)))?;
    if let Some(rx) = pending {
        let budget = deadline
            .saturating_duration_since(Instant::now())
            .saturating_sub(Duration::from_millis(150))
            .min(Duration::from_millis(35));
        identity.listener = rx.recv_timeout(budget).ok().flatten();
    }
    drop(pipe);
    remaining(deadline)?;
    Ok(Response {
        identity,
        clients,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_requires_the_original_pid_and_creation_time_before_writing() {
        let service = server_key(17, 100);
        let request = Request::Proxies(service);
        assert_eq!(request.check(service), Ok(()));
        assert_eq!(request.check(server_key(18, 100)), Err(OWNER));
        assert_eq!(request.check(server_key(17, 101)), Err(OWNER));
        assert_eq!(request.check(server_key(17, 0)), Err(IDENTITY));
        assert_eq!(Request::Proxies(17).check(service), Err(IDENTITY));
        assert_eq!(Request::Connections.check(17), Ok(()));
        assert_eq!(
            request.bytes(),
            b"GET /proxies HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        );
    }

    #[test]
    fn listener_fallback_binds_pid_port_family_and_creation_time() {
        let v4 = MIB_TCPROW_OWNER_MODULE {
            dwOwningPid: 17,
            dwLocalPort: u32::from(10808u16.to_be()),
            dwState: MIB_TCP_STATE_LISTEN as u32,
            liCreateTimestamp: 100,
            ..Default::default()
        };
        let v6 = MIB_TCP6ROW_OWNER_MODULE {
            dwOwningPid: 17,
            dwLocalPort: v4.dwLocalPort,
            dwState: v4.dwState,
            liCreateTimestamp: 100,
            ..Default::default()
        };
        let key = listener_key(17, 10808, &[v4], &[]).unwrap();
        let mut identity = Identity::new(17);
        identity.listener = Some(key);
        let request = Request::Proxies(identity.history_key());
        assert!(verified(key));
        assert_eq!(request.check(key), Ok(()));
        let missed = Identity::new(17).history_key();
        assert_eq!(request.check(missed), Err(IDENTITY));
        assert_eq!(Request::Proxies(missed).check(key), Err(IDENTITY));
        let restarted = MIB_TCPROW_OWNER_MODULE {
            liCreateTimestamp: 101,
            ..v4
        };
        let replaced = MIB_TCPROW_OWNER_MODULE {
            dwOwningPid: 18,
            ..v4
        };
        let changed = MIB_TCPROW_OWNER_MODULE {
            dwLocalPort: u32::from(8080u16.to_be()),
            ..v4
        };
        for other in [
            listener_key(17, 10808, &[restarted], &[]),
            listener_key(18, 10808, &[replaced], &[]),
            listener_key(17, 8080, &[changed], &[]),
            listener_key(17, 10808, &[], &[v6]),
            Some(server_key(17, 100)),
        ] {
            assert_eq!(request.check(other.unwrap()), Err(OWNER));
        }
        let local = MIB_TCPROW_OWNER_MODULE {
            dwLocalAddr: u32::from_ne_bytes([127, 0, 0, 1]),
            ..v4
        };
        assert_eq!(
            listener_key(17, 10808, &[v4, local], &[v6]),
            listener_key(17, 10808, &[local, v4], &[v6])
        );
        let invalid = [
            replaced,
            changed,
            MIB_TCPROW_OWNER_MODULE {
                liCreateTimestamp: 0,
                ..v4
            },
            MIB_TCPROW_OWNER_MODULE {
                liCreateTimestamp: -1,
                ..v4
            },
            MIB_TCPROW_OWNER_MODULE {
                dwLocalAddr: u32::from_ne_bytes([192, 0, 2, 1]),
                ..v4
            },
            MIB_TCPROW_OWNER_MODULE {
                dwState: MIB_TCP_STATE_ESTAB as u32,
                ..v4
            },
        ];
        assert_eq!(listener_key(17, 10808, &invalid, &[]), None);
        assert_eq!(listener_key(17, 10808, &[], &[]), None);
    }

    #[test]
    fn listener_table_checks_native_padding_and_row_count() {
        let offset = offset_of!(MIB_TCP6TABLE_OWNER_MODULE, table);
        let mut words = vec![0u64; size_of::<MIB_TCP6TABLE_OWNER_MODULE>() / size_of::<u64>()];
        words[0] = (u64::from(u32::MAX) << 32) | 1;
        // All-zero integer fields form a valid native row for this layout check.
        unsafe {
            assert_eq!(
                listener_rows::<MIB_TCP6ROW_OWNER_MODULE>(&words, offset)
                    .unwrap()
                    .len(),
                1
            );
            words[0] = 2;
            assert!(listener_rows::<MIB_TCP6ROW_OWNER_MODULE>(&words, offset).is_none());
            assert!(listener_rows::<MIB_TCPROW_OWNER_MODULE>(&[], offset).is_none());
        }
    }

    #[test]
    fn requires_a_local_listener_and_tracks_only_its_loopback_peers() {
        let listener = MIB_TCP6ROW_OWNER_PID {
            dwOwningPid: 17,
            dwLocalPort: 10808u16.to_be().into(),
            dwState: MIB_TCP_STATE_LISTEN as u32,
            ..Default::default()
        };
        let v4 = MIB_TCPROW_OWNER_PID {
            dwOwningPid: 17,
            dwLocalPort: listener.dwLocalPort,
            dwState: MIB_TCP_STATE_ESTAB as u32,
            dwLocalAddr: u32::from_ne_bytes([127, 0, 0, 1]),
            dwRemoteAddr: u32::from_ne_bytes([127, 0, 0, 1]),
            dwRemotePort: 51234u16.to_be().into(),
        };
        let peer = MIB_TCP6ROW_OWNER_PID {
            dwState: MIB_TCP_STATE_ESTAB as u32,
            ucLocalAddr: Ipv6Addr::LOCALHOST.octets(),
            ucRemoteAddr: Ipv6Addr::LOCALHOST.octets(),
            dwRemotePort: 51235u16.to_be().into(),
            ..listener
        };
        assert!(clients_for_listener(17, 10808, &[v4], &[peer]).is_none());
        assert!(clients_for_listener(18, 10808, &[v4], &[listener]).is_none());
        assert!(clients_for_listener(17, 8080, &[v4], &[listener]).is_none());
        let lan = MIB_TCP6ROW_OWNER_PID {
            ucLocalAddr: [1; 16],
            ..listener
        };
        assert!(clients_for_listener(17, 10808, &[], &[lan]).is_none());
        let other = MIB_TCPROW_OWNER_PID {
            dwOwningPid: 42,
            dwRemotePort: 1,
            ..v4
        };
        let clients = clients_for_listener(17, 10808, &[v4, other], &[listener, peer]).unwrap();
        assert_eq!(clients, Clients::from([(false, 51234), (true, 51235)]));
    }
}
