//! T3 desktop uses Chromium for the window and Node for some requests.
//! Never change the launcher, proxy rules, SSH or the remote service.
use crate::windows_snapshot::{candidates, same_path};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, &'static str>;
const IMAGE: &str = "T3 Code (Beta).exe";
const ALTERNATE: &str = "T3 Code.exe";
// Signed T3 Tools Windows 0.1.18.0 beta, originally installed per user.
pub const DIGEST: [u8; 32] = [
    0x9d, 0xdc, 0x9f, 0x41, 0x31, 0xed, 0xe8, 0x04, 0x58, 0x68, 0xd3, 0xe3, 0x74, 0x1e, 0x9d, 0x40,
    0x39, 0xfb, 0xe8, 0x94, 0xc7, 0x21, 0x9f, 0x7e, 0xa5, 0x46, 0x8b, 0xd6, 0xe1, 0xf0, 0x32, 0x33,
];

pub fn named(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        name.eq_ignore_ascii_case(IMAGE) || name.eq_ignore_ascii_case(ALTERNATE)
    })
}

fn installed() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("t3_missing")?)
            .join("Programs")
            .join("t3code")
            .join(IMAGE),
    )
}

pub fn matches_install(exe: &Path) -> Result<bool> {
    same_path(exe, &installed()?)
}

fn running_image() -> Result<Option<PathBuf>> {
    let mut result: Option<PathBuf> = None;
    for (path, _) in candidates(&[OsStr::new(IMAGE), OsStr::new(ALTERNATE)])? {
        if let Some(old) = &result {
            if !same_path(old, &path)? {
                return Err("ambiguous_target");
            }
        } else {
            result = Some(path);
        }
    }
    Ok(result)
}

pub fn locate() -> Result<PathBuf> {
    if let Some(path) = running_image()? {
        return Ok(path);
    }
    let path = installed()?;
    if !path.try_exists().map_err(|_| "access_denied")? {
        return Err("t3_missing");
    }
    Ok(path)
}

pub fn running(exe: &Path) -> Result<bool> {
    match running_image()? {
        Some(path) if !same_path(exe, &path)? => Err("ambiguous_target"),
        Some(_) => Ok(true),
        None => Ok(false),
    }
}
