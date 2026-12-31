use super::*;
use std::{
    env, fs,
    net::{Ipv4Addr, TcpListener, TcpStream},
};

// The live acceptance test must recognise its own child, even if another
// instance of the same build appears during the observation period.
thread_local! {
    pub(super) static DESKTOP_CHILD: std::cell::Cell<Option<std::process::Child>> = const { std::cell::Cell::new(None) };
}

pub(super) fn background_options(command: &mut Command) {
    command
        .args(["--start-inactive", "--start-minimized"])
        .creation_flags(CREATE_NO_WINDOW);
}

// The opt-ins for live restart trials authorize these builds only. Production
// follows trusted updates, but must never broaden a test operator's consent.
pub(super) fn require_trial_build(target: &Target) {
    use sha2::{Digest, Sha256};
    let expected = match target.capability {
        Capability::DiscordStable => {
            "5b050701fefa4671331762540dbe76536a6e7c0505f7dac6c780934429cf2813"
        }
        Capability::T3Code => "9ddc9f4131ede8045868d3e3741e9d4039fbe894c7219f7ea5468bd6e1f03233",
        _ => panic!("no trial permission for this application"),
    };
    let mut image = target.verify_for_launch().unwrap().unwrap();
    std::io::Seek::rewind(&mut image).unwrap();
    let mut digest = Sha256::new();
    let mut buffer = [0; 32768];
    loop {
        let n = std::io::Read::read(&mut image, &mut buffer).unwrap();
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    let actual: String = digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(actual, expected);
}

/// Only available in the native unit-test executable. Neither the UI nor a
/// normal test run may close Discord or opt in to a real client launch.
#[test]
#[ignore = "explicit opt-in, launches installed Discord in the background"]
fn background_discord_cold_start() {
    if env::var("LAPRASHIFT_TEST_CLIENT").as_deref() != Ok("discord-1.0.9275") {
        return;
    }
    let port = env::var("LAPRASHIFT_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let mut session = Session::default();
    let target = Target::select("discord", 0).unwrap().unwrap();
    require_trial_build(&target);
    let selected = session.select(target, "discord").unwrap();
    assert!(selected.discord_proxy && !selected.running && !selected.read_only);
    let preview = session.prepare(selected.id, Some(port)).unwrap();
    let expected = format!("http://127.0.0.1:{port}");
    assert_eq!(preview.all_proxy.as_deref(), Some(expected.as_str()));
    assert_eq!(preview.args, [format!("--proxy-server={expected}")]);
    let result = session.submit(preview.plan).unwrap();
    println!(
        "discord probe={} request={} error={:?}",
        result.probe, result.request, result.error
    );
    assert_eq!(result.probe, "open");
    assert_eq!(result.request, "submitted");
    assert_eq!(session.submit(preview.plan).unwrap().at, result.at);
}

#[test]
#[ignore = "read-only check of the supported local Discord installation"]
fn discord_existing_instance() {
    let mut session = Session::default();
    let target = Target::select("discord", 0).unwrap().unwrap();
    let selected = session.select(target, "discord").unwrap();
    assert!(selected.discord_proxy && selected.running);
    assert!(matches!(
        session.prepare(selected.id, Some(10808)),
        Err("already_running")
    ));
    let result = Report::inspect(session.target(selected.id).unwrap());
    assert_eq!(result.request, "skipped");
    assert_eq!(result.probe, "skipped");
    let sample = result.snapshot.unwrap();
    println!(
        "Discord running={} connected_to_10808={} no activation",
        sample.processes.len(),
        sample
            .processes
            .iter()
            .filter(|p| p.ports.contains(&10808))
            .count()
    );
}

#[test]
#[ignore = "read-only check of installed desktop apps"]
fn check_t3_and_telegram() {
    for kind in ["t3", "telegram"] {
        let mut session = Session::default();
        let selected = session
            .select(Target::select(kind, 0).unwrap().unwrap(), kind)
            .unwrap();
        assert!(!selected.read_only);
        assert_eq!(selected.t3_proxy, kind == "t3");
        assert_eq!(selected.supports_proxy, kind == "t3");
        assert_eq!(selected.telegram, kind == "telegram");
        let report = Report::inspect(session.target(selected.id).unwrap());
        assert_eq!((report.request, report.probe), ("skipped", "skipped"));
        let sample = report.snapshot.unwrap();
        assert_eq!(selected.running, !sample.processes.is_empty());
        if selected.running {
            assert!(matches!(
                session.prepare(selected.id, None),
                Err("already_running")
            ));
        } else if selected.telegram {
            assert!(matches!(
                session.prepare(selected.id, Some(10808)),
                Err("unsupported_proxy")
            ));
            let preview = session.prepare(selected.id, None).unwrap();
            assert!(
                preview.args.is_empty()
                    && preview.all_proxy.is_none()
                    && preview.t3_endpoint.is_none()
            );
        }
        println!(
            "{kind} running={} connected_to_10808={} no activation",
            sample.processes.len(),
            sample
                .processes
                .iter()
                .filter(|p| p.ports.contains(&10808))
                .count()
        );
    }
}

/// The optional local test exercises the production launch path, without
/// permitting a restart, caller-supplied arguments or a caller-supplied file.
#[test]
#[ignore = "explicit opt-in, launches T3 on the previous local port"]
fn t3_desktop_trial() {
    let action = env::var("LAPRASHIFT_T3_TRIAL").unwrap_or_default();
    if !matches!(action.as_str(), "preflight" | "cold-start") {
        return;
    }
    let mut session = Session::default();
    let selection = session
        .select(Target::select("t3", 0).unwrap().unwrap(), "t3")
        .unwrap();
    assert!(selection.t3_proxy);
    let route = Route::from_port(Some(10808)).unwrap();
    assert!(validate_environment(Capability::T3Code, route)
        .unwrap()
        .is_some());
    if action == "preflight" {
        let target = session.target(selection.id).unwrap();
        let _guard = target.verify_for_launch().unwrap();
        assert!(target.launch_blocked_by_instance().unwrap());
        assert!(probe::check(10808).unwrap());
        return;
    }
    assert!(!selection.running);
    require_trial_build(session.target(selection.id).unwrap());
    let preview = session.prepare(selection.id, Some(10808)).unwrap();
    assert_eq!(preview.args, route.chromium_args());
    assert_eq!(preview.t3_endpoint, route.http_uri());
    assert!(preview.all_proxy.is_none());
    let report = session.submit(preview.plan).unwrap();
    println!(
        "t3 request={} probe={} error={:?}",
        report.request, report.probe, report.error
    );
    assert_eq!((report.request, report.probe), ("submitted", "open"));
    assert_eq!(report.at, session.submit(preview.plan).unwrap().at);
}

fn demo(session: &mut Session) -> Selection {
    let target = Target::select("demo", 0).unwrap().unwrap();
    session.select(target, "demo").unwrap()
}

#[test]
fn stale_selection_and_stale_preview_cannot_be_submitted() {
    let mut session = Session::default();
    let first = demo(&mut session);
    let old = session.prepare(first.id, Some(65535)).unwrap();
    let second = demo(&mut session);
    assert_eq!(session.submit(old.plan).unwrap_err(), "stale_plan");
    let next = session.prepare(second.id, None).unwrap();
    assert!(next.args.is_empty());
    assert!(matches!(session.prepare(first.id, None), Err("stale_plan")));
    assert!(matches!(session.plan, Some(Plan::Ready(id, _)) if id == next.plan));
    assert!(matches!(
        session.prepare(second.id, Some(0)),
        Err("invalid_port")
    ));
    assert_eq!(session.submit(next.plan).unwrap_err(), "stale_plan");
}

#[test]
fn closed_port_consumes_plan_without_spawning_or_retrying() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let port = client.local_addr().unwrap().port();
    let mut session = Session::default();
    let app = demo(&mut session);
    let preview = session.prepare(app.id, Some(port)).unwrap();
    let result = session.submit(preview.plan).unwrap();
    assert_eq!(result.request, "skipped");
    assert_eq!(result.probe, "closed");
    assert_eq!(result.error, Some("port_closed"));
    assert_eq!(session.submit(preview.plan).unwrap().at, result.at);
}

#[test]
fn verifier_only_accepts_an_optional_loopback_flag() {
    assert_eq!(verifier(&[]), None);
    assert_eq!(verifier(&[VERIFY.into()]), Some(verifier_code(0)));
    assert_eq!(
        verifier(&[
            VERIFY.into(),
            "--proxy-server=http://127.0.0.1:65535".into()
        ]),
        Some(verifier_code(65535))
    );
    assert_eq!(
        verifier(&[VERIFY.into(), "--proxy-server=http://example.org:80".into()]),
        Some(1)
    );
    assert_eq!(
        verifier(&[VERIFY.into(), "--other".into(), "2".into()]),
        Some(1)
    );
}

#[test]
fn own_process_observation_is_passive_and_attributes_a_local_connection() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let _stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let target = Target::file(&env::current_exe().unwrap()).unwrap();
    let live = crate::windows_snapshot::sample(&target.path).unwrap();
    assert!(live.working_set.is_some_and(|n| n > 0));
    assert!(live.cpu_ticks.is_some());
    assert!(live.tcp_connections.is_some_and(|n| n > 0));
    assert!(!live.identity.is_empty());
    assert!(live
        .port_counts
        .contains(&(listener.local_addr().unwrap().port(), 1)));
    let report = Report::inspect(&target);
    assert_eq!(report.request, "skipped");
    assert_eq!(report.probe, "skipped");
    assert_eq!(report.error, None);
    let sample = report.snapshot.unwrap();
    assert!(sample.tcp);
    assert!(sample
        .processes
        .iter()
        .any(|process| process.pid == std::process::id()
            && process
                .ports
                .contains(&listener.local_addr().unwrap().port())));
    let mut session = Session::default();
    let selection = session.select(target, "file").unwrap();
    assert!(selection.running);
    assert!(matches!(
        session.prepare(selection.id, None),
        Err("already_running")
    ));
}

#[test]
fn native_exe_launch_checks_path_replacement_and_duplicate_submission() {
    let base = env::temp_dir().join(format!("LapraShift 单次启动 {}", std::process::id()));
    fs::create_dir(&base).unwrap();
    let exe = base.join("验证 程序.exe");
    let mut compiler = Command::new("rustc");
    #[cfg(target_env = "gnu")]
    compiler.arg("-Clink-self-contained=yes");
    assert!(compiler
        .arg("tests/fixtures/background.rs")
        .arg("-o")
        .arg(&exe)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .unwrap()
        .success());

    let mut session = Session::default();
    // A file picker must not promote a shared or versioned desktop host.
    for name in [
        "Discord.exe",
        "ChatGPT.exe",
        "chatgpt-desktop.exe",
        "openai-skydive-taskbar.exe",
        "Codex.exe",
        "Update.exe",
        "T3 Code (Beta).exe",
        "T3 Code.exe",
    ] {
        let restricted = base.join(name);
        fs::copy(&exe, &restricted).unwrap();
        assert_eq!(
            Target::file(&restricted).unwrap().capability,
            Capability::InspectOnly
        );
    }
    let select =
        |session: &mut Session| session.select(Target::file(&exe).unwrap(), "file").unwrap();
    let original = select(&mut session);
    assert!(matches!(
        session.prepare(original.id, Some(10808)),
        Err("unsupported_proxy")
    ));
    let old = session.prepare(original.id, None).unwrap();
    let copy = base.join("original.exe");
    fs::rename(&exe, &copy).unwrap();
    fs::copy(&copy, &exe).unwrap();
    let failed = session.submit(old.plan).unwrap();
    assert_eq!(failed.request, "skipped");
    assert_eq!(failed.error, Some("target_changed"));

    let app = select(&mut session);
    let preview = session.prepare(app.id, None).unwrap();
    let report = session.submit(preview.plan).unwrap();
    assert_eq!(report.request, "submitted", "{report:?}");
    assert_eq!(report.probe, "skipped");
    assert_eq!(report.at, session.submit(preview.plan).unwrap().at);
    let receipts = || {
        fs::read_dir(&base)
            .unwrap()
            .filter_map(|f| f.ok())
            .filter(|f| {
                f.path()
                    .extension()
                    .is_some_and(|v| v.to_string_lossy().parse::<u32>().is_ok())
            })
            .count()
    };
    let deadline = Instant::now() + Duration::from_secs(4);
    while receipts() == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(receipts(), 1);
    let target = session.target(app.id).unwrap();
    assert!(target.running().unwrap());
    assert!(!Target::file(&copy).unwrap().running().unwrap());
    assert!(matches!(
        session.prepare(app.id, None),
        Err("already_running")
    ));
    fs::write(base.join("done"), []).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && fs::remove_file(&exe).is_err() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!exe.exists());
    assert_eq!(receipts(), 1);
    fs::remove_dir_all(base).unwrap();
}

#[test]
#[ignore = "opt-in, reads running Windows desktop clients only"]
fn check_installed_clients_without_activation() {
    for kind in ["codex", "discord"] {
        let mut session = Session::default();
        let target = Target::select(kind, 0).unwrap().unwrap();
        let selection = session.select(target, kind).unwrap();
        assert!(selection.running);
        assert!(
            selection.read_only
                || (kind == "discord" && selection.discord_proxy)
                || (kind == "codex" && selection.codex_proxy)
        );
        let reason = if selection.read_only {
            "read_only"
        } else {
            "already_running"
        };
        assert!(matches!(session.prepare(selection.id, None), Err(e) if e == reason));
        let result = Report::inspect(session.target(selection.id).unwrap());
        assert_eq!(result.request, "skipped");
        assert_eq!(result.probe, "skipped");
        assert_eq!(result.error, None);
        let snapshot = result.snapshot.unwrap();
        assert!(!snapshot.processes.is_empty());
        let connected = snapshot
            .processes
            .iter()
            .filter(|p| p.ports.contains(&10808))
            .count();
        println!(
            "{kind} processes={} tcp={} connected_to_10808={connected}",
            snapshot.processes.len(),
            snapshot.tcp
        );
    }
}
