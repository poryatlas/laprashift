use super::*;
use serde_json::json;
use std::fs;

#[test]
fn changing_pi_keeps_direct_models_and_invalidates_earlier_approvals() {
    let direct = custom();
    let pi = Config {
        source: "pi".into(),
        provider: "fixture".into(),
        auth: "pi".into(),
        ..direct.clone()
    };
    let mut p = Preferences {
        current: Some(pi.clone()),
        previous: Some(direct.clone()),
        ..Preferences::default()
    };
    let original = serde_json::to_value(&p).unwrap();
    assert!(original.get("piExe").is_none());
    p.switch_pi(Some(PathBuf::from("missing.exe")));
    assert!(p.current.is_none() && p.previous == Some(direct.clone()));
    assert_eq!(p.check(1), Err("stale"));
    p.current = Some(direct.clone());
    p.previous = Some(pi);
    p.switch_pi(None);
    assert!(p.current == Some(direct) && p.previous.is_none() && p.pi_exe.is_none());
}

#[test]
#[ignore = "manual paid test, only on explicit opt-in with a trusted default Pi provider"]
fn approved_pi_acceptance() {
    assert!(std::env::var("LAPRASHIFT_TEST_LIVE_PI").is_ok_and(|v| v == "synthetic-only"));
    validate_pi_tasks(None)
}

pub(super) fn validate_pi_tasks(loopback: Option<&str>) {
    use std::time::Instant;
    let start = Instant::now();
    let info = cli::locate(None);
    let models = cli::list(info.exe().unwrap(), || true).unwrap();
    let default = models
        .iter()
        .find(|choice| choice.preferred)
        .expect("no supported default");
    let c = &default.config;
    if let Some(expected) = loopback {
        assert!(c.base_url == expected && c.provider == "fixture" && c.model == "primary")
    }
    assert!(!c.provider.to_ascii_lowercase().contains("codex"));
    println!(
        "Compatible models={}, discovery ms={}",
        models.len(),
        start.elapsed().as_millis()
    );
    let prefs = Preferences {
        current: Some(c.clone()),
        approved_pi: Some(info.exe().unwrap().to_owned()),
        ..Preferences::default()
    };
    let send = |kind: &str, input: Value| {
        let mut r = task(kind, input);
        r.revision = Some(1);
        r.config = c.clone();
        let begin = Instant::now();
        let answer = exchange(&prefs, &r, &|| true).unwrap();
        println!("{kind} ms={}", begin.elapsed().as_millis());
        serde_json::from_str::<Value>(answer.as_str().unwrap()).expect("invalid reply format")
    };
    let tabs = send(
        "tabs",
        json!([
            {"id":1,"host":"127.0.0.1","title":"Rust 所有权与借用"},
            {"id":2,"host":"127.0.0.1","title":"Rust 生命周期指南"},
            {"id":3,"host":"127.0.0.1","title":"周末咖啡食谱"}
        ]),
    );
    assert!(
        tabs.as_object().is_some_and(|o| o.len() == 1)
            && tabs["groups"].as_array().is_some_and(|g| g.len() == 1)
    );
    let group = &tabs["groups"][0];
    assert!(
        group.as_object().is_some_and(|o| o.len() == 2)
            && (group["ids"] == json!([1, 2]) || group["ids"] == json!([2, 1]))
    );
    let name = group["name"].as_str().unwrap().trim();
    assert!(
        (1..=24).contains(&name.chars().count())
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || " -_（）()".contains(c))
    );
    println!(
        "Approved synthetic group={}",
        json!({"name":name,"ids":[1,2]})
    );
    let results = send(
        "monitor",
        json!({"scope":"chrome","minutes":10,"startMiB":2048,"endMiB":2560,
        "peakMiB":2600,"processes":12,"cpuPercent":null,"samples":11,"missing":0}),
    );
    assert!(results.as_object().is_some_and(|o| o.len() == 3));
    for key in ["observations", "uncertainties", "suggestions"] {
        let lines = results[key].as_array().unwrap();
        assert!(
            (1..=4).contains(&lines.len())
                && lines
                    .iter()
                    .all(|line| line.as_str().is_some_and(|s| !s.trim().is_empty()
                        && s.chars().count() <= 300
                        && !s.contains("://")
                        && !s.chars().any(char::is_control)))
        );
    }
    println!(
        "Analysis mentions 512 MiB delta={}, mentions CPU={}",
        results.to_string().contains("512"),
        results.to_string().to_ascii_lowercase().contains("cpu")
    );
}

#[test]
#[ignore = "creates and removes only a uniquely named synthetic Windows test credential"]
fn synthetic_windows_credential_is_bound_to_its_exact_address() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let mut c = custom();
    c.base_url = format!("https://fixture-{stamp}.invalid/v1");
    c.auth = "bearer".into();
    let file = std::env::temp_dir().join(format!("LapraShift-vault-{stamp}.json"));
    assert!(!file.exists());
    struct Cleanup(PathBuf, String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
            for version in [2, 3] {
                let _ = vault::remove(&self.1, version);
            }
        }
    }
    let _cleanup = Cleanup(file.clone(), c.base_url.clone());
    let read = || Preferences::read(&file).unwrap();
    for (rev, key) in [(1, "test-value-a"), (2, "test-value-b")] {
        let status = read().apply(&file, rev, Some(c.clone()), key).unwrap();
        assert!(!status.cleanup_failed);
        assert!(!serde_json::to_string(&status)
            .unwrap()
            .contains("test-value"));
        assert!(!fs::read_to_string(&file).unwrap().contains("test-value"));
        assert!(read().key(&c, "").unwrap().as_deref() == Some(key));
        let other = Config {
            base_url: format!("{}/other", c.base_url),
            ..c.clone()
        };
        assert!(matches!(read().key(&other, ""), Err("missing_key")));
    }
    assert!(matches!(vault::get(&c.base_url, 2), Err("missing_key")));
    vault::remove(&c.base_url, 3).unwrap();
    assert!(matches!(read().key(&c, ""), Err("missing_key")));
}

fn custom() -> Config {
    Config {
        source: "custom".into(),
        provider: "custom".into(),
        api: "chat".into(),
        base_url: "https://example.test/v1".into(),
        model: "fixture".into(),
        auth: "none".into(),
    }
}

fn task(name: &str, data: Value) -> Exchange {
    serde_json::from_value(
        json!({"task":name,"config":custom(),"key":"","input":data,"ticket":"synthetic"}),
    )
    .unwrap()
}

#[test]
fn preferences_are_optional_revisioned_and_keep_one_rollback() {
    let dir = std::env::temp_dir().join(format!(
        "LapraShift-ai-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("settings.json");
    let read = || Preferences::read(&path).unwrap();
    assert!(read().current.is_none() && !path.exists());
    assert_eq!(
        read().apply(&path, 1, None, "synthetic").err(),
        Some("invalid")
    );
    let c = custom();
    assert_eq!(
        read()
            .apply(&path, 1, Some(c.clone()), "")
            .unwrap()
            .revision,
        2
    );
    assert_eq!(read().apply(&path, 1, None, "").err(), Some("stale"));
    let mut other = c.clone();
    other.model = "another".into();
    let now = read().apply(&path, 2, Some(other.clone()), "").unwrap();
    assert!(now.current == Some(other.clone()) && now.previous == Some(c));
    read().apply(&path, 3, None, "").unwrap();
    assert!(read().current.is_none() && read().previous == Some(other));
    fs::write(&path, b"bad").unwrap();
    assert_eq!(Preferences::read(&path).err(), Some("storage"));
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn selections_and_credentials_cannot_move_between_services() {
    let mut c = custom();
    let prefs = Preferences::default();
    assert_eq!(prefs.key(&c, "test"), Err("invalid"));
    c.auth = "bearer".into();
    assert_eq!(prefs.key(&c, ""), Err("missing_key"));
    assert_eq!(prefs.key(&c, "key\n"), Err("invalid"));
    c.source = "pi".into();
    assert_eq!(c.validate(false), Err("invalid"));
    c.auth = "pi".into();
    let exe = Path::new("one/pi.exe");
    let mut catalog = Catalog {
        shown: Some(exe.to_owned()),
        models: vec![c.clone()],
    };
    assert!(catalog.approve(&c, exe).is_ok());
    let other = Path::new("two/pi.exe");
    assert_eq!(catalog.approve(&c, other), Err("stale"));
    catalog.display(Some(other));
    assert_eq!(catalog.approve(&c, other), Err("stale"));
    catalog.models.push(c.clone());
    c.base_url = "https://changed.example".into();
    assert_eq!(catalog.approve(&c, other), Err("stale"));
    assert_eq!(c.validate(true), Err("invalid"));
    assert_eq!(prefs.key(&c, "synthetic"), Err("invalid"));
}

#[test]
fn only_reviewed_ordinal_tabs_or_exact_samples_are_allowed() {
    let mut r = task(
        "tabs",
        json!([{"id":1,"host":"one.example"},{"id":2,"host":"two.example"}]),
    );
    assert_eq!(r.payload(), Err("invalid"));
    r.revision = Some(1);
    assert!(r.payload().is_ok());
    let prefs = Preferences::default();
    assert_eq!(exchange(&prefs, &r, &|| true), Err("stale"));
    let prefs = Preferences {
        current: Some(custom()),
        ..prefs
    };
    assert_eq!(exchange(&prefs, &r, &|| false), Err("cancelled"));
    r.key = "synthetic".into();
    assert_eq!(exchange(&prefs, &r, &|| true), Err("stale"));
    for bad in [
        json!({"id":1,"host":"one.example","url":"/path"}),
        json!({"id":2,"host":"one.example"}),
        json!({"id":1,"host":"one.example?q=test"}),
        json!({"id":1,"host":"one.example","title":"https://example.test"}),
        json!({"id":1,"host":"one.example","title":"result ?q=test"}),
    ] {
        r.input = Some(json!([bad,{"id":2,"host":"two.example"}]));
        assert_eq!(r.payload(), Err("invalid"));
    }
    assert!(serde_json::from_value::<Exchange>(json!({"task":"connection","ticket":"example","config":custom(),"key":"","input":"ping","system":"unexpected"})).is_err());
}

#[test]
fn monitoring_payload_cannot_carry_log_lines_or_overwrite_missing_data() {
    let mut r = task(
        "monitor",
        json!({"scope":"chrome","minutes":1,"startMiB":23,"endMiB":34,
        "peakMiB":34,"samples":2,"missing":0,"cpuPercent":null,"processes":5}),
    );
    assert_eq!(r.payload(), Err("invalid"));
    r.revision = Some(1);
    r.config.api = "responses".into();
    let body = r.payload().unwrap().unwrap();
    assert_eq!(body["store"], false);
    assert!(body["input"][1]["content"]
        .as_str()
        .unwrap()
        .contains(r#""cpuPercent":null"#));
    r.input.as_mut().unwrap()["log"] = "synthetic".into();
    assert_eq!(r.payload(), Err("invalid"));
    assert_eq!(task("connection", json!("any")).payload(), Err("invalid"));
    for base in ["https://api.openai.com/v1", "https://api.openai.com:443/v1"] {
        let mut r = task("connection", json!("ping"));
        r.config.base_url = base.into();
        assert_eq!(r.payload().unwrap().unwrap()["max_completion_tokens"], 256);
    }
}

#[test]
fn response_parsers_reject_partial_text_function_calls_and_unapproved_fields() {
    use protocol::extract;
    assert_eq!(
        extract(
            "models",
            &json!({"data":[{"id":"b"},{"id":"a"},{"id":"b"},{"id":"bad id"}]})
        ),
        Ok(json!(["a", "b"]))
    );
    assert_eq!(
        extract(
            "responses",
            &json!({"status":"completed","output":[{"type":"reasoning"},{"type":"message","role":"assistant","content":[{"type":"output_text","text":"OK"}]}]})
        ),
        Ok(json!("OK"))
    );
    assert_eq!(
        extract("responses", &json!({"output":[{"type":"tool_call"}]})),
        Err("protocol")
    );
    let mut r = json!({"choices":[{"message":{"content":"OK"},"finish_reason":"stop"}]});
    assert_eq!(extract("chat", &r), Ok(json!("OK")));
    r["choices"][0]["finish_reason"] = "length".into();
    assert_eq!(extract("chat", &r), Err("protocol"));
    r["choices"][0]["finish_reason"] = "stop".into();
    r["choices"][0]["message"]["function_call"] = json!({});
    assert_eq!(extract("chat", &r), Err("protocol"));
}
