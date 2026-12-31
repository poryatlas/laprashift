//! Only built-in installation selectors and fixed local snapshots. No IPC
//! argument is interpreted as a pathname, program, endpoint or argument list.
use super::*;
use sha2::{Digest, Sha256};
use tauri::WebviewWindow;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Source {
    Preset,
    Backup,
    Undo,
    Original,
}

#[derive(Serialize)]
struct Check {
    label: &'static str,
    error: Option<&'static str>,
}
#[derive(Serialize)]
pub(crate) struct Preview {
    token: String,
    next: Preferences,
    checks: Vec<Check>,
    changed: bool,
}

fn ensure_endpoint(next: &mut Preferences) -> Result<u32> {
    if let Some(e) = next.endpoints.iter().find(|e| e.port == 10808) {
        return Ok(e.id);
    }
    for i in 0..=MAX_ENDPOINTS {
        let name = if i == 0 {
            "10808 启动台".into()
        } else {
            format!("10808 启动台 ({i})")
        };
        match next.save_endpoint(None, name, 10808, &[]) {
            Err("endpoint_duplicate") => continue,
            result => result?,
        }
        return Ok(next.endpoints.last().ok_or("endpoint_full")?.id);
    }
    Err("endpoint_full")
}

fn merge(next: &mut Preferences, mut entry: Saved, endpoint: u32) -> Result<()> {
    for old in &next.entries {
        if old.key == entry.key
            || old.same_family(&entry)
            || same_path(Path::new(&old.path), Path::new(&entry.path))?
        {
            return Err("transfer_kept");
        }
    }
    entry.endpoint = Some(endpoint);
    next.put(entry)
}

fn preset(current: &Preferences) -> Result<(Preferences, Vec<Check>)> {
    let mut next = current.clone();
    let endpoint = ensure_endpoint(&mut next)?;
    let mut checks = Vec::new();
    for (kind, label) in [
        ("t3", "T3 Code"),
        ("discord", "Discord"),
        ("codex", "ChatGPT / Codex"),
    ] {
        let result = Target::select(kind, 0)
            .and_then(|t| Saved::from_target(&t.ok_or("invalid_target")?, Some(10808)))
            .and_then(|entry| merge(&mut next, entry, endpoint));
        checks.push(Check {
            label,
            error: result.err(),
        });
    }
    Ok((next, checks))
}

fn read_snapshot(path: &Path, source: Source) -> Result<Vec<u8>> {
    let file = path.with_extension(match source {
        Source::Backup => "backup.json",
        Source::Undo => "undo.json",
        Source::Original => "before-v3.json",
        Source::Preset => return Err("transfer_changed"),
    });
    // Missing files are never interpreted as a request to restore defaults.
    read_bytes(&file)
        .map_err(|reason| match reason {
            "settings_version" => "transfer_invalid",
            _ => "transfer_missing",
        })?
        .ok_or("transfer_missing")
}

// Keep the bounded file contents private. A corrupt main file cannot be
// identified by the fallback preferences, which are identical for every error.
#[derive(PartialEq)]
struct Snapshot {
    path: PathBuf,
    current: Preferences,
    damaged: bool,
    source: Option<Source>,
    main: Option<Vec<u8>>,
    backup: Option<Vec<u8>>,
}

impl Snapshot {
    fn capture(store: &Store, source: Option<Source>) -> Result<Self> {
        let damaged = match (store.warning, source) {
            (None, _) => false,
            (Some("settings_damaged"), Some(Source::Backup)) => true,
            (Some(reason), _) => return Err(reason),
        };
        let path = store.file.clone().ok_or("settings_unavailable")?;
        let main = store.verified_bytes(&path)?;
        let backup = match source {
            None | Some(Source::Preset) => None,
            Some(source) => Some(read_snapshot(&path, source)?),
        };
        Ok(Self {
            path,
            current: store.prefs.clone(),
            damaged,
            source,
            main,
            backup,
        })
    }

    fn plan(&self) -> Result<Preview> {
        let source = self.source.ok_or("transfer_changed")?;
        let (next, checks) = match &self.backup {
            Some(raw) => (
                Preferences::decode(raw).map_err(|_| "transfer_invalid")?,
                Vec::new(),
            ),
            None => preset(&self.current)?,
        };
        let digest = |bytes: &[u8]| -> [u8; 32] { Sha256::digest(bytes).into() };
        let main = self.main.as_deref().map(digest);
        let backup = self.backup.as_deref().map(digest);
        let bytes = serde_json::to_vec(&(main, source, backup, &next, &checks))
            .map_err(|_| "transfer_changed")?;
        Ok(Preview {
            token: Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
            changed: self.damaged || self.current != next,
            next,
            checks,
        })
    }
}

fn visible(window: &WebviewWindow) -> Result<()> {
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
        return Err("hidden");
    }
    Ok(())
}

fn snapshot(window: &WebviewWindow, source: Option<Source>) -> Result<Snapshot> {
    visible(window)?;
    let state = window.state::<State>();
    let store = state.lock().map_err(|_| "settings_unavailable")?;
    Snapshot::capture(&store, source)
}

#[tauri::command]
pub(crate) async fn preview_transfer(window: WebviewWindow, source: Source) -> Result<Preview> {
    tauri::async_runtime::spawn_blocking(move || snapshot(&window, Some(source))?.plan())
        .await
        .map_err(|_| "transfer_changed")?
}

#[tauri::command]
pub(crate) async fn backup_preferences(window: WebviewWindow) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let before = snapshot(&window, None)?;
        let message = "将当前应用路径、代理入口、组合与托盘偏好保存到本机？\n已有手动备份会被替换。不会包含监控历史。";
        if !tray::confirm(&window, "LapraShift · 备份本机设置", message) {
            return Err("transfer_cancelled");
        }
        visible(&window)?;
        let state = window.state::<State>();
        let store = state.lock().map_err(|_| "settings_unavailable")?;
        if Snapshot::capture(&store, None)? != before {
            return Err("transfer_changed");
        }
        Store::write(&before.path.with_extension("backup.json"), &before.current, None)
    })
    .await
    .map_err(|_| "settings_write")?
}

fn replace(store: &mut Store, before: Snapshot, preview: Preview, token: &str) -> Result<()> {
    if !preview.changed
        || preview.token != token
        || Snapshot::capture(store, before.source)? != before
    {
        return Err("transfer_changed");
    }
    let apply = |p: &mut Preferences| {
        *p = preview.next;
        Ok(())
    };
    // Store::update preserves the damaged bytes. The in-memory defaults
    // aren't an undo point, so leave any previous valid undo alone.
    if before.damaged {
        return store.update(apply);
    }
    let path = before.path;
    // Keep the last undo point until BOTH writes succeed. A sharing
    // violation on preferences.json must never consume a previous undo.
    let undo = path.with_extension("undo.json");
    let prior = path.with_extension("undo.previous.json");
    let exists = undo.try_exists().map_err(|_| "settings_write")?;
    if exists {
        fs::rename(&undo, &prior).map_err(|_| "settings_write")?;
    }
    let result = Store::write(&undo, &store.prefs, None).and_then(|()| store.update(apply));
    if result.is_err() {
        if exists {
            fs::rename(&prior, &undo).map_err(|_| "transfer_rollback")?;
        } else {
            let _ = fs::remove_file(&undo);
        }
    } else if exists {
        let _ = fs::remove_file(&prior);
    }
    result
}

#[tauri::command]
pub(crate) async fn apply_transfer(
    window: WebviewWindow,
    source: Source,
    token: String,
) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        let before = snapshot(&window, Some(source))?;
        let preview = before.plan()?;
        if !preview.changed || preview.token != token {
            return Err("transfer_changed");
        }
        let action = if source == Source::Preset { "补充 10808 预设" } else { "替换本机设置" };
        let preservation = if before.damaged {
            "将保留损坏原件，不会覆盖上次撤销点。本次恢复无法撤销。"
        } else {
            "将保留本次操作前的设置，覆盖上次撤销点。"
        };
        let next = &preview.next;
        let message = format!(
            "确认{action}？\n完成后有 {} 个应用、{} 个入口、{} 个组合。\n\n{preservation}不会启动应用或修改正在运行的代理。",
            next.entries.len(), next.endpoints.len(), next.groups.len()
        );
        if !tray::confirm(&window, "LapraShift · 迁移与备份", &message) {
            return Err("transfer_cancelled");
        }
        visible(&window)?;
        change_store(window.app_handle(), |store| {
            replace(store, before, preview, &token)
        })
    })
    .await
    .map_err(|_| "settings_write")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    fn preview(store: &Store, source: Source) -> Result<(Snapshot, Preview)> {
        let before = Snapshot::capture(store, Some(source))?;
        let plan = before.plan()?;
        Ok((before, plan))
    }

    fn confirm(store: &mut Store, source: Source, token: &str) -> Result<()> {
        let (before, plan) = preview(store, source)?;
        replace(store, before, plan, token)
    }

    #[test]
    fn repeated_upgrade_preserves_first_snapshot() {
        let dir = std::env::temp_dir().join(format!("LapraShift v3 {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("preferences.json");
        let mut store = Store::open(Some(path.clone()));
        store
            .update(|p| {
                p.version = 3;
                Ok(())
            })
            .unwrap();
        let first = read_snapshot(&path, Source::Original).unwrap();
        store
            .update(|p| {
                p.version = 2;
                p.resident = false;
                Ok(())
            })
            .unwrap();
        store
            .update(|p| {
                p.version = 3;
                Ok(())
            })
            .unwrap();
        assert_eq!(read_snapshot(&path, Source::Original), Ok(first));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn preset_preserves_custom_ports_and_does_not_duplicate_apps() {
        let mut p = Preferences::default();
        p.save_endpoint(None, "10808 启动台".into(), 8888, &[])
            .unwrap();
        let id = ensure_endpoint(&mut p).unwrap();
        assert_eq!(ensure_endpoint(&mut p), Ok(id));
        assert_eq!(p.endpoints.len(), 2);
        let mut item = Saved {
            key: "a".repeat(64),
            path: r"C:\app.exe".into(),
            port: Some(8888),
            endpoint: Some(1),
            skydive: false,
        };
        p.put(item.clone()).unwrap();
        item.port = Some(10808);
        assert_eq!(merge(&mut p, item, id), Err("transfer_kept"));
        assert_eq!(p.entries[0].port, Some(8888));
    }
    #[test]
    fn restore_verifies_preview_and_undo_is_independent_from_backup() {
        let dir = std::env::temp_dir().join(format!("LapraShift restore {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("preferences.json");
        let mut store = Store::open(Some(path.clone()));
        assert_eq!(
            preview(&store, Source::Backup).err(),
            Some("transfer_missing")
        );
        let backup = path.with_extension("backup.json");
        fs::write(&backup, b"broken").unwrap();
        assert_eq!(
            preview(&store, Source::Backup).err(),
            Some("transfer_invalid")
        );
        Store::write(&backup, &store.prefs, None).unwrap();
        store
            .update(|p| {
                p.resident = false;
                Ok(())
            })
            .unwrap();
        let token = preview(&store, Source::Backup).unwrap().1.token;
        assert_eq!(
            confirm(&mut store, Source::Backup, "stale"),
            Err("transfer_changed")
        );
        assert!(!load(&path).unwrap().resident);
        confirm(&mut store, Source::Backup, &token).unwrap();
        assert!(store.prefs.resident);
        let token = preview(&store, Source::Undo).unwrap().1.token;
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert_eq!(
            confirm(&mut store, Source::Undo, &token),
            Err("settings_write")
        );
        drop(locked);
        assert!(store.prefs.resident);
        confirm(&mut store, Source::Undo, &token).unwrap();
        assert!(!store.prefs.resident && load(&backup).unwrap().resident);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn damaged_main_restores_even_a_default_backup_and_preserves_the_previous_undo() {
        let dir = std::env::temp_dir().join(format!("LapraShift damaged {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("preferences.json");
        let backup = path.with_extension("backup.json");
        let undo = path.with_extension("undo.json");
        let invalid = path.with_extension(format!("{}.invalid.json", std::process::id()));
        let broken = b"\xffbroken";
        let previous = br#"{"version":2,"entries":[],"resident":false}"#;
        fs::write(&path, broken).unwrap();
        fs::write(&undo, previous).unwrap();
        let mut store = Store::open(Some(path.clone()));
        for source in [
            None,
            Some(Source::Undo),
            Some(Source::Original),
            Some(Source::Preset),
        ] {
            assert_eq!(
                Snapshot::capture(&store, source).err(),
                Some("settings_damaged")
            );
        }
        fs::write(&backup, b"broken backup").unwrap();
        assert_eq!(
            preview(&store, Source::Backup).err(),
            Some("transfer_invalid")
        );
        let valid = serde_json::to_vec(&Preferences::default()).unwrap();
        fs::write(&backup, &valid).unwrap();
        let (_, plan) = preview(&store, Source::Backup).unwrap();
        assert!(plan.changed);
        assert_eq!(plan.next, store.prefs);
        assert!(!invalid.exists());
        assert_eq!(fs::read(&path).unwrap(), broken);

        let locked = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert_eq!(
            confirm(&mut store, Source::Backup, &plan.token),
            Err("settings_write")
        );
        drop(locked);
        assert_eq!(store.warning, Some("settings_damaged"));
        assert_eq!(fs::read(&path).unwrap(), broken);
        assert_eq!(fs::read(&undo).unwrap(), previous);
        assert!(!invalid.exists());

        fs::write(&invalid, b"earlier copy").unwrap();
        confirm(&mut store, Source::Backup, &plan.token).unwrap();
        assert_eq!(store.warning, None);
        assert_eq!(load(&path).unwrap(), Preferences::default());
        assert_eq!(fs::read(invalid).unwrap(), b"earlier copy");
        let alternative = path.with_extension(format!("{}.1.invalid.json", std::process::id()));
        assert_eq!(fs::read(alternative).unwrap(), broken);
        assert_eq!(fs::read(backup).unwrap(), valid);
        assert_eq!(fs::read(undo).unwrap(), previous);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recovery_rechecks_both_files_before_and_after_confirmation() {
        let dir = std::env::temp_dir().join(format!("LapraShift recover {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("preferences.json");
        let backup = path.with_extension("backup.json");
        let valid = br#"{"version":3,"entries":[],"resident":false}"#;
        fs::write(&path, b"broken").unwrap();
        fs::write(&backup, valid).unwrap();
        let mut store = Store::open(Some(path.clone()));
        let (before, plan) = preview(&store, Source::Backup).unwrap();
        let token = plan.token.clone();
        fs::write(&path, b"other damage").unwrap();
        assert_eq!(
            confirm(&mut store, Source::Backup, &token),
            Err("transfer_changed")
        );
        assert_eq!(
            replace(&mut store, before, plan, &token),
            Err("transfer_changed")
        );

        let (before, plan) = preview(&store, Source::Backup).unwrap();
        let token = plan.token.clone();
        Store::write(&backup, &Preferences::default(), None).unwrap();
        assert_eq!(
            confirm(&mut store, Source::Backup, &token),
            Err("transfer_changed")
        );
        assert_eq!(
            replace(&mut store, before, plan, &token),
            Err("transfer_changed")
        );
        assert_eq!(fs::read(&path).unwrap(), b"other damage");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);

        fs::write(&backup, valid).unwrap();
        confirm(&mut store, Source::Backup, &token).unwrap();
        assert_eq!(load(&path).unwrap(), Preferences::decode(valid).unwrap());
        assert!(!path.with_extension("undo.json").exists());
        assert!(!path.with_extension("before-v3.json").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recovery_refuses_future_or_unreadable_main_files() {
        let dir = std::env::temp_dir().join(format!("LapraShift readonly {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("preferences.json");
        Store::write(
            &path.with_extension("backup.json"),
            &Preferences::default(),
            None,
        )
        .unwrap();
        fs::write(&path, b"broken").unwrap();
        let mut store = Store::open(Some(path.clone()));
        let (before, plan) = preview(&store, Source::Backup).unwrap();
        let token = plan.token.clone();
        let future = br#"{"version":4}"#;
        fs::write(&path, future).unwrap();
        assert_eq!(
            replace(&mut store, before, plan, &token),
            Err("settings_version")
        );
        let future_store = Store::open(Some(path.clone()));
        assert_eq!(
            preview(&future_store, Source::Backup).err(),
            Some("settings_version")
        );

        let locked = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let unreadable = Store::open(Some(path.clone()));
        assert_eq!(
            preview(&unreadable, Source::Backup).err(),
            Some("settings_unavailable")
        );
        assert_eq!(
            preview(&store, Source::Backup).err(),
            Some("settings_unavailable")
        );
        drop(locked);
        assert_eq!(fs::read(&path).unwrap(), future);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    #[ignore = "read-only recognition of installed clients without activation or writing settings"]
    fn installed_preset_is_passive() {
        let (p, checks) = preset(&Preferences::default()).unwrap();
        assert_eq!(checks.len(), 3);
        eprintln!(
            "recognized {} of 3, reasons {:?}",
            p.entries.len(),
            checks.iter().map(|c| c.error).collect::<Vec<_>>()
        );
        assert!(p
            .entries
            .iter()
            .all(|e| e.port == Some(10808) && e.endpoint.is_some()));
        assert_eq!(preset(&p).unwrap().0, p);
    }
}
