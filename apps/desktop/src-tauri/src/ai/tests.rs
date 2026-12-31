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

// Only model metadata. Never set the user's Pi defaults or send a prompt.
#[test]
#[ignore = "manual opt-in, query the default Pi catalog and selected levels offline"]
fn approved_pi_catalog_only() {
    assert!(std::env::var("LAPRASHIFT_TEST_PI_CATALOG").is_ok_and(|s| s == "metadata-only"));
    let info = cli::locate(None);
    let exe = info.exe().unwrap();
    assert_eq!(cli::version(exe, &|| true).unwrap(), "1.12.0");
    let models = cli::list(exe, || true).unwrap();
    assert!(!models.is_empty());
    let mut queried = 0;
    let mut with_levels = 0;
    let mut max_levels = 0;
    for item in models
        .iter()
        .filter(|item| item.preferred)
        .chain(models.iter().filter(|item| !item.preferred))
        .take(32)
    {
        let levels = cli::thinking_levels(exe, &item.config, || true).unwrap();
        queried += 1;
        with_levels += usize::from(!levels.is_empty());
        max_levels = max_levels.max(levels.len());
    }
    println!("Catalog entries={}, inspected={queried}, adjustable={with_levels}, most levels={max_levels}", models.len());
}

#[test]
#[ignore = "manual paid test, only on explicit opt-in with a trusted default Pi provider"]
fn approved_pi_acceptance() {
    assert!(std::env::var("LAPRASHIFT_TEST_LIVE_PI").is_ok_and(|v| v == "synthetic-only"));
    validate_pi_tasks(None)
}

#[test]
#[ignore = "requires explicit consent for up to five paid synthetic requests to the saved model"]
fn approved_saved_acceptance() {
    assert!(std::env::var("LAPRASHIFT_TEST_LIVE_SAVED").is_ok_and(|v| v == "synthetic-only"));
    let file = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
        .join("io.github.poryatlas.laprashift")
        .join("ai-service-v1.json");
    let prefs = Preferences::read(&file).unwrap();
    let selected = prefs.current.as_ref().expect("no saved model");
    assert!(selected.source == "custom" && selected.auth == "bearer");
    assert!(selected.base_url.starts_with("https://"));
    assert_eq!(
        selected.proxy_port,
        Some(10808),
        "select the local proxy before this test"
    );
    verify_synthetic_tasks(&prefs, Some(&file));
}

#[test]
#[ignore = "one unauthenticated model list request through the selected local proxy"]
fn approved_openai_proxy_reachability() {
    assert!(std::env::var("LAPRASHIFT_CHECK_PROXY").is_ok_and(|v| v == "10808-no-key"));
    let mut r = task("models", Value::Null);
    r.input = None;
    r.config.model.clear();
    r.config.base_url = "https://api.openai.com/v1".into();
    r.config.proxy_port = Some(10808);
    assert!(r.key.is_empty() && r.config.auth == "none");
    match exchange(&Preferences::default(), &r, &|| true) {
        Err("auth") => {
            println!("HTTPS response received: authorization required (no token supplied)")
        }
        Ok(_) => println!("HTTPS response received without credentials"),
        Err(reason) => panic!("proxy reachability: {reason}"),
    }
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
    verify_synthetic_tasks(&prefs, None);
}

pub(super) fn verify_synthetic_tasks(prefs: &Preferences, saved: Option<&Path>) {
    use std::time::Instant;
    let c = prefs.current.as_ref().unwrap();
    let request = |kind: &str, input: Value, revision| {
        if let Some(file) = saved {
            let current = Preferences::read(file).unwrap();
            assert!(
                current.revision == prefs.revision
                    && current.current.as_ref() == Some(c)
                    && current.credentials.get(&c.base_url) == prefs.credentials.get(&c.base_url),
                "selection changed"
            );
        }
        let mut r = task(kind, input);
        r.revision = revision;
        r.config = c.clone();
        let begin = Instant::now();
        let answer = exchange(prefs, &r, &|| true);
        println!("{kind} ms={}", begin.elapsed().as_millis());
        let result = answer.unwrap();
        assert!(result["text"].is_string());
        result["text"].clone()
    };
    // Mirror the three candidate checks before sending the two synthetic
    // application samples. Abort on the first failure without trying another account.
    let response = request("connection", json!("ping"), None);
    assert!(response.as_str().is_some_and(|s| s.trim() == "OK"));
    let parse = |raw: Value| {
        serde_json::from_str::<Value>(raw.as_str().unwrap()).expect("invalid reply format")
    };
    let sample = parse(request(
        "tabs",
        json!([
            {"id":1,"host":"docs.example","title":"API 使用手册"},
            {"id":2,"host":"docs.example","title":"API 参考"},
            {"id":3,"host":"news.example","title":"天气"}
        ]),
        None,
    ));
    assert!(sample.as_object().is_some_and(|o| o.len() == 1));
    assert!(sample["groups"].as_array().is_some_and(|g| g.len() == 1));
    let group = &sample["groups"][0];
    assert!(
        group.as_object().is_some_and(|o| o.len() == 2)
            && group["name"]
                .as_str()
                .is_some_and(|n| !n.trim().is_empty() && n.chars().count() <= 24)
            && (group["ids"] == json!([1, 2]) || group["ids"] == json!([2, 1]))
    );
    let sample = parse(request(
        "monitorCheck",
        json!({"startGB":3.2,"endGB":4.6,"cpuPercent":null}),
        None,
    ));
    assert!(
        sample.as_object().is_some_and(|o| o.len() == 3)
            && sample["deltaGB"]
                .as_f64()
                .is_some_and(|v| (v - 1.4).abs() <= 4.0 * f64::EPSILON)
            && sample.get("cpuPercent") == Some(&Value::Null)
            && sample.get("cause") == Some(&Value::Null)
    );
    let send = |kind: &str, input: Value| parse(request(kind, input, Some(prefs.revision)));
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
    println!("Synthetic grouping passed, ids 1 and 2 only");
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
                let _ = vault::SystemStore.remove(Entry {
                    address: &self.1,
                    version,
                });
            }
        }
    }
    let _cleanup = Cleanup(file.clone(), c.base_url.clone());
    let read = || Preferences::read(&file).unwrap();
    for (rev, key) in [(1, "test-value-a"), (2, "test-value-b")] {
        let mut draft = c.clone();
        draft.model.clear();
        draft.proxy_port = Some(10808);
        let status = read()
            .persist(&file, rev, Some(draft.clone()), key, false)
            .unwrap();
        assert!(status.current.is_none() && status.connection == Some(draft.clone()));
        assert!(read().connection == Some(draft));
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
    c.proxy_port = Some(10808);
    let current = read().apply(&file, 3, Some(c.clone()), "").unwrap();
    assert!(current.current.as_ref() == Some(&c));
    assert_eq!(read().key(&c, "").unwrap().as_deref(), Some("test-value-b"));
    assert!(matches!(
        vault::SystemStore.read(Entry {
            address: &c.base_url,
            version: 2
        }),
        Err(lapra_core::credentials::StoreError::Missing)
    ));
    vault::SystemStore
        .remove(Entry {
            address: &c.base_url,
            version: 3,
        })
        .unwrap();
    assert!(matches!(read().key(&c, ""), Err("missing_key")));
    // An address copied without its credential must still be removable.
    let forgotten = read().forget(&file, 4, &c.base_url).unwrap();
    assert!(!forgotten.cleanup_failed && forgotten.saved_bases.is_empty());
    assert!(read().credentials.is_empty());
}

pub(super) fn custom() -> Config {
    Config {
        source: "custom".into(),
        provider: "custom".into(),
        api: "chat".into(),
        base_url: "https://example.test/v1".into(),
        model: "fixture".into(),
        auth: "none".into(),
        proxy_port: None,
    }
}

pub(super) fn task(name: &str, data: Value) -> Exchange {
    serde_json::from_value(
        json!({"task":name,"config":custom(),"key":"","input":data,"ticket":"synthetic"}),
    )
    .unwrap()
}

#[test]
fn thinking_is_explicit_and_scoped_to_the_selected_protocol() {
    let mut r = task("connection", json!("ping"));
    r.config.model = "gpt-5".into();
    r.config.base_url = "https://api.openai.com/v1".into();
    for api in ["chat", "responses"] {
        r.config.api = api.into();
        r.effort = None;
        let body = r.payload().unwrap().unwrap();
        assert!(body.get("reasoning").is_none() && body.get("reasoning_effort").is_none());
        for level in ["low", "medium", "high"] {
            r.effort = Some(level.into());
            let body = r.payload().unwrap().unwrap();
            if api == "responses" {
                assert_eq!(body["reasoning"]["effort"], level);
                assert!(body.get("reasoning_effort").is_none());
            } else {
                assert_eq!(body["reasoning_effort"], level);
                assert!(body.get("reasoning").is_none());
            }
        }
    }
    for model in ["gpt-6.2-sol", "gpt-6.2-astra"] {
        r.config.model = model.into();
        assert_eq!(r.payload().unwrap().unwrap()["reasoning"]["effort"], "high");
    }
    r.effort = Some("unrecognized".into());
    assert_eq!(r.payload(), Err("invalid"));
    r.effort = Some("high".into());
    r.config.model = "gpt-5-pro".into();
    assert_eq!(r.payload(), Err("invalid"));
    r.config.model = "gpt-5".into();
    r.config.base_url = "https://example.test/v1".into();
    assert_eq!(r.payload(), Err("invalid"));
    r.config.base_url = "https://api.openai.com/v1".into();
    r.config.source = "pi".into();
    assert_eq!(r.payload(), Err("invalid"));
    r.config.source = "custom".into();
    r.task = "models".into();
    r.input = None;
    assert_eq!(r.payload(), Err("invalid"));
}

#[test]
fn usage_exposes_only_reported_nonnegative_integral_counters() {
    let incomplete = json!({"status":"incomplete","output":[{"content":"untrusted"}],"usage":{"input_tokens":12}});
    assert_eq!(
        protocol::reported_completion("responses", &incomplete),
        json!({"text":null,"inputTokens":12})
    );
    let cutoff = json!({"choices":[{"finish_reason":"length","message":{"content":"partial"}}],"usage":{"completion_tokens":64}});
    assert_eq!(
        protocol::reported_completion("chat", &cutoff),
        json!({"text":null,"outputTokens":64,"truncated":true})
    );
    assert_eq!(
        protocol::reported_completion(
            "responses",
            &json!({"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"usage":{"input_tokens":12,"output_tokens":100}})
        ),
        json!({"text":null,"inputTokens":12,"outputTokens":100,"truncated":true})
    );
    let reply = json!({"usage":{"prompt_tokens": 12, "completion_tokens":0, "input_tokens":2, "output_tokens":-1,"notes":"ignored"}});
    assert_eq!(
        protocol::completion("chat", json!("OK"), &reply),
        json!({"text":"OK","inputTokens":12,"outputTokens":0})
    );
    assert_eq!(
        protocol::completion("responses", json!("OK"), &reply),
        json!({"text":"OK","inputTokens":2})
    );
    for invalid in [
        json!({}),
        json!({"usage":{"input_tokens":0.5,"output_tokens": "55"}}),
    ] {
        assert_eq!(
            protocol::completion("responses", json!("OK"), &invalid),
            json!({"text":"OK"})
        );
    }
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
    let mut meta = read();
    for invalid in [0, meta.revision + 1] {
        meta.credentials
            .insert("https://fixture.invalid/v1".into(), invalid);
        fs::write(&path, serde_json::to_vec(&meta).unwrap()).unwrap();
        assert_eq!(Preferences::read(&path).err(), Some("storage"));
    }
    fs::write(&path, b"bad").unwrap();
    assert_eq!(Preferences::read(&path).err(), Some("storage"));
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn connection_can_be_saved_before_discovery_without_switching_a_model() {
    let folder = std::env::temp_dir().join(format!("LapraShift-connection-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let file = folder.join("settings.json");
    let old = custom();
    let mut previous = custom();
    previous.model = "previous".into();
    let stored = json!({"revision":7,"current":old,"previous":previous,"credentials":{}});
    assert!(stored["current"].get("proxyPort").is_none());
    fs::write(&file, stored.to_string()).unwrap();
    let read = || Preferences::read(&file).unwrap();
    assert!(read().current.as_ref().unwrap().proxy_port.is_none());
    let mut draft = Config {
        model: String::new(),
        proxy_port: Some(10808),
        ..custom()
    };
    assert_eq!(
        read().apply(&file, 7, Some(draft.clone()), "").err(),
        Some("invalid")
    );
    let saved = read()
        .persist(&file, 7, Some(draft.clone()), "", false)
        .unwrap();
    assert!(saved.current.as_ref() == Some(&old) && saved.previous == Some(previous));
    assert!(
        saved.connection.as_ref() == Some(&draft) && read().connection.as_ref() == Some(&draft)
    );
    assert_eq!(
        read()
            .persist(&file, 7, Some(draft.clone()), "", false)
            .err(),
        Some("stale")
    );
    assert!(read().current == Some(old.clone()));
    draft.model = "next".into();
    let active = read().apply(&file, 8, Some(draft.clone()), "").unwrap();
    assert!(active.previous == Some(old) && active.current == Some(draft.clone()));
    assert!(read().connection == Some(draft.clone()));
    // Exact route is part of task approval. A stale client cannot silently go direct.
    let mut r = task(
        "tabs",
        json!([{"id":1,"host":"a.example"},{"id":2,"host":"a.example"}]),
    );
    r.config = draft.clone();
    r.config.proxy_port = None;
    r.revision = Some(9);
    assert_eq!(exchange(&read(), &r, &|| false), Err("stale"));
    r.config = draft.clone();
    assert_eq!(exchange(&read(), &r, &|| false), Err("cancelled"));
    draft.source = "pi".into();
    draft.auth = "pi".into();
    assert_eq!(draft.validate(false), Err("invalid"));
    assert_eq!(
        read().persist(&file, 9, Some(draft), "", false).err(),
        Some("invalid")
    );
    fs::remove_file(file).unwrap();
    fs::remove_dir(folder).unwrap();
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
