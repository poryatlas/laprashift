pub mod credentials;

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
    pub fn http_uri(self) -> Option<String> {
        match self {
            Self::Inherit => None,
            Self::Http(port) => Some(format!("http://{}", endpoint(port))),
        }
    }

    /// A missing port preserves the application's own configuration.
    pub fn from_port(port: Option<u16>) -> Result<Self, &'static str> {
        match port {
            None => Ok(Self::Inherit),
            Some(n) => NonZeroU16::new(n).map(Self::Http).ok_or("invalid_port"),
        }
    }

    /// Builds Chromium proxy arguments without launching a process.
    pub fn chromium_args(self) -> Vec<String> {
        self.http_uri()
            .map(|uri| format!("--proxy-server={uri}"))
            .into_iter()
            .collect()
    }
}

/// Granted by the native target resolver, never by a WebView argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    InspectOnly,
    InheritOnly,
    VerifyArguments,
    DiscordStable,
    T3Code,
    CodexDesktop,
    Telegram,
}

impl Capability {
    pub fn supports_proxy(self) -> bool {
        matches!(
            self,
            Self::VerifyArguments | Self::DiscordStable | Self::T3Code | Self::CodexDesktop
        )
    }

    /// Only this adapter needs an extra variable for its non-Chromium traffic.
    pub fn all_proxy(self, route: Route) -> Option<String> {
        if self == Self::DiscordStable {
            route.http_uri()
        } else {
            None
        }
    }
}

/// The preview accepts bare executables only. There is no shortcut or
/// user-supplied argument vector to merge with the fixed proxy switch.
pub fn plan_route(
    capability: Capability,
    running: bool,
    port: Option<u16>,
) -> Result<Route, &'static str> {
    if capability == Capability::InspectOnly {
        return Err("read_only");
    }
    if running {
        return Err("already_running");
    }
    let route = Route::from_port(port)?;
    if matches!(route, Route::Http(_)) && !capability.supports_proxy() {
        return Err("unsupported_proxy");
    }
    Ok(route)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_desktop_never_reuses_a_running_group_for_a_launch() {
        let host = Capability::CodexDesktop;
        for port in [None, Some(10808)] {
            assert_eq!(plan_route(host, true, port), Err("already_running"));
            let route = plan_route(host, false, port).unwrap();
            assert_eq!(route, Route::from_port(port).unwrap());
            assert_eq!(host.all_proxy(route), None);
        }
        assert_eq!(plan_route(host, false, Some(0)), Err("invalid_port"));
    }

    #[test]
    fn t3_and_telegram_have_independent_permissions() {
        use Capability::*;
        let route = plan_route(T3Code, false, Some(10808)).unwrap();
        assert_eq!(route.http_uri().as_deref(), Some("http://127.0.0.1:10808"));
        assert_eq!(T3Code.all_proxy(route), None);
        assert_eq!(
            plan_route(T3Code, true, Some(10808)),
            Err("already_running")
        );
        assert_eq!(
            plan_route(Telegram, false, Some(10808)),
            Err("unsupported_proxy")
        );
        assert_eq!(plan_route(Telegram, false, None), Ok(Route::Inherit));
        assert_eq!(plan_route(Telegram, true, None), Err("already_running"));
    }

    #[test]
    fn discord_uses_one_endpoint_for_both_stacks_only_at_cold_start() {
        use Capability::*;
        assert_eq!(
            plan_route(DiscordStable, true, Some(10808)),
            Err("already_running")
        );
        assert_eq!(DiscordStable.all_proxy(Route::Inherit), None);
        for port in [1, 10808, 65535] {
            let route = plan_route(DiscordStable, false, Some(port)).unwrap();
            let uri = DiscordStable.all_proxy(route).unwrap();
            assert_eq!(uri, format!("http://127.0.0.1:{port}"));
            assert_eq!(route.chromium_args(), [format!("--proxy-server={uri}")]);
            for other in [VerifyArguments, InspectOnly, InheritOnly] {
                assert_eq!(other.all_proxy(route), None);
            }
        }
    }

    #[test]
    fn unmanaged_apps_can_only_inherit_and_cannot_be_restarted() {
        use Capability::*;
        assert_eq!(plan_route(InspectOnly, false, None), Err("read_only"));
        assert_eq!(plan_route(InheritOnly, true, None), Err("already_running"));
        assert_eq!(plan_route(InheritOnly, false, None), Ok(Route::Inherit));
        assert_eq!(
            plan_route(InheritOnly, false, Some(8080)),
            Err("unsupported_proxy")
        );
        assert_eq!(
            plan_route(VerifyArguments, false, Some(0)),
            Err("invalid_port")
        );
        assert_eq!(
            plan_route(VerifyArguments, false, Some(1))
                .unwrap()
                .chromium_args(),
            ["--proxy-server=http://127.0.0.1:1"]
        );
    }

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
