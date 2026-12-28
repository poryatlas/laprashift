//! No SQLite handle ever points at the chosen files. Keep both read handles
//! open without write/delete sharing until the complete snapshot is copied.
use super::summary::{self, Report};
use super::{Kind, Result, INVALID, LIMIT};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_EXPLORER, OFN_FILEMUSTEXIST,
    OFN_NOCHANGEDIR, OFN_NODEREFERENCELINKS, OFN_NOTESTFILECREATE, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};

const MAX_SIZE: u64 = 512 * 1024 * 1024;
const SOURCE: &str = "legacy_source";
const TEMP: &str = "legacy_temp";
const NAME: &str = "legacy_name";

pub(super) fn choose(owner: isize) -> Result<Option<PathBuf>> {
    let mut file = vec![0u16; 32768];
    let filter: Vec<_> =
        "旧版历史 (monitor.sqlite3 / quality.sqlite3)\0monitor.sqlite3;quality.sqlite3\0\0"
            .encode_utf16()
            .collect();
    let title: Vec<_> = "选择已停止写入的旧版数据库副本\0".encode_utf16().collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner as _,
        lpstrFilter: filter.as_ptr(),
        lpstrTitle: title.as_ptr(),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_NODEREFERENCELINKS
            | OFN_NOTESTFILECREATE,
        ..Default::default()
    };
    // All string buffers live through this synchronous call.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(None)
        } else {
            Err(SOURCE)
        };
    }
    let len = file.iter().position(|&c| c == 0).ok_or(SOURCE)?;
    Ok(Some(OsString::from_wide(&file[..len]).into()))
}

fn local_folder(folder: &Path) -> Result<()> {
    let Some(Component::Prefix(prefix)) = folder.components().next() else {
        return Err(SOURCE);
    };
    let drive = match prefix.kind() {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
        _ => return Err(SOURCE),
    };
    let root = [u16::from(drive), 58, 92, 0];
    if !folder.is_absolute() || unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
        return Err(SOURCE);
    }
    // Check parents from the drive down before following any directory.
    let mut dir = PathBuf::new();
    for part in folder.components() {
        dir.push(part);
        match part {
            Component::Prefix(_) | Component::RootDir => continue,
            Component::Normal(name) if !name.to_string_lossy().contains(':') => (),
            _ => return Err(SOURCE),
        }
        let info = fs::symlink_metadata(&dir).map_err(|_| SOURCE)?;
        if !info.is_dir() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(SOURCE);
        }
    }
    Ok(())
}

fn source(path: &Path) -> Result<Option<(File, u64)>> {
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ)
        .open(path);
    let file = match opened {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(SOURCE),
    };
    let info = file.metadata().map_err(|_| SOURCE)?;
    if !info.is_file() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(SOURCE);
    }
    Ok(Some((file, info.len())))
}

fn copy((file, size): &(File, u64), dest: &Path) -> Result<()> {
    let mut out = File::create_new(dest).map_err(|_| TEMP)?;
    let copied = io::copy(&mut file.take(size + 1), &mut out).map_err(|_| TEMP)?;
    if copied != *size {
        return Err(SOURCE);
    }
    Ok(())
}

// Keep cleanup confined to the files that SQLite can create in this fresh
// directory. In particular, never recurse into an unexpected child.
pub(super) struct Scratch {
    pub path: PathBuf,
    cleaned: bool,
}

impl Scratch {
    pub(super) fn create(source: Option<&Path>) -> Result<Self> {
        static SERIAL: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir();
        local_folder(&root).map_err(|_| TEMP)?;
        if let Some(folder) = source {
            if fs::canonicalize(folder).map_err(|_| SOURCE)?
                == fs::canonicalize(&root).map_err(|_| TEMP)?
            {
                return Err("legacy_folder");
            }
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| TEMP)?
            .as_nanos();
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let path = root.join(format!(
            "LapraShift-legacy-{}-{stamp}-{serial}",
            std::process::id()
        ));
        fs::create_dir(&path).map_err(|_| TEMP)?;
        Ok(Self {
            path,
            cleaned: false,
        })
    }
    fn clean(&mut self) -> Result<()> {
        for file in [
            "snapshot",
            "snapshot-wal",
            "snapshot-shm",
            "snapshot-journal",
        ] {
            let _ = fs::remove_file(self.path.join(file));
        }
        fs::remove_dir(&self.path).map_err(|_| "legacy_cleanup")?;
        self.cleaned = true;
        Ok(())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.cleaned {
            let _ = self.clean();
        }
    }
}

// SQLite's WAL checksum chains the 24 header bytes with the first eight
// bytes and page data of each frame. The magic selects the input word
// order, while the two stored checksum words are always big-endian.
fn wal_checksum(sum: &mut [u32; 2], bytes: &[u8], big_endian: bool) {
    let word = if big_endian {
        u32::from_be_bytes
    } else {
        u32::from_le_bytes
    };
    for pair in bytes.as_chunks::<8>().0 {
        let a = word(pair[..4].try_into().unwrap());
        let b = word(pair[4..].try_into().unwrap());
        sum[0] = sum[0].wrapping_add(a).wrapping_add(sum[1]);
        sum[1] = sum[1].wrapping_add(b).wrapping_add(sum[0]);
    }
}

fn checksum_matches(sum: [u32; 2], stored: &[u8]) -> bool {
    sum[0].to_be_bytes() == stored[..4] && sum[1].to_be_bytes() == stored[4..]
}

// WAL recovery stops at the first invalid frame. quick_check can then
// report success on an older committed view. Validate before opening the
// read-only connection, without checkpointing even the temporary database.
fn check_wal(dir: &Path, size: u64) -> Result<()> {
    if size == 0 {
        return Ok(());
    }
    let frames = size.checked_sub(32).ok_or(INVALID)?;
    let mut header = [0; 20];
    File::open(dir.join("snapshot"))
        .and_then(|mut f| f.read_exact(&mut header))
        .map_err(|_| INVALID)?;
    let page = u16::from_be_bytes([header[16], header[17]]);
    let page = if page == 1 { 65_536 } else { u32::from(page) };
    let mut wal = [0; 32];
    let file = File::open(dir.join("snapshot-wal")).map_err(|_| INVALID)?;
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    reader.read_exact(&mut wal).map_err(|_| INVALID)?;
    let frame_size = u64::from(page) + 24;
    if header[18..20] != [2, 2]
        || !matches!(wal[..4], [0x37, 0x7f, 0x06, 0x82 | 0x83])
        || wal[4..8] != 3_007_000u32.to_be_bytes()
        || page < 512
        || !page.is_power_of_two()
        || wal[8..12] != page.to_be_bytes()
        || !frames.is_multiple_of(frame_size)
    {
        return Err(INVALID);
    }
    let mut sum = [0; 2];
    let big_endian = wal[3] == 0x83;
    wal_checksum(&mut sum, &wal[..24], big_endian);
    if !checksum_matches(sum, &wal[24..]) {
        return Err(INVALID);
    }
    let mut frame = vec![0; frame_size as usize];
    let mut committed = false;
    let mut stale_tail = false;
    for _ in 0..frames / frame_size {
        reader.read_exact(&mut frame).map_err(|_| INVALID)?;
        if frame[8..16] != wal[16..24] {
            // On restart SQLite increments salt 1, randomizes salt 2 and
            // can leave older frames beyond the new committed prefix.
            if !committed || frame[8..12] == wal[16..20] || frame[12..16] == wal[20..24] {
                return Err(INVALID);
            }
            stale_tail = true;
            continue;
        }
        if stale_tail || frame[..4] == [0; 4] {
            return Err(INVALID);
        }
        wal_checksum(&mut sum, &frame[..8], big_endian);
        wal_checksum(&mut sum, &frame[24..], big_endian);
        if !checksum_matches(sum, &frame[16..24]) {
            return Err(INVALID);
        }
        committed |= frame[4..8] != [0; 4];
    }
    Ok(())
}

pub(super) fn read(path: &Path) -> Result<Report> {
    let name = path.file_name().ok_or(NAME)?;
    let kind = [Kind::Monitor, Kind::Quality]
        .into_iter()
        .find(|k| name.eq_ignore_ascii_case(k.filename()))
        .ok_or(NAME)?;
    let folder = path.parent().ok_or(SOURCE)?;
    local_folder(folder)?;
    let db = source(path)?.ok_or(SOURCE)?;
    let sidecar = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    let wal = source(&sidecar("-wal"))?;
    let size = wal.as_ref().map_or(0, |(_, n)| *n);
    if db.1.saturating_add(size) > MAX_SIZE {
        return Err(LIMIT);
    }
    if db.1 < 100 || sidecar("-journal").try_exists().map_err(|_| SOURCE)? {
        return Err(INVALID);
    }
    let mut scratch = Scratch::create(Some(folder))?;
    let report = (|| {
        let dest = scratch.path.join("snapshot");
        copy(&db, &dest)?;
        if let Some(ref wal) = wal {
            copy(wal, &scratch.path.join("snapshot-wal"))?;
        }
        drop((db, wal));
        check_wal(&scratch.path, size)?;
        summary::read(&dest, kind)
    })();
    scratch.clean()?;
    report
}
