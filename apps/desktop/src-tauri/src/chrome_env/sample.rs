//! Attribute only descendants of a still-pinned root. Drop the whole sample
//! on a missing candidate, changed parent, exited member or ambiguous timing.
use super::{Result, View};
use crate::chrome_memory::private_working_set;
use crate::windows_snapshot::{inspect, read_tcp_tables, same_path, visit_process_tree, Inspected};
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    MIB_TCP_STATE_ESTAB, TCP_TABLE_OWNER_PID_CONNECTIONS,
};
use windows_sys::Win32::System::Threading::{
    GetActiveProcessorCount, WaitForSingleObject, ALL_PROCESSOR_GROUPS,
};

const CHANGED: &str = "instance_changed";
pub(super) type Members = BTreeMap<u32, u64>;
type Parents = BTreeMap<u32, u32>;

pub(super) struct Baseline {
    at: Instant,
    members: Members,
    ticks: u64,
}

pub(super) struct Group {
    pub(super) members: Members,
    root: u32,
    parents: Parents,
    processes: Vec<Inspected>,
}

pub(super) fn subtree(root: u32, parents: &Parents) -> Result<Parents> {
    let parent = *parents.get(&root).ok_or(CHANGED)?;
    let mut selected = BTreeMap::from([(root, parent)]);
    loop {
        let prior = selected.len();
        for (&pid, &parent) in parents {
            if selected.contains_key(&parent) {
                selected.insert(pid, parent);
            }
        }
        if prior == selected.len() {
            return Ok(selected);
        }
    }
}

fn tree(root: u32) -> Result<Parents> {
    let mut parents = Parents::new();
    visit_process_tree(|name, pid, parent| {
        if name.len() == "chrome.exe".len()
            && String::from_utf16_lossy(name).eq_ignore_ascii_case("chrome.exe")
        {
            parents.insert(pid, parent);
        }
        Ok(())
    })?;
    subtree(root, &parents)
}

pub(super) fn ordered(root: u32, parents: &Parents, members: &Members) -> bool {
    members.contains_key(&root)
        && parents.len() == members.len()
        && parents.iter().all(|(pid, parent)| {
            if *pid == root {
                !members.contains_key(parent)
            } else {
                members
                    .get(parent)
                    .zip(members.get(pid))
                    .is_some_and(|(p, c)| p < c)
            }
        })
}

impl Group {
    pub(super) fn capture(root: u32, path: &Path) -> Result<Self> {
        let parents = tree(root)?;
        let mut members = Members::new();
        let mut processes = Vec::new();
        for &pid in parents.keys() {
            let process = inspect(pid)?;
            if !same_path(&process.path, path)? {
                return Err(CHANGED);
            }
            members.insert(pid, process.instance.started.parse().map_err(|_| CHANGED)?);
            processes.push(process);
        }
        if !ordered(root, &parents, &members) {
            return Err(CHANGED);
        }
        Ok(Self {
            members,
            root,
            parents,
            processes,
        })
    }

    pub(super) fn check(&self) -> Result<()> {
        if self.parents != tree(self.root)?
            || self.processes.iter().any(|process| unsafe {
                WaitForSingleObject(process.handle.as_raw_handle(), 0) != WAIT_TIMEOUT
            })
        {
            return Err(CHANGED);
        }
        Ok(())
    }

    pub(super) fn wait(&self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(8);
        for process in &self.processes {
            let ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as u32;
            match unsafe { WaitForSingleObject(process.handle.as_raw_handle(), ms) } {
                WAIT_OBJECT_0 => {}
                WAIT_TIMEOUT => return Err("exit_timeout"),
                _ => return Err("instance_unknown"),
            }
        }
        Ok(())
    }

    pub(super) fn observed(&self, port: u16) -> Option<bool> {
        let mut found = false;
        read_tcp_tables(TCP_TABLE_OWNER_PID_CONNECTIONS, |v4, v6| {
            let matches = |pid, state, raw_port: u32, address| {
                connected(
                    &self.members,
                    port,
                    pid,
                    state,
                    u16::from_be(raw_port as u16),
                    address,
                )
            };
            found = v4.iter().any(|row| {
                matches(
                    row.dwOwningPid,
                    row.dwState,
                    row.dwRemotePort,
                    Some(Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes())),
                )
            }) || v6.iter().any(|row| {
                matches(
                    row.dwOwningPid,
                    row.dwState,
                    row.dwRemotePort,
                    Ipv6Addr::from(row.ucRemoteAddr).to_ipv4_mapped(),
                )
            });
        })
        .ok()?;
        Some(found)
    }

    pub(super) fn resources(&self, baseline: &mut Option<Baseline>, view: &mut View) {
        view.processes = Some(self.members.len());
        view.private_working_set = self.processes.iter().try_fold(0u64, |sum, process| {
            sum.checked_add(private_working_set(&process.handle)?)
        });
        let ticks = self
            .processes
            .iter()
            .try_fold(0u64, |sum, process| sum.checked_add(process.cpu_ticks?));
        let current = ticks.map(|ticks| Baseline {
            at: Instant::now(),
            members: self.members.clone(),
            ticks,
        });
        if let (Some(old), Some(new)) = (baseline.as_ref(), current.as_ref()) {
            if old.members == new.members {
                let cpus = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
                view.cpu_percent =
                    cpu_percent(old.ticks, new.ticks, new.at.duration_since(old.at), cpus);
            }
        }
        *baseline = current;
    }
}

pub(super) fn connected(
    members: &Members,
    port: u16,
    pid: u32,
    state: u32,
    remote_port: u16,
    address: Option<Ipv4Addr>,
) -> bool {
    members.contains_key(&pid)
        && state == MIB_TCP_STATE_ESTAB as u32
        && remote_port == port
        && address == Some(Ipv4Addr::LOCALHOST)
}

pub(super) fn cpu_percent(before: u64, now: u64, elapsed: Duration, cpus: u32) -> Option<f64> {
    if cpus == 0 || !(Duration::from_millis(250)..=Duration::from_secs(120)).contains(&elapsed) {
        return None;
    }
    // Windows CPU time is in 100 ns units. Express the result as a percentage
    // of the entire machine, including all processor groups.
    let used = now.checked_sub(before)? as f64 / 10_000_000.0;
    Some((used * 100.0 / (elapsed.as_secs_f64() * f64::from(cpus))).min(100.0))
}
