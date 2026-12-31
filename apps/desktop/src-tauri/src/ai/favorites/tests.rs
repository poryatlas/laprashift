mod live;

use super::*;
use crate::ai::tests::{custom, task};
use serde_json::json;
use std::fs;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "LapraShift-library-{}-{suffix}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir.join("ai-service-v1.json"))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        for file in [
            self.0.clone(),
            Library::file(&self.0),
            self.0.with_file_name("ai-efforts-v1.json"),
        ] {
            if file.exists() {
                fs::remove_file(file).unwrap();
            }
        }
        fs::remove_dir(self.0.parent().unwrap()).unwrap();
    }
}

#[test]
fn one_off_model_uses_only_an_exact_saved_destination_and_keeps_v1_unchanged() {
    let dir = Fixture::new();
    let path = dir.0.as_path();
    Preferences::default()
        .apply(path, 1, Some(custom()), "")
        .unwrap();
    let original = fs::read(path).unwrap();
    let prefs = Preferences::read(path).unwrap();
    let mut library = Library::read(path).unwrap();
    let mut r = task("tabs", json!([]));
    r.config.proxy_port = Some(10808);
    r.config.api = "responses".into();
    r.revision = Some(prefs.revision);
    assert_eq!(authorize(path, &mut prefs.clone(), &r), Err("stale"));
    library.update(&prefs, 1, r.config.clone(), false).unwrap();
    write_record(&Library::file(path), &library).unwrap();
    let state = prefs.clone().status().with_library(path);
    assert!(!state.library_unavailable && state.favorites == [r.config.clone()]);
    r.library_revision = state.library_revision;
    let mut selected = prefs.clone();
    authorize(path, &mut selected, &r).unwrap();
    assert!(selected.current.as_ref() == Some(&r.config));
    assert_eq!(fs::read(path).unwrap(), original);
    assert!(Preferences::read(path).unwrap().current == Some(custom()));
    for (key, value) in [
        ("baseUrl", json!("https://other.test")),
        ("api", json!("chat")),
        ("model", json!("other")),
        ("proxyPort", json!(null)),
        ("auth", json!("bearer")),
    ] {
        let mut changed = serde_json::to_value(&r.config).unwrap();
        changed[key] = value;
        let saved = r.config.clone();
        r.config = serde_json::from_value(changed).unwrap();
        assert_eq!(authorize(path, &mut prefs.clone(), &r), Err("stale"));
        r.config = saved;
    }
    r.key = "not-allowed".into();
    assert_eq!(authorize(path, &mut prefs.clone(), &r), Err("stale"));
    r.key.clear();
    let mut rules = prefs.clone();
    rules.current = None;
    assert_eq!(authorize(path, &mut rules, &r), Err("stale"));
    library
        .update(&prefs, library.revision, r.config.clone(), true)
        .unwrap();
    write_record(&Library::file(path), &library).unwrap();
    assert_eq!(authorize(path, &mut prefs.clone(), &r), Err("stale"));
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn saved_addresses_are_bounded_and_contain_neither_keys_nor_credential_handles() {
    let mut prefs = Preferences::default();
    let dir = Fixture::new();
    let mut library = Library::read(&dir.0).unwrap();
    let mut c = custom();
    c.auth = "bearer".into();
    c.model.clear();
    assert_eq!(
        library.update(&prefs, 1, c.clone(), false),
        Err("missing_key")
    );
    prefs.credentials.insert(c.base_url.clone(), 1);
    library.update(&prefs, 1, c.clone(), false).unwrap();
    assert_eq!(library.update(&prefs, 1, c.clone(), false), Err("stale"));
    library.update(&prefs, 2, c.clone(), false).unwrap();
    assert_eq!(library.items.len(), 1);
    for i in 1..MAX_ITEMS {
        c.model = format!("model-{i}");
        library
            .update(&prefs, library.revision, c.clone(), false)
            .unwrap();
    }
    assert_eq!(
        library.update(&prefs, library.revision, custom(), false),
        Err("library_full")
    );
    let file = Library::file(&dir.0);
    write_record(&file, &library).unwrap();
    assert_eq!(Library::read(&dir.0).unwrap().items.len(), MAX_ITEMS);
    let bytes = fs::read_to_string(file).unwrap();
    assert!(!bytes.contains("credentials") && !bytes.contains("key"));
    prefs.credentials.clear();
    library.update(&prefs, library.revision, c, true).unwrap();
    assert!(!dir.0.exists());
}

#[test]
fn damaged_library_does_not_block_the_default_or_enable_an_override() {
    let dir = Fixture::new();
    let prefs = Preferences {
        current: Some(custom()),
        ..Preferences::default()
    };
    fs::write(Library::file(&dir.0), b"broken").unwrap();
    let status = prefs.clone().status().with_library(&dir.0);
    assert!(
        status.library_unavailable
            && status.library_revision.is_none()
            && status.favorites.is_empty()
    );
    let mut request = task("tabs", json!([]));
    request.revision = Some(prefs.revision);
    authorize(&dir.0, &mut prefs.clone(), &request).unwrap();
    request.config.model = "unknown".into();
    assert_eq!(
        authorize(&dir.0, &mut prefs.clone(), &request),
        Err("stale")
    );
}

#[test]
fn matching_pi_model_at_another_path_needs_a_new_approval() {
    let dir = Fixture::new();
    let mut library = Library::read(&dir.0).unwrap();
    let pi = Config {
        source: "pi".into(),
        auth: "pi".into(),
        provider: "test".into(),
        ..custom()
    };
    let mut prefs = Preferences::default();
    assert_eq!(library.update(&prefs, 1, pi.clone(), false), Err("stale"));
    prefs.approved_pi = Some("one.exe".into());
    library.update(&prefs, 1, pi.clone(), false).unwrap();
    assert_eq!(library.inactive(None), [0]);
    assert_eq!(library.inactive(Some(Path::new("two.exe"))), [0]);
    prefs.approved_pi = Some("two.exe".into());
    library.update(&prefs, 2, pi, false).unwrap();
    assert_eq!(library.items.len(), 1);
    assert!(library.inactive(Some(Path::new("two.exe"))).is_empty());
    assert_eq!(library.inactive(Some(Path::new("one.exe"))), [0]);
}
