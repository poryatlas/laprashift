use super::*;
use serde_json::json;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

#[cfg(test)]
mod pi_loopback;

#[test]
fn only_canonical_bases_and_explicit_http_loopback_are_accepted() {
    for base in [
        "https://example.invalid",
        "https://api.example.invalid:443/v1",
        "https://api.example.invalid:8443/path-name/v1.2",
        "http://127.0.0.1:8080/v1",
        "http://localhost:80",
    ] {
        assert_eq!(validate_base(base), Ok(()), "{base}");
    }
    for base in [
        "https://",
        "http://example.invalid:80",
        "http://localhost",
        "http://localhost.example.invalid:80",
        "http://127.1:1234",
        "http://127.0.0.1:0",
        "https://host.invalid:0443",
        "https://host.invalid:65536",
        "https://host.invalid:443:80",
        "https://user:pass@host.invalid/v1",
        "https://host.invalid/v1?key=value",
        "https://host.invalid/v1#x",
        "https://host.invalid\\v1",
        "https://host.invalid/v1/",
        "https://host.invalid/v1//v2",
        "https://host.invalid/../v1",
        "https://host.invalid/%2e%2e/v1",
        "https://host.invalid/v1/models",
        "https://host.invalid/v1/chat/completions",
        "https://host.invalid/v1/Responses",
        "https://host.invalid/\0",
    ] {
        assert_eq!(validate_base(base), Err(INVALID), "{base}");
    }
}

#[test]
fn proxy_requires_a_nonzero_port_and_non_loopback_https_service() {
    let remote = "https://api.example.invalid:8443/v1";
    for port in [1, 10808, u16::MAX] {
        assert_eq!(validate_proxy(remote, Some(port)), Ok(()));
    }
    assert_eq!(validate_proxy(remote, Some(0)), Err(INVALID));
    for base in [
        "http://127.0.0.1:8080/v1",
        "http://localhost:80",
        "https://localhost",
        "https://api.localhost:443",
        "https://127.0.0.1:443",
        "https://127.42.0.3/v1",
    ] {
        assert_eq!(validate_proxy(base, None), Ok(()), "{base}");
        assert_eq!(validate_proxy(base, Some(10808)), Err(INVALID), "{base}");
    }
}

#[test]
fn invalid_requests_and_cancellation_never_connect() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    assert_eq!(
        request(&base, "models", None, None, None, || false),
        Err("cancelled")
    );
    let port = Some(listener.local_addr().unwrap().port());
    assert_eq!(
        request(&base, "models", None, None, port, || true),
        Err(INVALID)
    );
    assert_eq!(
        request(
            "https://example.invalid",
            "models",
            None,
            None,
            port,
            || false
        ),
        Err("cancelled")
    );
    for (api, key, payload) in [
        ("models", Some("fake\r\nX-Fake: value"), None),
        ("models", Some(""), None),
        ("models", None, Some(json!({}))),
        ("chat", None, None),
        ("unknown", None, None),
        ("responses", None, Some(json!("x".repeat(MAX_REQUEST)))),
    ] {
        assert_eq!(
            request(&base, api, key, payload.as_ref(), None, || true),
            Err(INVALID)
        );
    }
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

fn read_request(stream: &TcpStream) -> (String, Vec<u8>) {
    let mut reader = BufReader::new(stream);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert_ne!(reader.read_line(&mut headers).unwrap(), 0);
    }
    let headers = headers.to_ascii_lowercase();
    let len = headers
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .map(|s| s.trim().parse::<usize>().unwrap())
        .unwrap_or(0);
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes).unwrap();
    (headers, bytes)
}

fn accept<T>(listener: &TcpListener, client: &thread::ScopedJoinHandle<'_, T>) -> TcpStream {
    let timeout = Duration::from_secs(5);
    let deadline = Instant::now() + timeout;
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                assert!(!client.is_finished(), "client exited before connecting");
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("expected loopback request: {e}"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    stream.set_write_timeout(Some(timeout)).unwrap();
    stream
}

// One local TCP exchange. All headers, keys and bodies are synthetic.
fn exchange(
    api: &str,
    key: Option<&str>,
    payload: Option<&Value>,
    status: &str,
    reply: &str,
    cancel: bool,
) -> (String, Vec<u8>, Result<Value, &'static str>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!(
        "http://localhost:{}/service/v1",
        listener.local_addr().unwrap().port()
    );
    let active = AtomicBool::new(true);
    thread::scope(|scope| {
        let client = scope.spawn(|| {
            request(&base, api, key, payload, None, || {
                active.load(Ordering::SeqCst)
            })
        });
        let mut stream = accept(&listener, &client);
        let (headers, body) = read_request(&stream);
        active.store(!cancel, Ordering::SeqCst);
        let sent = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        );
        // A cancelled client can close as soon as SendRequest completes.
        if !cancel {
            sent.unwrap();
        }
        drop(stream);
        let result = client.join().unwrap();
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
        (headers, body, result)
    })
}

fn test_proxy() -> TcpListener {
    let proxy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    proxy.set_nonblocking(true).unwrap();
    proxy
}

fn accept_connect<T>(
    proxy: &TcpListener,
    client: &thread::ScopedJoinHandle<'_, T>,
    port: u16,
) -> TcpStream {
    let stream = accept(proxy, client);
    let (headers, body) = read_request(&stream);
    assert!(headers.starts_with(&format!("connect api.example.invalid:{port} http/1.")));
    assert!(!headers.contains("authorization:"));
    assert!(!headers.contains("cookie:"));
    assert!(!headers.contains("synthetic-key"));
    assert!(!headers.contains("synthetic-input"));
    assert!(body.is_empty());
    stream
}

fn reject_connect(mut stream: TcpStream) {
    stream
        .write_all(
            b"HTTP/1.1 407 Proxy Authentication Required\r\n\
              Proxy-Authenticate: Basic realm=\"fixture\"\r\n\
              Content-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .unwrap();
}

fn assert_proxy_result(
    proxy: &TcpListener,
    client: thread::ScopedJoinHandle<'_, Result<Value, &'static str>>,
    expected: &'static str,
) {
    // Fail on an unexpected retry immediately instead of leaving WinHTTP
    // waiting for a second proxy response until its network timeout.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !client.is_finished() {
        assert_eq!(proxy.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
        assert!(Instant::now() < deadline, "proxy request did not finish");
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(client.join().unwrap(), Err(expected));
    assert_eq!(proxy.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn https_routes_only_send_connect_to_a_rejecting_proxy() {
    use crate::ai::{exchange, tests::task, Preferences};
    for (name, api, port) in [
        ("models", "chat", 443),
        ("connection", "chat", 8443),
        ("connection", "responses", 443),
        ("tabs", "responses", 8443),
    ] {
        let proxy = test_proxy();
        let proxy_port = Some(proxy.local_addr().unwrap().port());
        let base = format!("https://api.example.invalid:{port}/v1");
        let mut r = task(name, json!("ping"));
        r.config.api = api.into();
        r.config.base_url = base;
        r.config.proxy_port = proxy_port;
        let mut prefs = Preferences::default();
        if name == "tabs" {
            r.input = Some(json!([
                {"id":1,"host":"docs.example","title":"synthetic-input"},
                {"id":2,"host":"docs.example","title":"second"}
            ]));
            r.revision = Some(prefs.revision);
            prefs.current = Some(r.config.clone());
        } else {
            if name == "models" {
                r.input = None;
                r.config.model.clear();
            }
            r.config.auth = "bearer".into();
            r.key = "synthetic-key".into();
        }
        thread::scope(|scope| {
            let client = scope.spawn(|| exchange(&prefs, &r, &|| true));
            reject_connect(accept_connect(&proxy, &client, port));
            assert_proxy_result(&proxy, client, "proxy");
        });
    }
}

fn via_proxy(proxy: &TcpListener, active: impl Fn() -> bool) -> Result<Value, &'static str> {
    request(
        "https://api.example.invalid:8443/v1",
        "responses",
        Some("synthetic-key"),
        Some(&json!({"input": "synthetic-input"})),
        Some(proxy.local_addr().unwrap().port()),
        active,
    )
}

// A fresh manual request must reach the same proxy. Stop at CONNECT so the
// reserved .invalid authority never needs a service or a TLS certificate.
fn manual_retry(proxy: &TcpListener) {
    thread::scope(|scope| {
        let retry = scope.spawn(|| via_proxy(proxy, || true));
        reject_connect(accept_connect(proxy, &retry, 8443));
        assert_proxy_result(proxy, retry, "proxy");
    });
}

#[test]
fn proxy_disconnect_requires_manual_retry() {
    let proxy = test_proxy();
    thread::scope(|scope| {
        let client = scope.spawn(|| via_proxy(&proxy, || true));
        drop(accept_connect(&proxy, &client, 8443));
        assert_proxy_result(&proxy, client, "proxy");
    });
    manual_retry(&proxy);
}

#[test]
fn proxy_cancel_discards_late_reply_and_allows_retry() {
    let proxy = test_proxy();
    let active = AtomicBool::new(true);
    thread::scope(|scope| {
        let client = scope.spawn(|| via_proxy(&proxy, || active.load(Ordering::Acquire)));
        let pending = accept_connect(&proxy, &client, 8443);
        assert!(!client.is_finished());
        active.store(false, Ordering::Release);
        // The cancelled synchronous call can still be waiting for CONNECT
        // while its replacement reaches the proxy independently.
        manual_retry(&proxy);
        reject_connect(pending);
        assert_proxy_result(&proxy, client, "cancelled");
    });
}

#[test]
#[ignore = "creates unique synthetic local Windows credentials, never calls an external service"]
fn saved_model_loopback_acceptance() {
    use crate::ai::{tests::verify_synthetic_tasks, vault, Config, Preferences};
    use lapra_core::credentials::{CredentialStore, Entry, StoreError};
    struct Temp(std::path::PathBuf, String);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            let _ = vault::SystemStore.remove(Entry {
                address: &self.1,
                version: 2,
            });
        }
    }
    for (api, route) in [("chat", "chat/completions"), ("responses", "responses")] {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let file = std::env::temp_dir().join(format!("LapraShift-fake-{stamp}.json"));
        assert!(!file.exists());
        let base = format!("http://{}/test-{stamp}/v1", listener.local_addr().unwrap());
        let config = Config {
            source: "custom".into(),
            provider: "custom".into(),
            api: api.into(),
            base_url: base.clone(),
            model: "local-test".into(),
            auth: "bearer".into(),
            proxy_port: None,
        };
        let cleanup = Temp(file.clone(), base.clone());
        Preferences::default()
            .apply(&file, 1, Some(config), "synthetic-only")
            .unwrap();
        let prefs = Preferences::read(&file).unwrap();
        assert!(!std::fs::read_to_string(&file)
            .unwrap()
            .contains("synthetic-only"));
        thread::scope(|scope| {
            let client = scope.spawn(|| verify_synthetic_tasks(&prefs, Some(&file)));
            for (marker, text) in [
                ("ping", "OK"),
                ("API 参考", r#"{"groups":[{"name":"API","ids":[1,2]}]}"#),
                (
                    "startGB",
                    r#"{"deltaGB":1.4,"cpuPercent":null,"cause":null}"#,
                ),
                (
                    "Rust 生命周期指南",
                    r#"{"groups":[{"name":"学习","ids":[2,1]}]}"#,
                ),
                (
                    "2560",
                    r#"{"observations":["增加 512 MiB"],"uncertainties":["CPU 缺测"],"suggestions":["延长观测"]}"#,
                ),
            ] {
                let mut stream = accept(&listener, &client);
                let (headers, data) = read_request(&stream);
                assert!(headers.starts_with(&format!("post /test-{stamp}/v1/{route} ")));
                assert!(headers.contains("\r\nauthorization: bearer synthetic-only\r\n"));
                let body: Value = serde_json::from_slice(&data).unwrap();
                assert!(body["model"] == "local-test" && body.to_string().contains(marker));
                let payload=if api=="chat" {
                    json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":text}}]})
                }else{
                    json!({"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}]})
                }.to_string();
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",payload.len()).unwrap();
            }
            client.join().unwrap();
        });
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
        drop(cleanup);
        assert!(matches!(
            vault::SystemStore.read(Entry {
                address: &base,
                version: 2
            }),
            Err(StoreError::Missing)
        ));
    }
}

#[test]
fn model_list_uses_bearer_and_no_request_body() {
    let models = json!({"data": [{"id": "test/model"}]});
    let (headers, body, result) = exchange(
        "models",
        Some("fake-key"),
        None,
        "200 OK",
        &models.to_string(),
        false,
    );
    assert!(headers.starts_with("get /service/v1/models http/1."));
    assert!(headers.contains("\r\nauthorization: bearer fake-key\r\n"));
    assert!(!headers.contains("cookie:"));
    assert!(body.is_empty());
    assert_eq!(result, Ok(models));
}

#[test]
fn both_generation_routes_send_exact_json_without_implicit_credentials() {
    let payload = json!({"model":"test/model", "input":"合成数据"});
    for (api, suffix) in [("chat", "chat/completions"), ("responses", "responses")] {
        let (headers, body, result) = exchange(api, None, Some(&payload), "200 OK", "{}", false);
        assert!(headers.starts_with(&format!("post /service/v1/{suffix} http/1.")));
        assert!(headers.contains("content-type: application/json"));
        assert!(!headers.contains("authorization:"));
        assert!(!headers.contains("cookie:"));
        assert_eq!(body, serde_json::to_vec(&payload).unwrap());
        assert_eq!(result, Ok(json!({})));
    }
}

#[test]
fn no_redirect_or_retry_and_only_fixed_errors() {
    for (status, expected) in [
        ("307 Temporary Redirect\r\nLocation: /other", "protocol"),
        ("401 Unauthorized\r\nWWW-Authenticate: Negotiate", "auth"),
        ("404 Not Found", "not_found"),
        ("429 Too Many Requests\r\nRetry-After: 0", "rate"),
        ("503 Unavailable", "server"),
        ("504 Gateway Timeout", "timeout"),
        ("200 OK", "protocol"),
    ] {
        let (_, _, result) = exchange(
            "models",
            Some("fake-key"),
            None,
            status,
            "private error text",
            false,
        );
        assert_eq!(result, Err(expected));
    }
}

#[test]
fn cancelled_and_oversized_responses_are_discarded() {
    let (_, _, result) = exchange("models", None, None, "200 OK", "{}", true);
    assert_eq!(result, Err("cancelled"));
    let oversized = format!("{}[]", " ".repeat(MAX_RESPONSE));
    let (_, _, result) = exchange("models", None, None, "200 OK", &oversized, false);
    assert_eq!(result, Err("protocol"));
}
