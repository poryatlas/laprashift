//! Telegram Desktop discovery only. The client owns its profile and proxy settings.
use crate::target::local_exe;
use crate::windows_snapshot::{candidates, same_path};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf, Prefix};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_SZ,
    RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY,
};

type Result<T> = std::result::Result<T, &'static str>;
const EXE: &str = "Telegram.exe";

fn registered_dir(hive: HKEY, view: u32) -> Option<PathBuf> {
    let key = w!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{53F49750-6209-4FBF-9CA8-7A333C87D1ED}_is1"
    );
    let mut buffer = vec![0u16; 32768];
    let mut bytes = std::mem::size_of_val(&buffer[..]) as u32;
    // Read only the install directory. RegGetValueW counts the NUL in the
    // returned byte length. Neither the uninstall command nor a URI is used.
    let status = unsafe {
        RegGetValueW(
            hive,
            key,
            w!("InstallLocation"),
            view | RRF_RT_REG_SZ | RRF_NOEXPAND,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS || !bytes.is_multiple_of(2) {
        return None;
    }
    let value = buffer.get(..bytes as usize / 2)?.strip_suffix(&[0])?;
    String::from_utf16(value).ok().map(PathBuf::from)
}

// Accept a plain directory only. Never split a command line or expand variables.
fn install_image(dir: &Path) -> Option<PathBuf> {
    let mut parts = dir.components();
    if !matches!(parts.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        || parts.next() != Some(Component::RootDir)
        || dir.file_name().is_none()
    {
        return None;
    }
    for part in parts {
        let Component::Normal(name) = part else {
            return None;
        };
        let name = name.to_str()?;
        let lower = name.to_ascii_lowercase();
        if name.chars().any(char::is_control)
            || name.contains(['"', ':', '<', '>', '|', '*', '?'])
            || name.ends_with(['.', ' '])
            || lower.ends_with(".exe")
            || lower.contains(".exe ")
        {
            return None;
        }
    }
    Some(dir.join(EXE))
}

fn resolve(path: &Path) -> Option<PathBuf> {
    local_exe(path).ok()?;
    let path = std::fs::canonicalize(path).ok()?;
    local_exe(&path).ok()?;
    (path.file_name()?.eq_ignore_ascii_case(EXE) && path.is_file()).then_some(path)
}

// Multiple PIDs and registry views may refer to one image. A different
// installation must also block a launch after the user selected an image.
fn unique(
    paths: impl IntoIterator<Item = PathBuf>,
    selected: Option<&Path>,
) -> Result<Option<PathBuf>> {
    let mut found: Option<PathBuf> = None;
    for path in paths {
        if let Some(other) = selected.or(found.as_deref()) {
            if !same_path(other, &path)? {
                return Err("ambiguous_target");
            }
        }
        found = Some(path);
    }
    Ok(found)
}

fn active(selected: Option<&Path>) -> Result<Option<PathBuf>> {
    let processes = candidates(&[OsStr::new(EXE)])?;
    unique(processes.into_iter().map(|(path, _)| path), selected)
}

pub(crate) fn running(exe: &Path) -> Result<bool> {
    Ok(active(Some(exe))?.is_some())
}

pub(crate) fn locate() -> Result<PathBuf> {
    if let Some(path) = active(None)? {
        return resolve(&path).ok_or("invalid_target");
    }
    let registered = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .flat_map(|hive| {
            [RRF_SUBKEY_WOW6464KEY, RRF_SUBKEY_WOW6432KEY]
                .into_iter()
                .filter_map(move |view| registered_dir(hive, view))
        });
    let defaults = [
        ("APPDATA", "Telegram Desktop"),
        ("LOCALAPPDATA", r"Programs\Telegram Desktop"),
        ("ProgramFiles", "Telegram Desktop"),
        ("ProgramFiles(x86)", "Telegram Desktop"),
        ("ProgramW6432", "Telegram Desktop"),
    ]
    .into_iter()
    .filter_map(|(var, subdir)| std::env::var_os(var).map(|root| PathBuf::from(root).join(subdir)));
    let installed = registered
        .chain(defaults)
        .filter_map(|dir| install_image(&dir))
        .filter_map(|path| resolve(&path));
    unique(installed, None)?.ok_or("telegram_missing")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_appends_the_fixed_executable_to_a_disk_directory() {
        assert_eq!(
            install_image(Path::new(r"D:\应用\Telegram Desktop\")),
            Some(PathBuf::from(r"D:\应用\Telegram Desktop\Telegram.exe"))
        );
        for dir in [
            "",
            r"Telegram Desktop",
            r"C:Telegram Desktop",
            r"\\server\share\Telegram Desktop",
            r"\\?\UNC\server\share\Telegram Desktop",
            r"\\.\C:\apps",
            r"C:\apps\..\other",
            r"C:\apps:stream",
            r#""C:\Telegram Desktop\Telegram.exe" -workdir tmp"#,
            r"C:\apps\TELEGRAM.EXE -many",
            r"C:\apps\Telegram.exe",
            "C:\\apps\0other",
        ] {
            assert_eq!(install_image(Path::new(dir)), None, "{dir:?}");
        }
    }

    #[test]
    fn deduplicates_installations_and_rechecks_the_selected_path() {
        let exe = PathBuf::from(r"\\?\D:\应用\Telegram.exe");
        let alias = PathBuf::from(r"d:\应用\TELEGRAM.EXE");
        let other = PathBuf::from(r"D:\portable\Telegram.exe");
        assert_eq!(unique([], Some(&exe)), Ok(None));
        assert_eq!(
            unique([alias.clone(), exe.clone()], None),
            Ok(Some(exe.clone()))
        );
        assert!(unique([alias.clone()], Some(&exe)).unwrap().is_some());
        assert_eq!(
            unique([alias, other.clone()], None),
            Err("ambiguous_target")
        );
        assert_eq!(unique([other], Some(&exe)), Err("ambiguous_target"));
    }
}
