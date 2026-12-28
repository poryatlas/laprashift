#![windows_subsystem = "windows"]

// No WebView, user data, app hand-off or external network. A second copy
// creates a second receipt, so the caller can verify exactly-once execution.
fn main() {
    assert_eq!(std::env::args_os().count(), 1);
    let path = std::env::current_exe().unwrap().with_extension(std::process::id().to_string());
    std::fs::write(path, b"ok").unwrap();
    for _ in 0..100 {
        if std::path::Path::new("done").exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
