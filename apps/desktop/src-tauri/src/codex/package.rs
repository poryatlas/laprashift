//! Bind the current user's MSIX registration and AppExecLink to one desktop build.
use crate::target::local_exe;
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
use windows::Data::Xml::Dom::{XmlDocument, XmlLoadSettings};
use windows_core::HSTRING;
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
    GetPackagePathByFullName, GetPackagesByPackageFamily, GetStagedPackageOrigin,
    PackageOrigin_Store, PACKAGE_FULL_NAME_MAX_LENGTH,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
use windows_sys::Win32::System::SystemServices::IO_REPARSE_TAG_APPEXECLINK;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};

const FAMILY: &str = "OpenAI.Codex_2p2nqsd0c76g0";
const PUBLISHER: &str = "CN=50BDFD77-8903-4850-9FFE-6E8522F64D5B";
const MAX_MANIFEST: u64 = 256 * 1024;

fn version(full_name: &str) -> Option<[u16; 4]> {
    let input = full_name
        .strip_prefix("OpenAI.Codex_")?
        .strip_suffix("_x64__2p2nqsd0c76g0")?;
    let mut parts = input.split('.');
    let mut values = [0; 4];
    for value in &mut values {
        let part = parts.next()?;
        *value = part.parse().ok()?;
        if part != value.to_string() {
            return None;
        }
    }
    (parts.next().is_none() && values >= [26, 1218, 6710, 0]).then_some(values)
}

// Only classify the standard name and path. This is never proof of installation.
pub(crate) fn build(path: &Path) -> Option<[u16; 4]> {
    let folder = path.parent()?.parent()?;
    let root = folder.parent()?;
    let canonical = folder.join(r"app\ChatGPT.exe");
    if !root.file_name()?.eq_ignore_ascii_case("WindowsApps")
        || !crate::windows_snapshot::same_path(path, &canonical).ok()?
    {
        return None;
    }
    version(folder.file_name()?.to_str()?)
}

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
            if String::from_utf16(&name[..end])
                .ok()
                .and_then(|s| version(&s))
                .is_some()
            {
                Ok(())
            } else {
                Err("codex_updated")
            }
        }
        _ => Err(package_error(status)),
    }
}

/// The package image is used for identification only. Launch through the alias.
fn registration() -> Result<PathBuf, &'static str> {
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

    let mut origin = 0;
    // Bind to the OS-recorded Store origin for this exact registration.
    if unsafe { GetStagedPackageOrigin(name.as_ptr(), &mut origin) } != ERROR_SUCCESS
        || origin != PackageOrigin_Store
    {
        return Err("codex_updated");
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
    Ok(PathBuf::from(OsString::from_wide(&root[..end])))
}

// A cheap freshness check for cached monitoring snapshots. No activation.
pub(crate) fn registered_image() -> Result<PathBuf, &'static str> {
    Ok(registration()?.join(r"app\ChatGPT.exe"))
}

pub(super) fn host() -> Result<PathBuf, &'static str> {
    let path = registered_image()?;
    local_exe(&path).map_err(|_| "codex_missing")?;
    let meta = fs::symlink_metadata(&path).map_err(|e| match e.kind() {
        io::ErrorKind::PermissionDenied => "access_denied",
        io::ErrorKind::NotFound => "codex_missing",
        _ => "instance_unknown",
    })?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("codex_missing");
    }
    manifest(&path, false)?;
    Ok(path)
}

// Read only the signed package's launch contract. Ignore unrelated changes to
// capabilities, localization and additional registered applications.
fn declares(xml: &str, skydive: bool) -> windows_core::Result<bool> {
    let doc = XmlDocument::new()?;
    let settings = XmlLoadSettings::new()?;
    settings.SetProhibitDtd(true)?;
    settings.SetResolveExternals(false)?;
    doc.LoadXmlWithSettings(&HSTRING::from(xml), &settings)?;
    let one = |xpath: &str| -> windows_core::Result<bool> {
        Ok(doc.SelectNodes(&HSTRING::from(xpath))?.Length()? == 1)
    };
    if !one(&format!("/*[local-name()='Package']/*[local-name()='Identity' and @Name='OpenAI.Codex' and @ProcessorArchitecture='x64' and @Publisher='{PUBLISHER}']"))? {
        return Ok(false);
    }
    let apps =
        "/*[local-name()='Package']/*[local-name()='Applications']/*[local-name()='Application']";
    let common = r"@EntryPoint='Windows.FullTrustApplication' and (@Executable='app/ChatGPT.exe' or @Executable='app\ChatGPT.exe')";
    let app = format!("{apps}[@Id='App']");
    let alias = format!("{app}/*[local-name()='Extensions']/*[local-name()='Extension' and @Category='windows.appExecutionAlias' and not(@*[local-name()='Parameters' or local-name()='Executable' or local-name()='EntryPoint'])]/*[local-name()='AppExecutionAlias']/*[local-name()='ExecutionAlias' and @Alias='chatgpt-desktop.exe']");
    if !one(&app)?
        || !one(&format!(
            "{app}[{common} and not(@*[local-name()='Parameters'])]"
        ))?
        || !one(&alias)?
    {
        return Ok(false);
    }
    if !skydive {
        return Ok(true);
    }
    let sky = format!("{apps}[@Id='Skydive']");
    Ok(one(&sky)? && one(&format!("{sky}[{common} and @*[local-name()='Parameters' and namespace-uri()='http://schemas.microsoft.com/appx/manifest/uap/windows10/10']='--open-skydive']"))?)
}

pub(super) fn manifest(host: &Path, skydive: bool) -> Result<File, &'static str> {
    let error = if skydive {
        "skydive_unavailable"
    } else {
        "codex_updated"
    };
    let root = host.ancestors().nth(2).ok_or(error)?;
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ)
        .open(root.join("AppxManifest.xml"))
        .map_err(|_| error)?;
    let meta = file.metadata().map_err(|_| error)?;
    if !meta.is_file()
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || meta.len() > MAX_MANIFEST
    {
        return Err(error);
    }
    let mut xml = String::new();
    file.by_ref()
        .take(MAX_MANIFEST + 1)
        .read_to_string(&mut xml)
        .map_err(|_| error)?;
    if xml.len() as u64 > MAX_MANIFEST
        || !declares(xml.trim_start_matches('\u{feff}'), skydive).unwrap_or(false)
    {
        return Err(error);
    }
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

    const FULL_NAME: &str = "OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0";
    #[test]
    fn checks_declarations_instead_of_hashing_unrelated_metadata() {
        let xml = r#"<Package xmlns:u="http://schemas.microsoft.com/appx/manifest/uap/windows10/10"><Identity Name="OpenAI.Codex" ProcessorArchitecture="x64" Publisher="CN=50BDFD77-8903-4850-9FFE-6E8522F64D5B"/><Applications>
          <Application Id="App" Executable="app/ChatGPT.exe" EntryPoint="Windows.FullTrustApplication">
          <Extensions><Extension Category="windows.appExecutionAlias"><AppExecutionAlias>
          <ExecutionAlias Alias="chatgpt-desktop.exe"/></AppExecutionAlias></Extension></Extensions></Application>
          <Application Id="Skydive" Executable="app/ChatGPT.exe" EntryPoint="Windows.FullTrustApplication" u:Parameters="--open-skydive"/>
          </Applications></Package>"#;
        assert!(declares(xml, true).unwrap());
        let changed = xml.replace("--open-skydive", "--other");
        assert!(declares(&changed, false).unwrap());
        assert!(!declares(&changed, true).unwrap());
        for other in [
            xml.replace(PUBLISHER, "CN=Other"),
            xml.replace("app/ChatGPT.exe", "other.exe"),
            xml.replace("chatgpt-desktop.exe", "other.exe"),
            xml.replace("Id=\"App\"", "Id=\"App\" u:Parameters=\"--other\""),
            xml.replace("Category=", "Executable=\"other.exe\" Category="),
            xml.replace("Id=\"Skydive\"", "Id=\"App\""),
        ] {
            assert!(!declares(&other, false).unwrap());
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
        assert_eq!(check_registration(ERROR_SUCCESS, 1, &updated), Ok(()));
        for other in ["6709", "00111", "99999", "0.0", "-1", "+7777"] {
            assert_eq!(version(&FULL_NAME.replace("6710", other)), None);
        }
        for other in [
            "arm64__2p2nqsd0c76g0",
            "x64__other",
            "x64__2p2nqsd0c76g0_extra",
        ] {
            assert_eq!(
                version(&FULL_NAME.replace("x64__2p2nqsd0c76g0", other)),
                None
            );
        }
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
