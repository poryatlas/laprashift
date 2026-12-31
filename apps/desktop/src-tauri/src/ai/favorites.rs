//! Optional local library. Kept separate because older launchers reject
//! unknown fields in ai-service-v1.json, including inside saved configs.
use super::*;

const MAX_ITEMS: usize = 20;

#[cfg(test)]
mod tests;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Favorite {
    config: Config,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved_pi: Option<PathBuf>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Library {
    revision: u64,
    items: Vec<Favorite>,
}

impl Library {
    fn file(settings: &Path) -> PathBuf {
        settings.with_file_name("ai-library-v1.json")
    }
    fn read(settings: &Path) -> Result<Self> {
        let file = match std::fs::File::open(Self::file(settings)) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    revision: 1,
                    items: Vec::new(),
                });
            }
            _ => return Err(STORAGE),
        };
        let mut bytes = Vec::new();
        file.take(65537)
            .read_to_end(&mut bytes)
            .map_err(|_| STORAGE)?;
        if bytes.len() > 65536 {
            return Err(STORAGE);
        }
        let library: Self = serde_json::from_slice(&bytes).map_err(|_| STORAGE)?;
        if !(1..9_007_199_254_740_991).contains(&library.revision)
            || library.items.len() > MAX_ITEMS
        {
            return Err(STORAGE);
        }
        for (i, item) in library.items.iter().enumerate() {
            let c = &item.config;
            if c.validate(c.source == "custom").is_err()
                || (c.source == "pi") != item.approved_pi.is_some()
                || library.items[..i].iter().any(|other| other.config == *c)
            {
                return Err(STORAGE);
            }
        }
        Ok(library)
    }
    fn update(
        &mut self,
        prefs: &Preferences,
        revision: u64,
        config: Config,
        remove: bool,
    ) -> Result<()> {
        if revision != self.revision || revision >= 9_007_199_254_740_990 {
            return Err("stale");
        }
        let index = self.items.iter().position(|item| item.config == config);
        if remove {
            self.items.remove(index.ok_or("stale")?);
        } else {
            config.validate(config.source == "custom")?;
            if config.auth == "bearer" && !prefs.credentials.contains_key(&config.base_url) {
                return Err("missing_key");
            }
            let approved_pi = if config.source == "pi" {
                Some(prefs.approved_pi.clone().ok_or("stale")?)
            } else {
                None
            };
            let item = Favorite {
                config,
                approved_pi,
            };
            if let Some(index) = index {
                self.items[index] = item;
            } else if self.items.len() < MAX_ITEMS {
                self.items.push(item);
            } else {
                return Err("library_full");
            }
        }
        self.revision += 1;
        Ok(())
    }
}

impl Status {
    pub(super) fn with_library(mut self, file: &Path) -> Self {
        self.effort = effort::Info::load(file);
        match Library::read(file) {
            Ok(library) => {
                self.library_revision = Some(library.revision);
                if library.items.iter().any(|f| f.approved_pi.is_some()) {
                    let location = cli::locate(self.pi_exe.as_deref());
                    self.inactive_favorites = library.inactive(location.exe().ok());
                }
                self.favorites = library.items.into_iter().map(|item| item.config).collect();
            }
            Err(_) => self.library_unavailable = true,
        }
        self
    }
}

impl Library {
    fn inactive(&self, exe: Option<&Path>) -> Vec<usize> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                (item.config.source == "pi" && item.approved_pi.as_deref() != exe).then_some(index)
            })
            .collect()
    }
}

#[tauri::command]
pub(crate) fn ai_favorite(
    window: WebviewWindow,
    revision: u64,
    library_revision: u64,
    config: Config,
    remove: bool,
) -> Result<Status> {
    if !visible(&window) {
        return Err("hidden");
    }
    let service = window.state::<Service>();
    let lock = service.job.lock().map_err(|_| "busy")?;
    if lock.is_some() {
        return Err("busy");
    }
    let file = path(&service)?;
    let mut prefs = Preferences::read(file)?;
    prefs.check(revision)?;
    let mut library = Library::read(file)?;
    if !remove {
        approve_candidate(&service, &mut prefs, &config)?;
    }
    library.update(&prefs, library_revision, config, remove)?;
    write_record(&Library::file(file), &library)?;
    Ok(prefs.status().with_library(file))
}

// The caller owns a fresh, request-local copy. Never persist a temporary
// selection, use a key from the UI, or substitute a different destination.
pub(super) fn authorize(file: &Path, prefs: &mut Preferences, request: &Exchange) -> Result<()> {
    prefs.check(request.revision.ok_or("stale")?)?;
    if !request.key.is_empty() || prefs.current.is_none() {
        return Err("stale");
    }
    select_saved(file, prefs, &request.config, request.library_revision)
}

pub(super) fn select_saved(
    file: &Path,
    prefs: &mut Preferences,
    config: &Config,
    library_revision: Option<u64>,
) -> Result<()> {
    let current = prefs.current.as_ref() == Some(config);
    let Some(revision) = library_revision else {
        return if current { Ok(()) } else { Err("stale") };
    };
    let library = Library::read(file)?;
    if revision != library.revision {
        return Err("stale");
    }
    if !current {
        let item = library
            .items
            .into_iter()
            .find(|item| &item.config == config)
            .ok_or("stale")?;
        item.config.validate(false)?;
        prefs.current = Some(item.config);
        prefs.approved_pi = item.approved_pi;
    }
    Ok(())
}
