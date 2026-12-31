//! Keep profile metadata separate from portable preferences. Importing a
//! backup must never grant access to somebody else's browser data directory.
use super::{unique_id, Choice, Entry, Result, CHANGED, MAX_ENTRIES, UNAVAILABLE};
use crate::windows_snapshot::same_path;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ADD_FILE,
    FILE_ADD_SUBDIRECTORY, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};

const MANIFEST: &str = "environments.json";
const MAX_BYTES: u64 = 64 * 1024;
pub(super) type DirectoryId = (u32, u64);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    entries: Vec<Entry>,
}

pub(super) struct Repository {
    root: PathBuf,
    manifest: Manifest,
    // Keep both directories pinned across metadata / Chrome operations.
    _guards: Vec<File>,
}

pub(super) struct Profile {
    pub(super) path: PathBuf,
    pub(super) identity: DirectoryId,
    _guard: File,
}

pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn check_name(name: &str, id: Option<&str>, others: &[Entry]) -> Result<()> {
    if name.trim() != name
        || name.chars().count() > 32
        || !name.chars().any(char::is_alphanumeric)
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-·()（）".contains(c))
    {
        return Err("chrome_env_name");
    }
    let folded = name.to_lowercase();
    if others
        .iter()
        .any(|e| id != Some(&e.id) && e.name.to_lowercase() == folded)
    {
        return Err("chrome_env_duplicate");
    }
    Ok(())
}

pub(super) fn decode(bytes: &[u8]) -> Result<Vec<Entry>> {
    let data: Manifest = serde_json::from_slice(bytes).map_err(|_| UNAVAILABLE)?;
    if data.version != 1 || data.entries.len() > MAX_ENTRIES {
        return Err(UNAVAILABLE);
    }
    for (index, entry) in data.entries.iter().enumerate() {
        let prior = &data.entries[..index];
        if !valid_id(&entry.id)
            || entry.directory.1 == 0
            || prior
                .iter()
                .any(|p| p.id == entry.id || p.directory == entry.directory)
            || check_name(&entry.name, None, prior).is_err()
            || entry.choice.port == Some(0)
            || entry.choice.named.as_ref().is_some_and(|(id, name)| {
                *id == 0 || name.trim().is_empty() || entry.choice.port.is_none()
            })
        {
            return Err(UNAVAILABLE);
        }
    }
    Ok(data.entries)
}

fn read(root: &Path) -> Result<Vec<Entry>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(root.join(MANIFEST))
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(UNAVAILABLE),
    };
    let info = file.metadata().map_err(|_| UNAVAILABLE)?;
    if !info.is_file() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(UNAVAILABLE);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNAVAILABLE)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(UNAVAILABLE);
    }
    decode(&bytes)
}

// Fail closed on junctions, mount points, renamed/replaced directories and
// unexpected path normalization. Deny deletion while the directory is in use.
fn pin(path: &Path, writable: bool) -> Result<(File, DirectoryId)> {
    let rights = FILE_READ_ATTRIBUTES
        | if writable {
            FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY
        } else {
            0
        };
    let handle = OpenOptions::new()
        .access_mode(rights)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| UNAVAILABLE)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
            != FILE_ATTRIBUTE_DIRECTORY
        || !same_path(&fs::canonicalize(path).map_err(|_| UNAVAILABLE)?, path)?
    {
        return Err(UNAVAILABLE);
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    if index == 0 {
        return Err(UNAVAILABLE);
    }
    Ok((handle, (info.dwVolumeSerialNumber, index)))
}

impl Profile {
    pub(super) fn writable(&self) -> Result<File> {
        let (guard, identity) = pin(&self.path, true)?;
        if identity != self.identity {
            return Err(CHANGED);
        }
        Ok(guard)
    }
}

impl Repository {
    pub(super) fn open(base: &Path) -> Result<Self> {
        let Some(Component::Prefix(prefix)) = base.components().next() else {
            return Err(UNAVAILABLE);
        };
        let Prefix::Disk(letter) = prefix.kind() else {
            return Err(UNAVAILABLE);
        };
        let drive = [u16::from(letter), 58, 92, 0];
        let root = base.join("ChromeEnvironments");
        // Chromium on Windows expands --user-data-dir in a MAX_PATH buffer.
        if !base.is_absolute()
            || unsafe { GetDriveTypeW(drive.as_ptr()) } != 3
            || root.as_os_str().encode_wide().count() + 33 >= 240
        {
            return Err(UNAVAILABLE);
        }
        let mut guards = Vec::new();
        for path in [base, root.as_path()] {
            if path.try_exists().map_err(|_| UNAVAILABLE)? {
                guards.push(pin(path, false)?.0);
            } else {
                break;
            }
        }
        let entries = if guards.len() == 2 {
            read(&root)?
        } else {
            Vec::new()
        };
        Ok(Self {
            root,
            manifest: Manifest {
                version: 1,
                entries,
            },
            _guards: guards,
        })
    }

    fn initialize(&mut self) -> Result<()> {
        let base = self.root.parent().ok_or(UNAVAILABLE)?;
        for path in [base, self.root.as_path()]
            .into_iter()
            .skip(self._guards.len())
        {
            fs::create_dir(path).map_err(|_| UNAVAILABLE)?;
            self._guards.push(pin(path, false)?.0);
        }
        Ok(())
    }

    pub(super) fn entries(&self) -> &[Entry] {
        &self.manifest.entries
    }

    pub(super) fn entry(&self, id: &str) -> Result<&Entry> {
        self.entries()
            .iter()
            .find(|item| item.id == id)
            .ok_or(CHANGED)
    }

    pub(super) fn profile(&self, entry: &Entry) -> Result<Profile> {
        // The only path component comes from a validated, native-generated ID.
        if !valid_id(&entry.id) {
            return Err(CHANGED);
        }
        let path = self.root.join(&entry.id);
        let (guard, identity) = pin(&path, false)?;
        if entry.directory != identity {
            return Err(CHANGED);
        }
        Ok(Profile {
            path,
            identity,
            _guard: guard,
        })
    }

    pub(super) fn save(&mut self, id: Option<&str>, name: String, choice: Choice) -> Result<()> {
        check_name(&name, id, self.entries())?;
        let entries = &mut self.manifest.entries;
        if let Some(id) = id {
            let item = entries.iter_mut().find(|e| e.id == id).ok_or(CHANGED)?;
            item.name = name;
            item.choice = choice;
        } else {
            if entries.len() >= MAX_ENTRIES {
                return Err("chrome_env_full");
            }
            self.initialize()?;
            let id = unique_id()?;
            let path = self.root.join(&id);
            fs::create_dir(&path).map_err(|_| UNAVAILABLE)?;
            let (_guard, directory) = pin(&path, true)?;
            self.manifest.entries.push(Entry {
                id,
                name,
                choice,
                directory,
            });
        }
        self.commit()
    }

    pub(super) fn remove(&mut self, id: &str) -> Result<()> {
        self.entry(id)?;
        self.manifest.entries.retain(|e| e.id != id);
        self.commit()
    }

    fn commit(&self) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(&self.manifest).map_err(|_| UNAVAILABLE)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("chrome_env_full");
        }
        let temp = self.root.join(format!("{}.tmp", unique_id()?));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)
            .map_err(|_| UNAVAILABLE)?;
        let written = file.write_all(&bytes).and_then(|()| file.sync_all());
        drop(file);
        if written
            .and_then(|()| fs::rename(&temp, self.root.join(MANIFEST)))
            .is_err()
        {
            // Only this attempt's newly created metadata file may be removed.
            let _ = fs::remove_file(temp);
            return Err(UNAVAILABLE);
        }
        Ok(())
    }
}
