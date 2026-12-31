//! A saved key identifies a preference and its groups. A freshly verified
//! executable binding identifies one launch, stop or monitoring interval.
//! No directory enumeration, file hashing or writes on preferences load.
use super::*;
use crate::{codex, discord, t3, target::pick_exe};
use lapra_core::Capability;
use sha2::{Digest, Sha256};
use std::time::Instant;
use tauri::WebviewWindow;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Family {
    Codex,
    Discord,
    T3,
}

impl Family {
    // Classification alone never grants a launch capability. The native
    // adapter must independently recognize the actual current installation.
    fn classify(path: &Path) -> Option<Self> {
        if codex::build(path).is_some() {
            Some(Self::Codex)
        } else if discord::build(path).is_some() {
            Some(Self::Discord)
        } else if t3::matches_install(path).unwrap_or(false) {
            Some(Self::T3)
        } else {
            None
        }
    }

    fn installed(self) -> Result<PathBuf> {
        match self {
            Self::Codex => codex::installed(),
            Self::Discord => discord::installed(),
            Self::T3 => t3::installed(),
        }
    }

    fn capability(self) -> Capability {
        match self {
            Self::Codex => Capability::CodexDesktop,
            Self::Discord => Capability::DiscordStable,
            Self::T3 => Capability::T3Code,
        }
    }

    fn accepts(self, previous: &Path, current: &Path) -> bool {
        match self {
            Self::Codex => {
                let root = |path: &Path| path.ancestors().nth(3).map(Path::to_owned);
                let same_root = root(previous)
                    .zip(root(current))
                    .is_some_and(|(a, b)| same_path(&a, &b).unwrap_or(false));
                same_root
                    && codex::build(previous)
                        .zip(codex::build(current))
                        .is_some_and(|(a, b)| b >= a)
            }
            Self::Discord => discord::build(previous)
                .zip(discord::build(current))
                .is_some_and(|(a, b)| b >= a),
            Self::T3 => same_path(previous, current).unwrap_or(false),
        }
    }
}

fn single(entries: &[Saved], family: Family) -> Result<Option<&Saved>> {
    let mut matches = entries
        .iter()
        .filter(|e| Family::classify(Path::new(&e.path)) == Some(family));
    let first = matches.next();
    if matches.next().is_some() {
        return Err("upgrade_conflict");
    }
    Ok(first)
}

pub(crate) fn tracks_updates(path: &Path) -> bool {
    Family::classify(path).is_some()
}

pub(crate) fn associate(target: &mut Target, entries: &[Saved]) -> Result<()> {
    let Some(family) = Family::classify(&target.path) else {
        return Ok(());
    };
    if target.capability == family.capability() {
        if let Some(saved) = single(entries, family)? {
            if !family.accepts(Path::new(&saved.path), &target.path) {
                return Err("relink_incompatible");
            }
            target.preference = Some(saved.key.clone());
        }
    }
    Ok(())
}

pub(crate) fn saved_t3(entries: &[Saved]) -> Result<Option<Target>> {
    single(entries, Family::T3)?.map(Saved::resolve).transpose()
}

impl Saved {
    // Display hints only. Operations must resolve and reverify the actual image.
    pub(super) fn controls(&self) -> (bool, bool) {
        match self.family() {
            Some(Family::Discord | Family::T3) => (true, true),
            Some(Family::Codex) => (true, false),
            None => (false, false),
        }
    }

    fn family(&self) -> Option<Family> {
        Family::classify(Path::new(&self.path))
    }

    fn detected_path(&self, family: Family) -> Result<PathBuf> {
        match family {
            // A per-machine T3 install can coexist with a per-user one.
            // Crossing locations always requires an explicit file selection.
            Family::T3 => Ok(self.path.clone().into()),
            _ => family.installed(),
        }
    }

    pub(super) fn same_family(&self, other: &Saved) -> bool {
        self.family().is_some_and(|f| other.family() == Some(f))
    }

    pub(crate) fn unambiguous(&self, entries: &[Saved]) -> Result<()> {
        if let Some(family) = self.family() {
            single(entries, family)?;
        }
        Ok(())
    }

    fn checked(&self, family: Family, path: &Path, automatic: bool) -> Result<Target> {
        let mut target = Target::file(path).map_err(|_| "relink_incompatible")?;
        if target.capability != family.capability()
            || Family::classify(&target.path) != Some(family)
            || (automatic && !family.accepts(Path::new(&self.path), &target.path))
        {
            return Err("relink_incompatible");
        }
        if self.skydive {
            validate_skydive(&target)?;
        }
        plan_route(target.capability, false, self.port)?;
        target.preference = Some(self.key.clone());
        Ok(target)
    }

    pub(crate) fn resolve(&self) -> Result<Target> {
        if let Some(family) = self.family() {
            return self.checked(family, &self.detected_path(family)?, true);
        }
        let target = Target::file(Path::new(&self.path)).map_err(|_| "saved_changed")?;
        if target.binding().as_deref() != Some(&self.key) {
            return Err("saved_changed");
        }
        if self.skydive {
            validate_skydive(&target)?;
        }
        plan_route(target.capability, false, self.port).map_err(|_| "saved_changed")?;
        Ok(target)
    }

    // Full publisher checks happen once on an explicit refresh/recording,
    // never on the five-second polling path.
    pub(crate) fn watch(&self) -> Result<Watch> {
        if self.family().is_some() {
            let target = self.resolve()?;
            return Ok(Watch {
                physical: target.binding().ok_or("saved_changed")?,
                path: target.path,
            });
        }
        Ok(Watch {
            path: self.path.clone().into(),
            physical: self.key.clone(),
        })
    }
}

#[derive(Clone)]
pub(crate) struct Watch {
    path: PathBuf,
    physical: String,
}
impl Watch {
    pub(crate) fn current(&self) -> Result<PathBuf> {
        let path = self.verify()?;
        let now = match Family::classify(&path) {
            Some(Family::Codex) => codex::registered_image()?,
            Some(Family::Discord) => discord::installed()?,
            _ => return Ok(path),
        };
        if !same_path(&now, &path)? {
            return Err("saved_changed");
        }
        Ok(path)
    }

    pub(crate) fn verify(&self) -> Result<PathBuf> {
        Target::watched(&self.path, &self.physical)
    }
}

#[derive(Serialize)]
pub(crate) struct Relink {
    path: String,
    binding: String,
}

struct Checked {
    path: String,
    digest: [u8; 32],
}

pub(crate) struct PendingRelink {
    binding: String,
    checked: Checked,
    created: Instant,
}

fn remember(session: &mut launch::Session, checked: Checked) -> Result<Relink> {
    // The same file and preferences can be reviewed several times. Give each
    // confirmation its own identity and retain the original digest natively.
    let serial = session
        .relink_serial
        .checked_add(1)
        .ok_or("saved_changed")?;
    session.relink_serial = serial;
    let binding = Sha256::new()
        .chain_update(serial.to_le_bytes())
        .chain_update(checked.digest)
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let path = checked.path.clone();
    session.relink = Some(PendingRelink {
        binding: binding.clone(),
        checked,
        created: Instant::now(),
    });
    Ok(Relink { path, binding })
}

fn snapshot(window: &WebviewWindow) -> Result<Preferences> {
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
        return Err("hidden");
    }
    let state = window.state::<State>();
    let store = state.lock().map_err(|_| "settings_unavailable")?;
    if let Some(reason) = store.warning {
        return Err(reason);
    }
    Ok(store.prefs.clone())
}

fn source<'a>(prefs: &'a Preferences, key: &str) -> Result<(&'a Saved, Family)> {
    let saved = prefs
        .entries
        .iter()
        .find(|e| e.key == key)
        .ok_or("saved_changed")?;
    let family = saved.family().ok_or("relink_unsupported")?;
    saved.unambiguous(&prefs.entries)?;
    Ok((saved, family))
}

fn preview(prefs: &Preferences, saved: &Saved, family: Family, path: &Path) -> Result<Checked> {
    let target = saved.checked(family, path, false)?;
    if family == Family::Codex {
        codex::preflight()?;
    }
    let physical = target.binding().ok_or("relink_incompatible")?;
    let bytes = serde_json::to_vec(&(prefs, &saved.key, physical)).map_err(|_| "settings_write")?;
    Ok(Checked {
        digest: Sha256::digest(bytes).into(),
        path: target
            .path
            .to_str()
            .ok_or("invalid_target")?
            .trim_start_matches(r"\\?\")
            .to_owned(),
    })
}

#[tauri::command]
pub(crate) async fn preview_relink(
    window: WebviewWindow,
    state: tauri::State<'_, launch::State>,
    key: String,
    manual: Option<bool>,
) -> Result<Option<Relink>> {
    let owner = window.hwnd().map_err(|_| "invalid_target")?.0 as isize;
    launch::run(state, move |session| {
        session.relink = None;
        let prefs = snapshot(&window)?;
        let (saved, family) = source(&prefs, &key)?;
        let path = if manual.unwrap_or(false) {
            let Some(path) = pick_exe(owner)? else {
                return Ok(None);
            };
            path
        } else {
            saved.detected_path(family)?
        };
        let result = preview(&prefs, saved, family, &path)?;
        remember(session, result).map(Some)
    })
    .await
}

fn apply(
    prefs: &mut Preferences,
    before: &Preferences,
    key: &str,
    selected: Checked,
    digest: [u8; 32],
) -> Result<()> {
    if selected.digest != digest || prefs != before {
        return Err("saved_changed");
    }
    let saved = prefs
        .entries
        .iter_mut()
        .find(|e| e.key == key)
        .ok_or("saved_changed")?;
    saved.path = selected.path;
    Ok(())
}

fn take_selection(session: &mut launch::Session, binding: &str) -> Result<Checked> {
    // A delayed confirmation for an older preview must not consume its successor.
    let pending = session
        .relink
        .take_if(|pending| pending.binding == binding)
        .ok_or("saved_changed")?;
    if pending.created.elapsed().as_secs() >= 120 {
        return Err("relink_expired");
    }
    Ok(pending.checked)
}

#[tauri::command]
pub(crate) async fn apply_relink(
    window: WebviewWindow,
    state: tauri::State<'_, launch::State>,
    key: String,
    binding: String,
) -> Result<View> {
    launch::run(state, move |session| {
        let original = take_selection(session, &binding)?;
        let prefs = snapshot(&window)?;
        let (saved, family) = source(&prefs, &key)?;
        // Reopen the exact native selection, never a path supplied by IPC.
        let selected = preview(&prefs, saved, family, Path::new(&original.path))?;
        if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
            return Err("hidden");
        }
        let view = change(window.app_handle(), |next| {
            apply(next, &prefs, &key, selected, original.digest)
        })?;
        session.discard_plans();
        Ok(view)
    })
    .await
}

#[cfg(test)]
mod tests;
