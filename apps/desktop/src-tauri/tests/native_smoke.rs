use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{Manager, RunEvent, WebviewWindow};

// Keep the platform event loop on the main thread. Only this test executable
// drives the WebView, with no extra commands or permissions in the app.
fn main() {
    #[cfg(windows)]
    if let Some(code) = laprashift::argument_check() {
        std::process::exit(code);
    }
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--perf") {
        return run_perf();
    }
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--tray-roundtrip") {
        return run_tray();
    }
    let started = Instant::now();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = laprashift::build_hidden().expect("could not build the desktop app");
    let (done, result) = mpsc::channel();
    let code = app.run_return(move |app, event| {
        if let RunEvent::Ready = event {
            let window = app.get_webview_window("main").expect("missing main window");
            assert!(!window.is_visible().unwrap());
            let done = done.clone();
            thread::spawn(move || {
                // A failed assertion on this worker must also stop the GUI event loop.
                let passed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    exercise_window(&window, port, started)
                }))
                .unwrap_or(false);
                let _ = done.send(passed);
                window.app_handle().exit(if passed { 0 } else { 1 });
            });
        }
    });

    assert_eq!(
        result.try_recv(),
        Ok(true),
        "preview and TCP check did not complete"
    );
    assert_eq!(code, 0);
    listener.set_nonblocking(true).unwrap();
    // One explicit port check, plus exactly one preflight on Windows.
    for _ in 0..if cfg!(windows) { 2 } else { 1 } {
        listener.accept().expect("missing expected TCP connection");
    }
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

// Bound the whole run, including WebView creation and blocked UI callbacks.
// Only the worker's own Child handle can be terminated, never a PID lookup.
#[cfg(windows)]
fn wait_tray_worker(mut worker: std::process::Child) -> std::io::Result<std::process::ExitStatus> {
    let deadline = Instant::now() + Duration::from_secs(90);
    let error = loop {
        match worker.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(100)),
            Ok(None) => {
                break std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "tray smoke worker exceeded 90 seconds",
                )
            }
            Err(error) => break error,
        }
    };
    worker.kill()?;
    worker.wait()?;
    Err(error)
}

// The parent owns a fresh profile and waits for all WebView and SQLite handles
// in the fixture process to close before cleaning it up.
#[cfg(windows)]
fn run_tray() {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    if std::env::args().nth(2).as_deref() != Some("--worker") {
        let root = std::env::temp_dir();
        let profile = root.join(format!("LapraShift-tray-{}", std::process::id()));
        std::fs::create_dir(&profile).expect("expected a new, isolated profile");
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--tray-roundtrip", "--worker"])
            .env("WEBVIEW2_USER_DATA_FOLDER", &profile)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .and_then(wait_tray_worker);
        assert_eq!(
            profile.canonicalize().unwrap().parent(),
            Some(root.canonicalize().unwrap().as_path())
        );
        for _ in 0..50 {
            if std::fs::remove_dir_all(&profile).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert!(!profile.exists(), "could not remove isolated profile");
        assert!(status.unwrap().success(), "tray smoke failed");
        return;
    }

    let profile = std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").unwrap();
    assert!(std::fs::read_dir(profile).unwrap().next().is_none());
    let app = laprashift::build_tray_smoke().expect("could not build tray fixture");
    let (done, result) = mpsc::channel();
    let code = app.run_return(move |app, event| {
        if let RunEvent::Ready = event {
            let window = app.get_webview_window("main").unwrap();
            let done = done.clone();
            thread::spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    laprashift::exercise_tray(&window, |stage| {
                        let script =
                            format!("({})(0, false, '{stage}')", include_str!("native_smoke.js"));
                        assert!(wait_ready(&window, &script, None), "tray stage: {stage}");
                    });
                }));
                let _ = done.send(outcome.is_ok());
                window.app_handle().exit(i32::from(outcome.is_err()));
            });
        }
    });
    assert_eq!(result.try_recv(), Ok(true), "tray checks did not complete");
    assert_eq!(code, 0);
}

fn exercise_window(window: &WebviewWindow, port: u16, started: Instant) -> bool {
    let codex = cfg!(windows) && std::env::args().any(|arg| arg == "--check-running-codex");
    let script = format!(
        "({})({port}, {codex}, null, '{}')",
        include_str!("native_smoke.js"),
        env!("CARGO_PKG_VERSION"),
    );
    // Only Windows has the dashboard, version label and setup guide.
    let ready = wait_ready(window, &script, cfg!(windows).then_some(started));
    if !ready {
        let (tx, rx) = mpsc::channel();
        let stage = "document.querySelector('#app')?.dataset.page || 'start'";
        let _ = window.eval_with_callback(stage, move |result| {
            let _ = tx.send(result);
        });
        eprintln!(
            "Hidden navigation stage: {:?}",
            rx.recv_timeout(Duration::from_secs(1))
        );
    }
    #[cfg(windows)]
    if ready {
        let mark = "(() => {document.querySelector('#app').dataset.draft='kept';return true})()";
        if !wait_ready(window, mark, None) {
            return false;
        }
        laprashift::perf_tray(window);
        laprashift::perf_resume(window);
        let restored = "document.querySelector('#app')?.dataset.draft==='kept' && !!document.querySelector('#demo:enabled')";
        if !wait_ready(window, restored, None) {
            return false;
        }
        assert!(!window.is_visible().unwrap() && !window.is_focused().unwrap());
        println!("Hidden WebView resumed with state intact");
    }
    ready
}

fn wait_ready(window: &WebviewWindow, script: &str, mut startup: Option<Instant>) -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        let (tx, rx) = mpsc::channel();
        if let Err(error) = window.eval_with_callback(script, move |result| {
            let _ = tx.send(result);
        }) {
            eprintln!("WebView evaluation failed: {error}");
            return false;
        }
        // The first usable screen returns 1 only once and advances the UI.
        // Keep that callback alive until the overall deadline, even on slow hosts.
        let timeout = if startup.is_some() {
            deadline.saturating_duration_since(Instant::now())
        } else {
            Duration::from_secs(1)
        };
        if let Ok(result) = rx.recv_timeout(timeout) {
            match (result.as_str(), startup) {
                (r#""version-mismatch""#, Some(_)) => {
                    eprintln!("Embedded UI version does not match the native package");
                    return false;
                }
                ("true", None) => return true,
                ("true", Some(_)) => {
                    eprintln!("Navigation completed without the initial controls timing");
                    return false;
                }
                ("1", Some(started)) => {
                    println!(
                        "Hidden controls ready by {} ms (polling)",
                        started.elapsed().as_millis()
                    );
                    startup = None;
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

// The external sampler owns the temporary WebView2 profile and stdin pipe.
// Never show or focus the window, register a tray icon or select a target.
#[cfg(windows)]
fn run_perf() {
    use std::io::{IsTerminal, Write};
    let scenario = std::env::args().nth(2);
    let recovery = scenario.as_deref() == Some("recovery");
    let (hidden, monitoring) = match scenario.as_deref() {
        Some("recovery") => (false, false),
        Some("foreground") => (false, false),
        Some("tray") => (true, false),
        Some("monitor") => (true, true),
        _ => panic!("expected foreground, tray, monitor or recovery"),
    };
    assert!(!std::io::stdin().is_terminal());
    assert!(std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some());
    let app = laprashift::build_hidden().expect("could not build the performance fixture");
    let code = app.run_return(move |app, event| {
        if let RunEvent::Ready = event {
            let window = app.get_webview_window("main").unwrap();
            thread::spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let script = format!("({})({hidden})", include_str!("perf.js"));
                    assert!(wait_ready(&window, &script, None));
                    assert!(!window.is_visible().unwrap() && !window.is_focused().unwrap());
                    if recovery {
                        exercise_recovery(&window);
                        return;
                    }
                    if hidden {
                        laprashift::perf_tray(&window);
                    }
                    let app = window.app_handle();
                    let stop = monitoring
                        .then(|| (laprashift::perf_traffic(app), laprashift::perf_quality(app)));
                    println!("PERF_READY");
                    std::io::stdout().flush().unwrap();
                    let mut line = String::new();
                    std::io::stdin().read_line(&mut line).unwrap();
                    let (ticks, probes) = stop.map_or((0, 0), |(t, q)| (t(), q()));
                    assert_eq!(line.trim(), "stop");
                    assert!(!window.is_visible().unwrap() && !window.is_focused().unwrap());
                    println!("PERF_DONE {ticks} {probes}");
                    std::io::stdout().flush().unwrap();
                }));
                window.app_handle().exit(i32::from(result.is_err()));
            });
        }
    });
    assert_eq!(code, 0);
}

#[cfg(windows)]
fn exercise_recovery(window: &WebviewWindow) {
    let check = |stage| {
        let script = format!("({})({stage})", include_str!("recovery.js"));
        assert!(wait_ready(window, &script, None), "recovery step {stage}");
        assert!(!window.is_visible().unwrap() && !window.is_focused().unwrap());
    };
    check(0);
    let traffic = laprashift::perf_traffic(window.app_handle());
    laprashift::perf_tray(window);
    laprashift::perf_recovery(window.app_handle(), |count| {
        if count == 4 || count == 5 {
            laprashift::perf_resume(window);
            check(count);
            if count == 4 {
                laprashift::perf_tray(window);
            }
        } else if count == 6 {
            check(count);
        }
    });
    let ticks = traffic();
    assert!(ticks >= 29, "traffic collection stalled while suspended");
    println!("RECOVERY_DONE ticks={ticks} probes=6 alerts=1 recoveries=1");
}
