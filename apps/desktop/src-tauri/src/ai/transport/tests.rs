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
fn invalid_requests_and_cancellation_never_connect() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    assert_eq!(
        request(&base, "models", None, None, || false),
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
            request(&base, api, key, payload.as_ref(), || true),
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
        let client =
            scope.spawn(|| request(&base, api, key, payload, || active.load(Ordering::SeqCst)));
        let timeout = Duration::from_secs(5);
        let deadline = Instant::now() + timeout;
        let mut stream = loop {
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
