use super::*;
use crate::{node_proxy, target::Target};
use lapra_core::{Capability, Route};
use std::fs;
use std::os::windows::process::CommandExt;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[test]
fn shared_desktop_never_includes_a_cli_or_targets_another_build() {
    let host = PathBuf::from(
        r"C:\Program Files\WindowsApps\OpenAI.Codex_1_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
    );
    let cli = PathBuf::from(r"C:\tools\codex.exe");
    let backend = host.with_file_name("resources").join("codex.exe");
    assert_eq!(occupied(&host, [cli, backend]), Ok(false));
    assert_eq!(occupied(&host, [host.clone(), host.clone()]), Ok(true));
    for other in [
        host.with_file_name("Codex.exe"),
        PathBuf::from(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_2_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
        ),
        PathBuf::from(r"C:\other\ChatGPT.exe"),
        PathBuf::from(r"C:\other\openai-skydive-taskbar.exe"),
    ] {
        assert_eq!(occupied(&host, [other]), Err("codex_busy"));
    }
}

#[test]
fn another_instance_or_uncertain_identity_blocks_even_after_preflight() {
    let mut handoff = Handoff::default();
    for (state, expected) in [
        (Ok(true), "already_running"),
        (Err("access_denied"), "access_denied"),
        (Err("codex_busy"), "codex_busy"),
    ] {
        assert_eq!(
            handoff.submit(|| state, || -> Result<()> { panic!("must not activate") }),
            Err(expected)
        );
    }
    assert_eq!(
        handoff.submit(|| Ok(false), || Err::<(), _>("launch_failed")),
        Err("launch_failed")
    );
    assert_eq!(handoff.submit(|| Ok(false), || Ok(1)), Ok(1));
    assert_eq!(handoff.submit(|| Ok(false), || Ok(2)), Err("codex_pending"));
    handoff.0 = Some(Instant::now() - Duration::from_secs(31));
    assert_eq!(handoff.submit(|| Ok(false), || Ok(3)), Ok(3));
}

#[test]
fn inherit_preserves_all_user_settings() {
    let alias = Path::new(r"C:\local\chatgpt-desktop.exe");
    let cmd = command(alias, Path::new(r"C:\local"), None, false);
    assert_eq!(cmd.get_program(), alias);
    assert_eq!(cmd.get_args().count(), 0);
    assert_eq!(cmd.get_envs().count(), 0);
}

#[test]
fn skydive_appends_only_the_fixed_switch_to_the_shared_alias() {
    let dir = Path::new(r"C:\local");
    let alias = dir.join("chatgpt-desktop.exe");
    for port in [None, Some(19081)] {
        let route = Route::from_port(port).unwrap();
        let make = |skydive| {
            let environment = node_proxy::resolve(route, |_| None).unwrap();
            command(&alias, dir, environment, skydive)
        };
        let app = make(false);
        let sky = make(true);
        assert_eq!(sky.get_program(), alias);
        assert_eq!(sky.get_current_dir(), Some(dir));
        assert!(sky.get_envs().eq(app.get_envs()));
        let mut expected = route.chromium_args();
        assert!(app.get_args().eq(expected.iter().map(OsStr::new)));
        expected.push("--open-skydive".to_owned());
        assert!(sky.get_args().eq(expected.iter().map(OsStr::new)));
    }
}

#[test]
fn isolated_windowless_receiver_checks_arguments_and_child_environment() {
    let dir = std::env::temp_dir().join(format!("LapraShift 参数接收 {}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("proxy-fixture.exe");
    let mut compiler = Command::new("rustc");
    #[cfg(target_env = "gnu")]
    compiler.arg("-Clink-self-contained=yes");
    assert!(compiler
        .args(["--edition=2021", "tests/fixtures/desktop_proxy.rs", "-o"])
        .arg(&exe)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .unwrap()
        .success());
    let route = Route::from_port(Some(19081)).unwrap();
    let environment = node_proxy::resolve(route, |key| {
        (key == "NO_PROXY").then(|| ".test.local".into())
    })
    .unwrap();
    let mut cmd = command(&exe, &dir, environment, false);
    assert_eq!(cmd.get_envs().count(), 4);
    let mut handoff = Handoff::default();
    let mut child = handoff
        .submit(|| Ok(false), || cmd.spawn().map_err(|_| "launch_failed"))
        .unwrap();
    check_handoff(&mut child).unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(fs::read(dir.join("receipt")).unwrap(), b"ok");
    assert_eq!(handoff.available(), Err("codex_pending"));
    let mut failed = command(&exe, &dir, None, false).spawn().unwrap();
    assert_eq!(check_handoff(&mut failed), Err("codex_early_exit"));
    assert!(!failed.wait().unwrap().success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "read-only validation of the installed Store package and its App alias, never runs it"]
fn installed_codex_registration_is_passive() {
    let host = installed().unwrap();
    let (alias, _guard) = package::alias().unwrap();
    let desktop = Target::file(&host).unwrap();
    assert_eq!(desktop.capability, Capability::CodexDesktop);
    assert!(desktop.verify_for_launch().unwrap().is_some());
    assert!(running(&desktop.path).unwrap());
    let environment =
        node_proxy::resolve(Route::from_port(Some(10808)).unwrap(), |_| None).unwrap();
    let command = command(
        &alias,
        alias.ancestors().nth(4).unwrap(),
        environment,
        false,
    );
    assert_eq!(command.get_program(), alias);
    assert_ne!(command.get_program(), desktop.path);
    assert_eq!(command.get_args().count(), 1);
    assert_eq!(command.get_envs().count(), 4);
    println!("Installed package, App alias and host verified. Live host protected.");
}

#[test]
#[ignore = "read-only validation of the installed Skydive declaration, host and App alias"]
fn installed_skydive_entry_is_passive() {
    let desktop = Target::file(&installed().unwrap()).unwrap();
    assert_eq!(desktop.capability, Capability::CodexDesktop);
    let _image = desktop.verify_for_launch().unwrap().unwrap();
    check_skydive(&desktop.path).unwrap();
    let (alias, _guard) = package::alias().unwrap();
    assert_eq!(check_skydive(&alias), Err("codex_updated"));
    let cmd = command(&alias, alias.ancestors().nth(4).unwrap(), None, true);
    assert_eq!(cmd.get_program(), alias);
    assert_ne!(cmd.get_program(), desktop.path);
    assert!(cmd.get_args().eq([OsStr::new("--open-skydive")]));
}
