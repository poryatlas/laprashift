use super::{Result, PAYLOAD};

pub(super) const CONNECTIONS: &[u8] =
    b"GET /connections HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n";
pub(super) const PROXIES: &[u8] =
    b"GET /proxies HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n";
const MAX_HEADER: usize = 16 * 1024;
const MAX_BODY: usize = 4 * 1024 * 1024;

fn content_length(header: &[u8]) -> Result<Option<usize>> {
    let mut lines = std::str::from_utf8(header)
        .map_err(|_| PAYLOAD)?
        .split("\r\n");
    let status = lines.next().ok_or(PAYLOAD)?;
    let mut fields = status.split(' ');
    if !matches!(fields.next(), Some("HTTP/1.0" | "HTTP/1.1"))
        || fields.next() != Some("200")
        || status.contains(['\r', '\n'])
    {
        return Err(PAYLOAD);
    }
    let mut length = None;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(PAYLOAD)?;
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || value.contains(['\r', '\n'])
            || name.eq_ignore_ascii_case("transfer-encoding")
            || name.eq_ignore_ascii_case("content-encoding")
        {
            return Err(PAYLOAD);
        }
        if name.eq_ignore_ascii_case("content-length") {
            let value = value.trim_matches([' ', '\t']);
            if length.is_some() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(PAYLOAD);
            }
            let count = value.parse::<usize>().map_err(|_| PAYLOAD)?;
            if count > MAX_BODY {
                return Err(PAYLOAD);
            }
            length = Some(count);
        }
    }
    Ok(length)
}

// HTTP/1.0 close-delimited or one exact Content-Length. Never follow redirects.
pub(super) fn body(mut read: impl FnMut(&mut [u8]) -> Result<usize>) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut chunk = [0; MAX_HEADER];
    let mut header = None;
    loop {
        let n = read(&mut chunk)?;
        let scan = bytes.len().saturating_sub(3);
        bytes.extend_from_slice(&chunk[..n]);
        if header.is_none() {
            let Some(i) = bytes[scan..].windows(4).position(|w| w == b"\r\n\r\n") else {
                if n == 0 || bytes.len() >= MAX_HEADER {
                    return Err(PAYLOAD);
                }
                continue;
            };
            let end = scan + i;
            if end + 4 > MAX_HEADER {
                return Err(PAYLOAD);
            }
            header = Some((end + 4, content_length(&bytes[..end])?));
        }
        let (start, expected) = header.ok_or(PAYLOAD)?;
        let size = bytes.len() - start;
        if size > expected.unwrap_or(MAX_BODY) || (n == 0 && expected.is_some_and(|e| e != size)) {
            return Err(PAYLOAD);
        }
        if n == 0 || expected == Some(size) {
            bytes.drain(..start);
            return Ok(bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::TIMEOUT;
    use super::*;
    use std::io::Read;

    fn split(mut data: &[u8]) -> Result<Vec<u8>> {
        body(|chunk| Ok(data.read(&mut chunk[..3]).unwrap()))
    }

    #[test]
    fn handles_split_delimiters_and_counts_bytes() {
        assert_eq!(split(b"HTTP/1.0 200 OK\r\n\r\n{}").unwrap(), b"{}");
        let message = "HTTP/1.1 200 OK\r\ncontent-length: 3\r\n\r\n测";
        assert_eq!(split(message.as_bytes()).unwrap(), "测".as_bytes());
    }

    #[test]
    fn rejects_unsafe_or_truncated_framing() {
        assert_eq!(split(b"HTTP/1.1 302 Found\r\n\r\n{}"), Err(PAYLOAD));
        for invalid in [
            "Content-Length: 4",
            "Content-Length: 4194305",
            "Content-Length: 2\r\nContent-length: 2",
            "Transfer-Encoding: chunked",
            "Content-Encoding: gzip",
            "malformed",
        ] {
            let text = format!("HTTP/1.0 200 OK\r\n{invalid}\r\n\r\n{{}}");
            assert_eq!(split(text.as_bytes()), Err(PAYLOAD));
        }
        assert_eq!(split(&vec![b'x'; MAX_HEADER]), Err(PAYLOAD));
        let mut over_limit = b"HTTP/1.0 200 OK\r\n\r\n".to_vec();
        over_limit.resize(over_limit.len() + MAX_BODY + 1, b'x');
        let mut stream = &over_limit[..];
        assert_eq!(body(|buf| Ok(stream.read(buf).unwrap())), Err(PAYLOAD));
        assert_eq!(body(|_| Err(TIMEOUT)), Err(TIMEOUT));
    }
}
