use super::*;

fn sample() -> Value {
    json!({
        "provider": "example",
        "id": "test/model-v1",
        "baseUrl": "https://example.invalid/v1",
        "api": "openai-responses"
    })
}

#[test]
fn paths_and_version_probe_reject_unknown_installations() {
    assert!(local(Path::new(r"C:\Tools\Pi\pi.exe")));
    for name in [
        r"pi.exe",
        r"C:pi.exe",
        r"\\host\share\pi.exe",
        r"C:\bin\..\pi.exe",
        r"C:\bin:stream\pi.exe",
    ] {
        assert!(!local(Path::new(name)));
    }
    for name in [
        r"C:\Pi\pi.cmd",
        r"C:\Pi\pi.ps1",
        r"C:\Pi\other.exe",
        r"C:\Pi\node.exe",
    ] {
        assert!(!pi_exe(Path::new(name)));
    }
    for version in ["0.78.0", "0.10.3", "unknown", "0.78.1-beta", "0.78.1.2", ""] {
        assert!(!supported(version));
    }
    assert!(supported("0.78.1\r\n"));
    assert!(supported("1.12.0\n"));
    assert!(!supported("1.11.0"));
    assert!(!supported("1.12.0-beta"));
}

#[test]
fn node_warnings_do_not_mask_version_or_override_first_numeric_value() {
    let budget = Budget {
        active: &|| true,
        until: Instant::now() + Duration::from_secs(2),
    };
    let stdout = lines(&b""[..], 128).unwrap();
    let stderr = lines(&b"(node) warning before the version\n0.78.1\r\n"[..], 128).unwrap();
    assert_eq!(
        version_line(&stdout, &stderr, &budget).as_deref(),
        Ok("0.78.1")
    );
    let stdout = lines(&b"1.12.0\n"[..], 128).unwrap();
    let stderr = lines(&b""[..], 128).unwrap();
    assert_eq!(
        version_line(&stdout, &stderr, &budget).as_deref(),
        Ok("1.12.0")
    );
}

#[test]
fn catalog_keeps_only_verifiable_model_fields() {
    let mut row = sample();
    row["headers"] = json!({"X-Fake":"synthetic"});
    let config = model(&row).unwrap();
    assert_eq!(config.source, "pi");
    assert_eq!(config.auth, "pi");
    assert_eq!(config.api, "responses");
    assert!(serde_json::to_value(config)
        .unwrap()
        .get("headers")
        .is_none());
    row["api"] = "openai-completions".into();
    assert_eq!(model(&row).unwrap().api, "chat");
    for (key, value) in [
        ("api", "other-api"),
        ("provider", "--not-a-provider"),
        ("id", "invalid id"),
        ("baseUrl", "http://example.invalid/v1"),
        ("baseUrl", "https://example.invalid/v1?key=value"),
        ("baseUrl", "${DYNAMIC_BASE}"),
    ] {
        let mut bad = row.clone();
        bad[key] = value.into();
        assert!(model(&bad).is_none());
    }
}

#[test]
fn model_substitution_or_history_blocks_the_prompt() {
    let config = model(&sample()).unwrap();
    let state = json!({"model":sample(), "messageCount":0, "pendingMessageCount":0});
    assert_eq!(verify(&state, &config), Ok(()));
    for (key, value) in [
        ("provider", "other"),
        ("id", "other-model"),
        ("baseUrl", "https://other.invalid/v1"),
        ("api", "openai-completions"),
    ] {
        let mut changed = state.clone();
        changed["model"][key] = value.into();
        assert_eq!(verify(&changed, &config), Err("stale"));
    }
    for (key, value) in [
        ("messageCount", json!(1)),
        ("messageCount", Value::Null),
        ("pendingMessageCount", json!(1)),
        ("sessionFile", json!("synthetic.jsonl")),
        ("isStreaming", json!(true)),
    ] {
        let mut changed = state.clone();
        changed[key] = value;
        assert_eq!(verify(&changed, &config), Err("stale"));
    }
}

#[test]
fn provider_errors_only_expose_stable_categories() {
    let c = model(&sample()).unwrap();
    let mut message =
        json!({"role":"assistant","provider":c.provider,"model":c.model,"stopReason":"error"});
    for (raw, code) in [
        ("401 Invalid authorization private-detail", "pi_auth"),
        ("429 overloaded", "rate"),
        ("fetch failed", "network"),
        ("private service detail", "pi"),
    ] {
        message["errorMessage"] = json!(raw);
        assert_eq!(answer(&message, &c), Err(code));
    }
}

#[test]
fn only_finished_text_reaches_the_caller() {
    let config = model(&sample()).unwrap();
    let mut message = json!({
        "role":"assistant", "provider":"example", "model":"test/model-v1", "stopReason":"stop",
        "content":[{"type":"thinking","thinking":"ignored"}, {"type":"text","text":"ok"}]
    });
    assert_eq!(answer(&message, &config).unwrap(), "ok");
    message["stopReason"] = "length".into();
    assert_eq!(answer(&message, &config), Err("protocol"));
    message["stopReason"] = "stop".into();
    message["content"][0]["type"] = "toolCall".into();
    assert_eq!(answer(&message, &config), Err("protocol"));
    message["provider"] = "other".into();
    assert_eq!(answer(&message, &config), Err("stale"));
}

#[test]
fn synthetic_pipes_have_an_aggregate_byte_limit_and_can_be_cancelled() {
    let rx = lines(&b"one\ntwo\n"[..], 7).unwrap();
    let until = Instant::now() + Duration::from_secs(2);
    let budget = Budget {
        active: &|| true,
        until,
    };
    assert_eq!(budget.next(&rx).unwrap(), b"one\n");
    assert_eq!(budget.next(&rx), Err("protocol"));
    let rx = lines(&b""[..], 1).unwrap();
    assert_eq!(
        Budget {
            active: &|| false,
            until
        }
        .next(&rx),
        Err("cancelled")
    );
    assert_eq!(
        Budget {
            active: &|| true,
            until: Instant::now()
        }
        .next(&rx),
        Err("timeout")
    );
}
