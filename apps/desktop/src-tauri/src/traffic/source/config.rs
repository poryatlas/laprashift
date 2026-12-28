use super::{Result, CONFIG};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read};
use std::os::windows::{ffi::OsStringExt, fs::MetadataExt, fs::OpenOptionsExt};
use std::path::{Component, PathBuf, Prefix};
use std::ptr::null_mut;
use windows_sys::Win32::Globalization::lstrlenW;
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_RoamingAppData, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY,
};

fn app_data() -> Result<PathBuf> {
    let mut raw = null_mut();
    // Don't ask the shell to contact a redirected network share.
    unsafe {
        let hr = SHGetKnownFolderPath(
            &FOLDERID_RoamingAppData,
            KF_FLAG_DONT_VERIFY as u32,
            null_mut(),
            &mut raw,
        );
        let path = if hr < 0 || raw.is_null() {
            Err(CONFIG)
        } else {
            let units = std::slice::from_raw_parts(raw, lstrlenW(raw) as usize);
            Ok(PathBuf::from(OsString::from_wide(units)))
        };
        CoTaskMemFree(raw.cast());
        path
    }
}

pub(super) fn configured() -> Result<String> {
    let mut path = app_data()?;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err(CONFIG);
    };
    let Prefix::Disk(drive) = prefix.kind() else {
        return Err(CONFIG);
    };
    let root = [u16::from(drive), 58, 92, 0];
    if !path.is_absolute() || unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
        return Err(CONFIG);
    }
    path.push("io.github.clash-verge-rev.clash-verge-rev");
    let mut parent = PathBuf::new();
    for part in path.components() {
        parent.push(part);
        if matches!(part, Component::Normal(_)) {
            let meta = fs::symlink_metadata(&parent).map_err(|_| CONFIG)?;
            if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(CONFIG);
            }
        }
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path.join("clash-verge.yaml"))
        .map_err(|_| CONFIG)?;
    let meta = file.metadata().map_err(|_| CONFIG)?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(CONFIG);
    }
    pipe_name(file)
}

// Match only this unindented key. Do not deserialize YAML or copy other values.
fn pipe_name(file: impl Read) -> Result<String> {
    const KEY: &[u8] = b"external-controller-pipe:";
    const PREFIX: &str = r"\\.\pipe\";
    const LIMIT: usize = 4 * 1024 * 1024;
    let mut reader = BufReader::new(file.take(LIMIT as u64 + 1));
    let bom = reader
        .fill_buf()
        .map_err(|_| CONFIG)?
        .starts_with(b"\xef\xbb\xbf");
    let offset = if bom { 3 } else { 0 };
    reader.consume(offset);
    let mut matched = 0;
    let mut value = Vec::new();
    for (i, byte) in reader.bytes().enumerate() {
        if i + offset >= LIMIT {
            return Err(CONFIG);
        }
        let byte = byte.map_err(|_| CONFIG)?;
        if matched == KEY.len() {
            if matches!(byte, b'\r' | b'\n') {
                break;
            }
            if value.len() >= 256 {
                return Err(CONFIG);
            }
            value.push(byte);
        } else if byte == b'\n' {
            matched = 0;
        } else if KEY.get(matched) == Some(&byte) {
            matched += 1;
        } else {
            matched = usize::MAX;
        }
    }
    let text = std::str::from_utf8(&value).map_err(|_| CONFIG)?.trim();
    let text = text.split_once(" #").map_or(text, |(v, _)| v.trim_end());
    let value = match text.as_bytes() {
        [b'\'', .., b'\''] => text[1..text.len() - 1].to_owned(),
        [b'"', .., b'"'] => text[1..text.len() - 1].replace("\\\\", "\\"),
        _ => text.to_owned(),
    };
    let (prefix, name) = value.split_at_checked(PREFIX.len()).ok_or(CONFIG)?;
    let suffix = name.strip_prefix("verge-mihomo").ok_or(CONFIG)?;
    if !prefix.eq_ignore_ascii_case(PREFIX)
        || suffix.len() > 96
        || !suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(CONFIG);
    }
    Ok(name.to_owned())
}

// Verge can rewrite the YAML before replacing a running core. Only the old
// production name with exactly the same profile suffix is a candidate.
pub(super) fn prior_name(name: &str) -> Option<String> {
    let suffix = name
        .strip_prefix("verge-mihomo-sidecar-release-")
        .or_else(|| name.strip_prefix("verge-mihomo-service-release-"))?;
    (suffix.len() == 64
        && suffix
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
    .then(|| format!("verge-mihomo-production-{suffix}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_local_root_scalar() {
        let yaml = "\u{feff}# comment\n  external-controller-pipe: bad\r\nexternal-controller-pipe: '\\\\.\\pipe\\verge-mihomo-A.01' # ok";
        assert_eq!(pipe_name(yaml.as_bytes()).unwrap(), "verge-mihomo-A.01");
        let quoted = br#"external-controller-pipe: "\\\\.\\pipe\\verge-mihomo""#;
        assert_eq!(pipe_name(&quoted[..]).unwrap(), "verge-mihomo");
        for invalid in [
            r"  external-controller-pipe: \\.\pipe\verge-mihomo",
            r"external-controller-pipe: \\server\pipe\verge-mihomo",
            r"external-controller-pipe: \\.\pipe\other",
            r"external-controller-pipe: \\.\pipe\verge-mihomo\other",
            r"external-controller-pipe: \\.\pipe\verge-mihomo/other",
        ] {
            assert_eq!(pipe_name(invalid.as_bytes()), Err(CONFIG));
        }
    }

    #[test]
    fn prior_name_preserves_the_full_profile_suffix() {
        let suffix = "ab19".repeat(16);
        for variant in ["service", "sidecar"] {
            let name = format!("verge-mihomo-{variant}-release-{suffix}");
            assert_eq!(
                prior_name(&name),
                Some(format!("verge-mihomo-production-{suffix}"))
            );
            assert!(prior_name(&name[1..]).is_none());
            assert!(prior_name(&name[..name.len() - 1]).is_none());
        }
    }
}
