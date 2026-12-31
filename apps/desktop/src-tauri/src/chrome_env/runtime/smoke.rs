//! Opt-in checks for Windows only. Never start the regular Chrome executable.
use super::*;
use crate::chrome_env::Repository;
use sha2::{Digest, Sha256};

mod cost;
mod switch;

#[test]
#[ignore = "Read-only local Google Chrome Stable signature and UserDataDir policy check"]
fn verifies_installed_chrome_without_starting_it() {
    let _installation = installation().expect("Chrome Stable installation check failed");
    check_policy("Chrome").expect("UserDataDir policy check failed");
}

fn pinned_cft() -> (PathBuf, File) {
    const HASH: &str = "4B1329067F1AFF5E187DDEE67383F26281951F6435569CD5129659B7B429D521";
    let executable =
        PathBuf::from(std::env::var_os("LAPRASHIFT_CFT_EXE").expect("missing test fixture"));
    assert!(executable.is_absolute() && executable.ends_with(r"chrome-win64\chrome.exe"));
    let target = Target::file(&executable).unwrap();
    assert!(same_path(&executable, &target.path).unwrap());
    let guard = target.recheck().unwrap().unwrap();
    let digest = Sha256::digest(fs::read(&target.path).unwrap())
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<String>();
    assert_eq!(digest, HASH, "unrecognized test fixture");
    check_policy("Chrome for Testing").unwrap();
    check_policy("Chrome").unwrap();
    (target.path, guard)
}

struct Scratch {
    path: PathBuf,
    expected: PathBuf,
    marker: String,
}

impl Scratch {
    fn new() -> Self {
        let temp = std::env::temp_dir();
        let name = format!("LS-cft-{}", unique_id().unwrap());
        let path = temp.join(&name);
        let expected = fs::canonicalize(temp).unwrap().join(name);
        fs::create_dir(&path).unwrap();
        assert_eq!(fs::canonicalize(&path).unwrap(), expected);
        let marker = unique_id().unwrap();
        fs::write(path.join(".fixture"), &marker).unwrap();
        Self {
            path,
            expected,
            marker,
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Only remove this invocation's marked, direct temp child.
        if fs::canonicalize(&self.path).ok().as_ref() == Some(&self.expected)
            && fs::read_to_string(self.path.join(".fixture")).ok().as_ref() == Some(&self.marker)
        {
            for _ in 0..20 {
                if fs::canonicalize(&self.path).ok().as_ref() != Some(&self.expected) {
                    break;
                }
                if fs::remove_dir_all(&self.expected).is_ok() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if !std::thread::panicking() {
            panic!("refused or failed to clean up temporary test fixture");
        }
    }
}

#[test]
#[ignore = "Requires the pinned Windows Chrome for Testing fixture via LAPRASHIFT_CFT_EXE"]
fn isolated_cft_switch() {
    let (executable, _guard) = pinned_cft();
    switch::exercise(&executable);
}

#[test]
#[ignore = "Measures two local pages in fresh Windows Chrome for Testing via LAPRASHIFT_CFT_EXE"]
fn isolated_cft_cost() {
    let (executable, _guard) = pinned_cft();
    cost::compare(&executable);
}

#[test]
#[ignore = "Requires the pinned Windows Chrome for Testing fixture via LAPRASHIFT_CFT_EXE"]
fn isolated_cft_owner() {
    check_owned_exit(true);
}

#[test]
#[ignore = "Opens a minimized, isolated Chrome for Testing window for a normal exit check"]
fn isolated_cft_normal_exit() {
    check_owned_exit(false);
}

fn check_owned_exit(force: bool) {
    let (executable, _guard) = pinned_cft();
    let scratch = Scratch::new();
    let mut repo = Repository::open(&scratch.path).unwrap();
    for label in ["A", "B"] {
        repo.save(
            None,
            label.into(),
            Choice {
                port: None,
                named: None,
            },
        )
        .unwrap();
    }
    let profile = repo.profile(&repo.entries()[0]).unwrap();
    let other = repo.profile(&repo.entries()[1]).unwrap();
    let writable = profile.writable().unwrap();
    assert_eq!(idle(&profile.path), Ok(true));
    // Never forward any traffic. Holding the test browser's connection open
    // gives the PID-scoped TCP observer a stable, local positive control.
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let child = Command::new(&executable)
        .current_dir(executable.parent().unwrap())
        .args(arguments(&profile.path, Route::from_port(Some(port)).unwrap()).unwrap())
        .args([
            if force {
                "--headless=new"
            } else {
                "--start-minimized"
            },
            "--disable-background-mode",
            "--disable-extensions",
            "--disable-background-networking",
            "--disable-sync",
            "--no-default-browser-check",
            "--disable-component-update",
            "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
            "http://route.test/fixture",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("test fixture launch failed");
    let mut running = Running {
        child,
        path: executable,
        directory: profile.identity,
        port: Some(port),
        baseline: None,
        confirmation: None,
    };
    // Collect all assertions before cleanup. Even a failed ownership check
    // only tears down the synthetic process started by this exact command.
    let deadline = Instant::now() + Duration::from_secs(10);
    let detected = loop {
        if !matches!(running.child.try_wait(), Ok(None)) || Instant::now() >= deadline {
            break false;
        }
        let mut view = repo.entries()[0].view(false);
        if running.observe(&profile, &mut view).is_ok()
            && view.processes.is_some_and(|n| n > 1)
            && view.private_working_set.is_some_and(|bytes| bytes > 0)
            && view.cpu_percent.is_some()
            && view.observed == Some(true)
            && view.end_token.is_some()
        {
            break idle(&profile.path) == Ok(false) && idle(&other.path) == Ok(true);
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    let result = running
        .confirmation
        .clone()
        .map(|(token, _)| running.end(&profile, &token, force, || Ok(())));
    // Cleanup is restricted to this test's original child handle. If it was
    // needed, the normal-exit test must fail even when the directory is idle.
    let exited = matches!(running.child.try_wait(), Ok(Some(_)));
    if running.child.try_wait().unwrap().is_none() {
        running.child.kill().expect("could not stop test fixture");
    }
    running.child.wait().unwrap();
    let released = idle(&profile.path);
    drop((writable, profile, other, repo));
    assert!(
        detected,
        "could not verify the pinned child and its unique profile"
    );
    assert_eq!(released, Ok(true));
    assert_eq!(result, Some(Ok(())));
    assert!(exited, "browser was still running after the exit request");
}
