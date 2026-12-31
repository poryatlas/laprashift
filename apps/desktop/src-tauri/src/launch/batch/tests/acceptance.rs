//! Explicit, local-only acceptance of the two supported Windows desktop builds.
//! No fixture path, external arguments or target supplied by the caller.
use super::*;
use crate::windows_snapshot::{instances, read_tcp_tables, Instance};
use std::collections::{BTreeMap, HashSet};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    MIB_TCPROW_OWNER_PID, MIB_TCP_STATE_ESTAB, TCP_TABLE_OWNER_PID_CONNECTIONS,
};

const PORT: u16 = 10808;

// The TCP table only names a PID. Take identities before reading it and
// intersect with the verified group captured *after* the last TCP read.
#[derive(Default)]
struct ProxyOwners(HashSet<(u32, u64)>);

impl ProxyOwners {
    fn sample(&mut self, target: &Target) -> Result<()> {
        let processes = instances(&target.path)?;
        read_tcp_tables(TCP_TABLE_OWNER_PID_CONNECTIONS, |ipv4, _| {
            self.record(&processes, ipv4);
        })
    }

    fn record(&mut self, processes: &[Instance], rows: &[MIB_TCPROW_OWNER_PID]) {
        for process in processes {
            let Ok(started) = process.started.parse() else {
                continue;
            };
            if rows.iter().any(|row| {
                row.dwOwningPid == process.pid
                    && row.dwState == MIB_TCP_STATE_ESTAB as u32
                    && row.dwRemoteAddr.to_ne_bytes() == [127, 0, 0, 1]
                    && u16::from_be(row.dwRemotePort as u16) == PORT
            }) {
                self.0.insert((process.pid, started));
            }
        }
    }

    fn matches(&self, members: &BTreeMap<u32, u64>) -> bool {
        members
            .iter()
            .any(|(&pid, &started)| self.0.contains(&(pid, started)))
    }
}

#[test]
fn proxy_evidence_requires_the_exact_route_and_a_surviving_group_member() {
    let process = Instance {
        pid: 42,
        started: "101".into(),
        ports: vec![PORT],
    };
    let processes = [process];
    let group = BTreeMap::from([(41, 100), (42, 101)]);
    let row = MIB_TCPROW_OWNER_PID {
        dwOwningPid: 42,
        dwState: MIB_TCP_STATE_ESTAB as u32,
        dwRemoteAddr: u32::from_ne_bytes([127, 0, 0, 1]),
        dwRemotePort: PORT.to_be().into(),
        ..Default::default()
    };
    let mut owners = ProxyOwners::default();
    owners.record(
        &processes,
        &[
            MIB_TCPROW_OWNER_PID {
                dwRemoteAddr: u32::from_ne_bytes([127, 0, 0, 2]),
                ..row
            },
            MIB_TCPROW_OWNER_PID {
                dwRemotePort: 7890u16.to_be().into(),
                ..row
            },
            MIB_TCPROW_OWNER_PID { dwState: 3, ..row },
            MIB_TCPROW_OWNER_PID {
                dwOwningPid: 41,
                ..row
            },
        ],
    );
    assert!(!owners.matches(&group));
    owners.record(&processes, &[row]);
    owners.record(&processes, &[]);
    assert!(owners.matches(&group));
    assert!(!owners.matches(&BTreeMap::from([(41, 100), (42, 102)])));
    assert!(!owners.matches(&BTreeMap::from([(41, 100), (43, 101)])));
}

fn prepare_trial(saved: &Saved, expected: Option<&restart::Group>) -> Result<Pending> {
    let action = if expected.is_some() {
        Action::Stop
    } else {
        Action::Start
    };
    let target = resolve(saved, action)?;
    crate::launch::tests::require_trial_build(&target);
    assert_eq!(target.binding().as_ref(), Some(&saved.key));
    let mut session = Session::default();
    let entries = std::slice::from_ref(saved);
    let preview = session.preflight(entries, vec![saved.key.clone()], action)?;
    let row = &preview.rows[0];
    if row.status != "ready" {
        return Err(row.error.unwrap_or("not_ready"));
    }
    let plan = session.take_batch(preview.plan)?;
    assert_eq!(plan.items[0].physical.as_ref(), Some(&saved.key));
    if plan.items[0].group.as_ref() != expected {
        return Err("instance_changed");
    }
    assert!(session.take_batch(preview.plan).is_err());
    Ok(plan)
}

fn start_once(saved: &Saved) -> Result<std::process::Child> {
    let plan = prepare_trial(saved, None)?;
    let _ = crate::launch::tests::DESKTOP_CHILD.take();
    let results = plan.execute(std::slice::from_ref(saved));
    let row = &results[0];
    println!(
        "{} status={} error={:?}",
        row.adapter, row.status, row.error
    );
    if row.status != "submitted" {
        return Err(row.error.unwrap_or("not_submitted"));
    }
    crate::launch::tests::DESKTOP_CHILD
        .take()
        .ok_or("missing_child")
}

fn stop_once(saved: &Saved, expected: &restart::Group) -> Result<()> {
    let plan = prepare_trial(saved, Some(expected))?;
    assert_eq!(plan.action, Action::Stop);
    assert!(plan.items[0].row.port.is_none());
    assert!(crate::launch::tests::DESKTOP_CHILD.take().is_none());
    let entries = std::slice::from_ref(saved);
    let results = plan.execute(entries);
    let row = &results[0];
    if row.status != "closed" {
        return Err(row.error.unwrap_or("exit_failed"));
    }
    assert!(row.error.is_none());
    assert!(crate::launch::tests::DESKTOP_CHILD.take().is_none());
    let preview = Session::default().preflight(entries, vec![saved.key.clone()], Action::Stop)?;
    assert_eq!(preview.rows[0].status, "skipped");
    assert_eq!(preview.rows[0].error, Some("not_running"));
    Ok(())
}

fn same_desktop(child: &mut std::process::Child, main: u32) -> Result<()> {
    if child.id() != main || child.try_wait().map_err(|_| "instance_unknown")?.is_some() {
        return Err("instance_changed");
    }
    Ok(())
}

#[test]
fn never_adopt_a_replacement_desktop_after_child_exit() {
    let mut child = Command::new(env::current_exe().unwrap())
        .args(["--exact", "no_test_with_this_name"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    assert_eq!(
        same_desktop(&mut child, std::process::id()),
        Err("instance_changed")
    );
    child.wait().unwrap();
    assert_eq!(same_desktop(&mut child, pid), Err("instance_changed"));
}

// Observe the launch separately. The provider's business response cannot be
// inferred from either a submitted request or a loopback socket.
fn observe(saved: &Saved, mut child: std::process::Child) -> Result<(restart::Group, bool)> {
    let target = saved.resolve()?;
    let mut watches = Watches::default();
    let mut owners = ProxyOwners::default();
    let mut resources = false;
    for _ in 0..15 {
        thread::sleep(Duration::from_secs(2));
        let rows = read_selected(std::slice::from_ref(saved), None, &mut watches)?;
        if let Some(s) = &rows[0].sample {
            resources |= s.processes > 0 && s.working_set.is_some() && s.cpu_ticks.is_some();
        }
        // A transient failure during startup contributes no evidence.
        let _ = owners.sample(&target);
    }
    let group = restart::capture(&target)?;
    // A PID alone may have been recycled. The original process handle must
    // still be live *after* capturing the desktop group's creation timestamps.
    same_desktop(&mut child, group.main_pid())?;
    let endpoint_seen = owners.matches(group.members());
    println!("resources_available={resources} observed_local_proxy={endpoint_seen}");
    assert!(resources);
    let mut session = Session::default();
    let preview = session.preflight(
        std::slice::from_ref(saved),
        vec![saved.key.clone()],
        Action::Start,
    )?;
    assert_eq!(preview.rows[0].error, Some("already_running"));
    println!("new_desktop_confirmed=true duplicate_start_skipped=true");
    Ok((group, endpoint_seen))
}

// An error (including a failed post-launch snapshot) may leave a test desktop
// running. Never try to rediscover or close an unconfirmed replacement on drop.
struct PendingClose(Option<&'static str>);

impl PendingClose {
    fn start(
        &mut self,
        kind: &'static str,
        target: &Target,
        saved: &Saved,
    ) -> Result<(restart::Group, bool)> {
        if target.launch_blocked_by_instance()? {
            return Err("already_running");
        }
        self.0 = Some(kind);
        observe(saved, start_once(saved)?)
    }

    fn finish(mut self, saved: &Saved, group: &restart::Group) -> Result<()> {
        if self.0.is_some() {
            stop_once(saved, group)?;
            self.0 = None;
            println!("test_desktop_closed=true");
        }
        Ok(())
    }
}

impl Drop for PendingClose {
    fn drop(&mut self) {
        if let Some(kind) = self.0 {
            eprintln!("The {kind} test desktop may still be running. Please check it manually.");
        }
    }
}

// A live desktop requires separate consent bound to its PID and creation time.
// Never start a replacement, even when all observed members exited normally.
#[test]
#[ignore = "explicit opt-in: normal stop only, leaves the identified desktop closed"]
fn installed_desktop_stop() -> Result<()> {
    let (kind, expected) = match env::var("LAPRASHIFT_ACCEPT_DESKTOP").as_deref() {
        Ok("stop-only-discord-1.0.9275") => ("discord", Capability::DiscordStable),
        Ok("stop-only-t3-0.1.18") => ("t3", Capability::T3Code),
        _ => return Err("explicit_opt_in_required"),
    };
    let target = Target::select(kind, 0)?.ok_or("missing")?;
    assert_eq!(target.capability, expected);
    crate::launch::tests::require_trial_build(&target);
    let mut saved = entry(&target.path);
    saved.port = Some(PORT);
    let group = restart::capture(&target)?;
    let main = group.main_pid();
    let identity = format!("{main}:{}", group.members()[&main]);
    if env::var("LAPRASHIFT_ACCEPT_INSTANCE").as_deref() != Ok(identity.as_str()) {
        return Err("instance_changed");
    }
    stop_once(&saved, &group)
}

#[test]
#[ignore = "explicit opt-in: start and observe a test desktop, then separately request normal exit"]
fn installed_desktop_roundtrip() -> Result<()> {
    let (kind, expected) = match env::var("LAPRASHIFT_ACCEPT_DESKTOP").as_deref() {
        Ok("start-stop-discord-1.0.9275") => ("discord", Capability::DiscordStable),
        Ok("start-stop-t3-0.1.18") => ("t3", Capability::T3Code),
        _ => return Err("explicit_opt_in_required"),
    };
    let target = Target::select(kind, 0)?.ok_or("missing")?;
    assert_eq!(target.capability, expected);
    crate::launch::tests::require_trial_build(&target);
    let mut saved = entry(&target.path);
    check_route(&target, Some(PORT))?;
    let mut trial = PendingClose(None);
    saved.port = Some(PORT);
    let (group, connected) = trial.start(kind, &target, &saved)?;
    trial.finish(&saved, &group)?;
    assert!(connected, "no local proxy socket observed during the trial");
    Ok(())
}
