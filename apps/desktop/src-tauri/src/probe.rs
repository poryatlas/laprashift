use lapra_core::loopback_endpoint;
use std::io;
use std::net::TcpStream;
use std::time::Duration;

/// Try a single TCP connection without sending a proxy request.
pub fn check(port: u16) -> Result<bool, &'static str> {
    if port == 0 {
        return Err("invalid_port");
    }
    Ok(connect(port).is_ok())
}

pub(crate) fn connect(port: u16) -> io::Result<()> {
    let address = loopback_endpoint(port).ok_or(io::ErrorKind::InvalidInput)?;
    TcpStream::connect_timeout(&address, Duration::from_secs(1)).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{ErrorKind, Read};
    use std::net::{Ipv4Addr, TcpListener};
    use std::time::Instant;

    const TIMEOUT: Duration = Duration::from_secs(2);

    #[test]
    fn rejects_zero_before_connecting() {
        assert_eq!(check(0), Err("invalid_port"));
    }

    #[test]
    fn accepts_an_ordinary_listener_without_a_proxy_handshake() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(check(port), Ok(true));

        // Bound both waits even if a regression skips the connection or holds it open.
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + TIMEOUT;
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("expected a loopback connection: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
        assert_eq!(stream.read(&mut [0]).unwrap(), 0, "expected immediate EOF");
    }

    #[test]
    fn reports_a_non_listening_port_as_unreachable() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let client = TcpStream::connect_timeout(&listener.local_addr().unwrap(), TIMEOUT).unwrap();
        // The connected client keeps its source port allocated without listening on it.
        let port = client.local_addr().unwrap().port();
        assert_eq!(check(port), Ok(false));
    }
}
