//! One synchronous, anonymous HEAD through the selected HTTP listener.
use super::Target;
use lapra_core::loopback_endpoint;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{from_mut, from_ref, null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;

const UNAVAILABLE: &str = "probe_unavailable";

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, &'static str> {
        if raw.is_null() {
            return Err(UNAVAILABLE);
        }
        Ok(Self(raw))
    }

    // The value must match the WinHTTP option's documented type.
    unsafe fn set<T>(&self, option: u32, value: T) -> Result<(), &'static str> {
        if WinHttpSetOption(
            self.0,
            option,
            from_ref(&value).cast(),
            size_of::<T>() as u32,
        ) == 0
        {
            return Err(UNAVAILABLE);
        }
        Ok(())
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub(super) fn check(
    port: u16,
    target: Target,
    active: &dyn Fn() -> bool,
) -> Result<u16, &'static str> {
    let (host, path) = target.remote().ok_or(UNAVAILABLE)?;
    head(port, host, path, active)
}

fn head(
    port: u16,
    host: &'static str,
    path: &'static str,
    active: &dyn Fn() -> bool,
) -> Result<u16, &'static str> {
    let endpoint = loopback_endpoint(port).ok_or("invalid_port")?;
    let proxy = wide(&endpoint.to_string());
    let host = wide(host);
    let path = wide(path);
    // Synchronous calls only. Strings outlive the request and each child
    // handle closes before its parent, including on early returns.
    unsafe {
        // A single named HTTP proxy in host:port form, with no bypass list.
        let session = Handle::new(WinHttpOpen(
            null(),
            WINHTTP_ACCESS_TYPE_NAMED_PROXY,
            proxy.as_ptr(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 1_000, 2_000, 3_000, 5_000) == 0 {
            return Err(UNAVAILABLE);
        }
        session.set(WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, 5_000u32)?;
        session.set(WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE, 32 * 1024u32)?;
        session.set(WINHTTP_OPTION_CONNECT_RETRIES, 1u32)?;
        session.set(
            WINHTTP_OPTION_FAILED_CONNECTION_RETRIES,
            WINHTTP_FAILED_CONNECTION_RETRIES::default(),
        )?;
        session.set(WINHTTP_OPTION_DISABLE_SECURE_PROTOCOL_FALLBACK, 1i32)?;

        let connection = Handle::new(WinHttpConnect(
            session.0,
            host.as_ptr(),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("HEAD"),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        request.set(
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_AUTHENTICATION
                | WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_KEEP_ALIVE,
        )?;
        request.set(
            WINHTTP_OPTION_AUTOLOGON_POLICY,
            WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        )?;
        request.set(WINHTTP_OPTION_RECEIVE_PROXY_CONNECT_RESPONSE, 1i32)?;
        if !active() {
            return Err("quality_cancelled");
        }
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(request_error(GetLastError()));
        }
        status(&request)
    }
}

fn status(request: &Handle) -> Result<u16, &'static str> {
    // A refused CONNECT can expose the proxy's own HTTP response. Never
    // count it as a response from the HTTPS target.
    let mut from_proxy = 0i32;
    let mut len = size_of::<i32>() as u32;
    let mut code = 0u32;
    unsafe {
        if WinHttpQueryOption(
            request.0,
            WINHTTP_OPTION_IS_PROXY_CONNECT_RESPONSE,
            from_mut(&mut from_proxy).cast(),
            &mut len,
        ) == 0
        {
            return Err(UNAVAILABLE);
        }
        if from_proxy != 0 {
            return Err("proxy_connect");
        }
        len = size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            from_mut(&mut code).cast(),
            &mut len,
            null_mut(),
        ) == 0
        {
            return Err(request_error(GetLastError()));
        }
    }
    match code {
        HTTP_STATUS_PROXY_AUTH_REQ => Err("proxy_connect"),
        100..=599 => Ok(code as u16),
        _ => Err("request_failed"),
    }
}

fn request_error(code: u32) -> &'static str {
    match code {
        ERROR_WINHTTP_TIMEOUT => "timeout",
        ERROR_WINHTTP_CANNOT_CONNECT | ERROR_WINHTTP_LOGIN_FAILURE => "proxy_connect",
        ERROR_WINHTTP_SECURE_FAILURE
        | ERROR_WINHTTP_SECURE_CHANNEL_ERROR
        | ERROR_WINHTTP_SECURE_CERT_CN_INVALID
        | ERROR_WINHTTP_SECURE_CERT_DATE_INVALID
        | ERROR_WINHTTP_SECURE_CERT_REVOKED
        | ERROR_WINHTTP_SECURE_CERT_REV_FAILED
        | ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE
        | ERROR_WINHTTP_SECURE_INVALID_CA
        | ERROR_WINHTTP_SECURE_INVALID_CERT
        | ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED => "tls",
        _ => "request_failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{ErrorKind, Read, Write};
    use std::net::{Ipv4Addr, TcpListener};
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn rejects_invalid_inputs_before_opening_a_session() {
        assert_eq!(check(0, Target::Microsoft, &|| true), Err("invalid_port"));
        assert_eq!(check(1, Target::Local, &|| true), Err(UNAVAILABLE));
    }

    #[test]
    fn stop_during_setup_prevents_the_connect_request() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(
            head(port, "quality-test.invalid", "/", &|| false),
            Err("quality_cancelled")
        );
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }

    #[test]
    fn returns_only_fixed_transport_errors() {
        assert_eq!(request_error(ERROR_WINHTTP_TIMEOUT), "timeout");
        assert_eq!(request_error(ERROR_WINHTTP_SECURE_INVALID_CA), "tls");
        assert_eq!(request_error(ERROR_WINHTTP_CANNOT_CONNECT), "proxy_connect");
        assert_eq!(
            request_error(ERROR_WINHTTP_RESEND_REQUEST),
            "request_failed"
        );
    }

    #[test]
    fn proxy_challenge_is_not_a_target_response_and_never_retried() {
        assert_connect_rejected(
            "407 Proxy Authentication Required\r\nProxy-Authenticate: Negotiate",
        );
    }

    #[test]
    fn proxy_refusal_is_not_a_target_status() {
        assert_connect_rejected("403 Forbidden");
    }

    fn assert_connect_rejected(response: &str) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        // A literal loopback target may bypass the proxy on Windows. The
        // reserved .invalid name is only a CONNECT authority in this test.
        let client = thread::spawn(move || head(port, "quality-test.invalid", "/", &|| true));
        let timeout = Duration::from_secs(5);
        let deadline = Instant::now() + timeout;
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                    if client.is_finished() {
                        panic!("probe ended early: {:?}", client.join());
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("expected a loopback connection: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        let mut buf = [0; 4096];
        let mut n = 0;
        while !buf[..n].ends_with(b"\r\n\r\n") {
            let read = stream.read(&mut buf[n..]).unwrap();
            assert_ne!(read, 0);
            n += read;
        }
        let headers = std::str::from_utf8(&buf[..n]).unwrap().to_ascii_lowercase();
        assert!(headers.starts_with("connect quality-test.invalid:443 http/1."));
        assert!(!headers.contains("authorization:"));
        assert!(!headers.contains("cookie:"));
        write!(
            stream,
            "HTTP/1.1 {response}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        drop(stream);
        assert_eq!(client.join().unwrap(), Err("proxy_connect"));
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }
}
