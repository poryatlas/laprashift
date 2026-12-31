//! Track the newest signed Stable image under this user's installation.
use crate::windows_snapshot::{candidates, discover, same_path};
use lapra_core::{Capability, Route};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T> = std::result::Result<T, &'static str>;

fn root() -> Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|local| PathBuf::from(local).join("Discord"))
        .ok_or("discord_missing")
}

pub(crate) fn version(dir: &str) -> Option<[u32; 3]> {
    let mut parts = dir.strip_prefix("app-")?.split('.');
    let mut result = [0; 3];
    for value in &mut result {
        let part = parts.next()?;
        if part.is_empty()
            || (part.len() > 1 && part.starts_with('0'))
            || !part.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        *value = part.parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}

fn newest(root: &Path) -> Result<PathBuf> {
    let mut latest = None;
    for item in fs::read_dir(root).map_err(|_| "discord_missing")? {
        let item = item.map_err(|_| "access_denied")?;
        let Some(build) = version(&item.file_name().to_string_lossy()) else {
            continue;
        };
        let file = item.path().join("Discord.exe");
        if file.try_exists().map_err(|_| "access_denied")?
            && latest.as_ref().is_none_or(|(v, _)| build > *v)
        {
            latest = Some((build, file));
        }
    }
    latest.map(|(_, path)| path).ok_or("discord_missing")
}

pub(crate) fn installed() -> Result<PathBuf> {
    newest(&root()?)
}

pub(crate) fn build(path: &Path) -> Option<[u32; 3]> {
    let dir = path.parent()?.file_name()?.to_str()?;
    let build = version(dir)?;
    let expected = root().ok()?.join(dir).join("Discord.exe");
    same_path(path, &expected).ok()?.then_some(build)
}

pub fn locate() -> Result<PathBuf> {
    match discover("discord") {
        Err("not_running") => installed(),
        other => other,
    }
}

pub fn matches_install(path: &Path) -> Result<bool> {
    Ok(build(path).is_some() && same_path(path, &installed()?)?)
}

// An updater or a different version can take over the same single instance.
// Block the launch across versions without attributing their sockets to this one.
pub fn running(exe: &Path) -> Result<bool> {
    let mut running = false;
    for (path, _) in candidates(&[OsStr::new("Discord.exe"), OsStr::new("Update.exe")])? {
        if path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("Update.exe"))
        {
            if same_path(&path, &root()?.join("Update.exe"))? {
                return Err("discord_updated");
            }
        } else if same_path(exe, &path)? {
            running = true;
        } else {
            return Err("ambiguous_target");
        }
    }
    Ok(running)
}

fn acceptable(key: &str, value: &str, uri: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    match key {
        "ALL_PROXY" | "HTTP_PROXY" | "HTTPS_PROXY" => {
            value == uri || value.strip_suffix('/') == Some(uri)
        }
        "NO_PROXY" => value.split(',').all(|v| {
            matches!(v.trim(), "127.0.0.1" | "::1" | "[::1]")
                || v.trim().eq_ignore_ascii_case("localhost")
        }),
        "NODE_USE_ENV_PROXY" => value == "0",
        _ => false,
    }
}

pub fn validate_environment(route: Route) -> Result<()> {
    if ["ELECTRON_RUN_AS_NODE", "NODE_OPTIONS"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
    {
        return Err("discord_environment");
    }
    let Some(uri) = Capability::DiscordStable.all_proxy(route) else {
        return Ok(());
    };
    for key in [
        "ALL_PROXY",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "NO_PROXY",
        "NODE_USE_ENV_PROXY",
        "REQUEST_METHOD",
    ] {
        if let Some(value) = std::env::var_os(key) {
            if !value.to_str().is_some_and(|s| acceptable(key, s, &uri)) {
                return Err("proxy_conflict");
            }
        }
    }
    Ok(())
}

pub fn configure(command: &mut Command, route: Route) {
    if let Some(uri) = Capability::DiscordStable.all_proxy(route) {
        command.args(route.chromium_args()).env("ALL_PROXY", uri);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_extra_switches_or_global_environment_changes() {
        let before = std::env::var_os("ALL_PROXY");
        let mut command = Command::new("Discord.exe");
        configure(&mut command, Route::Inherit);
        assert_eq!(command.get_args().count(), 0);
        assert_eq!(command.get_envs().count(), 0);
        configure(&mut command, Route::from_port(Some(8123)).unwrap());
        let uri = OsStr::new("http://127.0.0.1:8123");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["--proxy-server=http://127.0.0.1:8123"]
        );
        assert_eq!(
            command.get_envs().collect::<Vec<_>>(),
            [(OsStr::new("ALL_PROXY"), Some(uri))]
        );
        assert_eq!(std::env::var_os("ALL_PROXY"), before);
    }

    #[test]
    fn never_override_conflicting_settings_or_delete_exceptions() {
        let uri = "http://127.0.0.1:10808";
        assert!(acceptable("ALL_PROXY", uri, uri));
        assert!(acceptable("NO_PROXY", "localhost,127.0.0.1,::1,[::1]", uri));
        for (key, value) in [
            ("ALL_PROXY", "socks5://127.0.0.1:10808"),
            ("HTTPS_PROXY", "http://127.0.0.1:10809"),
            ("NO_PROXY", "*"),
            ("NO_PROXY", "localhost,example.org"),
            ("NODE_USE_ENV_PROXY", "1"),
            ("ELECTRON_RUN_AS_NODE", "1"),
        ] {
            assert!(!acceptable(key, value, uri));
        }
    }

    #[test]
    fn stable_directories_are_compared_numerically() {
        assert!(version("app-1.0.10000") > version("app-1.0.9275"));
        for dir in [
            "app-1.0.9275-old",
            "app-1.0.09275",
            "app-1.0.9275.1",
            "app-1.0",
            "xapp-1.0.9275",
        ] {
            assert_eq!(version(dir), None);
        }
    }
}
