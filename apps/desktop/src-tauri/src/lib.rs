mod probe;

use lapra_core::Route;
use std::num::NonZeroU16;

#[tauri::command]
fn preview_chromium(port: Option<u16>) -> Result<Vec<String>, &'static str> {
    let route = match port {
        None => Route::Inherit,
        Some(port) => Route::Http(NonZeroU16::new(port).ok_or("invalid_port")?),
    };
    Ok(route.chromium_args())
}

#[tauri::command]
async fn check_port(port: u16) -> Result<bool, &'static str> {
    tauri::async_runtime::spawn_blocking(move || probe::check(port))
        .await
        .map_err(|_| "check_failed")?
}

/// The desktop executable and the native smoke test use the same window and IPC handlers.
pub fn build() -> tauri::Result<tauri::App> {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![preview_chromium, check_port])
        .build(tauri::generate_context!())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_distinguishes_inherit_from_an_invalid_port() {
        assert_eq!(preview_chromium(None), Ok(Vec::new()));
        assert_eq!(preview_chromium(Some(0)), Err("invalid_port"));
    }
}
