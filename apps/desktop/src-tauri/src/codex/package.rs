//! Bind the current user's MSIX registration and AppExecLink to one desktop build.
use crate::target::local_exe;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::{
    ffi::{OsStrExt, OsStringExt},
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    APPMODEL_ERROR_NO_PACKAGE, ERROR_ACCESS_DENIED, ERROR_INSTALL_PACKAGE_NOT_FOUND,
    ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_FOUND, ERROR_PACKAGE_NOT_REGISTERED_FOR_USER,
    ERROR_SUCCESS, E_ACCESSDENIED,
};
use windows_sys::Win32::Globalization::lstrlenW;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    MAXIMUM_REPARSE_DATA_BUFFER_SIZE,
};
use windows_sys::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily, PACKAGE_FULL_NAME_MAX_LENGTH,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
use windows_sys::Win32::System::SystemServices::IO_REPARSE_TAG_APPEXECLINK;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};

const FAMILY: &str = "OpenAI.Codex_2p2nqsd0c76g0";
const FULL_NAME: &str = "OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0";

// AppxManifest.xml in FULL_NAME declares App and Skydive on app/ChatGPT.exe,
// with uap10:Parameters="--open-skydive" for Skydive. Pin the whole document
// so a different entry, argument or alias cannot be substituted.
const MANIFEST_LEN: usize = 11_003;
const MANIFEST_DIGEST: [u8; 32] = [
    0xf4, 0x79, 0x56, 0xd6, 0x6e, 0x0c, 0x34, 0x3b, 0xfb, 0x66, 0xb9, 0x8c, 0xbb, 0x7a, 0x7f, 0xfe,
    0x7b, 0xa3, 0x3d, 0xf8, 0x72, 0xa7, 0x55, 0x89, 0x51, 0x1a, 0x56, 0x8a, 0xb1, 0xbc, 0xce, 0xaf,
];

fn package_error(status: u32) -> &'static str {
    match status {
        ERROR_ACCESS_DENIED => "access_denied",
        APPMODEL_ERROR_NO_PACKAGE
        | ERROR_NOT_FOUND
        | ERROR_INSTALL_PACKAGE_NOT_FOUND
        | ERROR_PACKAGE_NOT_REGISTERED_FOR_USER => "codex_missing",
        _ => "instance_unknown",
    }
}

fn check_registration(status: u32, count: u32, name: &[u16]) -> Result<(), &'static str> {
    match (status, count) {
        (ERROR_SUCCESS, 0) => Err("codex_missing"),
        (ERROR_SUCCESS | ERROR_INSUFFICIENT_BUFFER, 2..) => Err("ambiguous_target"),
        (ERROR_SUCCESS, 1) => {
            let end = name
                .iter()
                .position(|&c| c == 0)
                .ok_or("instance_unknown")?;
            if name[..end].iter().copied().eq(FULL_NAME.encode_utf16()) {
                Ok(())
            } else {
                Err("codex_updated")
            }
        }
        _ => Err(package_error(status)),
    }
}

/// The package image is used for identification only. Launch through the alias.
pub(super) fn host() -> Result<PathBuf, &'static str> {
    let family: Vec<_> = FAMILY.encode_utf16().chain([0]).collect();
    let mut name = [0u16; PACKAGE_FULL_NAME_MAX_LENGTH as usize + 1];
    let mut len = name.len() as u32;
    let mut first = null_mut();
    let mut count = 1;
    // One pointer and room for any single package name, including its NUL.
    // The API reports the required count when several packages are registered.
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            &mut first,
            &mut len,
            name.as_mut_ptr(),
        )
    };
    check_registration(status, count, &name)?;
    if first != name.as_mut_ptr() {
        return Err("instance_unknown");
    }

    let mut root = vec![0u16; 32768];
    let mut len = root.len() as u32;
    // The checked full name is NUL-terminated and len is in UTF-16 units.
    let status = unsafe { GetPackagePathByFullName(name.as_ptr(), &mut len, root.as_mut_ptr()) };
    if status != ERROR_SUCCESS {
        return Err(package_error(status));
    }
    let end = root
        .iter()
        .position(|&c| c == 0)
        .ok_or("instance_unknown")?;
    let path = PathBuf::from(OsString::from_wide(&root[..end])).join(r"app\ChatGPT.exe");
    local_exe(&path).map_err(|_| "codex_missing")?;
    let meta = fs::symlink_metadata(&path).map_err(|e| match e.kind() {
        io::ErrorKind::PermissionDenied => "access_denied",
        io::ErrorKind::NotFound => "codex_missing",
        _ => "instance_unknown",
    })?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("codex_missing");
    }
    Ok(path)
}

fn check_manifest(bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.len() != MANIFEST_LEN || Sha256::digest(bytes).as_slice() != MANIFEST_DIGEST {
        return Err("skydive_unavailable");
    }
    Ok(())
}

pub(super) fn skydive_manifest(host: &Path) -> Result<File, &'static str> {
    let root = host.ancestors().nth(2).ok_or("skydive_unavailable")?;
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ)
        .open(root.join("AppxManifest.xml"))
        .map_err(|_| "skydive_unavailable")?;
    let meta = file.metadata().map_err(|_| "skydive_unavailable")?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("skydive_unavailable");
    }
    // One extra byte detects an appended suffix while bounding the read.
    let mut bytes = Vec::with_capacity(MANIFEST_LEN + 1);
    file.by_ref()
        .take((MANIFEST_LEN + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "skydive_unavailable")?;
    check_manifest(&bytes)?;
    Ok(file)
}

fn local_app_data() -> Result<PathBuf, &'static str> {
    let mut raw = null_mut();
    // A null token selects the current user. Copy the shell's NUL-terminated
    // string and free the returned allocation even on a failed HRESULT.
    unsafe {
        let hr = SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, null_mut(), &mut raw);
        let result = if hr == E_ACCESSDENIED {
            Err("access_denied")
        } else if hr < 0 || raw.is_null() {
            Err("codex_alias")
        } else {
            let units = std::slice::from_raw_parts(raw, lstrlenW(raw) as usize);
            Ok(PathBuf::from(OsString::from_wide(units)))
        };
        CoTaskMemFree(raw.cast());
        result
    }
}

fn matches_link(data: &[u8], host: &Path) -> bool {
    let Some((header, body)) = data.split_at_checked(8) else {
        return false;
    };
    if header[..4] != IO_REPARSE_TAG_APPEXECLINK.to_le_bytes()
        || usize::from(u16::from_le_bytes([header[4], header[5]])) != body.len()
    {
        return false;
    }
    // Accept only the observed v3 layout. Compare the entire UTF-16 payload,
    // including all terminators, so another entry or extra fields fail closed.
    let Some(payload) = body.strip_prefix(&3u32.to_le_bytes()) else {
        return false;
    };
    FAMILY
        .encode_utf16()
        .chain([0])
        .chain(FAMILY.encode_utf16())
        .chain("!App\0".encode_utf16())
        .chain(host.as_os_str().encode_wide())
        .chain([0, u16::from(b'0'), 0])
        .flat_map(u16::to_le_bytes)
        .eq(payload.iter().copied())
}

fn alias_error(error: io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "access_denied",
        _ => "codex_alias",
    }
}

/// Keep the returned handle alive through activation to deny writes and deletes.
pub(super) fn alias() -> Result<(PathBuf, File), &'static str> {
    let host = host()?;
    let path = local_app_data()?
        .join(r"Microsoft\WindowsApps")
        .join(FAMILY)
        .join("chatgpt-desktop.exe");
    local_exe(&path).map_err(|_| "codex_alias")?;
    // Request read access so this handle participates in share checks.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .map_err(alias_error)?;
    let mut data = vec![0u8; MAXIMUM_REPARSE_DATA_BUFFER_SIZE as usize];
    let mut bytes = 0;
    // Query the reparse point itself on this synchronous handle. A regular
    // file cannot satisfy FSCTL_GET_REPARSE_POINT.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_GET_REPARSE_POINT,
            null(),
            0,
            data.as_mut_ptr().cast(),
            data.len() as u32,
            &mut bytes,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(alias_error(io::Error::last_os_error()));
    }
    if !matches_link(data.get(..bytes as usize).ok_or("codex_alias")?, &host) {
        return Err("codex_alias");
    }
    Ok((path, file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_different_manifest_even_with_matching_entry_text() {
        let mut other = br#"<Application Id="Skydive" Executable="app/ChatGPT.exe"
            uap10:Parameters="--open-skydive"/>"#
            .to_vec();
        for len in [MANIFEST_LEN - 1, MANIFEST_LEN, MANIFEST_LEN + 1, 0] {
            other.resize(len, b' ');
            assert_eq!(check_manifest(&other), Err("skydive_unavailable"));
        }
    }

    #[test]
    fn requires_exactly_one_registered_build() {
        let name: Vec<_> = FULL_NAME.encode_utf16().chain([0]).collect();
        assert_eq!(check_registration(ERROR_SUCCESS, 1, &name), Ok(()));
        assert_eq!(
            check_registration(ERROR_SUCCESS, 0, &[]),
            Err("codex_missing")
        );
        assert_eq!(
            check_registration(ERROR_INSUFFICIENT_BUFFER, 2, &name),
            Err("ambiguous_target")
        );
        assert_eq!(
            check_registration(ERROR_ACCESS_DENIED, 1, &name),
            Err("access_denied")
        );
        let updated: Vec<_> = FULL_NAME
            .replace("6710", "6711")
            .encode_utf16()
            .chain([0])
            .collect();
        assert_eq!(
            check_registration(ERROR_SUCCESS, 1, &updated),
            Err("codex_updated")
        );
    }

    fn link(fields: &[&str]) -> Vec<u8> {
        let mut data = vec![0x1b, 0, 0, 0x80, 0, 0, 0, 0, 3, 0, 0, 0];
        for s in fields {
            data.extend(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        let len = (data.len() - 8) as u16;
        data[4..6].copy_from_slice(&len.to_le_bytes());
        data
    }

    #[test]
    fn accepts_only_the_desktop_app_link_to_the_registered_host() {
        let image = r"C:\应用\app\ChatGPT.exe";
        let host = Path::new(image);
        let app = "OpenAI.Codex_2p2nqsd0c76g0!App";
        let valid = link(&[FAMILY, app, image, "0"]);
        assert!(matches_link(&valid, host));
        for end in 0..valid.len() {
            assert!(!matches_link(&valid[..end], host));
        }
        for offset in [0, 4, 8] {
            let mut changed = valid.clone();
            changed[offset] ^= 1;
            assert!(!matches_link(&changed, host));
        }
        for data in [
            link(&["other", app, image, "0"]),
            link(&[FAMILY, "OpenAI.Codex_2p2nqsd0c76g0!Skydive", image, "0"]),
            link(&[FAMILY, app, r"D:\app\ChatGPT.exe", "0"]),
            link(&[FAMILY, app, image, "1"]),
            link(&[FAMILY, app, image, "0", "extra"]),
        ] {
            assert!(!matches_link(&data, host));
        }
    }
}
