use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{Manager, RunEvent, WebviewWindow};

// Keep the platform event loop on the main thread. Only this test executable
// drives the WebView, with no extra commands or permissions in the app.
fn main() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = laprashift::build().expect("could not build the desktop app");
    let (done, result) = mpsc::channel();
    let code = app.run_return(move |app, event| {
        if let RunEvent::Ready = event {
            let window = app.get_webview_window("main").expect("missing main window");
            let done = done.clone();
            thread::spawn(move || {
                let passed = exercise_window(&window, port);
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
    listener
        .accept()
        .expect("no connection reached the test port");
}

fn exercise_window(window: &WebviewWindow, port: u16) -> bool {
    let script = format!("({})({port})", include_str!("native_smoke.js"));
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        let (tx, rx) = mpsc::channel();
        if let Err(error) = window.eval_with_callback(&script, move |result| {
            let _ = tx.send(result);
        }) {
            eprintln!("WebView evaluation failed: {error}");
            return false;
        }
        if rx.recv_timeout(Duration::from_secs(1)).as_deref() == Ok("true") {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}
