use super::*;
use std::fs;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use windows_sys::Win32::System::RestartManager::{
    RmConsole, RmCritical, RmExplorer, RmService, RmUnknownApp,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[test]
fn a_lone_helper_is_not_a_desktop_group() {
    let helper = Members::from([(2, 102)]);
    let parents = BTreeMap::from([(2, 8)]);
    assert_eq!(unique_root(&helper, &parents), Err("instance_unknown"));
}

#[test]
fn only_one_unambiguous_tree_is_eligible() {
    let processes = Members::from([(2, 102), (3, 103), (8, 100)]);
    let root = |parents| unique_root(&processes, &BTreeMap::from(parents));
    assert_eq!(root([(2, 8), (3, 2), (8, 40)]), Ok(8));
    assert_eq!(root([(2, 8), (3, 44), (8, 40)]), Err("ambiguous_target"));
    for parents in [
        [(2, 3), (3, 8), (8, 40)], // recycled parent
        [(2, 3), (3, 2), (8, 40)], // disconnected cycle
        [(2, 8), (3, 3), (8, 40)], // self
        [(2, 8), (3, 2), (7, 40)], // missing root
    ] {
        assert_eq!(root(parents), Err("instance_changed"));
    }
}

#[test]
fn only_the_confirmed_root_can_receive_terminate_access() {
    let expected = Group {
        binding: "signed-image".into(),
        main: 8,
        members: Members::from([(8, 101), (9, 102)]),
    };
    assert_eq!(expected.terminate_target(None, Method::Normal), Ok(None));
    assert_eq!(
        expected.terminate_target(None, Method::Kill),
        Err("stale_plan")
    );
    let check = |group: &Group, method| group.terminate_target(Some(&expected), method);
    assert_eq!(check(&expected, Method::Normal), Ok(None));
    assert_eq!(check(&expected, Method::Kill), Ok(Some(8)));
    for change in [
        Group {
            main: 9,
            ..expected.clone()
        },
        Group {
            binding: "update".into(),
            ..expected.clone()
        },
        Group {
            members: Members::from([(8, 101)]),
            ..expected.clone()
        },
        Group {
            members: Members::from([(8, 101), (9, 103)]),
            ..expected.clone()
        },
        Group {
            members: Members::from([(8, 100), (9, 102)]),
            ..expected.clone()
        },
        Group {
            members: Members::from([(8, 101), (9, 102), (10, 103)]),
            ..expected.clone()
        },
    ] {
        for method in [Method::Normal, Method::Kill] {
            assert_eq!(check(&change, method), Err("instance_changed"));
        }
    }
}

#[test]
fn restart_manager_must_identify_the_exact_live_window_process() {
    let group = Group {
        binding: "test".into(),
        main: 8,
        members: Members::from([(2, u64::MAX), (8, (1 << 40) + 123)]),
    };
    assert_eq!(group.pids(), [2, 8]);
    let app = group.application();
    assert_eq!(app.dwProcessId, 8);
    assert_eq!(app.ProcessStartTime.dwLowDateTime, 123);
    assert_eq!(app.ProcessStartTime.dwHighDateTime, 256);
    let mut info = RM_PROCESS_INFO {
        Process: app,
        TSSessionId: 3,
        AppStatus: RmStatusRunning as u32,
        ApplicationType: RmMainWindow,
        ..Default::default()
    };
    let check = |info: &RM_PROCESS_INFO| check_application(&app, 3, info);
    assert_eq!(check(&info), Ok(()));
    for kind in [RmConsole, RmService, RmExplorer, RmCritical, RmUnknownApp] {
        info.ApplicationType = kind;
        assert_eq!(check(&info), Err("instance_unknown"));
    }
    info.ApplicationType = RmOtherWindow;
    assert_eq!(check(&info), Ok(()));
    info.AppStatus = 0;
    assert_eq!(check(&info), Err("instance_unknown"));
    info.AppStatus = RmStatusRunning as u32;
    info.TSSessionId = 4;
    assert_eq!(check(&info), Err("instance_changed"));
    info.TSSessionId = 3;
    info.Process.dwProcessId = 2;
    assert_eq!(check(&info), Err("instance_changed"));
    info.Process = app;
    info.Process.ProcessStartTime.dwHighDateTime += 1;
    assert_eq!(check(&info), Err("instance_changed"));
}

#[test]
fn session_and_logon_must_both_match_and_live_handles_time_out() {
    let pid = std::process::id();
    let mut owner = login(unsafe { GetCurrentProcess() }).unwrap();
    let handle = pin(pid, &owner, false).unwrap();
    assert!(verify_login(handle.as_raw_handle()).is_ok());
    assert_eq!(
        request_single_exit(pid, 1, handle.as_raw_handle()),
        Err("instance_changed")
    );
    assert_eq!(
        wait_for_exit(&[handle], Duration::ZERO),
        Err("exit_timeout")
    );
    owner.session ^= 1;
    assert_eq!(pin(pid, &owner, false).unwrap_err(), "access_denied");
    owner.session ^= 1;
    owner.authentication.1 ^= 1;
    assert_eq!(pin(pid, &owner, false).unwrap_err(), "access_denied");
}

#[test]
fn unsupported_targets_cannot_prepare_or_close() {
    let mut target = Target::select("demo", 0).unwrap().unwrap();
    let group = Group {
        binding: String::new(),
        main: 0,
        members: Members::new(),
    };
    for capability in [
        Capability::InspectOnly,
        Capability::CodexDesktop,
        Capability::InheritOnly,
        Capability::Telegram,
        Capability::VerifyArguments,
    ] {
        target.capability = capability;
        assert_eq!(capture(&target), Err("stop_unsupported"));
        for method in [Method::Normal, Method::Kill] {
            let mut requested = true;
            assert_eq!(
                close(&target, &group, method, &mut requested),
                Err("stop_unsupported")
            );
            assert!(!requested);
        }
    }
}

#[test]
#[ignore = "opt-in, read-only exit eligibility for installed T3 Code and Discord"]
fn installed_stop_preflight() {
    for kind in ["t3", "discord"] {
        let result =
            Target::select(kind, 0).and_then(|target| capture(&target.ok_or("invalid_target")?));
        match result {
            Ok(group) => {
                assert!(group.members.len() >= 2 && group.members.contains_key(&group.main_pid()));
                println!("{kind} eligible processes={}", group.members.len());
            }
            Err(error) => println!("{kind} unavailable reason={error}"),
        }
    }
}

#[test]
#[ignore = "opt-in, compiles and closes only a fresh hidden fixture and waits for its helper"]
fn isolated_restart_manager_roundtrip() {
    isolated_trial(Method::Normal);
}

#[test]
#[ignore = "opt-in, force only a fresh hidden fixture root and verify its helper survives"]
fn isolated_force_does_not_kill_the_helper() {
    isolated_trial(Method::Kill);
}

fn isolated_trial(method: Method) {
    let label = if method == Method::Kill {
        "kill"
    } else {
        "normal"
    };
    let dir = std::env::temp_dir().join(format!("LapraShift-RM-{label}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("isolated-restart.exe");
    let mut compiler = Command::new("rustc");
    #[cfg(target_env = "gnu")]
    compiler.arg("-Clink-self-contained=yes");
    assert!(compiler
        .args(["--edition=2021", "tests/fixtures/restart_gui.rs", "-o"])
        .arg(&exe)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .unwrap()
        .success());
    let target = Target::file(&exe).unwrap();
    assert_eq!(capture(&target), Err("stop_unsupported"));
    let image = target.recheck().unwrap().unwrap();
    let mut child = Command::new(&exe)
        .current_dir(&dir)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !dir.join("ready").exists() {
        assert!(child.try_wait().unwrap().is_none() && Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(25));
    }
    // Use the private OS layer on the locked test image. No fixture path or
    // additional capability is recognized by the production entry points.
    let group = prepare(&target, None, Method::Normal).unwrap().group;
    assert_eq!(group.main, child.id());
    assert_eq!(group.members.len(), 2);
    let mut stale = group.clone();
    stale.members.retain(|&pid, _| pid == child.id());
    let mut requested = false;
    let mut recycled = group.clone();
    *recycled.members.get_mut(&child.id()).unwrap() += 1;
    for changed in [stale, recycled] {
        for method in [Method::Normal, Method::Kill] {
            assert_eq!(
                request_exit(&target, &changed, method, &mut requested),
                Err("instance_changed")
            );
            assert!(!requested);
        }
    }
    assert!(!dir.join("queried").exists());

    if method == Method::Kill {
        let helper = group
            .pids()
            .into_iter()
            .find(|&pid| pid != child.id())
            .unwrap();
        let handle = pin(
            helper,
            &login(unsafe { GetCurrentProcess() }).unwrap(),
            false,
        )
        .unwrap();
        verify_process(handle.as_raw_handle(), helper, group.members[&helper]).unwrap();
        assert_eq!(
            request_exit(&target, &group, method, &mut requested),
            Err("exit_timeout")
        );
        assert!(requested);
        assert_eq!(child.wait().unwrap().code(), Some(1));
        assert!(!dir.join("queried").exists() && !dir.join("accepted").exists());
        assert_eq!(
            wait_for_exit([&handle], Duration::ZERO),
            Err("exit_timeout")
        );
        // Release the surviving fixture helper using its file-based handshake.
        fs::write(dir.join("accepted"), []).unwrap();
        wait_for_exit([&handle], Duration::from_secs(5)).unwrap();
        assert!(dir.join("helper-finished").exists());
        drop(handle);
        drop(image);
        fs::remove_dir_all(dir).unwrap();
        return;
    }

    fs::write(dir.join("veto"), []).unwrap();
    assert!(request_exit(&target, &group, Method::Normal, &mut requested).is_err());
    assert!(requested);
    assert!(dir.join("queried").exists() && !dir.join("accepted").exists());
    assert!(child.try_wait().unwrap().is_none());
    fs::remove_file(dir.join("veto")).unwrap();
    requested = false;
    request_exit(&target, &group, Method::Normal, &mut requested).unwrap();
    assert!(requested);
    assert!(child.wait().unwrap().success());
    assert!(dir.join("accepted").exists());
    assert!(dir.join("helper-finished").exists());
    assert!(!target.running().unwrap());
    drop(image);
    fs::remove_dir_all(dir).unwrap();
}
