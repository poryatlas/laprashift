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

fn exercise_window(window: &WebviewWindow, port: u16, started: Instant) -> bool {
    let codex = cfg!(windows) && std::env::args().any(|arg| arg == "--check-running-codex");
    let script = format!("({})({port}, {codex})", include_str!("native_smoke.js"));
    let ready = wait_ready(window, &script, started);
    #[cfg(windows)]
    if ready {
        let mark = "(() => {document.querySelector('#app').dataset.draft='kept';return true})()";
        if !wait_ready(window, mark, Instant::now()) {
            return false;
        }
        laprashift::perf_tray(window);
        thread::sleep(Duration::from_millis(1200));
        laprashift::perf_resume(window);
        let restored = "document.querySelector('#app')?.dataset.draft==='kept' && !!document.querySelector('#demo:enabled')";
        if !wait_ready(window, restored, Instant::now()) {
            return false;
        }
        assert!(!window.is_visible().unwrap() && !window.is_focused().unwrap());
        println!("Hidden WebView resumed with state intact");
    }
    ready
}

fn wait_ready(window: &WebviewWindow, script: &str, started: Instant) -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        let (tx, rx) = mpsc::channel();
        if let Err(error) = window.eval_with_callback(script, move |result| {
            let _ = tx.send(result);
        }) {
            eprintln!("WebView evaluation failed: {error}");
            return false;
        }
        if let Ok(result) = rx.recv_timeout(Duration::from_secs(1)) {
            match result.as_str() {
                "true" => return true,
                "1" => println!(
                    "Hidden controls ready by {} ms (polling)",
                    started.elapsed().as_millis()
                ),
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
    let (hidden, monitoring) = match std::env::args().nth(2).as_deref() {
        Some("foreground") => (false, false),
        Some("tray") => (true, false),
        Some("monitor") => (true, true),
        _ => panic!("expected foreground, tray or monitor"),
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
                    assert!(wait_ready(&window, &script, Instant::now()));
                    assert!(!window.is_visible().unwrap() && !window.is_focused().unwrap());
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
