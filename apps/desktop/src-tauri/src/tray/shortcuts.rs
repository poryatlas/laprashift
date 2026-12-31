use super::*;
use crate::settings::{
    groups::{shortcuts, Group},
    Saved,
};
use std::{
    collections::HashMap,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::menu::Submenu;

#[derive(Clone)]
struct Request {
    entries: Vec<Saved>,
    group: Option<Group>,
}

#[derive(Default)]
struct MenuState {
    serial: u64,
    actions: HashMap<String, Request>,
    last: Option<Instant>,
    running: bool,
}
struct Shortcuts {
    menu: Submenu<tauri::Wry>,
    state: Mutex<MenuState>,
}

pub(super) fn create(app: &AppHandle) -> tauri::Result<Submenu<tauri::Wry>> {
    let menu = Submenu::new(app, "快捷启动 · 仅启动未运行项", true)?;
    app.manage(Shortcuts {
        menu: menu.clone(),
        state: Mutex::default(),
    });
    Ok(menu)
}

fn label(entry: &Saved) -> String {
    let path = Path::new(&entry.path);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("应用");
    let name = if entry.skydive {
        "Skydive"
    } else if stem.eq_ignore_ascii_case("ChatGPT") {
        "ChatGPT / Codex"
    } else {
        stem
    };
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(45)
        .collect();
    let route = entry
        .port
        .map(|p| format!("本机 {p}"))
        .unwrap_or_else(|| "沿用原设置".into());
    format!("{} · {route}", name.replace('&', "&&"))
}

fn choices(entries: &[Saved], groups: &[Group], recent: Vec<String>) -> Vec<(String, Request)> {
    let mut rows = Vec::new();
    for group in groups {
        let members: Vec<_> = entries
            .iter()
            .filter(|e| group.keys.contains(&e.key))
            .cloned()
            .collect();
        if !members.is_empty() && members.len() == group.keys.len() {
            rows.push((
                format!("组合 · {}（{}）", group.name, members.len()),
                Request {
                    entries: members,
                    group: Some(group.clone()),
                },
            ));
        }
    }
    let mut apps: Vec<_> = entries.iter().map(|e| (label(e), e)).collect();
    apps.sort_by_key(|(_, e)| {
        recent
            .iter()
            .position(|k| k == &e.key)
            .unwrap_or(usize::MAX)
    });
    for (i, (text, entry)) in apps.iter().enumerate() {
        // Identically labelled copies require the path-aware main window.
        if apps
            .iter()
            .any(|(other, e)| other.to_lowercase() == text.to_lowercase() && e.key != entry.key)
        {
            continue;
        }
        let prefix = if i < 3 && recent.contains(&entry.key) {
            "最近 · "
        } else {
            "应用 · "
        };
        rows.push((
            format!("{prefix}{text}"),
            Request {
                entries: vec![(*entry).clone()],
                group: None,
            },
        ));
    }
    rows
}

fn rebuild(app: &AppHandle, quick: &Shortcuts) -> tauri::Result<()> {
    let (entries, groups) = shortcuts(app).unwrap_or_default();
    let recent = app.state::<crate::journal::Journal>().recent();
    let items = choices(&entries, &groups, recent);
    let serial = {
        let Ok(mut state) = quick.state.lock() else {
            return Ok(());
        };
        state.actions.clear();
        state.serial += 1;
        state.serial
    };
    for i in (0..quick.menu.items()?.len()).rev() {
        quick.menu.remove_at(i)?;
    }
    let mut actions = HashMap::new();
    for (i, (text, request)) in items.into_iter().enumerate() {
        let id = format!("quick-{serial}-{i}");
        let item = MenuItem::with_id(app, &id, text, true, None::<&str>)?;
        quick.menu.append(&item)?;
        actions.insert(id, request);
    }
    if actions.is_empty() {
        quick.menu.append(&MenuItem::new(
            app,
            "请在主窗口保存可区分的应用",
            false,
            None::<&str>,
        )?)?;
    }
    if let Ok(mut state) = quick.state.lock() {
        state.actions = actions;
    }
    Ok(())
}

pub(crate) fn refresh_shortcuts(app: &AppHandle) {
    if app.try_state::<Shortcuts>().is_none() {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let quick = handle.state::<Shortcuts>();
        let _ = rebuild(&handle, &quick);
    });
}

impl MenuState {
    fn take(&mut self, id: &str, now: Instant) -> Option<Request> {
        if self.running
            || self
                .last
                .is_some_and(|at| now.duration_since(at) < Duration::from_secs(3))
        {
            return None;
        }
        let request = self.actions.get(id)?.clone();
        self.running = true;
        self.last = Some(now);
        Some(request)
    }
}

pub(super) fn click(app: &AppHandle, id: &str) {
    let quick = app.state::<Shortcuts>();
    let Some(request) = quick
        .state
        .lock()
        .ok()
        .and_then(|mut s| s.take(id, Instant::now()))
    else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let result =
            crate::launch::batch::quick_start(&app, &request.entries, request.group.as_ref());
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let quick = handle.state::<Shortcuts>();
            if let Ok(mut state) = quick.state.lock() {
                state.running = false;
                state.last = Some(Instant::now());
            }
            let _ = rebuild(&handle, &quick);
            report_result(&handle, result);
        });
    });
}

pub(super) fn report_result(app: &AppHandle, result: Result<(usize, usize), &'static str>) {
    let message = match result {
        Ok((_, 0)) => return,
        Ok((submitted, issues)) => {
            format!("快捷启动已提交 {submitted} 项，{issues} 项需检查。请在事件中心查看原因。")
        }
        Err("busy") => "正在处理其他操作，请稍后再试。".into(),
        Err(_) => "保存的应用或组合已变化，请重新核对。".into(),
    };
    restore(app);
    report_issue(app, &message);
}

// Build and rebuild a real native menu without a tray icon or click handler.
#[cfg(feature = "native-smoke")]
pub(super) fn check_menu(app: &AppHandle) -> tauri::Result<bool> {
    // The same hidden fixture can suspend and resume more than once.
    if app.try_state::<Shortcuts>().is_none() {
        create(app)?;
    }
    let quick = app.state::<Shortcuts>();
    let count = shortcuts(app).expect("in-memory settings").0.len();
    for _ in 0..2 {
        rebuild(app, &quick)?;
        if quick.state.lock().unwrap().actions.len() != count
            || quick.menu.items()?.len() != count.max(1)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

// Resolve the actual native menu item's id. Never take a path or menu command
// from the test driver, and fail closed if the menu isn't exactly our fixture.
#[cfg(feature = "native-smoke")]
pub(super) fn smoke_id(app: &AppHandle, expected: &Saved) -> Option<String> {
    let quick = app.state::<Shortcuts>();
    let items = quick.menu.items().ok()?;
    let [tauri::menu::MenuItemKind::MenuItem(item)] = items.as_slice() else {
        return None;
    };
    let id = item.id().as_ref();
    let state = quick.state.lock().ok()?;
    let request = state.actions.get(id)?;
    (request.group.is_none() && request.entries == std::slice::from_ref(expected))
        .then(|| id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_uses_saved_identity_and_ignores_stale_or_repeated_clicks() {
        let first = Saved {
            key: "a".into(),
            path: r"C:\A.exe".into(),
            port: Some(10808),
            endpoint: None,
            skydive: false,
        };
        let second = Saved {
            key: "b".into(),
            path: r"C:\B.exe".into(),
            ..first.clone()
        };
        let other = Saved {
            key: "c".into(),
            path: r"C:\D\A.exe".into(),
            ..first.clone()
        };
        let group = Group {
            id: 1,
            name: "常用".into(),
            keys: vec![first.key.clone(), second.key.clone()],
        };
        let named = Saved {
            key: "d".into(),
            path: r"C:\最近 · A.exe".into(),
            ..first.clone()
        };
        let options = choices(&[first.clone(), named], &[], vec![first.key.clone()]);
        assert_ne!(options[0].0, options[1].0);
        let items = choices(
            &[first.clone(), second.clone(), other],
            &[group],
            vec![second.key.clone()],
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].1.entries, vec![first, second]);
        assert!(items[1].0.starts_with("最近"));
        let mut s = MenuState::default();
        let now = Instant::now();
        s.actions.insert("current".into(), items[0].1.clone());
        assert!(s.take("old", now).is_none());
        assert!(s.take("current", now).is_some());
        assert!(s.take("current", now + Duration::from_secs(5)).is_none());
        s.running = false;
        assert!(s.take("current", now).is_none());
        assert!(s.take("current", now + Duration::from_secs(5)).is_some());
    }
}
