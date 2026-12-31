use super::{schedule, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Profile {
    pub id: String,
    pub alias: String,
    pub revision: u32,
    pub tabs_enabled: bool,
    pub proxy: Proxy,
    windows: Vec<Window>,
    organizer: Option<Organizer>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Organizer {
    rules: Vec<Rule>,
    history: Vec<Entry>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: String,
    scope: String,
    host: String,
    at: u64,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    id: String,
    at: u64,
    kind: String,
    requested: u32,
    completed: u32,
    status: String,
    expires_at: Option<u64>,
}
impl Entry {
    fn valid(&self) -> bool {
        let count = match self.kind.as_str() {
            "groupTabs" | "classifyTabs" => (2..=50).contains(&self.requested),
            "discardIdle" | "closeDuplicates" => (1..=20).contains(&self.requested),
            "closeTab" | "discardTab" => self.requested == 1,
            _ => false,
        };
        let status = match self.status.as_str() {
            "done" => self.completed == self.requested,
            "failed" | "unknown" => self.completed == 0,
            "partial" | "restored" | "restorePartial" | "restoreFailed" => self.completed > 0,
            _ => false,
        };
        count
            && status
            && self.completed <= self.requested
            && valid_id(&self.id)
            && (1..=8_640_000_000_000_000).contains(&self.at)
            && self.expires_at.is_none_or(|until| {
                matches!(self.status.as_str(), "done" | "partial") && until == self.at + 600_000
            })
    }
}
fn valid_host(host: &str) -> bool {
    host.len() <= 253
        && host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-_:[]".contains(&c))
}
impl Organizer {
    fn valid(&self) -> bool {
        let mut ids = HashSet::new();
        let mut sites = HashSet::new();
        self.rules.len() <= 100
            && self.history.len() <= 50
            && self.rules.iter().all(|rule| {
                valid_id(&rule.id)
                    && ids.insert(&rule.id)
                    && !rule.host.is_empty()
                    && valid_host(&rule.host)
                    && (1..=8_640_000_000_000_000).contains(&rule.at)
                    && (rule.scope == "page" || (rule.scope == "site" && sites.insert(&rule.host)))
            })
            && self
                .history
                .iter()
                .all(|entry| entry.valid() && ids.insert(&entry.id))
    }
    fn matches(&self, tab: &Tab) -> bool {
        let site = self
            .rules
            .iter()
            .any(|r| r.scope == "site" && r.host == tab.host);
        let page = tab.page_rule_id.as_ref();
        if page.is_some_and(|id| {
            !self
                .rules
                .iter()
                .any(|r| r.scope == "page" && &r.id == id && r.host == tab.host)
        }) {
            return false;
        }
        tab.protection.as_deref()
            == match (site, page.is_some()) {
                (true, true) => Some("both"),
                (true, false) => Some("site"),
                (false, true) => Some("page"),
                _ => None,
            }
    }
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Proxy {
    pub mode: String,
    pub port: Option<u16>,
    pub control: String,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Window {
    id: u32,
    focused: bool,
    tabs: Vec<Tab>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Tab {
    id: u32,
    title: String,
    host: String,
    active: bool,
    pinned: bool,
    audible: bool,
    discarded: bool,
    loading: bool,
    grouped: bool,
    can_discard: bool,
    can_close: bool,
    // These are optional for peers from the first preview. No address
    // or stable digest leaves the extension, even for exact matches.
    last_accessed: Option<u64>,
    duplicate_of: Option<u32>,
    protection: Option<String>,
    page_rule_id: Option<String>,
}

impl Window {
    fn valid_duplicates(&self) -> bool {
        let mut groups = HashMap::new();
        for t in &self.tabs {
            if let Some(id) = t.duplicate_of {
                if t.host.is_empty() || id > t.id {
                    return false;
                }
                let (host, leader, count) = groups.entry(id).or_insert((&t.host, false, 0usize));
                if *host != &t.host {
                    return false;
                }
                *leader |= id == t.id;
                *count += 1;
            }
        }
        groups
            .values()
            .all(|(_, leader, count)| *leader && *count >= 2)
    }
}

fn label(value: &str) -> bool {
    value.trim()==value && (1..=24).contains(&value.chars().count())
        && !value.chars().any(|c| c.is_control() || matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
fn valid_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            14 => c == b'4',
            19 => matches!(c, b'8' | b'9' | b'a' | b'b'),
            _ => c.is_ascii_hexdigit() && !c.is_ascii_uppercase(),
        })
}
impl Profile {
    pub(super) fn valid(&self) -> bool {
        let proxy = &self.proxy;
        if !valid_id(&self.id)
            || !label(&self.alias)
            || self.revision == 0
            || !matches!(
                proxy.control.as_str(),
                "ours" | "available" | "other" | "policy"
            )
            || !matches!(
                (proxy.mode.as_str(), proxy.port),
                ("local", Some(1..)) | ("direct" | "external" | "system", None)
            )
            || self
                .organizer
                .as_ref()
                .is_some_and(|o| !self.tabs_enabled || !o.valid())
            || self.windows.len() > 32
            || self.windows.iter().map(|w| w.tabs.len()).sum::<usize>() > 500
        {
            return false;
        }
        let mut windows = HashSet::new();
        let mut tabs = HashSet::new();
        self.windows.iter().all(|w| {
            w.id <= i32::MAX as u32
                && windows.insert(w.id)
                && (self.tabs_enabled || w.tabs.is_empty())
                && w.valid_duplicates()
                && w.tabs.iter().all(|t| {
                    t.id <= i32::MAX as u32
                        && tabs.insert(t.id)
                        && t.last_accessed
                            .is_none_or(|at| (1..=8_640_000_000_000_000).contains(&at))
                        && t.title.chars().count() <= 120
                        && valid_host(&t.host)
                        && self.organizer.as_ref().map_or_else(
                            || t.protection.is_none() && t.page_rule_id.is_none(),
                            |o| o.matches(t),
                        )
                })
        })
    }
    pub(super) fn successor(&self, next: &Self) -> bool {
        self.id == next.id
            && self.alias == next.alias
            && self.tabs_enabled == next.tabs_enabled
            && (next.revision > self.revision || self == next)
    }
    pub(super) fn can_schedule(&self, window_id: u32) -> bool {
        self.tabs_enabled
            && self.organizer.is_some()
            && self.windows.iter().any(|w| w.id == window_id)
    }
    pub(super) fn scheduled_actions(&self, options: schedule::Options, now: u64) -> Vec<Action> {
        let mut actions = Vec::new();
        if !self.can_schedule(options.window_id) {
            return actions;
        }
        let Some(window) = self.windows.iter().find(|w| w.id == options.window_id) else {
            return actions;
        };
        let mut action = Action::refresh(options.session, self.revision);
        action.window_id = Some(window.id);
        let eligible = |tab: &Tab| {
            tab.can_discard
                && !tab.active
                && !tab.grouped
                && !tab.pinned
                && !tab.audible
                && !tab.loading
                && !tab.discarded
                && !tab.host.is_empty()
                && tab.protection.is_none()
        };
        let idle = |tab: &Tab, age: u64| {
            tab.last_accessed
                .is_some_and(|at| at > 0 && at <= now.saturating_sub(age))
        };
        // duplicateOf identifies a full-URL set within this window. Its lowest
        // tab ID is just a label, never evidence of which page is newer.
        if options.duplicates {
            for leader in window.tabs.iter().filter(|t| t.duplicate_of == Some(t.id)) {
                let members = window
                    .tabs
                    .iter()
                    .filter(|t| t.duplicate_of == Some(leader.id));
                let keeper = members.clone().find(|t| t.active).or_else(|| {
                    if members.clone().any(|t| !idle(t, 0)) {
                        return None;
                    }
                    members.clone().max_by_key(|t| t.last_accessed)
                });
                let Some(keeper) = keeper.filter(|t| !t.loading && !t.discarded) else {
                    continue;
                };
                let copies: Vec<_> = members
                    .filter(|tab| {
                        tab.id != keeper.id
                            && eligible(tab)
                            && tab.can_close
                            && idle(tab, schedule::DAY)
                            && (keeper.active || tab.last_accessed < keeper.last_accessed)
                    })
                    .take(schedule::LIMIT)
                    .map(|t| t.id)
                    .collect();
                if !copies.is_empty() {
                    actions.push(Action {
                        kind: "closeDuplicates".into(),
                        tab_ids: copies,
                        keep_tab_id: Some(keeper.id),
                        ..action.clone()
                    });
                    break;
                }
            }
        }
        // Like the manual organizer, reserve all duplicate sets, including
        // unselected copies and keepers, from both grouping and discarding.
        let mut sites: HashMap<&str, Vec<u32>> = HashMap::new();
        let mut idle_ids = Vec::new();
        let mut host = None;
        for tab in window
            .tabs
            .iter()
            .filter(|t| eligible(t) && t.duplicate_of.is_none())
        {
            if options
                .idle_minutes
                .is_some_and(|minutes| idle(tab, u64::from(minutes) * 60_000))
            {
                if idle_ids.len() < schedule::LIMIT {
                    idle_ids.push(tab.id);
                }
            } else if options.group {
                let ids = sites.entry(&tab.host).or_default();
                ids.push(tab.id);
                if ids.len() == 2 && host.is_none() {
                    host = Some(&tab.host);
                }
            }
        }
        if !idle_ids.is_empty() {
            actions.push(Action {
                kind: "discardIdle".into(),
                idle_minutes: options.idle_minutes,
                tab_ids: idle_ids,
                ..action.clone()
            });
        }
        if let Some(host) = host {
            action.kind = "classifyTabs".into();
            action.tab_ids = sites.remove(host.as_str()).unwrap_or_default();
            action.tab_ids.truncate(schedule::LIMIT);
            action.name = Some(if host.len() <= 24 {
                host.clone()
            } else {
                format!("{}…", &host[..23])
            });
            actions.push(action);
        }
        actions
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Message {
    Snapshot {
        request: Option<u32>,
        profile: Profile,
    },
    Result {
        request: u32,
        ok: bool,
        error: Option<String>,
    },
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Action {
    #[serde(skip_serializing)]
    pub(super) session: u32,
    pub(super) revision: u32,
    pub(super) kind: String,
    pub(super) window_id: Option<u32>,
    target_window_id: Option<u32>,
    #[serde(default)]
    tab_ids: Vec<u32>,
    name: Option<String>,
    keep_tab_id: Option<u32>,
    idle_minutes: Option<u32>,
    entry_id: Option<String>,
    pub(super) mode: Option<String>,
    pub(super) port: Option<u16>,
}
pub(super) fn idle_threshold(minutes: u32) -> bool {
    matches!(minutes, 30 | 60 | 120 | 360 | 720 | 1440 | 4320 | 10080)
}
impl Action {
    pub(super) fn refresh(session: u32, revision: u32) -> Self {
        Self {
            session,
            revision,
            kind: "refresh".into(),
            window_id: None,
            target_window_id: None,
            tab_ids: Vec::new(),
            name: None,
            keep_tab_id: None,
            idle_minutes: None,
            entry_id: None,
            mode: None,
            port: None,
        }
    }
    pub(super) fn count(&self) -> usize {
        self.tab_ids.len()
    }
    pub(super) fn contains(&self, action: &Self) -> bool {
        self.session == action.session
            && self.revision == action.revision
            && self.window_id == action.window_id
            && self.kind == action.kind
            && self.keep_tab_id == action.keep_tab_id
            && self.idle_minutes == action.idle_minutes
            && !action.tab_ids.is_empty()
            && action.tab_ids.iter().all(|id| self.tab_ids.contains(id))
    }
    pub(super) fn validate(&self, p: &Profile) -> Result<()> {
        if self.tab_ids.len() > 50 || self.name.as_ref().is_some_and(|n| !label(n)) {
            return Err("invalid");
        }
        if self.revision != p.revision && !matches!(self.kind.as_str(), "refresh" | "disconnect") {
            return Err("stale");
        }
        let kind = self.kind.as_str();
        if matches!(
            kind,
            "protectPage" | "protectSite" | "removeRule" | "clearHistory" | "restore"
        ) {
            return self.validate_organizer(p);
        }
        if self.entry_id.is_some() {
            return Err("invalid");
        }
        match self.kind.as_str() {
            "refresh" | "disconnect" | "newWindow" => return Ok(()),
            "setProxy" => {
                if !matches!(p.proxy.control.as_str(), "available" | "ours") {
                    return Err("blocked");
                }
                return match (self.mode.as_deref(), self.port) {
                    (Some("local"), Some(1..)) | (Some("direct"), None) => Ok(()),
                    (Some("release"), None) if p.proxy.control == "ours" => Ok(()),
                    _ => Err("invalid"),
                };
            }
            _ => {}
        }
        let source = p
            .windows
            .iter()
            .find(|w| Some(w.id) == self.window_id)
            .ok_or("stale")?;
        if self.kind == "focusWindow" {
            return Ok(());
        }
        if !p.tabs_enabled {
            return Err("blocked");
        }
        let group = matches!(kind, "groupTabs" | "classifyTabs");
        let count = self.tab_ids.len();
        let size_ok = match kind {
            "closeDuplicates" | "discardIdle" => (1..=20).contains(&count),
            _ if group => (2..=50).contains(&count),
            _ => count == 1,
        };
        if !size_ok
            || self.tab_ids.iter().collect::<HashSet<_>>().len() != count
            || (group && self.name.is_none())
            || (kind == "closeDuplicates") != self.keep_tab_id.is_some()
            || (kind == "discardIdle") != self.idle_minutes.is_some()
        {
            return Err("invalid");
        }
        let oldest = if let Some(minutes) = self.idle_minutes {
            if !idle_threshold(minutes) {
                return Err("invalid");
            }
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| "unavailable")?;
            (now.as_millis() as u64).saturating_sub(u64::from(minutes) * 60_000)
        } else {
            0
        };
        let duplicate = if let Some(id) = self.keep_tab_id {
            let keep = source.tabs.iter().find(|t| t.id == id).ok_or("stale")?;
            if keep.loading
                || keep.duplicate_of.is_none()
                || self.tab_ids.contains(&id)
                || source.tabs.len() <= count
            {
                return Err("protected");
            }
            keep.duplicate_of
        } else {
            None
        };
        let mut site = None;
        for id in &self.tab_ids {
            let tab = source.tabs.iter().find(|t| t.id == *id).ok_or("stale")?;
            if tab.protection.is_some()
                && (group
                    || matches!(
                        kind,
                        "closeTab" | "discardTab" | "closeDuplicates" | "discardIdle"
                    ))
            {
                return Err("protected");
            }
            let safe = !tab.host.is_empty()
                && !tab.loading
                && !tab.pinned
                && !tab.audible
                && !tab.discarded;
            let candidate = safe && !tab.active && !tab.grouped;
            let allowed = match kind {
                "classifyTabs" => candidate && *site.get_or_insert(&tab.host) == &tab.host,
                "closeDuplicates" => candidate && tab.can_close && tab.duplicate_of == duplicate,
                "discardIdle" => {
                    candidate
                        && tab.can_discard
                        && tab.last_accessed.is_some_and(|at| at > 0 && at <= oldest)
                }
                "activateTab" => true,
                "pinTab" => !tab.grouped && !tab.pinned && !tab.host.is_empty(),
                "unpinTab" => tab.pinned && !tab.grouped && !tab.host.is_empty(),
                "discardTab" => safe && !tab.active && tab.can_discard,
                "closeTab" => safe && !tab.active && tab.can_close && source.tabs.len() > 1,
                "groupTabs" => safe && !tab.grouped,
                "moveTab" => {
                    !tab.pinned
                        && !tab.grouped
                        && !tab.host.is_empty()
                        && source.tabs.len() > 1
                        && p.windows
                            .iter()
                            .any(|w| w.id != source.id && Some(w.id) == self.target_window_id)
                }
                _ => return Err("invalid"),
            };
            if !allowed {
                return Err("protected");
            }
        }
        Ok(())
    }
    fn validate_organizer(&self, p: &Profile) -> Result<()> {
        let org = p
            .organizer
            .as_ref()
            .filter(|_| p.tabs_enabled)
            .ok_or("blocked")?;
        if self.target_window_id.is_some()
            || self.keep_tab_id.is_some()
            || self.idle_minutes.is_some()
            || self.mode.is_some()
            || self.port.is_some()
            || self.name.is_some()
        {
            return Err("invalid");
        }
        if matches!(self.kind.as_str(), "protectSite" | "protectPage") {
            if self.entry_id.is_some() || self.tab_ids.len() != 1 {
                return Err("invalid");
            }
            let tab = self.target(p).ok_or("stale")?;
            if tab.host.is_empty() || tab.loading || tab.discarded || self.has_protection(tab) {
                return Err("protected");
            }
            return if org.rules.len() < 100 {
                Ok(())
            } else {
                Err("full")
            };
        }
        if self.window_id.is_some() || !self.tab_ids.is_empty() {
            return Err("invalid");
        }
        if self.kind == "clearHistory" {
            return if self.entry_id.is_none() {
                Ok(())
            } else {
                Err("invalid")
            };
        }
        let id = self
            .entry_id
            .as_deref()
            .filter(|id| valid_id(id))
            .ok_or("invalid")?;
        if self.kind == "removeRule" {
            return if org.rules.iter().any(|r| r.id == id) {
                Ok(())
            } else {
                Err("stale")
            };
        }
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "unavailable")?
            .as_millis() as u64;
        if org
            .history
            .iter()
            .any(|e| e.id == id && e.at <= at && e.expires_at.is_some_and(|until| at < until))
        {
            Ok(())
        } else {
            Err("expired")
        }
    }
    fn target<'a>(&self, p: &'a Profile) -> Option<&'a Tab> {
        let id = *self.tab_ids.first()?;
        p.windows
            .iter()
            .find(|w| Some(w.id) == self.window_id)?
            .tabs
            .iter()
            .find(|t| t.id == id)
    }
    fn has_protection(&self, t: &Tab) -> bool {
        matches!(t.protection.as_deref(), Some("both"))
            || t.protection.as_deref()
                == Some(if self.kind == "protectSite" {
                    "site"
                } else {
                    "page"
                })
    }
    pub(super) fn verified(&self, p: &Profile) -> bool {
        match self.kind.as_str() {
            "protectSite" | "protectPage" => {
                return self.target(p).is_some_and(|t| self.has_protection(t))
            }
            "removeRule" => {
                return p.organizer.as_ref().is_some_and(|o| {
                    !o.rules
                        .iter()
                        .any(|r| Some(&r.id) == self.entry_id.as_ref())
                })
            }
            "restore" => {
                return p.organizer.as_ref().is_some_and(|o| {
                    o.history.iter().any(|e| {
                        Some(&e.id) == self.entry_id.as_ref()
                            && e.status == "restored"
                            && e.expires_at.is_none()
                    })
                })
            }
            "clearHistory" => return p.organizer.as_ref().is_some_and(|o| o.history.is_empty()),
            _ => {}
        }
        if matches!(
            self.kind.as_str(),
            "classifyTabs" | "discardIdle" | "closeDuplicates"
        ) {
            let Some(window) = p.windows.iter().find(|w| Some(w.id) == self.window_id) else {
                return false;
            };
            if self.kind == "closeDuplicates" {
                return window.tabs.iter().any(|t| Some(t.id) == self.keep_tab_id)
                    && !p
                        .windows
                        .iter()
                        .flat_map(|w| &w.tabs)
                        .any(|t| self.tab_ids.contains(&t.id));
            }
            return self.tab_ids.iter().all(|id| {
                window.tabs.iter().any(|t| {
                    t.id == *id
                        && if self.kind == "classifyTabs" {
                            t.grouped
                        } else {
                            t.discarded
                        }
                })
            });
        }
        if self.kind != "setProxy" {
            return true;
        }
        match self.mode.as_deref() {
            Some("release") => p.proxy.control != "ours",
            Some(mode) => {
                p.proxy.control == "ours" && p.proxy.mode == mode && p.proxy.port == self.port
            }
            None => false,
        }
    }
}

pub(super) fn outcome(ok: bool, error: Option<&str>) -> Result<()> {
    match (ok, error) {
        (true, None) => Ok(()),
        (false, Some("blocked")) => Err("blocked"),
        (false, Some("stale")) => Err("stale"),
        (false, Some("protected")) => Err("protected"),
        (false, Some("invalid")) => Err("invalid"),
        (false, Some("verify")) => Err("verify"),
        (false, Some("partial")) => Err("partial"),
        (false, Some("expired")) => Err("expired"),
        (false, Some("storage")) => Err("storage"),
        (false, Some("full")) => Err("full"),
        (false, Some("unavailable")) => Err("unavailable"),
        _ => Err("failed"),
    }
}
