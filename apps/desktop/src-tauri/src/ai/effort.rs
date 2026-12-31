//! Overrides live outside the versioned connection file. A downgrade ignores
//! this sidecar. Provider hints are short-lived and never contain API keys.
use super::*;

#[cfg(test)]
mod tests;

const MAX_RULES: usize = 64;

pub(super) fn valid_level(level: &str) -> bool {
    (1..=32).contains(&level.len())
        && level.as_bytes()[0].is_ascii_lowercase()
        && level
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

pub(super) fn builtin(config: &Config, value: &str) -> bool {
    if config.source != "custom"
        || !matches!(
            config.base_url.as_str(),
            "https://api.openai.com/v1" | "https://api.openai.com:443/v1"
        )
        || config.model.contains('/')
    {
        return false;
    }
    let exact = format!("{}/{}", config.model, config.api);
    include_str!("../../../src/ai-effort.txt")
        .lines()
        .any(|line| {
            let mut words = line.split_whitespace();
            words
                .next()
                .is_some_and(|key| key == config.model || key == exact)
                && words.any(|v| v == value)
        })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    config: Config,
    mode: String,
    levels: Vec<String>,
}

impl Rule {
    fn validate(&self) -> Result<()> {
        self.config.validate(false)?;
        if self.config.source != "custom"
            || !matches!(self.mode.as_str(), "manual" | "disabled")
            || (self.mode == "manual") == self.levels.is_empty()
            || self.levels.len() > 16
            || self
                .levels
                .iter()
                .enumerate()
                .any(|(i, v)| !valid_level(v) || self.levels[..i].contains(v))
        {
            return Err("invalid");
        }
        Ok(())
    }
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Info {
    effort_revision: Option<u64>,
    effort_rules: Vec<Rule>,
    effort_unavailable: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    revision: u64,
    items: Vec<Rule>,
}
impl Rules {
    fn file(path: &Path) -> PathBuf {
        path.with_file_name("ai-efforts-v1.json")
    }
    fn read(path: &Path) -> Result<Self> {
        let file = match std::fs::File::open(Self::file(path)) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    revision: 1,
                    items: vec![],
                })
            }
            Err(_) => return Err(STORAGE),
        };
        let mut bytes = vec![];
        file.take(65537)
            .read_to_end(&mut bytes)
            .map_err(|_| STORAGE)?;
        if bytes.len() > 65536 {
            return Err(STORAGE);
        }
        let rules: Self = serde_json::from_slice(&bytes).map_err(|_| STORAGE)?;
        if !(1..9_007_199_254_740_991).contains(&rules.revision)
            || rules.items.len() > MAX_RULES
            || rules.items.iter().enumerate().any(|(i, r)| {
                r.validate().is_err() || rules.items[..i].iter().any(|prev| prev.config == r.config)
            })
        {
            return Err(STORAGE);
        }
        Ok(rules)
    }

    fn update(&mut self, revision: u64, rule: Rule) -> Result<()> {
        if self.revision != revision || revision >= 9_007_199_254_740_990 {
            return Err("stale");
        }
        let index = self.items.iter().position(|r| r.config == rule.config);
        if rule.mode == "auto" {
            rule.config.validate(false)?;
            if rule.config.source != "custom" || !rule.levels.is_empty() {
                return Err("invalid");
            }
            if let Some(i) = index {
                self.items.remove(i);
            }
        } else {
            rule.validate()?;
            if let Some(i) = index {
                self.items[i] = rule;
            } else if self.items.len() < MAX_RULES {
                self.items.push(rule);
            } else {
                return Err("effort_full");
            }
        }
        self.revision += 1;
        Ok(())
    }
}
impl Info {
    pub(super) fn load(file: &Path) -> Self {
        match Rules::read(file) {
            Ok(rules) => Self {
                effort_revision: Some(rules.revision),
                effort_rules: rules.items,
                effort_unavailable: false,
            },
            Err(_) => Self {
                effort_unavailable: true,
                ..Self::default()
            },
        }
    }
}

#[tauri::command]
pub(crate) fn ai_effort_save(
    window: WebviewWindow,
    revision: u64,
    effort_revision: u64,
    config: Config,
    mode: String,
    levels: Vec<String>,
) -> Result<Status> {
    if !visible(&window) {
        return Err("hidden");
    }
    let service = window.state::<Service>();
    let guard = service.job.lock().map_err(|_| "busy")?;
    if guard.is_some() {
        return Err("busy");
    }
    let file = path(&service)?;
    let prefs = Preferences::read(file)?;
    prefs.check(revision)?;
    save(file, prefs, effort_revision, config, mode, levels)
}
pub(super) fn save(
    file: &Path,
    prefs: Preferences,
    effort_revision: u64,
    config: Config,
    mode: String,
    levels: Vec<String>,
) -> Result<Status> {
    let mut rules = Rules::read(file)?;
    rules.update(
        effort_revision,
        Rule {
            config,
            mode,
            levels,
        },
    )?;
    if serde_json::to_vec(&rules).map_err(|_| STORAGE)?.len() > 65536 {
        return Err("effort_full");
    }
    write_record(&Rules::file(file), &rules)?;
    Ok(prefs.status().with_library(file))
}

// Keep only explicit, bounded per-model data from the latest listing.
// A boolean "reasoning" flag alone says nothing about the supported levels.
#[derive(Default)]
pub(super) struct Discovery {
    receiver: Option<Config>,
    by_model: BTreeMap<String, Vec<String>>,
}
fn levels(row: &Value) -> Option<Vec<String>> {
    let names: Vec<_> = if let Some(items) = row
        .get("supported_reasoning_efforts")
        .or_else(|| row.get("reasoning_efforts"))
    {
        let items = items.as_array()?;
        if items.len() > 16 {
            return None;
        }
        items
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()?
    } else {
        let obj = row["capabilities"]["effort"].as_object()?;
        if obj.get("supported") == Some(&Value::Bool(false)) {
            return Some(vec![]);
        }
        if obj.len() > 17 {
            return None;
        }
        let mut names: Vec<_> = obj
            .iter()
            .filter_map(|(k, v)| (k != "supported" && v["supported"] == true).then_some(k.as_str()))
            .collect();
        if names.is_empty() {
            return None;
        }
        let order = [
            "off", "none", "minimal", "low", "medium", "high", "xhigh", "max",
        ];
        names.sort_by_key(|name| order.iter().position(|v| v == name).unwrap_or(order.len()));
        names
    };
    if names.len() > 16 || names.iter().any(|v| !valid_level(v)) {
        return None;
    }
    let mut unique = vec![];
    for level in names {
        if !unique.iter().any(|v| v == level) {
            unique.push(level.to_owned());
        }
    }
    Some(unique)
}
impl Discovery {
    pub(super) fn from_list(config: &Config, reply: &Value) -> Self {
        let mut result = Self {
            receiver: Some(config.clone()),
            by_model: BTreeMap::new(),
        };
        let Some(rows) = reply["data"].as_array() else {
            return result;
        };
        for row in rows {
            let Some(id) = row["id"].as_str().filter(|id| identifier(id)) else {
                continue;
            };
            if let Some(values) = levels(row) {
                result.by_model.insert(id.to_owned(), values);
                if result.by_model.len() > 5000 {
                    break;
                }
            }
        }
        result
    }
    pub(super) fn listing(&self, models: Value) -> Value {
        if self.by_model.is_empty() {
            return models;
        }
        let rows: Vec<_> = self
            .by_model
            .iter()
            .map(|(model, levels)| serde_json::json!({"model":model,"levels":levels}))
            .collect();
        serde_json::json!({"models":models,"efforts":rows})
    }
    fn get(&self, c: &Config) -> Option<&Vec<String>> {
        let receiver = self.receiver.as_ref()?;
        if receiver.base_url != c.base_url
            || receiver.provider != c.provider
            || receiver.source != c.source
            || receiver.api != c.api
            || receiver.auth != c.auth
            || receiver.proxy_port != c.proxy_port
        {
            return None;
        }
        self.by_model.get(&c.model)
    }
    pub(super) fn prepare(&self, file: &Path, r: &mut Exchange) -> Result<()> {
        r.approved_effort = false;
        let Some(level) = r.effort.as_ref() else {
            return Ok(());
        };
        if !valid_level(level) || r.task == "models" {
            return Err("invalid");
        }
        // Pi always verifies support in the same child that issues the prompt.
        if r.config.source == "pi" {
            r.approved_effort = true;
            return Ok(());
        }
        let rules = Rules::read(file)?;
        if r.effort_revision.is_some_and(|rev| rev != rules.revision) {
            return Err("effort_changed");
        }
        let rule = rules.items.iter().find(|rule| rule.config == r.config);
        let allowed = if let Some(rule) = rule {
            r.effort_revision.is_some() && rule.mode == "manual" && rule.levels.contains(level)
        } else if !r.key.is_empty() {
            builtin(&r.config, level)
        } else if let Some(hints) = self.get(&r.config) {
            hints.contains(level)
        } else {
            builtin(&r.config, level)
        };
        if !allowed {
            return Err("effort_changed");
        }
        r.approved_effort = true;
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn ai_pi_efforts(
    window: WebviewWindow,
    ticket: String,
    revision: u64,
    library_revision: Option<u64>,
    candidate: bool,
    config: Config,
) -> Result<Vec<String>> {
    if config.source != "pi" {
        return Err("invalid");
    }
    config.validate(false)?;
    job(window, ticket, move |service, active| {
        let file = path(service)?;
        let mut prefs = Preferences::read(file)?;
        prefs.check(revision)?;
        if candidate {
            approve_candidate(service, &mut prefs, &config)?;
        } else {
            if prefs.current.is_none() {
                return Err("stale");
            }
            favorites::select_saved(file, &mut prefs, &config, library_revision)?;
        }
        let location = cli::locate(prefs.pi_exe.as_deref());
        let exe = location.exe()?;
        if prefs.approved_pi.as_deref() != Some(exe) {
            return Err("stale");
        }
        cli::thinking_levels(exe, &config, active)
    })
    .await
}
