//! Shared child environment for apps using both Chromium and Node.
//! Build on the inherited environment without changing the launcher itself.
use lapra_core::Route;
use std::process::Command;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    Environment,
    Conflict,
}

type Result<T> = std::result::Result<T, Problem>;

fn with_loopbacks(existing: &str) -> Result<String> {
    let mut bypass = vec!["localhost", "127.0.0.1", "::1", "[::1]"];
    for part in existing.split(',').map(str::trim).filter(|v| !v.is_empty()) {
        if part == "*" {
            return Err(Problem::Conflict);
        }
        if !bypass.iter().any(|s| s.eq_ignore_ascii_case(part)) {
            bypass.push(part);
        }
    }
    Ok(bypass.join(","))
}

pub struct Environment {
    endpoint: String,
    bypass: String,
}

pub fn environment(route: Route) -> Result<Option<Environment>> {
    resolve(route, |key| std::env::var_os(key))
}

pub(crate) fn resolve(
    route: Route,
    value: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Result<Option<Environment>> {
    for key in ["ELECTRON_RUN_AS_NODE", "NODE_OPTIONS"] {
        if value(key).is_some_and(|v| !v.is_empty()) {
            return Err(Problem::Environment);
        }
    }
    let Some(endpoint) = route.http_uri() else {
        return Ok(None);
    };
    for key in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NODE_USE_ENV_PROXY",
        "REQUEST_METHOD",
    ] {
        if let Some(v) = value(key).filter(|v| !v.is_empty()) {
            let raw = v.to_str().ok_or(Problem::Conflict)?;
            let allowed = match key {
                "NODE_USE_ENV_PROXY" => raw == "1",
                "REQUEST_METHOD" => false,
                _ => raw == endpoint || raw.strip_suffix('/') == Some(&endpoint),
            };
            if !allowed {
                return Err(Problem::Conflict);
            }
        }
    }
    let existing = value("NO_PROXY").unwrap_or_default();
    let bypass = with_loopbacks(existing.to_str().ok_or(Problem::Conflict)?)?;
    Ok(Some(Environment { endpoint, bypass }))
}

impl Environment {
    pub fn apply(self, command: &mut Command) {
        command
            .arg(format!("--proxy-server={}", self.endpoint))
            .env("HTTP_PROXY", &self.endpoint)
            .env("HTTPS_PROXY", &self.endpoint)
            .env("NODE_USE_ENV_PROXY", "1")
            .env("NO_PROXY", self.bypass);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::{OsStr, OsString};

    #[test]
    fn proxy_arguments_match_both_stacks_and_exceptions_survive() {
        let route = Route::from_port(Some(10918)).unwrap();
        let config = resolve(route, |k| {
            (k == "NO_PROXY")
                .then(|| OsString::from(" LOCALHOST, .test.local,127.0.0.1,.TEST.local, host:42"))
        })
        .unwrap()
        .unwrap();
        let mut command = Command::new("desktop.exe");
        config.apply(&mut command);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            route
                .chromium_args()
                .iter()
                .map(OsStr::new)
                .collect::<Vec<_>>()
        );
        let vars: std::collections::BTreeMap<_, _> = command
            .get_envs()
            .map(|(key, value)| (key.to_str().unwrap(), value.unwrap().to_str().unwrap()))
            .collect();
        assert_eq!(vars.len(), 4);
        assert_eq!(vars["HTTP_PROXY"], "http://127.0.0.1:10918");
        assert_eq!(vars["HTTPS_PROXY"], vars["HTTP_PROXY"]);
        assert_eq!(vars["NODE_USE_ENV_PROXY"], "1");
        assert_eq!(
            vars["NO_PROXY"],
            "localhost,127.0.0.1,::1,[::1],.test.local,host:42"
        );
    }

    #[test]
    fn incompatible_values_stop_only_the_requested_mode() {
        for (key, value) in [
            ("HTTP_PROXY", "http://127.0.0.1:9"),
            ("ALL_PROXY", "socks5://localhost:7"),
            ("NO_PROXY", "test,*"),
            ("NODE_USE_ENV_PROXY", "0"),
        ] {
            let read = |k: &str| (k == key).then(|| OsString::from(value));
            assert!(matches!(
                resolve(Route::from_port(Some(1)).unwrap(), read),
                Err(Problem::Conflict)
            ));
            assert!(matches!(resolve(Route::Inherit, read), Ok(None)));
        }
        assert!(matches!(
            resolve(Route::Inherit, |k| (k == "ELECTRON_RUN_AS_NODE")
                .then(|| "1".into())),
            Err(Problem::Environment)
        ));
    }
}
