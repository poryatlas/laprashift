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

pub fn named(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        name.eq_ignore_ascii_case(IMAGE) || name.eq_ignore_ascii_case(ALTERNATE)
    })
}

pub(crate) fn installed() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("t3_missing")?)
            .join("Programs")
            .join("t3code")
            .join(IMAGE),
    )
}

pub fn matches_install(exe: &Path) -> Result<bool> {
    if same_path(exe, &installed()?)? {
        return Ok(true);
    }
    // Machine-wide installs may be selected explicitly. Do not scan program
    // directories or silently move a preference between installations.
    if let Some(base) = std::env::var_os("ProgramFiles") {
        for folder in ["t3code", "T3 Code (Beta)"] {
            if same_path(exe, &Path::new(&base).join(folder).join(IMAGE))? {
                return Ok(true);
            }
        }
    }
    Ok(false)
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
