//! Explicit, local-only acceptance of the two supported Windows desktop builds.
//! No fixture path, external arguments or target supplied by the caller.
use super::*;

const PORT: u16 = 10808;

fn run_once(saved: &Saved, expected: Option<&restart::Group>) -> Result<std::process::Child> {
    let mut session = Session::default();
    let action = if expected.is_some() {
        Action::Restart
    } else {
        Action::Start
    };
    let entries = std::slice::from_ref(saved);
    let preview = session.preflight(entries, vec![saved.key.clone()], action)?;
    let row = &preview.rows[0];
    if row.status != "ready" {
        return Err(row.error.unwrap_or("not_ready"));
    }
    let plan = session.take_batch(preview.plan)?;
    if plan.items[0].group.as_ref() != expected {
        return Err("instance_changed");
    }
    assert!(session.take_batch(preview.plan).is_err());
    let _ = crate::launch::tests::DESKTOP_CHILD.take();
    let results = plan.execute(entries);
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
    let mut endpoint_seen = false;
    let mut resources = false;
    for _ in 0..15 {
        thread::sleep(Duration::from_secs(2));
        let rows = read(vec![saved.clone()]);
        if let Some(s) = &rows[0].sample {
            resources |= s.processes > 0 && s.working_set.is_some() && s.cpu_ticks.is_some();
            endpoint_seen |= s.ports.contains(&PORT);
        }
    }
    println!("resources_available={resources} observed_local_proxy={endpoint_seen}");
    let group = restart::capture(&target)?;
    // A PID alone may have been recycled. The original process handle must
    // still be live *after* capturing the restart group's creation timestamps.
    same_desktop(&mut child, group.main_pid())?;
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

#[test]
#[ignore = "explicit opt-in only: normally restart an installed desktop, never a shared host"]
fn installed_desktop_roundtrip() -> Result<()> {
    let (kind, expected) = match env::var("LAPRASHIFT_ACCEPT_DESKTOP").as_deref() {
        Ok("restart-discord-1.0.9275") => ("discord", Capability::DiscordStable),
        Ok("start-restart-close-t3-0.1.18") => ("t3", Capability::T3Code),
        _ => return Err("explicit_opt_in_required"),
    };
    let target = Target::select(kind, 0)?.ok_or("missing")?;
    assert_eq!(target.capability, expected);
    let mut saved = entry(&target.path);
    check_route(&target, Some(PORT))?;
    let before = if expected == Capability::T3Code {
        // A pre-existing instance belongs to the user. Never adopt it.
        assert!(!target.launch_blocked_by_instance()?);
        let child = run_once(&saved, None)?;
        observe(&saved, child)?.0
    } else {
        restart::capture(&target)?
    };
    saved.port = Some(PORT);
    let child = run_once(&saved, Some(&before))?;
    let (after, connected) = observe(&saved, child)?;
    if expected == Capability::T3Code {
        let mut requested = false;
        restart::close(&target, &after, &mut requested)?;
        assert!(requested && !target.launch_blocked_by_instance()?);
        println!("test_desktop_closed=true");
    }
    assert!(connected, "no local proxy socket observed during the trial");
    Ok(())
}
