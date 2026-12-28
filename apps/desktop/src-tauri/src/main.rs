#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    if let Some(code) = laprashift::argument_check() {
        std::process::exit(code);
    }
    laprashift::run();
}
