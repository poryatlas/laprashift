#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    laprashift::build()
        .expect("failed to start LapraShift")
        .run(|_, _| {});
}
