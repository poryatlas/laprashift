use crate::{chrome_memory::history as chrome_history, quality, traffic};
mod shortcuts;
#[cfg(feature = "native-smoke")]
pub(crate) mod smoke;
mod suspend;
pub(crate) use shortcuts::refresh_shortcuts;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, WindowEvent};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, INFINITE, SYNCHRONIZATION_SYNCHRONIZE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDOK, MB_DEFBUTTON2, MB_ICONQUESTION, MB_OKCANCEL,
};

const ACTIVATE: &str = r"Local\io.github.poryatlas.laprashift.activate";
const MAIN: &str = "main";
const TRAY: &str = "laprashift";
const UNAVAILABLE: &str = "tray_unavailable";
const TRAFFIC_PAGE: &str = "流量与历史";

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

pub(crate) fn show_instance_error() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK};
    let title = wide("LapraShift");
    let message = wide("无法确认或唤回已有启动台。请检查托盘，并使用与原实例相同的用户权限打开。");
    // There is no owner window at this point. Never open a second preferences writer.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
}

// A session-local auto-reset event is both the claim and the activation signal.
// A second launch during startup stays signaled until the window is ready.
pub(crate) fn claim() -> std::io::Result<Option<OwnedHandle>> {
    claim_named(ACTIVATE)
}

fn claim_named(name: &str) -> std::io::Result<Option<OwnedHandle>> {
    let name = wide(name);
    let raw = unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // Every successful CreateEventW transfers one handle, even for a second launch.
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    if existing {
        if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        return Ok(None);
    }
    Ok(Some(event))
}

fn listen_for_activation(app: &AppHandle) -> std::io::Result<()> {
    let name = wide(ACTIVATE);
    let raw = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    // The waiter owns its own handle for the lifetime of the launcher process.
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    let app = app.clone();
    std::thread::Builder::new()
        .name("launcher-activation".into())
        .spawn(move || {
            while unsafe { WaitForSingleObject(event.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0 {
                let handle = app.clone();
                if app.run_on_main_thread(move || restore(&handle)).is_err() {
                    break;
                }
            }
        })?;
    Ok(())
}

struct Visibility(AtomicBool);

pub(crate) fn visible(app: &AppHandle) -> bool {
    app.try_state::<Visibility>()
        .is_some_and(|v| v.0.load(Ordering::Relaxed))
}

impl Visibility {
    fn update(&self, shown: bool, minimized: bool) -> Option<bool> {
        let visible = shown && !minimized;
        (self.0.swap(visible, Ordering::Relaxed) != visible).then_some(visible)
    }
}

#[cfg(feature = "native-smoke")]
pub fn perf_tray(window: &WebviewWindow) {
    assert!(!window.is_visible().unwrap());
    window
        .app_handle()
        .manage(Visibility(AtomicBool::new(true)));
    publish_visibility(window);
}

#[cfg(feature = "native-smoke")]
fn wait_suspended(window: &WebviewWindow, expected: bool) {
    use std::time::{Duration, Instant};
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use windows_core::Interface;

    // TrySuspend completes asynchronously on the UI thread. Only the smoke
    // worker waits, and all queries for this transition share one deadline.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let (tx, rx) = std::sync::mpsc::channel();
        window
            .with_webview(move |view| {
                let mut suspended = Default::default();
                let status = unsafe {
                    view.controller()
                        .CoreWebView2()
                        .and_then(|core| core.cast::<ICoreWebView2_3>())
                        .and_then(|v| v.IsSuspended(&mut suspended))
                };
                let _ = tx.send(status.map(|()| suspended.as_bool()));
            })
            .expect("could not dispatch WebView2 suspension query");
        let suspended = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("missing WebView2 suspension callback")
            .expect("WebView2 IsSuspended query failed");
        if suspended == expected {
            println!("WebView2 suspend query available=true suspended={suspended}");
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("timed out waiting for WebView2 IsSuspended={expected}");
}

#[cfg(feature = "native-smoke")]
pub fn perf_resume(window: &WebviewWindow) {
    assert!(!window.is_visible().unwrap());
    wait_suspended(window, true);
    let (tx, rx) = std::sync::mpsc::channel();
    let app = window.app_handle().clone();
    window
        .with_webview(move |_| {
            let _ = tx.send(shortcuts::check_menu(&app).unwrap_or(false));
        })
        .unwrap();
    assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)), Ok(true));
    println!("Hidden native submenu rebuilt twice");
    assert_eq!(window.state::<Visibility>().update(true, false), Some(true));
    suspend::update(window, true);
    wait_suspended(window, false);
    let _ = window.emit_to(MAIN, "launcher-visibility", true);
}

fn publish_visibility(window: &WebviewWindow) {
    let (Ok(shown), Ok(minimized)) = (window.is_visible(), window.is_minimized()) else {
        return;
    };
    if let Some(visible) = window.state::<Visibility>().update(shown, minimized) {
        if visible {
            suspend::update(window, true);
        }
        let _ = window.emit_to(MAIN, "launcher-visibility", visible);
        if !visible {
            suspend::update(window, false);
        }
    }
}

fn set_shown(window: &WebviewWindow, shown: bool) -> tauri::Result<()> {
    #[cfg(feature = "native-smoke")]
    if window.try_state::<smoke::Fixture>().is_some() {
        return smoke::set_shown(window, shown);
    }
    if shown {
        let result = window.show();
        if window.is_minimized().unwrap_or(false) {
            let _ = window.unminimize();
        }
        let _ = window.set_focus();
        result
    } else {
        window.hide()
    }
}

fn restore(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = set_shown(&window, true);
        publish_visibility(&window);
    }
}

pub(crate) fn available(app: &AppHandle) -> bool {
    app.tray_by_id(TRAY).is_some()
}

#[tauri::command]
pub(crate) fn hide_to_tray(app: AppHandle) -> Result<(), &'static str> {
    let gate = app.state::<crate::launch::batch::Gate>();
    let _guard = gate.acquire()?;
    app.tray_by_id(TRAY)
        .ok_or(UNAVAILABLE)?
        .set_tooltip(Some(tooltip(&app)))
        .map_err(|_| UNAVAILABLE)?;
    let window = app.get_webview_window(MAIN).ok_or(UNAVAILABLE)?;
    set_shown(&window, false).map_err(|_| UNAVAILABLE)?;
    publish_visibility(&window);
    Ok(())
}

fn writing_history(app: &AppHandle) -> bool {
    app.state::<quality::Service>().writing() || app.state::<traffic::Service>().writing()
}

fn drain_history(timeout: std::time::Duration, mut writing: impl FnMut() -> bool) {
    let started = std::time::Instant::now();
    while writing() && started.elapsed() < timeout {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn confirm_exit(app: &AppHandle) -> bool {
    let gate = app.state::<crate::launch::batch::Gate>();
    let Ok(guard) = gate.acquire() else {
        return false;
    };
    let confirmed = app.get_webview_window(MAIN).is_none_or(|window|
        confirm(&window, "退出 LapraShift", &format!("确定退出 LapraShift？\n\n退出后将停止监控和检测，保留已保存的流量历史，清除本次质量检测记录与未保存的编辑。已启动的应用会继续运行。{}",crate::chrome::exit_notice(app)))
    );
    if confirmed {
        quality::shutdown(app);
        traffic::shutdown(app);
        chrome_history::stop(app);
        // Leave the gate closed between the dialog and the event loop exiting.
        std::mem::forget(guard);
        // Shutdown has stopped new samples. Only wait for writes already in
        // progress, never for a network request or a stalled pipe. Keep the
        // event loop responsive and bound the wait even on a failing disk.
        if writing_history(app) {
            let handle = app.clone();
            let deferred = std::thread::Builder::new()
                .name("history-exit".into())
                .spawn(move || {
                    drain_history(std::time::Duration::from_secs(2), || {
                        writing_history(&handle)
                    });
                    handle.exit(0);
                });
            if deferred.is_ok() {
                return false;
            }
        }
    }
    confirmed
}

pub(crate) fn confirm(window: &WebviewWindow, title: &str, message: &str) -> bool {
    #[cfg(feature = "native-smoke")]
    if window.try_state::<smoke::Fixture>().is_some() {
        return false;
    }
    let Ok(hwnd) = window.hwnd() else {
        return false;
    };
    // Keep the dialog attached to the existing window. A missing or dismissed
    // dialog must not discard the user's draft.
    let title = wide(title);
    let message = wide(message);
    unsafe {
        MessageBoxW(
            hwnd.0,
            message.as_ptr(),
            title.as_ptr(),
            MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONQUESTION,
        ) == IDOK
    }
}

#[tauri::command]
pub(crate) fn exit_launcher(app: AppHandle) {
    restore(&app);
    if confirm_exit(&app) {
        app.exit(0);
    }
}

struct QualityStop(MenuItem<tauri::Wry>);
struct ChromeStop(MenuItem<tauri::Wry>);
struct TrafficStop(
    MenuItem<tauri::Wry>,
    MenuItem<tauri::Wry>,
    std::sync::atomic::AtomicUsize,
);

fn tooltip(app: &AppHandle) -> String {
    let mut text = quality::tooltip(app).to_owned();
    if chrome_history::running(app) {
        text.push_str(" · Chrome 内存记录中");
    }
    let view = traffic::status(app);
    if view.running {
        if view.alerts() > 0 {
            text.push_str(&format!(" · 流量诊断有 {} 项告警", view.alerts()));
            return text;
        }
        text.push_str(if view.error.is_some() {
            " · 流量数据暂不可用"
        } else {
            " · 流量记录中"
        });
    }
    text
}

pub(crate) fn traffic_changed(app: &AppHandle, view: &traffic::View) {
    if let Some(stop) = app.try_state::<TrafficStop>() {
        let state = usize::from(view.running)
            + 2 * usize::from(view.stopping)
            + 4 * usize::from(view.error.is_some())
            + 8 * view.alerts();
        if stop.2.swap(state, Ordering::Relaxed) == state {
            return;
        }
        let title = if view.running && view.alerts() > 0 {
            format!("{TRAFFIC_PAGE} · {} 项告警", view.alerts())
        } else {
            TRAFFIC_PAGE.into()
        };
        let _ = stop.1.set_text(title);
        let _ = stop.0.set_enabled(view.running);
        let _ = stop.0.set_text(if view.running {
            "停止流量记录"
        } else if view.stopping {
            "流量记录收尾中"
        } else {
            "流量记录未开启"
        });
    }
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_tooltip(Some(tooltip(app)));
    }
}

pub(crate) fn quality_changed(app: &AppHandle, view: &quality::View) {
    if let Some(stop) = app.try_state::<QualityStop>() {
        let _ = stop.0.set_enabled(view.running());
        let _ = stop.0.set_text(if view.running() {
            "停止质量检测"
        } else {
            "质量检测未开启"
        });
    }
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_tooltip(Some(tooltip(app)));
    }
}

pub(crate) fn chrome_history_changed(app: &AppHandle) {
    let running = chrome_history::running(app);
    if let Some(item) = app.try_state::<ChromeStop>() {
        let _ = item.0.set_enabled(running);
        let _ = item.0.set_text(if running {
            "停止 Chrome 内存记录"
        } else {
            "Chrome 内存记录未开启"
        });
    }
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_tooltip(Some(tooltip(app)));
    }
}

fn report_issue(app: &AppHandle, message: &str) {
    if visible(app) && app.emit_to(MAIN, "quick-result", message).is_ok() {
        return;
    }
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_tooltip(Some(format!("LapraShift · {message}")));
    }
}

fn open_page(app: &AppHandle, event: &str, payload: impl serde::Serialize + Clone) {
    // Resume the existing document before asking it to change pages. A failed
    // restore must leave the hidden page and its unsaved inputs untouched.
    restore(app);
    if !visible(app) || app.emit_to(MAIN, event, payload).is_err() {
        report_issue(app, "无法从托盘切换页面，请在主窗口选择。");
    }
}

fn handle_menu(app: &AppHandle, id: &str) {
    match id {
        "show" => restore(app),
        "home" | "chrome" | "journal" => open_page(app, "tray-navigate", id),
        "diagnosis" => open_page(app, "open-diagnosis", ()),
        "traffic" => open_page(app, "open-traffic", ()),
        "stop_quality" => quality::stop_from_tray(app),
        "stop_traffic" => traffic::stop_from_tray(app),
        "stop_chrome_history" => {
            chrome_history::stop(app);
            chrome_history_changed(app);
        }
        "quit" => exit_launcher(app.clone()),
        key if key.starts_with("quick-") => shortcuts::click(app, key),
        _ => {}
    }
}

fn install(app: &AppHandle) -> tauri::Result<()> {
    let Some(icon) = app.default_window_icon() else {
        return Ok(());
    };
    let show = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
    let home = MenuItem::with_id(app, "home", "首页", true, None::<&str>)?;
    let chrome = MenuItem::with_id(app, "chrome", "Chrome 管理", true, None::<&str>)?;
    let history = MenuItem::with_id(app, "traffic", TRAFFIC_PAGE, true, None::<&str>)?;
    let center = MenuItem::with_id(app, "diagnosis", "质量诊断", true, None::<&str>)?;
    let journal = MenuItem::with_id(app, "journal", "事件中心", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop_quality", "质量检测未开启", false, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 LapraShift", true, None::<&str>)?;
    let stop_traffic =
        MenuItem::with_id(app, "stop_traffic", "流量记录未开启", false, None::<&str>)?;
    let quick = shortcuts::create(app)?;
    let stop_chrome = MenuItem::with_id(
        app,
        "stop_chrome_history",
        "Chrome 内存记录未开启",
        false,
        None::<&str>,
    )?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &quick,
            &PredefinedMenuItem::separator(app)?,
            &home,
            &chrome,
            &history,
            &center,
            &journal,
            &PredefinedMenuItem::separator(app)?,
            &stop_chrome,
            &stop_traffic,
            &stop,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    app.manage(TrafficStop(
        stop_traffic,
        history,
        std::sync::atomic::AtomicUsize::new(0),
    ));
    app.manage(QualityStop(stop));
    app.manage(ChromeStop(stop_chrome));
    let tray = TrayIconBuilder::with_id(TRAY)
        .icon(icon.clone())
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| handle_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                restore(tray.app_handle());
            }
        })
        .build(app)?;
    // On Windows the builder can succeed even if Explorer rejected NIM_ADD.
    // Updating the tooltip checks that the shell has actually registered us.
    refresh_shortcuts(app);
    tray.set_tooltip(Some("LapraShift"))
}

pub(crate) fn setup(app: &mut tauri::App, primary: bool) -> tauri::Result<()> {
    let window = app
        .get_webview_window(MAIN)
        .ok_or(tauri::Error::WindowNotFound)?;
    app.manage(Visibility(AtomicBool::new(primary)));
    let app = app.handle().clone();
    if (primary && listen_for_activation(&app).is_err()) || install(&app).is_err() {
        let _ = app.remove_tray_by_id(TRAY);
    }
    let main = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            if (crate::settings::resident(&app) && hide_to_tray(app.clone()).is_ok())
                || !confirm_exit(&app)
            {
                api.prevent_close();
            }
        }
        WindowEvent::Resized(_) => publish_visibility(&main),
        _ => {}
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;

    #[test]
    fn shutdown_only_waits_for_inflight_history_with_a_deadline() {
        use std::time::Duration;
        let mut polls = 0;
        drain_history(Duration::from_secs(2), || {
            polls += 1;
            polls < 2
        });
        assert_eq!(polls, 2);
        let mut timed_out = 0;
        drain_history(Duration::ZERO, || {
            timed_out += 1;
            timed_out < 3
        });
        assert_eq!(timed_out, 1);
    }

    #[test]
    fn only_hide_minimize_and_restore_change_visibility() {
        let visibility = Visibility(AtomicBool::new(true));
        assert_eq!(visibility.update(true, false), None);
        assert_eq!(visibility.update(true, true), Some(false));
        assert_eq!(visibility.update(true, false), Some(true));
        assert_eq!(visibility.update(false, false), Some(false));
        assert_eq!(visibility.update(false, true), None);
        assert_eq!(visibility.update(true, true), None);
        assert_eq!(visibility.update(true, false), Some(true));
    }

    #[test]
    fn second_launch_signals_once_even_before_waiting_and_exit_releases_claim() {
        let name = format!(r"Local\LapraShift.test.{}", std::process::id());
        let first = claim_named(&name).unwrap().unwrap();
        let wait = || unsafe { WaitForSingleObject(first.as_raw_handle(), 0) };
        assert_eq!(wait(), WAIT_TIMEOUT);
        assert!(claim_named(&name).unwrap().is_none());
        assert_eq!(wait(), WAIT_OBJECT_0);
        assert_eq!(wait(), WAIT_TIMEOUT);
        drop(first);
        assert!(claim_named(&name).unwrap().is_some());
    }
}
