#[cfg(windows)]
mod ai;
#[cfg(windows)]
mod chrome;
#[cfg(windows)]
mod chrome_env;
#[cfg(windows)]
mod chrome_memory;
#[cfg(windows)]
mod codex;
#[cfg(windows)]
mod discord;
#[cfg(windows)]
mod extension_folder;
#[cfg(windows)]
mod journal;
#[cfg(windows)]
mod launch;
#[cfg(windows)]
mod legacy;
#[cfg(windows)]
mod node_proxy;
mod probe;
#[cfg(windows)]
mod publisher;
#[cfg(windows)]
mod quality;
#[cfg(windows)]
mod restart;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod setup;
#[cfg(windows)]
mod t3;
#[cfg(windows)]
mod target;
#[cfg(windows)]
mod telegram;
#[cfg(windows)]
mod traffic;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod windows_snapshot;

use lapra_core::Route;
#[cfg(all(windows, feature = "native-smoke"))]
use tauri::Manager;

#[tauri::command]
fn preview_chromium(port: Option<u16>) -> Result<Vec<String>, &'static str> {
    Ok(Route::from_port(port)?.chromium_args())
}

#[tauri::command]
async fn check_port(port: u16) -> Result<bool, &'static str> {
    tauri::async_runtime::spawn_blocking(move || probe::check(port))
        .await
        .map_err(|_| "check_failed")?
}

#[cfg(windows)]
pub fn argument_check() -> Option<i32> {
    launch::verifier(&std::env::args_os().skip(1).collect::<Vec<_>>())
}

pub fn run() {
    // Keep the claim alive for the event loop, but never intercept the
    // argument-verification child or the independent hidden smoke test.
    #[cfg(windows)]
    let _instance = match tray::claim() {
        Ok(None) => return,
        Ok(Some(guard)) => guard,
        Err(_) => {
            tray::show_instance_error();
            return;
        }
    };
    build_with_context(tauri::generate_context!(), false)
        .expect("failed to start LapraShift")
        .run(|_, _| {});
}

/// Hide the window before creating it. The smoke test never requests focus.
#[cfg(feature = "native-smoke")]
pub fn build_hidden() -> tauri::Result<tauri::App> {
    build_fixture(false)
}

#[cfg(all(windows, feature = "native-smoke"))]
pub fn build_tray_smoke() -> tauri::Result<tauri::App> {
    let app = build_fixture(true)?;
    // setup runs at Ready, after build and before the WebView reads settings.
    app.manage(tray::smoke::Fixture);
    Ok(app)
}

#[cfg(feature = "native-smoke")]
fn build_fixture(tray: bool) -> tauri::Result<tauri::App> {
    let mut context = tauri::generate_context!();
    for window in &mut context.config_mut().app.windows {
        window.visible = false;
        window.focus = false;
        if tray {
            window.title = "LapraShift · native smoke".into();
            window.focusable = false;
            window.skip_taskbar = true;
            window.x = Some(-20000.0);
            window.y = Some(-20000.0);
        }
    }
    build_with_context(context, true)
}

#[cfg(all(windows, feature = "native-smoke"))]
pub use {
    quality::{perf_quality, recovery::perf_recovery},
    traffic::perf_traffic,
    tray::{perf_resume, perf_tray, smoke::exercise_tray},
};

fn build_with_context(
    context: tauri::Context<tauri::Wry>,
    _hidden_test: bool,
) -> tauri::Result<tauri::App> {
    let builder = tauri::Builder::default();
    #[cfg(windows)]
    let builder = builder
        .manage(chrome::Service::default())
        .manage(launch::State::default())
        .manage(launch::batch::Gate::default())
        .setup(move |app| {
            settings::install(app, _hidden_test);
            chrome_env::install(app, _hidden_test);
            ai::install(app, _hidden_test);
            legacy::install(app, _hidden_test);
            journal::install(app, _hidden_test);
            chrome_memory::history::install(app, _hidden_test);
            traffic::install(app, _hidden_test);
            if !_hidden_test {
                tray::setup(app, true)?;
            }
            #[cfg(feature = "native-smoke")]
            if _hidden_test && app.try_state::<tray::smoke::Fixture>().is_some() {
                tray::setup(app, false)?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            preview_chromium,
            check_port,
            ai::ai_status,
            ai::favorites::ai_favorite,
            ai::ai_pi_info,
            ai::ai_pi_pick,
            ai::ai_choices,
            ai::effort::ai_pi_efforts,
            ai::effort::ai_effort_save,
            ai::ai_save,
            ai::ai_save_connection,
            ai::ai_forget,
            ai::ai_exchange,
            ai::ai_cancel,
            chrome_memory::chrome_memory,
            chrome_memory::history::chrome_history,
            chrome_memory::history::chrome_history_control,
            chrome::chrome_status,
            chrome_env::chrome_env_list,
            chrome_env::chrome_env_save,
            chrome_env::chrome_env_remove,
            chrome_env::chrome_env_launch,
            chrome_env::chrome_env_end,
            extension_folder::chrome_extension_path,
            chrome::chrome_schedule,
            chrome::chrome_schedule_status,
            chrome::chrome_schedule_preview,
            setup::setup_discover,
            chrome::chrome_link,
            chrome::chrome_registration,
            chrome::chrome_action,
            quality::quality_status,
            quality::quality_start,
            quality::quality_stop,
            quality::quality_clear,
            journal::journal_history,
            journal::journal_export,
            journal::journal_clear,
            traffic::traffic_status,
            traffic::traffic_watch,
            traffic::traffic_start,
            traffic::traffic_stop,
            traffic::traffic_history,
            traffic::traffic_clear,
            launch::select_target,
            launch::prepare_launch,
            launch::submit_launch,
            launch::inspect_target,
            launch::sample_target,
            launch::batch::sample_saved,
            launch::batch::prepare_batch,
            launch::batch::prepare_stop,
            launch::batch::submit_batch,
            launch::batch::cancel_batch,
            legacy::legacy_history,
            legacy::legacy_preview,
            legacy::legacy_import,
            legacy::legacy_remove,
            settings::groups::save_group,
            settings::groups::remove_group,
            settings::transfer::preview_transfer,
            settings::transfer::apply_transfer,
            settings::transfer::backup_preferences,
            settings::save_endpoint,
            settings::remove_endpoint,
            settings::read_preferences,
            settings::save_preference,
            settings::save_route,
            settings::remove_preference,
            settings::select_saved,
            settings::upgrade::preview_relink,
            settings::upgrade::apply_relink,
            settings::set_resident,
            tray::hide_to_tray,
            tray::exit_launcher
        ]);
    #[cfg(not(windows))]
    let builder = builder.invoke_handler(tauri::generate_handler![preview_chromium, check_port]);
    builder.build(context)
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
