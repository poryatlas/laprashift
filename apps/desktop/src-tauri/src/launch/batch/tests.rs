use super::*;
use std::os::windows::process::CommandExt;
use std::{env, fs, process::Command, thread};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

mod acceptance;

fn entry(path: &Path) -> Saved {
    let target = Target::file(path).unwrap();
    Saved {
        key: target.binding().unwrap(),
        path: target
            .path
            .to_str()
            .unwrap()
            .trim_start_matches(r"\\?\")
            .to_owned(),
        port: None,
        endpoint: None,
        skydive: false,
    }
}

#[test]
#[ignore = "read-only preflight and monitoring of a running Codex desktop, no submit"]
fn installed_codex_controls_are_passive() {
    let mut session = Session::default();
    let host = Target::select("codex", 0).unwrap().unwrap();
    let mut saved = entry(&host.path);
    saved.port = Some(10808);
    let selection = session.select(host, "codex").unwrap();
    assert!(selection.running && selection.codex_proxy && selection.supports_proxy);
    assert_eq!(selection.binding.as_ref(), Some(&saved.key));
    for port in [Some(10808), None] {
        assert!(matches!(
            session.prepare(selection.id, port),
            Err("already_running")
        ));
    }
    for skydive in [false, true] {
        saved.skydive = skydive;
        for (action, reason) in [
            (Action::Start, "already_running"),
            (Action::Restart, "restart_unsupported"),
        ] {
            let preview = session
                .preflight(
                    std::slice::from_ref(&saved),
                    vec![saved.key.clone()],
                    action,
                )
                .unwrap();
            assert_eq!(preview.rows[0].skydive, skydive);
            assert_eq!(preview.rows[0].adapter, "codex");
            assert_eq!(preview.rows[0].status, "skipped");
            assert_eq!(preview.rows[0].error, Some(reason));
        }
    }
    let rows = read(vec![saved]);
    let sample = rows[0].sample.as_ref().unwrap();
    assert!(sample.processes > 0);
    println!(
        "Codex processes={} working_set={:?} loopback={:?}. Both batch actions skipped for both entries.",
        sample.processes, sample.working_set, sample.tcp_connections
    );
}

#[test]
fn a_filtered_sample_still_checks_the_entire_app_list_for_conflicts() {
    let mut a = entry(&env::current_exe().unwrap());
    a.path = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe".into();
    let mut b = a.clone();
    b.key = "b".repeat(64);
    b.path = b.path.replace("6710", "14179");
    let mut cache = Watches::default();
    let rows = read_selected(&[a, b.clone()], Some(&b.key), &mut cache).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].error, Some("upgrade_conflict"));
    assert!(cache.0.is_empty());
}

#[test]
fn a_failed_verification_throttles_only_polling_and_expires() {
    let entry = entry(&env::current_exe().unwrap());
    let mut cache = Watches::default();
    let rejected = |time| (entry.clone(), CachedWatch::Rejected(time));
    cache.0.insert(entry.key.clone(), rejected(Instant::now()));
    assert!(matches!(cache.get(&entry), Err("relink_incompatible")));
    assert!(entry.resolve().is_ok());
    cache.0.insert(
        entry.key.clone(),
        rejected(Instant::now() - Duration::from_secs(16)),
    );
    assert!(cache.get(&entry).is_ok());
}

#[test]
fn changed_image_invalidates_a_watch_and_an_already_prepared_action() {
    let saved = entry(&env::current_exe().unwrap());
    let mut cache = Watches::default();
    cache.get(&saved).unwrap();
    let mut changed = saved.clone();
    changed.path.push_str(".missing");
    assert!(cache.get(&changed).is_err());
    assert!(cache.0.is_empty());
    let mut item = Item::new(saved.clone());
    item.physical = Some("previous-build".into());
    assert_eq!(
        item.execute(&[saved], Action::Restart),
        Err("target_changed")
    );
}

#[test]
fn stale_selection_and_replays_fail_closed() {
    let mut session = Session::default();
    let current = entry(&env::current_exe().unwrap());
    let keys = vec![current.key.clone()];
    let entries = [current];
    for invalid in [
        vec![],
        vec![keys[0].clone(), keys[0].clone()],
        vec!["old".to_string()],
    ] {
        assert!(session.preflight(&entries, invalid, Action::Start).is_err());
    }
    let first = session
        .preflight(&entries, keys.clone(), Action::Restart)
        .unwrap();
    assert_eq!(first.rows[0].error, Some("restart_unsupported"));
    let second = session
        .preflight(&entries, keys.clone(), Action::Start)
        .unwrap();
    assert_eq!(second.rows[0].error, Some("already_running"));
    assert!(session.take_batch(first.plan).is_err());
    assert_eq!(
        session.take_batch(second.plan).unwrap().execute(&[])[0].status,
        "skipped"
    );
    assert!(session.take_batch(second.plan).is_err());
    let third = session.preflight(&entries, keys, Action::Start).unwrap();
    session.batch.as_mut().unwrap().created -= Duration::from_secs(121);
    assert!(session.take_batch(third.plan).is_err());
    assert!(session.batch.is_none());
}

#[test]
fn batch_starts_only_missing_images_and_never_retries() {
    let dir = env::temp_dir().join(format!("LapraShift 批量 {}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let a = dir.join("one.exe");
    let b = dir.join("two.exe");
    let alias = dir.join("alias.exe");
    let mut compiler = Command::new("rustc");
    #[cfg(target_env = "gnu")]
    compiler.arg("-Clink-self-contained=yes");
    assert!(compiler
        .arg("tests/fixtures/background.rs")
        .arg("-o")
        .arg(&a)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .unwrap()
        .success());
    fs::copy(&a, &b).unwrap();
    fs::hard_link(&a, &alias).unwrap();
    let entries = [entry(&a), entry(&b), entry(&alias)];
    let keys = || entries.iter().map(|e| e.key.clone()).collect();
    let mut session = Session::default();
    let preview = session.preflight(&entries, keys(), Action::Start).unwrap();
    assert_eq!(preview.rows[2].error, Some("duplicate_image"));
    let mut changed = entries.clone();
    changed[1].endpoint = Some(10);
    let result = session.take_batch(preview.plan).unwrap().execute(&changed);
    assert_eq!(result[0].status, "submitted");
    assert_eq!(result[1].error, Some("saved_changed"));
    assert_eq!(result[2].status, "skipped");
    let preview = session.preflight(&entries, keys(), Action::Start).unwrap();
    assert_eq!(preview.rows[0].error, Some("already_running"));
    let result = session.take_batch(preview.plan).unwrap().execute(&entries);
    assert_eq!(result[0].status, "skipped");
    assert_eq!(result[1].status, "submitted");
    assert!(session.take_batch(preview.plan).is_err());
    let mut stale = entries[0].clone();
    stale.key = "stale".to_string();
    let rows = read(vec![entries[0].clone(), stale, entries[1].clone()]);
    assert_eq!(rows[1].error, Some("saved_changed"));
    for i in [0, 2] {
        assert_eq!(rows[i].sample.as_ref().unwrap().processes, 1);
    }
    fs::write(dir.join("done"), []).unwrap();
    let deadline = Instant::now() + Duration::from_secs(4);
    for exe in [a, b] {
        while Instant::now() < deadline && fs::remove_file(&exe).is_err() {
            thread::sleep(Duration::from_millis(40));
        }
        assert!(!exe.exists());
    }
    let receipts = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|file| {
            file.path()
                .extension()
                .is_some_and(|s| s.to_string_lossy().parse::<u32>().is_ok())
        })
        .count();
    assert_eq!(receipts, 2);
    // Windows may still hold the other link while the image is unmapping.
    while Instant::now() < deadline && fs::remove_file(&alias).is_err() {
        thread::sleep(Duration::from_millis(40));
    }
    assert!(!alias.exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn batch_gate_never_overlaps_and_releases_on_return() {
    let gate = Gate::default();
    let guard = gate.acquire().unwrap();
    assert!(matches!(gate.acquire(), Err("busy")));
    drop(guard);
    assert!(gate.acquire().is_ok());
}

#[test]
#[ignore = "read-only observation of supported local desktop clients"]
fn installed_overview() {
    let entries = ["t3", "discord"].map(|kind| {
        let verified = Target::select(kind, 0).unwrap().unwrap();
        entry(&verified.path)
    });
    let rows = read(entries.to_vec());
    assert_eq!(rows.len(), entries.len());
    for (row, saved) in rows.iter().zip(&entries) {
        assert_eq!(row.key, saved.key);
        let sample = row.sample.as_ref().expect("failed to take overview sample");
        println!(
            "processes={} working_set={:?} loopback={:?}",
            sample.processes, sample.working_set, sample.tcp_connections
        );
        assert_eq!(
            sample.processes > 0,
            saved.resolve().unwrap().running().unwrap()
        );
    }
}
