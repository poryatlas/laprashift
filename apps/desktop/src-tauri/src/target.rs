//! Native application selection. IPC never accepts an executable path.
use crate::{
    codex, discord,
    publisher::{self, Product},
    t3, telegram,
    windows_snapshot::{discover, instances, snapshot, Snapshot},
};
use lapra_core::Capability;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_EXPLORER, OFN_FILEMUSTEXIST,
    OFN_NOCHANGEDIR, OFN_NODEREFERENCELINKS, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

type Result<T> = std::result::Result<T, &'static str>;

pub(crate) fn pick_exe(owner: isize) -> Result<Option<PathBuf>> {
    let mut file = vec![0u16; 32768];
    let filter: Vec<_> = "Windows 应用 (*.exe)\0*.exe\0\0".encode_utf16().collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner as _,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_NODEREFERENCELINKS,
        ..Default::default()
    };
    // The owner belongs to our local WebView. Both buffers live until the
    // synchronous native dialog returns. A zero extended error means cancel.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(None)
        } else {
            Err("invalid_target")
        };
    }
    let len = file.iter().position(|&c| c == 0).ok_or("invalid_target")?;
    Ok(Some(OsString::from_wide(&file[..len]).into()))
}

pub(crate) fn local_exe(path: &Path) -> Result<()> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err("invalid_target");
    };
    let drive = match prefix.kind() {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
        _ => return Err("invalid_target"),
    };
    let root = [u16::from(drive), 58, 92, 0];
    // Accept only fixed local disks (DRIVE_FIXED). Do not resolve UNC paths.
    if !path.is_absolute()
        || unsafe { GetDriveTypeW(root.as_ptr()) } != 3
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        || path
            .file_name()
            .is_none_or(|s| s.to_str().is_none_or(|s| s.contains(':')))
    {
        return Err("invalid_target");
    }
    Ok(())
}

fn signed_discord(path: &Path, image: &File) -> bool {
    discord::build(path)
        .is_some_and(|build| publisher::verified(image, path, Product::Discord(build)))
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
struct Identity {
    volume: u32,
    index: (u32, u32),
    size: (u32, u32),
    modified: (u32, u32),
}

fn open_image(path: &Path) -> Result<(File, Identity)> {
    // Keep a non-writable, non-deletable handle across the actual launch.
    open_shared(path, FILE_SHARE_READ)
}

fn open_shared(path: &Path, sharing: u32) -> Result<(File, Identity)> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(sharing)
        .open(path)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => "access_denied",
            _ => "target_changed",
        })?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The file owns the handle and the output buffer has the required layout.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err("instance_unknown");
    }
    // Reject renamed scripts, DLLs and shortcuts. The OS loader performs the
    // complete executable check when the user asks to start the application.
    let mut dos = [0u8; 64];
    let mut pe = [0u8; 24];
    file.read_exact(&mut dos).map_err(|_| "invalid_target")?;
    let offset = u32::from_le_bytes(dos[60..].try_into().unwrap());
    file.seek(SeekFrom::Start(offset.into()))
        .and_then(|_| file.read_exact(&mut pe))
        .map_err(|_| "invalid_target")?;
    let flags = u16::from_le_bytes([pe[22], pe[23]]);
    if &dos[..2] != b"MZ" || &pe[..4] != b"PE\0\0" || flags & 0x2002 != 2 {
        return Err("invalid_target");
    }
    let stamp = info.ftLastWriteTime;
    Ok((
        file,
        Identity {
            volume: info.dwVolumeSerialNumber,
            index: (info.nFileIndexHigh, info.nFileIndexLow),
            size: (info.nFileSizeHigh, info.nFileSizeLow),
            modified: (stamp.dwHighDateTime, stamp.dwLowDateTime),
        },
    ))
}

#[derive(Debug)]
pub(crate) struct Target {
    pub path: PathBuf,
    pub capability: Capability,
    identity: Option<Identity>,
    // Logical preference, never used to authorize a file or running process.
    pub(crate) preference: Option<String>,
}

impl Target {
    pub(crate) fn preference_key(&self) -> Option<String> {
        self.preference.clone().or_else(|| self.binding())
    }

    // A pending launch, restart or resource sample pins one physical image.
    pub(crate) fn binding(&self) -> Option<String> {
        if matches!(
            self.capability,
            Capability::InspectOnly | Capability::VerifyArguments
        ) {
            return None;
        }
        Self::binding_for(&self.path, self.identity.as_ref()?)
    }

    fn binding_for(path: &Path, identity: &Identity) -> Option<String> {
        let encoded = serde_json::to_vec(&(path.to_str()?, identity)).ok()?;
        use std::fmt::Write;
        let mut key = String::with_capacity(64);
        for byte in Sha256::digest(encoded) {
            write!(key, "{byte:02x}").ok()?;
        }
        Some(key)
    }

    // Sampling must not block updates. Check both sides of the system scan,
    // without rehashing large Electron binaries or granting launch capability.
    pub(crate) fn watched(path: &Path, key: &str) -> Result<PathBuf> {
        local_exe(path)?;
        let path = fs::canonicalize(path).map_err(|_| "saved_changed")?;
        local_exe(&path)?;
        let (_, identity) = open_shared(
            &path,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        )?;
        if Self::binding_for(&path, &identity).as_deref() != Some(key) {
            return Err("saved_changed");
        }
        Ok(path)
    }

    pub(crate) fn image_id(&self) -> Result<(u32, (u32, u32))> {
        let id = self.identity.as_ref().ok_or("invalid_target")?;
        Ok((id.volume, id.index))
    }

    // A named shortcut must never turn into an ordinary launch of another
    // executable after resolving a filesystem link.
    fn installed(path: &Path, expected: Capability) -> Result<Self> {
        let target = Self::file(path)?;
        if target.capability == expected || target.capability == Capability::InspectOnly {
            Ok(target)
        } else {
            Err("invalid_target")
        }
    }

    pub fn select(kind: &str, owner: isize) -> Result<Option<Self>> {
        let target = match kind {
            "discord" => Self::installed(&discord::locate()?, Capability::DiscordStable)?,
            "t3" => Self::installed(&t3::locate()?, Capability::T3Code)?,
            "telegram" => Self::installed(&telegram::locate()?, Capability::Telegram)?,
            "codex" => match discover(kind) {
                // Older builds and hosts that deny open_image remain observable.
                Ok(path) => Self::installed(&path, Capability::CodexDesktop).unwrap_or(Self {
                    path,
                    capability: Capability::InspectOnly,
                    identity: None,
                    preference: None,
                }),
                Err("not_running") => {
                    let target = Self::installed(&codex::installed()?, Capability::CodexDesktop)?;
                    if target.capability != Capability::CodexDesktop {
                        return Err("codex_updated");
                    }
                    target
                }
                Err(err) => return Err(err),
            },
            "demo" => Self {
                path: std::env::current_exe().map_err(|_| "invalid_target")?,
                capability: Capability::VerifyArguments,
                identity: None,
                preference: None,
            },
            "file" => match pick_exe(owner)? {
                Some(path) => Self::file(&path)?,
                None => return Ok(None),
            },
            _ => return Err("invalid_target"),
        };
        Ok(Some(target))
    }

    pub(crate) fn file(path: &Path) -> Result<Self> {
        local_exe(path)?;
        let path = fs::canonicalize(path).map_err(|_| "invalid_target")?;
        local_exe(&path)?;
        let (image, identity) = open_image(&path)?;
        let codex = path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("ChatGPT.exe"))
            && codex::matches_install(&path).unwrap_or(false);
        let discord = path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("Discord.exe"))
            && discord::matches_install(&path).unwrap_or(false)
            && signed_discord(&path, &image);
        let t3 = t3::named(&path)
            && t3::matches_install(&path).unwrap_or(false)
            && publisher::verified(&image, &path, Product::T3);
        let telegram = path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("Telegram.exe"));
        let restricted = t3::named(&path)
            || path
                .iter()
                .any(|part| part.eq_ignore_ascii_case("WindowsApps"))
            || [
                "codex.exe",
                "chatgpt.exe",
                "chatgpt-desktop.exe",
                "openai-skydive-taskbar.exe",
                "skydive.exe",
                "discord.exe",
                "update.exe",
                "laprashift.exe",
            ]
            .iter()
            .any(|name| {
                path.file_name()
                    .is_some_and(|s| s.eq_ignore_ascii_case(name))
            });
        Ok(Self {
            path,
            capability: if codex {
                Capability::CodexDesktop
            } else if discord {
                Capability::DiscordStable
            } else if t3 {
                Capability::T3Code
            } else if restricted {
                Capability::InspectOnly
            } else if telegram {
                Capability::Telegram
            } else {
                Capability::InheritOnly
            },
            identity: Some(identity),
            preference: None,
        })
    }

    pub fn recheck(&self) -> Result<Option<File>> {
        let Some(expected) = &self.identity else {
            return Ok(None);
        };
        let (file, actual) = open_image(&self.path).map_err(|_| "target_changed")?;
        if &actual != expected {
            return Err("target_changed");
        }
        Ok(Some(file))
    }

    pub fn running(&self) -> Result<bool> {
        if self.capability == Capability::VerifyArguments {
            return Ok(false);
        }
        Ok(!instances(&self.path)?.is_empty())
    }

    // Keep exact-path inspection available even if a second installation
    // or updater makes submitting a new launch unsafe.
    pub fn launch_blocked_by_instance(&self) -> Result<bool> {
        match self.capability {
            Capability::CodexDesktop => codex::running(&self.path),
            Capability::DiscordStable => discord::running(&self.path),
            Capability::T3Code => t3::running(&self.path),
            Capability::Telegram => telegram::running(&self.path),
            _ => self.running(),
        }
    }

    pub fn verify_for_launch(&self) -> Result<Option<File>> {
        let image = self.recheck()?;
        let file = || image.as_ref().ok_or("target_changed");
        match self.capability {
            Capability::CodexDesktop if !codex::matches_install(&self.path)? => {
                return Err("codex_updated")
            }
            Capability::DiscordStable
                if !discord::matches_install(&self.path)?
                    || !signed_discord(&self.path, file()?) =>
            {
                return Err("discord_updated")
            }
            Capability::T3Code
                if !t3::matches_install(&self.path)?
                    || !publisher::verified(file()?, &self.path, Product::T3) =>
            {
                return Err("t3_updated")
            }
            _ => {}
        }
        Ok(image)
    }

    pub fn observe(&self) -> Result<Snapshot> {
        if self.capability == Capability::VerifyArguments {
            return Err("invalid_target");
        }
        let _guard = self.recheck()?;
        snapshot(&self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_entry_never_falls_back_to_generic_launch() {
        let other = std::env::current_exe().unwrap();
        for expected in [
            Capability::CodexDesktop,
            Capability::DiscordStable,
            Capability::T3Code,
            Capability::Telegram,
        ] {
            assert_eq!(
                Target::installed(&other, expected).unwrap_err(),
                "invalid_target"
            );
        }
    }
}
