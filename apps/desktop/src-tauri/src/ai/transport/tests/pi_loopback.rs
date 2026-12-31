use super::*;
use crate::ai::cli;
use std::fs;
use std::path::PathBuf;

#[test]
#[ignore = "requires a trusted Pi install and a fresh isolated PI_CODING_AGENT_DIR"]
fn isolated_pi_cli_roundtrip() {
    let dir = PathBuf::from(std::env::var_os("PI_CODING_AGENT_DIR").unwrap());
    assert!(
        dir.is_absolute()
            && dir.ends_with("agent")
            && dir
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("LapraShift-pi44-")
    );
    fs::create_dir(&dir).unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().unwrap().port()
    );
    let settings = json!({
        "defaultProvider":"fixture","defaultModel":"primary","defaultThinkingLevel":"low"
    })
    .to_string();
    let models = json!({"providers":{"fixture":{"baseUrl":base,"api":"openai-completions","apiKey":"fixture-only","models":[
        {"id":"primary","name":"Default","reasoning":false,"input":["text"],"contextWindow":8192,"maxTokens":1024,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0}},
        {"id":"sample","name":"Test","reasoning":false,"input":["text"],"contextWindow":8192,"maxTokens":1024,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0}},
        {"id":"think","name":"Thinking","reasoning":true,"input":["text"],"contextWindow":8192,"maxTokens":1024,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0},"compat":{"supportsReasoningEffort":true}}
    ]}}});
    fs::write(dir.join("models.json"), models.to_string()).unwrap();
    fs::write(dir.join("settings.json"), &settings).unwrap();
    fs::write(dir.join("auth.json"), "{}").unwrap();
    fs::write(dir.join("APPEND_SYSTEM.md"), "private-context-marker").unwrap();
    let exe = cli::locate(None).exe().expect("missing Pi CLI").to_owned();
    let choices = cli::list(&exe, || true).expect("list");
    let item = choices
        .iter()
        .find(|c| c.config.provider == "fixture" && c.config.model == "sample")
        .unwrap();
    assert!(choices
        .iter()
        .any(|c| c.preferred && c.config.provider == "fixture" && c.config.model == "primary"));
    assert!(!item.preferred && item.config.base_url == base);
    let mut changed = item.config.clone();
    changed.base_url.push_str("/other");
    assert_eq!(
        cli::complete(&exe, &changed, "Reply with OK.", "ping", None, || true),
        Err("stale")
    );
    assert_eq!(cli::thinking_levels(&exe, &changed, || true), Err("stale"));
    let thinking = &choices
        .iter()
        .find(|c| c.config.provider == "fixture" && c.config.model == "think")
        .unwrap()
        .config;
    let levels = cli::thinking_levels(&exe, thinking, || true);
    if cli::version(&exe, &|| true).unwrap() == "1.12.0" {
        let levels = levels.unwrap();
        assert!(levels.iter().any(|s| s == "high"));
        assert!(cli::thinking_levels(&exe, &item.config, || true)
            .unwrap()
            .is_empty());
        assert_eq!(
            cli::complete(&exe, thinking, "Only OK.", "ping", Some("missing"), || true),
            Err("effort_changed")
        );
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
        // The next fresh process must still use the fixture's default.
        for (effort, expected) in [(Some("high"), "high"), (None, "low")] {
            thread::scope(|scope| {
                let client = scope
                    .spawn(|| cli::complete(&exe, thinking, "Only OK.", "ping", effort, || true));
                let (mut stream, body) = receive(&listener, &client);
                assert_eq!(body["model"], "think");
                assert_eq!(body["reasoning_effort"], expected);
                reply(&mut stream, "think", "OK");
                drop(stream);
                assert_eq!(client.join().unwrap().unwrap()["text"], "OK");
            });
        }
    } else {
        assert_eq!(levels, Err("effort_unavailable"));
        assert_eq!(
            cli::complete(&exe, thinking, "Only OK.", "ping", Some("high"), || true),
            Err("effort_unavailable")
        );
    }
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);

    for scenario in ["ok", "denied", "cancel"] {
        let active = AtomicBool::new(true);
        thread::scope(|scope| {
            let client = scope.spawn(|| {
                cli::complete(&exe, &item.config, "Reply with OK.", "ping", None, || {
                    active.load(Ordering::Acquire)
                })
            });
            let (mut stream, body) = receive(&listener, &client);
            assert!(body["model"] == "sample");
            match scenario {
                "ok" => reply(&mut stream, "sample", "OK"),
                "denied" => {
                    let data = r#"{"error":{"message":"401 Invalid authorization","type":"authentication_error"}}"#;
                    write!(stream,"HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).unwrap();
                }
                _ => active.store(false, Ordering::Release),
            }
            let start = Instant::now();
            if scenario != "cancel" {
                drop(stream)
            }
            let result = client.join().unwrap();
            match scenario {
                "ok" => assert_eq!(
                    result.unwrap(),
                    json!({"text":"OK","inputTokens":17,"outputTokens":3})
                ),
                "denied" => assert_eq!(result, Err("pi_auth")),
                _ => {
                    assert_eq!(result, Err("cancelled"));
                    println!(
                        "In-flight cancel and wait ms={}",
                        start.elapsed().as_millis()
                    );
                    assert!(start.elapsed() < Duration::from_secs(3));
                }
            }
        });
    }
    thread::scope(|scope| {
        let client = scope.spawn(|| crate::ai::tests::validate_pi_tasks(Some(&base)));
        for (marker, answer) in [
            ("ping", "OK"),
            ("API 参考", r#"{"groups":[{"name":"文档","ids":[2,1]}]}"#),
            (
                "startGB",
                r#"{"deltaGB":1.4,"cpuPercent":null,"cause":null}"#,
            ),
        ] {
            let (mut stream, body) = receive(&listener, &client);
            assert_eq!(body["model"], "primary");
            assert!(body["messages"].to_string().contains(marker));
            reply(&mut stream, "primary", answer);
        }
        for tabs in [true, false] {
            let (mut stream, body) = receive(&listener, &client);
            assert!(body["model"] == "primary");
            let input = body["messages"].to_string();
            let answer = if tabs {
                assert!(input.contains("Rust 生命周期指南") && input.contains("周末咖啡食谱"));
                json!({"groups":[{"name":"Rust 学习","ids":[1,2]}]})
            } else {
                assert!(input.contains("cpuPercent") && input.contains("2560"));
                json!({"observations":["内存增加 512 MiB"],"uncertainties":["CPU 缺测"],"suggestions":["复查下一时段"]})
            };
            reply(&mut stream, "primary", &answer.to_string());
        }
        client.join().unwrap();
    });
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    assert_eq!(
        fs::read_to_string(dir.join("settings.json")).unwrap(),
        settings
    );
    assert!(
        !dir.join("sessions").exists()
            || fs::read_dir(dir.join("sessions")).unwrap().next().is_none()
    );
}

fn receive<T>(
    listener: &TcpListener,
    client: &thread::ScopedJoinHandle<'_, T>,
) -> (TcpStream, Value) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                assert!(
                    !client.is_finished(),
                    "Pi exited before sending to the loopback fixture"
                );
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("Expected a loopback request: {e}"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let (headers, bytes) = read_request(&stream);
    assert!(headers.starts_with("post /v1/chat/completions "));
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(body["stream"] == true);
    assert!(body["tools"].is_null() || body["tools"] == json!([]));
    assert!(!body.to_string().contains("private-context-marker"));
    (stream, body)
}
fn reply(stream: &mut TcpStream, model: &str, text: &str) {
    let chunk = |delta: Value, reason: Value| {
        json!({
            "id":"chatcmpl-test","object":"chat.completion.chunk","created":1,"model":model,
            "choices":[{"index":0,"delta":delta,"finish_reason":reason}]
        })
    };
    let response = format!(
        "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        chunk(json!({"role":"assistant","content":text}), Value::Null),
        chunk(json!({}), json!("stop")),
        json!({"id":"chatcmpl-test","object":"chat.completion.chunk","created":1,"model":model,"choices":[],"usage":{"prompt_tokens":17,"completion_tokens":3,"total_tokens":20}})
    );
    write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).unwrap();
}
