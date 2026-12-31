//! Opt-in, dedicated native_smoke process. No production instance claim, real
//! client selection, global input, foreground activation or persistent settings.
use super::*;
use crate::{journal, launch, settings, target::Target};
use std::time::{Duration, Instant};
use tauri::async_runtime::block_on;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, ShowWindow, GWL_EXSTYLE, SW_HIDE, SW_SHOWNOACTIVATE, WS_EX_NOACTIVATE,
};

pub(crate) struct Fixture;

// Tao's normal show() uses SW_SHOW after initial creation. Keep both changes
// on the same HWND API so Tao's cached visibility cannot suppress a later hide.
pub(super) fn set_shown(window: &WebviewWindow, shown: bool) -> tauri::Result<()> {
    let hwnd = window.hwnd()?.0;
    unsafe {
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE == 0 {
            return Err(tauri::Error::WindowNotFound);
        }
        ShowWindow(hwnd, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
    Ok(())
}

fn until(label: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn menu(app: &AppHandle, id: &'static str) {
    let handle = app.clone();
    app.run_on_main_thread(move || handle_menu(&handle, id))
        .unwrap();
}

fn save_self(app: &AppHandle) -> settings::Saved {
    assert!(settings::entries(app).unwrap().is_empty());
    let target = Target::file(&std::env::current_exe().unwrap()).unwrap();
    assert_eq!(target.capability, lapra_core::Capability::InheritOnly);
    assert!(target.launch_blocked_by_instance().unwrap());
    let key = target.binding().unwrap();
    let state = app.state::<launch::State>();
    let selected = state.lock().unwrap().select(target, "file").unwrap();
    let id = serde_json::to_value(selected).unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    block_on(settings::save_preference(
        app.clone(),
        state,
        id,
        None,
        None,
    ))
    .unwrap();
    let mut entries = settings::entries(app).unwrap();
    assert_eq!(entries.len(), 1);
    let entry = entries.pop().unwrap();
    assert_eq!(entry.key, key);
    entry
}

fn background(window: &WebviewWindow) {
    let app = window.app_handle();
    // Take this baseline only after both the HWND and launcher are hidden.
    // The recorder updates "at" after saving a sample. Other changes (e.g.
    // stopping) can also advance its revision without committing a new tick.
    let baseline = serde_json::to_value(traffic::status(app)).unwrap()["at"]
        .as_u64()
        .unwrap();
    assert!(baseline > 0, "missing visible traffic sample");
    let probes = quality::perf_quality(app);
    let quality_stop = app.state::<QualityStop>();
    let traffic_stop = app.state::<TrafficStop>();
    until(
        "hidden loopback probe and a new synthetic traffic sample",
        || {
            assert!(!visible(app) && !window.is_visible().unwrap());
            let view = serde_json::to_value(traffic::status(app)).unwrap();
            quality_stop.0.is_enabled().unwrap()
                && traffic_stop.0.is_enabled().unwrap()
                && view["at"].as_u64().unwrap() > baseline
                && view["error"].is_null()
                && view["routes"].as_array().is_some_and(|r| !r.is_empty())
        },
    );
    assert!(!visible(app) && !window.is_visible().unwrap());
    menu(app, "stop_quality");
    menu(app, "stop_traffic");
    until("both Stop actions", || {
        let view = traffic::status(app);
        !quality_stop.0.is_enabled().unwrap()
            && !traffic_stop.0.is_enabled().unwrap()
            && !quality::quality_status(app.state()).unwrap().running()
            && !view.running
            && !view.stopping
            && view.error.is_none()
    });
    assert!(probes() > 0);
    println!("Hidden loopback and synthetic traffic advanced, both tray Stop actions passed");
}

struct Cleanup<'a>(&'a AppHandle);
impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        quality::shutdown(self.0);
        traffic::shutdown(self.0);
        let _ = self.0.remove_tray_by_id(TRAY);
    }
}

pub fn exercise_tray(window: &WebviewWindow, check: impl Fn(&str)) {
    let app = window.app_handle();
    let _fixture = app.state::<Fixture>();
    let cleanup = Cleanup(app);
    assert!(available(app), "Explorer rejected tray registration");
    assert!(!window.is_visible().unwrap() && !window.is_focused().unwrap());
    let shown = |expected| {
        until("HWND and launcher visibility", || {
            visible(app) == expected && window.is_visible().unwrap() == expected
        });
        assert!(!window.is_focused().unwrap());
    };
    let entry = save_self(app);
    menu(app, "show");
    shown(true);
    if std::env::var("LAPRASHIFT_TEST_GUIDE").is_ok_and(|v| v == "check-local-10808") {
        check("guide");
        println!("Native onboarding discovery completed, no settings applied");
    }
    check("draft");
    // Start the recorder while visible. Its next sample must arrive hidden.
    // Stop via the menu instead of invoking the perf sampler's stop closure.
    let _traffic = traffic::perf_traffic(app);
    until("first traffic sample", || {
        app.state::<TrafficStop>().0.is_enabled().unwrap()
    });
    window
        .eval("document.querySelector('#hide').click()")
        .unwrap();
    shown(false);
    background(window);
    menu(app, "show");
    shown(true);
    check("kept");
    println!("Shell registration, Vue hide and menu restore preserved an unsaved endpoint");

    // Exercise the same editor after rapid and longer hides. Time from
    // queuing Show until the retained draft accepts another input event.
    let mut latency = [0u128; 30];
    for (index, elapsed) in latency.iter_mut().enumerate() {
        window
            .eval("document.querySelector('#hide').click()")
            .unwrap();
        shown(false);
        if index % 2 == 0 {
            std::thread::sleep(Duration::from_millis(250));
        }
        let start = Instant::now();
        menu(app, "show");
        shown(true);
        check("edit");
        *elapsed = start.elapsed().as_micros();
        check("repair");
        check("kept");
    }
    latency.sort_unstable();
    println!(
        "Tray restores n=30 median_us={} p95_us={} max_us={}",
        (latency[14] + latency[15]) / 2,
        latency[28],
        latency[29]
    );

    // Also cover the resident title-bar close path. Both events use the same
    // real submenu id in one UI turn, before completion can rebuild the menu.
    window.close().unwrap();
    shown(false);
    let id = shortcuts::smoke_id(app, &entry).expect("missing native shortcut");
    let previous_id = id.clone();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        handle_menu(&handle, &id);
        handle_menu(&handle, &id);
    })
    .unwrap();
    until("shortcut completion without restoring the launcher", || {
        shortcuts::smoke_id(app, &entry).is_some_and(|id| id != previous_id)
    });
    assert!(!visible(app) && !window.is_visible().unwrap());
    // Exercise the separate error path with a synthetic failure so there is
    // no need to select, launch or stop a second application in this fixture.
    let handle = app.clone();
    app.run_on_main_thread(move || shortcuts::report_result(&handle, Ok((0, 1))))
        .unwrap();
    shown(true);
    check("result");
    let history = block_on(journal::journal_history(window.clone(), 1)).unwrap();
    let launches: Vec<_> = history
        .events
        .iter()
        .filter(|e| e.source == journal::Source::Launch)
        .collect();
    assert_eq!(launches.len(), 1);
    assert_eq!(launches[0].app.as_ref(), Some(&entry.key));
    assert_eq!(launches[0].label, "跳过启动");
    assert_eq!(launches[0].detail, "应用已在运行");
    println!(
        "Double quick command stayed hidden on one already-running skip. A synthetic error reached Vue."
    );
    // A plain Show preserves the draft above. Only explicit page commands
    // should navigate, including after WebView2 has had time to suspend.
    for (id, stage) in [
        ("chrome", "page-chrome"),
        ("traffic", "page-traffic"),
        ("diagnosis", "page-quality"),
        ("journal", "page-journal"),
        ("home", "page-home"),
    ] {
        window
            .eval("document.querySelector('#hide').click()")
            .unwrap();
        shown(false);
        if id == "chrome" {
            std::thread::sleep(Duration::from_millis(250));
        }
        menu(app, id);
        shown(true);
        check(stage);
    }
    assert!(!quality::quality_status(app.state()).unwrap().running());
    assert!(!traffic::status(app).running);
    assert!(!chrome_history::running(app));
    println!("Five tray destinations restored the window without starting any recorder");
    drop(cleanup);
    assert!(!available(app));
    assert_eq!(hide_to_tray(app.clone()), Err(UNAVAILABLE));
    shown(true);
    println!("Tray icon removed, refusing to hide without a tray");
}
