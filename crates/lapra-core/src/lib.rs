use std::net::{Ipv4Addr, SocketAddr};
use std::num::NonZeroU16;

/// Returns the IPv4 loopback address for a proxy port, or `None` for port zero.
pub fn loopback_endpoint(port: u16) -> Option<SocketAddr> {
    NonZeroU16::new(port).map(endpoint)
}

fn endpoint(port: NonZeroU16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port.get()))
}

/// Proxy settings for a single application launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Leave the application's proxy settings unchanged.
    Inherit,
    /// Use an HTTP proxy on the IPv4 loopback interface.
    Http(NonZeroU16),
}

impl Route {
    /// Builds Chromium proxy arguments without launching a process.
    pub fn chromium_args(self) -> Vec<String> {
        match self {
            Self::Inherit => Vec::new(),
            Self::Http(port) => vec![format!("--proxy-server=http://{}", endpoint(port))],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_port_zero() {
        assert_eq!(loopback_endpoint(0), None);
    }

    #[test]
    fn accepts_both_port_limits_on_ipv4_loopback() {
        for port in [1, u16::MAX] {
            let expected = SocketAddr::from(([127, 0, 0, 1], port));
            assert_eq!(loopback_endpoint(port), Some(expected));
        }
    }

    #[test]
    fn inherit_adds_no_arguments() {
        assert!(Route::Inherit.chromium_args().is_empty());
    }

    #[test]
    fn http_adds_one_loopback_proxy_argument() {
        let route = Route::Http(NonZeroU16::new(10808).unwrap());
        assert_eq!(
            route.chromium_args(),
            ["--proxy-server=http://127.0.0.1:10808"]
        );
    }
}
