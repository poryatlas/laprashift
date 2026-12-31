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
    assert_eq!(verify(&state, &config, None), Ok(()));
    for (key, value) in [
        ("provider", "other"),
        ("id", "other-model"),
        ("baseUrl", "https://other.invalid/v1"),
        ("api", "openai-completions"),
    ] {
        let mut changed = state.clone();
        changed["model"][key] = value.into();
        assert_eq!(verify(&changed, &config, None), Err("stale"));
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
        assert_eq!(verify(&changed, &config, None), Err("stale"));
    }
}

#[test]
fn thinking_levels_preserve_model_order_and_reject_invalid_data() {
    assert_eq!(
        parse_levels(&json!(["off", "high", "high", "new-level_2", "low"])).unwrap(),
        ["off", "high", "new-level_2", "low"]
    );
    for empty in [json!([]), json!(["off"]), json!(["off", "off"])] {
        assert!(parse_levels(&empty).unwrap().is_empty());
    }
    for bad in [
        Value::Null,
        json!("low"),
        json!(["low", 2]),
        json!(["low", "High"]),
        json!(["low", "private detail"]),
        json!(["x".repeat(33)]),
    ] {
        assert_eq!(parse_levels(&bad), Err("effort_unavailable"));
    }
    let mut levels: Vec<_> = (0..16).map(|n| format!("level{n}")).collect();
    assert_eq!(parse_levels(&json!(levels)).unwrap(), levels);
    levels.push("extra".into());
    assert_eq!(parse_levels(&json!(levels)), Err("effort_unavailable"));
}

#[test]
fn setting_effort_requires_exact_readback_and_an_unchanged_empty_session() {
    let config = model(&sample()).unwrap();
    let mut state = json!({"model":sample(), "messageCount":0});
    assert_eq!(verify(&state, &config, Some("high")), Err("effort_changed"));
    state["thinkingLevel"] = json!("medium");
    assert_eq!(verify(&state, &config, Some("high")), Err("effort_changed"));
    assert_eq!(verify(&state, &config, None), Ok(()));
    state["thinkingLevel"] = json!("high");
    assert_eq!(verify(&state, &config, Some("high")), Ok(()));
    state["pendingMessageCount"] = json!(1);
    assert_eq!(verify(&state, &config, Some("high")), Err("stale"));
    state["pendingMessageCount"] = json!(0);
    state["model"]["id"] = json!("substitute");
    assert_eq!(verify(&state, &config, Some("high")), Err("stale"));
}

#[test]
fn invalid_effort_or_non_pi_models_are_rejected_before_startup() {
    let exe = Path::new("missing.exe");
    let mut config = model(&sample()).unwrap();
    assert_eq!(
        complete(exe, &config, "task", "input", Some("--high"), || true),
        Err("effort_changed")
    );
    assert_eq!(thinking_levels(exe, &config, || false), Err("cancelled"));
    config.source = "custom".into();
    assert_eq!(thinking_levels(exe, &config, || true), Err("stale"));
}

#[test]
fn provider_errors_only_expose_stable_categories() {
    let c = model(&sample()).unwrap();
    let mut message =
        json!({"role":"assistant","provider":c.provider,"model":c.model,"stopReason":"error"});
    for (raw, code) in [
        ("401 Invalid authorization private-detail", "pi_auth"),
        ("401 Access denied", "pi_auth"),
        ("403 You do not have access to this model", "pi_auth"),
        ("403 Permission denied", "pi_auth"),
        ("401 401 Invalid token", "pi_auth"),
        ("Provider error (403): private-detail", "pi_auth"),
        ("HTTP/2 401", "pi_auth"),
        ("403: private-detail", "pi_auth"),
        ("authentication_error", "pi_auth"),
        ("Authentication failed", "pi_auth"),
        ("invalid_api_key", "pi_auth"),
        ("No API key found for provider fixture", "pi_auth"),
        ("Invalid_request_error", "provider_invalid"),
        ("unsupported_parameter", "provider_invalid"),
        ("400 Bad Request", "provider_invalid"),
        ("405 Method Not Allowed", "provider_invalid"),
        ("HTTP 422: private-detail", "provider_invalid"),
        ("422 Unprocessable Entity", "provider_invalid"),
        ("HTTP/1.1 404", "not_found"),
        ("429 overloaded", "rate"),
        ("insufficient_quota", "rate"),
        ("response status code: 503", "server"),
        ("Connection timed out after 500 ms", "timeout"),
        ("HTTP 504", "timeout"),
        ("401 ms timeout; HTTP status: 503", "server"),
        ("fetch failed", "network"),
        ("connect ECONNREFUSED 127.0.0.1:4010", "network"),
        ("private-401-request-id", "pi"),
        ("private service detail", "pi"),
    ] {
        message["errorMessage"] = json!(raw);
        assert_eq!(answer(&message, &c), Err(code));
    }
    message["errorMessage"] = json!({"status":429,"code":401,"message":"HTTP 401"});
    assert_eq!(answer(&message, &c), Err("rate"));
    message["errorMessage"] = json!({"statusCode":"401","message":"HTTP 503"});
    assert_eq!(answer(&message, &c), Err("pi_auth"));
    message["errorMessage"] = json!({"statusCode":405,"message":"private-detail"});
    assert_eq!(answer(&message, &c), Err("provider_invalid"));
    message["errorMessage"] = json!({"code":"model_not_found","message":"private-detail"});
    assert_eq!(answer(&message, &c), Err("not_found"));
    message["provider"] = "another".into();
    assert_eq!(answer(&message, &c), Err("pi_mismatch"));
}

#[test]
fn only_generic_pi_failures_before_the_prompt_are_startup_errors() {
    assert_eq!(startup_error("pi"), "pi_start");
    for code in [
        "cancelled",
        "timeout",
        "pi_missing",
        "pi_version",
        "stale",
        "protocol",
        "pi_auth",
    ] {
        assert_eq!(startup_error(code), code);
    }
}

#[test]
fn durations_and_provider_ids_are_not_http_statuses() {
    for (raw, expected) in [
        ("connection timed out (401 ms)", "timeout"),
        ("401 ms timeout", "timeout"),
        ("JSON contains an invalid token", "pi"),
        ("403.5 seconds timeout", "timeout"),
        ("authentication service unavailable", "server"),
        ("authentication endpoint connection failed", "network"),
        ("request ID (401)", "pi"),
        ("401-request-id", "pi"),
        ("error 403", "pi"),
        ("error code: 401", "pi"),
        ("response 401 ms timeout", "timeout"),
        ("connect ECONNREFUSED 127.0.0.1:401", "network"),
    ] {
        assert_eq!(provider_error(&json!(raw)), expected, "{raw}");
    }
    for code in [json!(401), json!("403")] {
        assert_eq!(
            provider_error(&json!({"code":code,"message":"service unavailable"})),
            "server"
        );
    }
    assert_eq!(
        provider_error(&json!({"type":"authentication_error"})),
        "pi_auth"
    );
}

#[test]
fn only_finished_text_reaches_the_caller() {
    let config = model(&sample()).unwrap();
    let mut message = json!({
        "role":"assistant", "provider":"example", "model":"test/model-v1", "stopReason":"stop",
        "content":[{"type":"thinking","thinking":"ignored"}, {"type":"text","text":"ok"}]
    });
    assert_eq!(answer(&message, &config).unwrap(), json!({"text":"ok"}));
    message["stopReason"] = "length".into();
    assert_eq!(
        answer(&message, &config).unwrap(),
        json!({"text":null,"truncated":true})
    );
    message["usage"] = json!({"output":128});
    assert_eq!(
        answer(&message, &config).unwrap(),
        json!({"text":null,"truncated":true,"outputTokens":128})
    );
    message["stopReason"] = "toolUse".into();
    assert_eq!(answer(&message, &config), Err("protocol"));
    message["stopReason"] = "stop".into();
    message["content"][0]["type"] = "toolCall".into();
    assert_eq!(
        answer(&message, &config).unwrap(),
        json!({"text":null,"outputTokens":128})
    );
    message["usage"] = json!({"input":12,"output":3});
    for content in [
        json!([]),
        json!([{"type":"thinking","thinking":"ignored"}]),
        json!([{"type":"text","text":"x".repeat(65537)}]),
    ] {
        message["content"] = content;
        assert_eq!(
            answer(&message, &config).unwrap(),
            json!({"text":null,"inputTokens":12,"outputTokens":3})
        );
    }
    message["provider"] = "other".into();
    assert_eq!(answer(&message, &config), Err("pi_mismatch"));
}

#[test]
fn pi_reports_only_known_safe_usage_fields() {
    let config = model(&sample()).unwrap();
    let mut message = json!({
        "role":"assistant", "provider":"example", "model":"test/model-v1", "stopReason":"stop",
        "content":[{"type":"text","text":"ok"}]
    });
    for (usage, expected) in [
        (
            json!({"input":12,"output":3,"cacheRead":40,"cacheWrite":2,"totalTokens":57}),
            json!({"text":"ok","inputTokens":12,"outputTokens":3}),
        ),
        (
            json!({"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"totalTokens":0}),
            json!({"text":"ok"}),
        ),
        (
            json!({"input":12,"output":0}),
            json!({"text":"ok","inputTokens":12,"outputTokens":0}),
        ),
        (
            json!({"input":9_007_199_254_740_991_u64,"output":9_007_199_254_740_992_u64}),
            json!({"text":"ok","inputTokens":9_007_199_254_740_991_u64}),
        ),
        (
            json!({"input":-1,"output":5}),
            json!({"text":"ok","outputTokens":5}),
        ),
        (json!({"input":"42","output":1.5}), json!({"text":"ok"})),
        (
            json!({"cacheRead":4,"totalTokens":12}),
            json!({"text":"ok"}),
        ),
    ] {
        message["usage"] = usage;
        assert_eq!(answer(&message, &config).unwrap(), expected);
    }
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
