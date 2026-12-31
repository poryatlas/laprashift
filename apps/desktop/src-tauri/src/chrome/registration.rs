//! The packaged manifest uses a relative path beside the desktop executable.
//! Installation is explicit, scoped to this user, and never replaces a different registration.
use super::{transport, Result};
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};
const KEY: &str = r"Software\Google\Chrome\NativeMessagingHosts\io.github.poryatlas.laprashift";
const MANIFEST: &str = "laprashift-chrome.json";
pub(super) const HOST: &str = "laprashift-chrome.exe";

fn manifest() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|_| "host_missing")?;
    if !exe
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("LapraShift.exe"))
    {
        return Err("host_missing");
    }
    Ok(exe.with_file_name(MANIFEST))
}

fn validate(path: &Path) -> Result<()> {
    let body = std::fs::read(path).map_err(|_| "host_missing")?;
    let data: serde_json::Value = serde_json::from_slice(&body).map_err(|_| "host_missing")?;
    if data["name"] != "io.github.poryatlas.laprashift"
        || data["type"] != "stdio"
        || data["path"] != HOST
        || data["allowed_origins"] != serde_json::json!([transport::ORIGIN])
        || !path.with_file_name(HOST).is_file()
    {
        return Err("host_missing");
    }
    Ok(())
}

fn current() -> Result<Option<PathBuf>> {
    let key: Vec<_> = KEY.encode_utf16().chain([0]).collect();
    let mut buffer = vec![0u16; 32768];
    let mut bytes = std::mem::size_of_val(&buffer[..]) as u32;
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            null(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    match code {
        ERROR_FILE_NOT_FOUND => Ok(None),
        ERROR_SUCCESS if bytes >= 2 && bytes.is_multiple_of(2) => {
            buffer.truncate(bytes as usize / 2);
            if buffer.pop() != Some(0) || buffer.contains(&0) {
                return Err("conflict");
            }
            Ok(Some(OsString::from_wide(&buffer).into()))
        }
        _ => Err("conflict"),
    }
}

// Preserve the option to remove this installation even when a file is missing.
pub(super) fn status() -> (bool, bool) {
    let Ok(path) = manifest() else {
        return (false, false);
    };
    let registered = current().is_ok_and(|p| p.as_ref() == Some(&path));
    (registered, registered && validate(&path).is_err())
}

fn needs_write(path: &Path, existing: Option<&Path>, install: bool) -> Result<bool> {
    match existing {
        Some(old) if old != path => Err("conflict"),
        Some(_) => Ok(!install),
        None => Ok(install),
    }
}

pub(super) fn change(install: bool) -> Result<()> {
    let path = manifest()?;
    if install {
        validate(&path)?
    }
    if !needs_write(&path, current()?.as_deref(), install)? {
        return Ok(());
    }
    let key: Vec<_> = KEY.encode_utf16().chain([0]).collect();
    let code = if install {
        let data: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                null(),
                REG_SZ,
                data.as_ptr().cast(),
                std::mem::size_of_val(&data[..]) as u32,
            )
        }
    } else {
        // Only remove our own default value. Never delete a user's other values.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), null()) }
    };
    if code != ERROR_SUCCESS || (current()?.as_ref() == Some(&path)) != install {
        return Err("verify");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registration_decisions_are_local_and_reversible_without_touching_the_registry() {
        let here = Path::new("current/host.json");
        let old = Path::new("previous/host.json");
        assert_eq!(needs_write(here, None, true), Ok(true));
        assert_eq!(needs_write(here, None, false), Ok(false));
        assert_eq!(needs_write(here, Some(here), true), Ok(false));
        assert_eq!(needs_write(here, Some(here), false), Ok(true));
        for next in [true, false] {
            assert_eq!(needs_write(here, Some(old), next), Err("conflict"))
        }
        let m: serde_json::Value =
            serde_json::from_str(include_str!("../../laprashift-chrome.json")).unwrap();
        assert_eq!(m["allowed_origins"], serde_json::json!([transport::ORIGIN]));
        assert_eq!(m["path"], HOST);
    }
}
