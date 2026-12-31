//! One synchronous request, direct or via a selected loopback HTTP proxy.
use serde_json::Value;
use std::ffi::c_void;
use std::mem::size_of;
use std::net::Ipv4Addr;
use std::ptr::{from_mut, from_ref, null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;

const MAX_REQUEST: usize = 256 * 1024;
const MAX_RESPONSE: usize = 2 * 1024 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(45);
const INVALID: &str = "invalid";

struct Endpoint<'a> {
    host: &'a str,
    port: u16,
    secure: bool,
    path: &'a str,
}

pub(super) fn validate_base(base: &str) -> Result<(), &'static str> {
    validate_proxy(base, None)
}

pub(super) fn validate_proxy(base: &str, proxy_port: Option<u16>) -> Result<(), &'static str> {
    endpoint(base, proxy_port).map(|_| ())
}

// Accept a restricted, canonical spelling so the reviewed address and the
// host, port and path used by WinHTTP cannot differ through URL normalization.
fn endpoint(base: &str, proxy_port: Option<u16>) -> Result<Endpoint<'_>, &'static str> {
    if base.len() > 512 {
        return Err(INVALID);
    }
    let (scheme, rest) = base.split_once("://").ok_or(INVALID)?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match authority.split_once(':') {
        Some((host, digits)) => {
            if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(INVALID);
            }
            (host, digits.parse::<u16>().map_err(|_| INVALID)?)
        }
        None if scheme == "https" => (authority, INTERNET_DEFAULT_HTTPS_PORT),
        None => return Err(INVALID),
    };
    let host = match scheme {
        "https" if valid_host(host) => host,
        // Never send cleartext via DNS, even for the localhost alias.
        "http" if matches!(host, "127.0.0.1" | "localhost") => "127.0.0.1",
        _ => return Err(INVALID),
    };
    if let Some(port) = proxy_port {
        if port == 0
            || scheme != "https"
            || host == "localhost"
            || host.ends_with(".localhost")
            || host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
        {
            return Err(INVALID);
        }
    }
    for segment in path.split('/').skip(1) {
        if matches!(segment, "" | "." | "..")
            || !segment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
            || matches!(
                segment.to_ascii_lowercase().as_str(),
                "models" | "responses" | "completions" | "embeddings"
            )
        {
            return Err(INVALID);
        }
    }
    Ok(Endpoint {
        host,
        port,
        secure: scheme == "https",
        path,
    })
}

fn valid_host(host: &str) -> bool {
    host.parse::<Ipv4Addr>().is_ok()
        || (host.len() <= 253
            && host
                .rsplit('.')
                .next()
                .is_some_and(|last| last.starts_with(|c: char| c.is_ascii_lowercase()))
            && host.split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            }))
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, &'static str> {
        if raw.is_null() {
            return Err(last_error());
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
            return Err(last_error());
        }
        Ok(())
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn last_error() -> &'static str {
    request_error(false)
}

fn request_error(via_proxy: bool) -> &'static str {
    match unsafe { GetLastError() } {
        ERROR_WINHTTP_CANNOT_CONNECT
        | ERROR_WINHTTP_CONNECTION_ERROR
        | ERROR_WINHTTP_LOGIN_FAILURE
        | ERROR_WINHTTP_INVALID_SERVER_RESPONSE
            if via_proxy =>
        {
            "proxy"
        }
        ERROR_WINHTTP_TIMEOUT => "timeout",
        ERROR_WINHTTP_HEADER_SIZE_OVERFLOW | ERROR_WINHTTP_INVALID_SERVER_RESPONSE => "protocol",
        _ => "network",
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub(super) fn request(
    base: &str,
    api: &str,
    key: Option<&str>,
    payload: Option<&Value>,
    proxy_port: Option<u16>,
    active: impl Fn() -> bool,
) -> Result<Value, &'static str> {
    let target = endpoint(base, proxy_port)?;
    let (method, suffix) = match (api, payload) {
        ("models", None) => (w!("GET"), "/models"),
        ("chat", Some(_)) => (w!("POST"), "/chat/completions"),
        ("responses", Some(_)) => (w!("POST"), "/responses"),
        _ => return Err(INVALID),
    };
    let mut headers = String::from("Accept: application/json\r\n");
    if let Some(key) = key {
        if key.is_empty() || key.len() > 4096 || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(INVALID);
        }
        headers.push_str("Authorization: Bearer ");
        headers.push_str(key);
        headers.push_str("\r\n");
    }
    let body = if let Some(payload) = payload {
        headers.push_str("Content-Type: application/json\r\n");
        serde_json::to_vec(payload).map_err(|_| INVALID)?
    } else {
        Vec::new()
    };
    if body.len() > MAX_REQUEST {
        return Err(INVALID);
    }
    let deadline = Instant::now() + TIME_LIMIT;
    let check = || {
        if !active() {
            Err("cancelled")
        } else if Instant::now() >= deadline {
            Err("timeout")
        } else {
            Ok(())
        }
    };
    // A synchronous call may fail after cancellation. Capture GetLastError
    // before invoking the callback, but discard late failures as well as data.
    let finish_io = |ok, via_proxy| {
        let result = if ok == 0 {
            Err(request_error(via_proxy))
        } else {
            Ok(())
        };
        check().and(result)
    };
    check()?;
    let host = wide(target.host);
    let path = wide(&format!("{}{suffix}", target.path));
    let flags = if target.secure {
        WINHTTP_FLAG_SECURE
    } else {
        0
    };
    let headers = wide(&headers);
    let len = body.len() as u32;
    let data = if len == 0 {
        null()
    } else {
        body.as_ptr().cast()
    };

    // A single named proxy, no bypass list or direct fallback. Keep the
    // original HTTPS host as the CONNECT target and TLS certificate name.
    let proxy = proxy_port.map(|port| wide(&format!("127.0.0.1:{port}")));
    let (access, proxy_name) = match &proxy {
        Some(name) => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, name.as_ptr()),
        None => (WINHTTP_ACCESS_TYPE_NO_PROXY, null()),
    };

    // Synchronous WinHTTP borrows all buffers until the call returns. Keep
    // the body alive through ReceiveResponse and close child handles first.
    unsafe {
        let session = Handle::new(WinHttpOpen(null(), access, proxy_name, null(), 0))?;
        if WinHttpSetTimeouts(session.0, 3_000, 5_000, 5_000, 30_000) == 0 {
            return Err(last_error());
        }
        session.set(WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, 30_000u32)?;
        session.set(WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE, 32 * 1024u32)?;
        session.set(WINHTTP_OPTION_CONNECT_RETRIES, 1u32)?;
        session.set(
            WINHTTP_OPTION_FAILED_CONNECTION_RETRIES,
            WINHTTP_FAILED_CONNECTION_RETRIES::default(),
        )?;
        session.set(WINHTTP_OPTION_DISABLE_SECURE_PROTOCOL_FALLBACK, 1i32)?;

        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), target.port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            method,
            path.as_ptr(),
            null(),
            null(),
            null(),
            flags,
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
        check()?;
        finish_io(
            WinHttpSendRequest(
                request.0,
                headers.as_ptr(),
                (headers.len() - 1) as u32,
                data,
                len,
                len,
                0,
            ),
            proxy.is_some(),
        )?;
        finish_io(
            WinHttpReceiveResponse(request.0, null_mut()),
            proxy.is_some(),
        )?;
        check_status(&request, proxy.is_some())?;
        let mut bytes = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let mut read = 0;
            finish_io(
                WinHttpReadData(
                    request.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                ),
                false,
            )?;
            if read == 0 {
                return serde_json::from_slice(&bytes).map_err(|_| "protocol");
            }
            if bytes.len() + read as usize > MAX_RESPONSE {
                return Err("protocol");
            }
            bytes.extend_from_slice(&buf[..read as usize]);
        }
    }
}

fn check_status(request: &Handle, via_proxy: bool) -> Result<(), &'static str> {
    let mut code = 0u32;
    let mut len = size_of::<u32>() as u32;
    unsafe {
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            from_mut(&mut code).cast(),
            &mut len,
            null_mut(),
        ) == 0
        {
            return Err(last_error());
        }
    }
    match code {
        200..=299 => Ok(()),
        401 | 403 => Err("auth"),
        404 => Err("not_found"),
        407 if via_proxy => Err("proxy"),
        408 | 504 => Err("timeout"),
        429 => Err("rate"),
        500..=599 => Err("server"),
        _ => Err("protocol"),
    }
}

#[cfg(test)]
mod tests;
