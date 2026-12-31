//! Local preferences. IPC may reference only an existing selection or a stored
//! binding. It cannot supply paths, program arguments or environment variables.
use crate::{launch, target::Target, tray, windows_snapshot::same_path};
use lapra_core::plan_route;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::Manager;
pub(crate) mod groups;
pub(crate) mod transfer;
pub(crate) mod upgrade;
use groups::Group;
pub(crate) use upgrade::Watch;

type Result<T> = std::result::Result<T, &'static str>;
const MAX_SIZE: u64 = 256 * 1024;
const MAX_APPS: usize = 64;
const MAX_ENDPOINTS: usize = 32;

// Names are display labels only. The launch path still takes just a local port.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Endpoint {
    id: u32,
    name: String,
    port: u16,
}

impl Endpoint {
    fn validate(&self, others: &[Endpoint]) -> Result<()> {
        if self.port == 0 {
            return Err("invalid_port");
        }
        if self.name.trim() != self.name
            || self.name.chars().count() > 32
            || !self.name.chars().any(char::is_alphanumeric)
            || !self
                .name
                .chars()
                .all(|c| c.is_alphanumeric() || " ._-·()（）".contains(c))
        {
            return Err("endpoint_name");
        }
        let name = self.name.to_lowercase();
        if others
            .iter()
            .any(|item| item.id != self.id && item.name.to_lowercase() == name)
        {
            return Err("endpoint_duplicate");
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Saved {
    pub(crate) key: String,
    pub(crate) path: String,
    pub(crate) port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) endpoint: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) skydive: bool,
}

impl Saved {
    fn from_target(target: &Target, port: Option<u16>) -> Result<Self> {
        // Saving is independent of running state, environment and reachability.
        // The launch workflow always checks those again.
        plan_route(target.capability, false, port)?;
        let key = target.preference_key().ok_or("invalid_target")?;
        let _guard = target.verify_for_launch()?;
        let path = target
            .path
            .to_str()
            .ok_or("invalid_target")?
            .trim_start_matches(r"\\?\")
            .to_owned();
        Ok(Self {
            key,
            path,
            port,
            endpoint: None,
            skydive: false,
        })
    }
}

pub(crate) fn validate_skydive(target: &Target) -> Result<()> {
    if target.capability != lapra_core::Capability::CodexDesktop {
        return Err("skydive_unavailable");
    }
    crate::codex::check_skydive(&target.path)
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Preferences {
    version: u32,
    resident: bool,
    entries: Vec<Saved>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    endpoints: Vec<Endpoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    groups: Vec<Group>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: 1,
            resident: true,
            entries: Vec::new(),
            endpoints: Vec::new(),
            groups: Vec::new(),
        }
    }
}

impl Preferences {
    fn decode(bytes: &[u8]) -> Result<Self> {
        // Do not silently replace a file from a newer version.
        let raw: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|_| "settings_damaged")?;
        if raw
            .get("version")
            .is_some_and(|v| v != 1 && v != 2 && v != 3)
        {
            return Err("settings_version");
        }
        // Keep the original on-disk shape until the first named endpoint.
        // Preview 1 treats unknown fields in v1 as damage, but v2 as read-only.
        if raw["version"] == 1
            && (raw.get("endpoints").is_some()
                || raw["entries"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|e| e.get("endpoint").is_some())))
        {
            return Err("settings_damaged");
        }
        if raw["version"] != 3
            && (raw.get("groups").is_some()
                || raw["entries"]
                    .as_array()
                    .is_some_and(|list| list.iter().any(|e| e.get("skydive").is_some())))
        {
            return Err("settings_damaged");
        }
        let prefs: Self = serde_json::from_value(raw).map_err(|_| "settings_damaged")?;
        if prefs.entries.len() > MAX_APPS || prefs.endpoints.len() > MAX_ENDPOINTS {
            return Err("settings_damaged");
        }
        for (i, item) in prefs.endpoints.iter().enumerate() {
            let prior = &prefs.endpoints[..i];
            if item.id == 0
                || prior.iter().any(|other| other.id == item.id)
                || item.validate(prior).is_err()
            {
                return Err("settings_damaged");
            }
        }
        for (i, item) in prefs.entries.iter().enumerate() {
            let bytes = item.path.as_bytes();
            if item.port == Some(0)
                || !prefs.matches_endpoint(item)
                || item.key.len() != 64
                || !item.key.bytes().all(|c| c.is_ascii_hexdigit())
                || bytes.len() < 4
                || !bytes[0].is_ascii_alphabetic()
                || &bytes[1..3] != b":\\"
                || item.path.chars().any(char::is_control)
                || item.path[2..].contains(':')
                || prefs.entries[..i].iter().any(|prior| prior.key == item.key)
            {
                return Err("settings_damaged");
            }
        }
        prefs.validate_groups().map_err(|_| "settings_damaged")?;
        Ok(prefs)
    }

    fn matches_endpoint(&self, entry: &Saved) -> bool {
        entry.endpoint.is_none_or(|id| {
            self.endpoints
                .iter()
                .any(|item| item.id == id && Some(item.port) == entry.port)
        })
    }

    // Route edits cannot add a binding or change a path. Recheck the row and
    // the endpoint under the write lock after slow installation verification.
    fn set_route(
        &mut self,
        before: &Saved,
        port: Option<u16>,
        endpoint: Option<u32>,
        skydive: Option<bool>,
    ) -> Result<()> {
        let index = self
            .entries
            .iter()
            .position(|row| row == before)
            .ok_or("saved_changed")?;
        let mut next = before.clone();
        next.port = port;
        next.endpoint = endpoint;
        if let Some(value) = skydive {
            next.skydive = value;
        }
        if port == Some(0) {
            return Err("invalid_port");
        }
        if !self.matches_endpoint(&next) {
            return Err("endpoint_changed");
        }
        if next.skydive {
            self.version = 3;
        }
        self.entries[index] = next;
        Ok(())
    }

    fn put(&mut self, entry: Saved) -> Result<()> {
        if !self.matches_endpoint(&entry) {
            return Err("endpoint_changed");
        }
        if self
            .entries
            .iter()
            .any(|old| old.key != entry.key && old.same_family(&entry))
        {
            return Err("upgrade_conflict");
        }
        if entry.skydive {
            self.version = 3;
        }
        for prior in &mut self.entries {
            if prior.key == entry.key || same_path(Path::new(&prior.path), Path::new(&entry.path))?
            {
                *prior = entry;
                self.prune_groups();
                return Ok(());
            }
        }
        if self.entries.len() >= MAX_APPS {
            return Err("settings_full");
        }
        self.entries.push(entry);
        Ok(())
    }

    fn save_endpoint(
        &mut self,
        previous: Option<Endpoint>,
        name: String,
        port: u16,
        affected: &[String],
    ) -> Result<()> {
        if let Some(old) = previous {
            // Compare the exact usage list shown for confirmation under the
            // store lock. A concurrent rebind must never join an agreed edit.
            let current = self
                .entries
                .iter()
                .filter(|item| item.endpoint == Some(old.id))
                .map(|item| &item.key);
            if !current.eq(affected) {
                return Err("endpoint_changed");
            }
            let replacement = Endpoint {
                id: old.id,
                name,
                port,
            };
            replacement.validate(&self.endpoints)?;
            let slot = self
                .endpoints
                .iter_mut()
                .find(|item| **item == old)
                .ok_or("endpoint_changed")?;
            *slot = replacement;
            for entry in &mut self.entries {
                if entry.endpoint == Some(old.id) {
                    entry.port = Some(port);
                }
            }
        } else {
            if !affected.is_empty() {
                return Err("endpoint_changed");
            }
            if self.endpoints.len() >= MAX_ENDPOINTS {
                return Err("endpoint_full");
            }
            let id = self
                .endpoints
                .iter()
                .map(|item| item.id)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("endpoint_full")?;
            let endpoint = Endpoint { id, name, port };
            endpoint.validate(&self.endpoints)?;
            self.version = self.version.max(2);
            self.endpoints.push(endpoint);
        }
        Ok(())
    }

    fn remove_endpoint(&mut self, endpoint: Endpoint) -> Result<()> {
        let index = self
            .endpoints
            .iter()
            .position(|item| *item == endpoint)
            .ok_or("endpoint_changed")?;
        if self
            .entries
            .iter()
            .any(|item| item.endpoint == Some(endpoint.id))
        {
            return Err("endpoint_in_use");
        }
        self.endpoints.remove(index);
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedView {
    #[serde(flatten)]
    saved: Saved,
    supports_proxy: bool,
    can_stop: bool,
}

impl From<&Saved> for SavedView {
    fn from(item: &Saved) -> Self {
        let (supports_proxy, can_stop) = item.controls();
        Self {
            saved: item.clone(),
            supports_proxy,
            can_stop,
        }
    }
}

// Keep UI hints out of the strict preferences / backup schema.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    version: u32,
    resident: bool,
    entries: Vec<SavedView>,
    endpoints: Vec<Endpoint>,
    groups: Vec<Group>,
    warning: Option<&'static str>,
    tray_available: bool,
}

pub(crate) struct Store {
    file: Option<PathBuf>,
    prefs: Preferences,
    warning: Option<&'static str>,
}

pub(crate) type State = Arc<Mutex<Store>>;

fn read_bytes(file: &Path) -> Result<Option<Vec<u8>>> {
    let reader = match fs::File::open(file) {
        Ok(reader) => reader,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("settings_unavailable"),
    };
    let mut raw = Vec::new();
    reader
        .take(MAX_SIZE + 1)
        .read_to_end(&mut raw)
        .map_err(|_| "settings_unavailable")?;
    if raw.len() as u64 > MAX_SIZE {
        return Err("settings_version");
    }
    Ok(Some(raw))
}

fn decode_main(raw: Option<&[u8]>) -> Result<Preferences> {
    raw.map_or_else(|| Ok(Preferences::default()), Preferences::decode)
}

fn load(file: &Path) -> Result<Preferences> {
    decode_main(read_bytes(file)?.as_deref())
}

impl Store {
    fn open(file: Option<PathBuf>) -> Self {
        match file.as_deref().ok_or("settings_unavailable").and_then(load) {
            Ok(prefs) => Self {
                file,
                prefs,
                warning: None,
            },
            Err(reason) => Self {
                file,
                prefs: Preferences::default(),
                warning: Some(reason),
            },
        }
    }

    fn view(&self, app: &tauri::AppHandle) -> View {
        View {
            version: self.prefs.version,
            resident: self.prefs.resident,
            entries: self.prefs.entries.iter().map(SavedView::from).collect(),
            endpoints: self.prefs.endpoints.clone(),
            groups: self.prefs.groups.clone(),
            warning: self.warning,
            tray_available: tray::available(app),
        }
    }

    fn verified_bytes(&self, path: &Path) -> Result<Option<Vec<u8>>> {
        let raw = read_bytes(path)?;
        match decode_main(raw.as_deref()) {
            Ok(prefs) if self.warning.is_none() && prefs == self.prefs => Ok(raw),
            Err("settings_damaged") if self.warning == Some("settings_damaged") => Ok(raw),
            Err(reason) => Err(reason),
            Ok(_) => Err("transfer_changed"),
        }
    }

    fn update(&mut self, edit: impl FnOnce(&mut Preferences) -> Result<()>) -> Result<()> {
        if let Some(reason) = self.warning.filter(|v| *v != "settings_damaged") {
            return Err(reason);
        }
        let mut next = self.prefs.clone();
        edit(&mut next)?;
        #[cfg(feature = "native-smoke")]
        if self.file.is_none() && self.warning.is_none() {
            // The hidden integration test has no access to user preferences.
            self.prefs = next;
            return Ok(());
        }
        let path = self.file.as_ref().ok_or("settings_unavailable")?;
        // A second version may have replaced the file since we opened it.
        // Check every save, including upgrades with an existing snapshot.
        let current = self.verified_bytes(path)?;
        let backup = if self.warning == Some("settings_damaged") {
            let raw = current.ok_or("transfer_changed")?;
            // A prior run can have the same process ID. Store::write still
            // uses create_new to avoid overwriting a racing recovery.
            let pid = std::process::id();
            let mut invalid = path.with_extension(format!("{pid}.invalid.json"));
            for suffix in 1..=100 {
                if !invalid.try_exists().map_err(|_| "settings_write")? {
                    break;
                }
                invalid = path.with_extension(format!("{pid}.{suffix}.invalid.json"));
            }
            Some((invalid, raw))
        } else if next.version >= 3 && self.prefs.version < 3 {
            let original = path.with_extension("before-v3.json");
            if original.try_exists().map_err(|_| "settings_write")? {
                None
            } else {
                let raw = match current {
                    Some(raw) => raw,
                    None => serde_json::to_vec_pretty(&self.prefs).map_err(|_| "settings_write")?,
                };
                Some((original, raw))
            }
        } else {
            None
        };
        Self::write(path, &next, backup)?;
        self.prefs = next;
        self.warning = None;
        Ok(())
    }

    fn write(path: &Path, next: &Preferences, backup: Option<(PathBuf, Vec<u8>)>) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(next).map_err(|_| "settings_write")?;
        if bytes.len() as u64 > MAX_SIZE {
            return Err("settings_full");
        }
        // Write adjacent to the destination so the replacement stays on one volume.
        let parent = path.parent().ok_or("settings_write")?;
        fs::create_dir_all(parent).map_err(|_| "settings_write")?;
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut out = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)
            .map_err(|_| "settings_write")?;
        let written = (|| {
            out.write_all(&bytes)?;
            out.sync_all()?;
            drop(out);
            if let Some((file, raw)) = backup {
                // Only this attempt's new copy may be removed on failure.
                // Never replace a prior successful upgrade or damaged original.
                let mut copy = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&file)?;
                let saved = copy.write_all(&raw).and_then(|()| copy.sync_all());
                drop(copy);
                if let Err(error) = saved.and_then(|()| fs::rename(&tmp, path)) {
                    fs::remove_file(file)?;
                    return Err(error);
                }
                return Ok(());
            }
            fs::rename(&tmp, path)
        })();
        if written.is_err() {
            let _ = fs::remove_file(tmp);
            return Err("settings_write");
        }
        Ok(())
    }
}

pub(crate) fn install(app: &tauri::App, hidden_test: bool) {
    #[cfg(feature = "native-smoke")]
    if hidden_test {
        app.manage(Arc::new(Mutex::new(Store {
            file: None,
            prefs: Preferences::default(),
            warning: None,
        })));
        return;
    }
    let path = if hidden_test {
        None
    } else {
        app.path()
            .app_local_data_dir()
            .ok()
            .map(|dir| dir.join("preferences.json"))
    };
    app.manage(Arc::new(Mutex::new(Store::open(path))));
}

pub(crate) fn resident(app: &tauri::AppHandle) -> bool {
    app.state::<State>()
        .lock()
        .map(|s| s.prefs.resident)
        .unwrap_or(false)
}

// Snapshot the saved metadata only. Resolving an executable is always an
// explicit operation by the caller, performed after releasing the store lock.
pub(crate) fn entries(app: &tauri::AppHandle) -> Result<Vec<Saved>> {
    let state = app.state::<State>();
    let store = state.lock().map_err(|_| "settings_unavailable")?;
    if let Some(reason) = store.warning {
        return Err(reason);
    }
    Ok(store.prefs.entries.clone())
}

pub(crate) fn endpoint_binding(app: &tauri::AppHandle, id: u32) -> Result<(String, u16)> {
    let state = app.state::<State>();
    let store = state.lock().map_err(|_| "settings_unavailable")?;
    if let Some(reason) = store.warning {
        return Err(reason);
    }
    store
        .prefs
        .endpoints
        .iter()
        .find(|item| item.id == id)
        .map(|item| (item.name.clone(), item.port))
        .ok_or("endpoint_changed")
}

#[tauri::command]
pub(crate) fn read_preferences(app: tauri::AppHandle) -> Result<View> {
    Ok(app
        .state::<State>()
        .lock()
        .map_err(|_| "settings_unavailable")?
        .view(&app))
}

fn change(
    app: &tauri::AppHandle,
    edit: impl FnOnce(&mut Preferences) -> Result<()>,
) -> Result<View> {
    change_store(app, |store| store.update(edit))
}

fn change_store(
    app: &tauri::AppHandle,
    edit: impl FnOnce(&mut Store) -> Result<()>,
) -> Result<View> {
    let state = app.state::<State>();
    let mut store = state.lock().map_err(|_| "settings_unavailable")?;
    if crate::launch::batch::active(app) {
        return Err("busy");
    }
    edit(&mut store)?;
    let view = store.view(app);
    drop(store);
    tray::refresh_shortcuts(app);
    Ok(view)
}

#[tauri::command]
pub(crate) async fn set_resident(app: tauri::AppHandle, enabled: bool) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        change(&app, |prefs| {
            prefs.resident = enabled;
            Ok(())
        })
    })
    .await
    .map_err(|_| "settings_write")?
}

#[tauri::command]
pub(crate) async fn remove_preference(app: tauri::AppHandle, key: String) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        change(&app, |prefs| {
            prefs.entries.retain(|item| item.key != key);
            prefs.prune_groups();
            Ok(())
        })
    })
    .await
    .map_err(|_| "settings_write")?
}

#[tauri::command]
pub(crate) async fn save_endpoint(
    app: tauri::AppHandle,
    previous: Option<Endpoint>,
    name: String,
    port: u16,
    affected: Vec<String>,
) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        change(&app, |prefs| {
            prefs.save_endpoint(previous, name, port, &affected)
        })
    })
    .await
    .map_err(|_| "settings_write")?
}

#[tauri::command]
pub(crate) async fn remove_endpoint(app: tauri::AppHandle, endpoint: Endpoint) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        change(&app, |prefs| prefs.remove_endpoint(endpoint))
    })
    .await
    .map_err(|_| "settings_write")?
}

#[tauri::command]
pub(crate) async fn save_preference(
    app: tauri::AppHandle,
    state: tauri::State<'_, launch::State>,
    id: u32,
    port: Option<u16>,
    endpoint_id: Option<u32>,
) -> Result<View> {
    launch::run(state, move |session| {
        let mut entry = Saved::from_target(session.target(id)?, port)?;
        entry.endpoint = endpoint_id;
        entry.skydive = session.skydive;
        if entry.skydive {
            validate_skydive(session.target(id)?)?;
        }
        change(&app, |prefs| prefs.put(entry))
    })
    .await
}

#[tauri::command]
pub(crate) async fn save_route(
    app: tauri::AppHandle,
    key: String,
    port: Option<u16>,
    endpoint_id: Option<u32>,
    skydive: Option<bool>,
) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        let entries = entries(&app)?;
        let original = entries
            .iter()
            .find(|entry| entry.key == key)
            .ok_or("saved_changed")?;
        original.unambiguous(&entries)?;
        let target = original.resolve()?;
        plan_route(target.capability, false, port)?;
        let _guard = target.verify_for_launch()?;
        if skydive.unwrap_or(original.skydive) {
            validate_skydive(&target)?;
        }
        change(&app, |prefs| {
            prefs.set_route(original, port, endpoint_id, skydive)
        })
    })
    .await
    .map_err(|_| "settings_write")?
}

#[tauri::command]
pub(crate) async fn select_saved(
    app: tauri::AppHandle,
    state: tauri::State<'_, launch::State>,
    key: String,
) -> Result<launch::Selection> {
    launch::run(state, move |session| {
        let entries = entries(&app)?;
        let entry = entries
            .iter()
            .find(|e| e.key == key)
            .ok_or("saved_changed")?;
        entry.unambiguous(&entries)?;
        session.select(
            entry.resolve()?,
            if entry.skydive { "skydive" } else { "file" },
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "in-memory only, checks bindings against the installed desktop host"]
    fn installed_codex_preference() {
        let target = Target::select("codex", 0).unwrap().unwrap();
        assert!(target.running().unwrap());
        let mut prefs = Preferences::default();
        prefs
            .save_endpoint(None, "Work".to_owned(), 10809, &[])
            .unwrap();
        let mut item = Saved::from_target(&target, Some(10809)).unwrap();
        item.endpoint = Some(prefs.endpoints[0].id);
        prefs.put(item).unwrap();
        let restored = Preferences::decode(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        let next = &restored.entries[0];
        assert_eq!(next.port, Some(10809));
        assert_eq!(
            next.resolve().unwrap().capability,
            lapra_core::Capability::CodexDesktop
        );
        assert!(next
            .resolve()
            .unwrap()
            .launch_blocked_by_instance()
            .unwrap());
    }

    fn directory(case: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "LapraShift preferences {} {case}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }

    fn saved(letter: &str, endpoint: Option<u32>) -> Saved {
        Saved {
            key: letter.repeat(64),
            path: format!(r"C:\{letter}\app.exe"),
            port: Some(10808),
            skydive: false,
            endpoint,
        }
    }

    #[test]
    fn route_edits_preserve_bindings_and_reject_stale_or_invalid_input() {
        let mut prefs = Preferences::default();
        prefs
            .save_endpoint(None, "Work".into(), 10808, &[])
            .unwrap();
        let mut row = saved("a", Some(1));
        row.skydive = true;
        prefs.put(row.clone()).unwrap();
        prefs.put(saved("b", None)).unwrap();
        prefs.groups.push(Group {
            id: 1,
            name: "Pair".into(),
            keys: prefs.entries.iter().map(|e| e.key.clone()).collect(),
        });
        let before = prefs.clone();
        assert_eq!(
            prefs.set_route(&row, Some(0), None, None),
            Err("invalid_port")
        );
        assert_eq!(
            prefs.set_route(&row, Some(10809), Some(1), None),
            Err("endpoint_changed")
        );
        assert_eq!(
            prefs.set_route(&row, None, Some(1), None),
            Err("endpoint_changed")
        );
        assert_eq!(prefs, before);
        prefs.set_route(&row, Some(10808), None, None).unwrap();
        assert_eq!(prefs.entries[0].endpoint, None);
        assert!(prefs.entries[0].skydive);
        assert_eq!(
            prefs.set_route(&row, None, None, None),
            Err("saved_changed")
        );
        let manual = prefs.entries[0].clone();
        prefs
            .set_route(&manual, Some(10808), Some(1), None)
            .unwrap();
        assert_eq!(prefs, before);
        let hints = serde_json::to_value(SavedView::from(&row)).unwrap();
        assert_eq!(hints["canStop"], false);
        assert_eq!(hints["supportsProxy"], false);
        assert!(serde_json::to_value(&row).unwrap().get("canStop").is_none());
    }

    #[test]
    fn interrupted_preferences_leave_the_last_committed_version_writable() {
        use std::process::Command;

        const CHILD: &str = "LAPRASHIFT_TEST_INTERRUPTED_PREFS";
        if let Some(folder) = std::env::var_os(CHILD) {
            let dir = PathBuf::from(folder);
            assert_eq!(dir.parent(), Some(std::env::temp_dir().as_path()));
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
            let path = dir.join("preferences.json");
            let mut store = Store::open(Some(path.clone()));
            store.update(|prefs| prefs.put(saved("a", None))).unwrap();
            // Exit with an unfinished adjacent write, before atomic replacement.
            let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
            let mut partial = fs::File::create_new(tmp).unwrap();
            partial.write_all(br#"{"version":"#).unwrap();
            partial.sync_all().unwrap();
            std::process::exit(73);
        }

        let dir = directory("interrupted");
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "settings::tests::interrupted_preferences_leave_the_last_committed_version_writable"])
            .env(CHILD, &dir)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(73), "{output:?}");
        let path = dir.join("preferences.json");
        let mut store = Store::open(Some(path.clone()));
        assert!(store.warning.is_none());
        assert_eq!(store.prefs.entries, [saved("a", None)]);
        store.update(|prefs| prefs.put(saved("b", None))).unwrap();
        assert_eq!(load(&path).unwrap().entries.len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn named_endpoints_upgrade_v1_only_on_use_and_commit_every_reference_together() {
        let dir = directory("upgrade");
        let path = dir.join("preferences.json");
        let manual = saved("a", None);
        let mut store = Store::open(Some(path.clone()));
        store
            .update(|p| {
                p.resident = false;
                p.put(manual.clone())
            })
            .unwrap();
        let v1: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(v1["version"], 1);
        assert!(v1.get("endpoints").is_none());
        assert!(v1["entries"][0].get("endpoint").is_none());

        let mut store = Store::open(Some(path.clone()));
        store
            .update(|p| {
                p.save_endpoint(None, "工作".into(), 10808, &[])?;
                p.put(saved("b", Some(1)))?;
                p.put(saved("c", Some(1)))
            })
            .unwrap();
        let original = load(&path).unwrap();
        assert_eq!(original.version, 2);
        assert!(!original.resident);
        let old = original.endpoints[0].clone();
        let affected = ["b".repeat(64), "c".repeat(64)];
        let edit = |p: &mut Preferences| {
            p.save_endpoint(Some(old.clone()), "备用".into(), 10809, &affected)
        };
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, b"occupied").unwrap();
        assert_eq!(store.update(edit), Err("settings_write"));
        assert_eq!(store.prefs.entries, original.entries);
        assert_eq!(load(&path).unwrap().endpoints, original.endpoints);
        fs::remove_file(tmp).unwrap();
        store.update(edit).unwrap();

        let loaded = load(&path).unwrap();
        assert_eq!(loaded.entries[0], manual);
        assert_eq!(loaded.endpoints[0].name, "备用");
        assert_eq!(loaded.endpoints[0].port, 10809);
        for item in &loaded.entries[1..] {
            assert_eq!(item.endpoint, Some(old.id));
            assert_eq!(item.port, Some(10809));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn normal_saves_and_repeat_upgrades_recheck_the_disk_version() {
        let dir = directory("newer-settings");
        let path = dir.join("preferences.json");
        let original = path.with_extension("before-v3.json");
        let mut store = Store::open(Some(path.clone()));
        store
            .update(|p| p.save_endpoint(None, "A".into(), 10808, &[]))
            .unwrap();
        let old = store.prefs.clone();
        fs::copy(&path, &original).unwrap();
        let future = br#"{"version":4}"#;
        fs::write(&path, future).unwrap();
        for version in [old.version, 3] {
            assert_eq!(
                store.update(|p| {
                    p.version = version;
                    p.resident = !p.resident;
                    Ok(())
                }),
                Err("settings_version")
            );
            assert_eq!(store.prefs, old);
            assert_eq!(fs::read(&path).unwrap(), future);
            assert_eq!(load(&original).unwrap(), old);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_upgrade_does_not_consume_the_first_successful_snapshot() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = directory("retry-upgrade");
        let path = dir.join("preferences.json");
        let original = path.with_extension("before-v3.json");
        let mut store = Store::open(Some(path.clone()));
        store
            .update(|p| p.save_endpoint(None, "A".into(), 10808, &[]))
            .unwrap();
        let upgrade = |p: &mut Preferences| {
            p.version = 3;
            Ok(())
        };
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert_eq!(store.update(upgrade), Err("settings_write"));
        assert!(!original.exists());
        assert_eq!(load(&path).unwrap(), store.prefs);
        drop(locked);

        store
            .update(|p| p.save_endpoint(None, "B".into(), 10809, &[]))
            .unwrap();
        let prior = fs::read(&path).unwrap();
        store.update(upgrade).unwrap();
        assert_eq!(load(&path).unwrap().version, 3);
        assert_eq!(fs::read(&original).unwrap(), prior);
        assert_eq!(load(&original).unwrap().endpoints.len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reject_unconfirmed_references_stale_ports_and_removal_while_bound() {
        let mut p = Preferences::default();
        p.save_endpoint(None, "A".into(), 10808, &[]).unwrap();
        let old = p.endpoints[0].clone();
        let bound = saved("b", Some(old.id));
        p.put(bound.clone()).unwrap();
        assert_eq!(
            p.save_endpoint(Some(old.clone()), "B".into(), 1, &[]),
            Err("endpoint_changed")
        );
        assert_eq!(p.remove_endpoint(old.clone()), Err("endpoint_in_use"));
        let wrong = Saved {
            port: Some(10809),
            ..bound.clone()
        };
        assert_eq!(p.put(wrong), Err("endpoint_changed"));
        assert_eq!(p.entries, std::slice::from_ref(&bound));
        p.put(saved("b", None)).unwrap();
        p.save_endpoint(Some(old.clone()), "B".into(), 1, &[])
            .unwrap();
        assert_eq!(p.remove_endpoint(old), Err("endpoint_changed"));
        p.remove_endpoint(p.endpoints[0].clone()).unwrap();
        assert_eq!(p.put(bound), Err("endpoint_changed"));
        assert_eq!(p.entries[0], saved("b", None));
    }

    #[test]
    fn validate_endpoint_names_ports_and_references_at_input_and_load() {
        let mut p = Preferences::default();
        for name in [
            "",
            "   ",
            "x\n",
            "a\u{202e}b",
            "http://x",
            "user@host",
            &"a".repeat(33),
        ] {
            assert_eq!(
                p.save_endpoint(None, name.to_owned(), 1, &[]),
                Err("endpoint_name")
            );
        }
        assert_eq!(
            p.save_endpoint(None, "X".into(), 0, &[]),
            Err("invalid_port")
        );
        p.save_endpoint(None, "Work".into(), 65535, &[]).unwrap();
        assert_eq!(
            p.save_endpoint(None, "work".into(), 1, &[]),
            Err("endpoint_duplicate")
        );
        let valid = serde_json::to_value(&p).unwrap();
        for endpoint in [
            serde_json::json!({"id":0,"name":"Work","port":1}),
            serde_json::json!({"id":1,"name":"Work","port":65536}),
            serde_json::json!({"id":1,"name":"Work","port":1,"host":"localhost"}),
            serde_json::json!({"id":1,"name":"!","port":1}),
        ] {
            let mut invalid = valid.clone();
            invalid["endpoints"][0] = endpoint;
            assert_eq!(
                Preferences::decode(&serde_json::to_vec(&invalid).unwrap()).unwrap_err(),
                "settings_damaged"
            );
        }
        for entry in [saved("a", Some(1)), saved("b", Some(2))] {
            let mut invalid = p.clone();
            invalid.entries.push(entry);
            assert_eq!(
                Preferences::decode(&serde_json::to_vec(&invalid).unwrap()).unwrap_err(),
                "settings_damaged"
            );
        }
    }

    #[test]
    fn preferences_round_trip_without_crossing_app_boundaries() {
        let dir = directory("write");
        let path = dir.join("preferences.json");
        let mut store = Store::open(Some(path.clone()));
        assert!(store.prefs.resident && !path.exists());
        let first = Saved {
            key: "a".repeat(64),
            path: r"C:\one\Discord.exe".into(),
            port: Some(10808),
            endpoint: None,
            skydive: false,
        };
        let second = Saved {
            key: "b".repeat(64),
            path: r"C:\two\Discord.exe".into(),
            port: None,
            endpoint: None,
            skydive: false,
        };
        store
            .update(|p| {
                p.put(first.clone())?;
                p.put(second.clone())
            })
            .unwrap();
        store
            .update(|p| {
                p.resident = false;
                p.put(Saved {
                    port: Some(10809),
                    ..first
                })
            })
            .unwrap();
        let loaded = load(&path).unwrap();
        assert!(!loaded.resident);
        assert_eq!(loaded.entries.len(), 2);
        assert_eq!(loaded.entries[0].port, Some(10809));
        assert_eq!(loaded.entries[1], second);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_file_is_preserved_and_future_format_is_read_only() {
        let dir = directory("damaged");
        let path = dir.join("preferences.json");
        fs::write(&path, b"broken").unwrap();
        let mut store = Store::open(Some(path.clone()));
        assert_eq!(store.warning, Some("settings_damaged"));
        assert!(store.prefs.entries.is_empty());
        store.update(|_| Ok(())).unwrap();
        assert_eq!(
            fs::read(path.with_extension(format!("{}.invalid.json", std::process::id()))).unwrap(),
            b"broken"
        );
        assert!(load(&path).unwrap().resident);
        let future = br#"{"version":4}"#;
        fs::write(&path, future).unwrap();
        let mut store = Store::open(Some(path.clone()));
        assert_eq!(store.update(|_| Ok(())), Err("settings_version"));
        assert_eq!(fs::read(path).unwrap(), future);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_stored_file_cannot_be_reused_after_replacement() {
        let dir = directory("changed");
        let path = dir.join("本机 应用.exe");
        let exe = std::env::current_exe().unwrap();
        fs::copy(&exe, &path).unwrap();
        let target = Target::file(&path).unwrap();
        assert_eq!(
            Saved::from_target(&target, Some(10808)).unwrap_err(),
            "unsupported_proxy"
        );
        let saved = Saved::from_target(&target, None).unwrap();
        assert!(saved.resolve().is_ok());
        fs::rename(&path, dir.join("old.exe")).unwrap();
        fs::copy(&exe, &path).unwrap();
        assert_eq!(saved.resolve().unwrap_err(), "saved_changed");
        fs::remove_dir_all(dir).unwrap();
    }
}
