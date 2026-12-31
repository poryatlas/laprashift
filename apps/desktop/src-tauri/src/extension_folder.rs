//! Reveal only the matching unpacked extension shipped alongside this desktop.
//! Never accept a path, URL or executable from the webview.
use std::{
    fs,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
};

macro_rules! contents {
    ($($file:literal),+) => {
        &[$(($file, include_bytes!(concat!("../../../chrome-extension/", $file)).as_slice())),+]
    };
}
const FILES: &[(&str, &[u8])] = contents!(
    "manifest.json",
    "background.js",
    "bridge.mjs",
    "popup.css",
    "popup.html",
    "popup.js",
    "profile.mjs",
    "protection.mjs",
    "recovery.mjs"
);

fn packaged(parent: &Path) -> Option<PathBuf> {
    let directory = parent.join("chrome-extension");
    let meta = fs::symlink_metadata(&directory).ok()?;
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return None;
    }
    for &(name, bytes) in FILES {
        let file = directory.join(name);
        let meta = fs::symlink_metadata(&file).ok()?;
        if !meta.is_file()
            || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || meta.len() != bytes.len() as u64
            || fs::read(&file).ok()? != bytes
        {
            return None;
        }
    }
    Some(directory)
}

#[tauri::command]
pub(crate) fn chrome_extension_path(
    window: tauri::WebviewWindow,
    open: bool,
) -> Result<String, &'static str> {
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
        return Err("hidden");
    }
    let directory = std::env::current_exe()
        .ok()
        .and_then(|file| packaged(file.parent()?))
        .ok_or("extension_missing")?;
    if open {
        let path: Vec<_> = directory.as_os_str().encode_wide().chain([0]).collect();
        // Only a fixed local folder, no arguments or command interpreter.
        let result = unsafe {
            ShellExecuteW(
                null_mut(),
                windows_sys::w!("open"),
                path.as_ptr(),
                null_mut(),
                null_mut(),
                SW_SHOWNORMAL,
            )
        };
        if result as isize <= 32 {
            return Err("extension_open_failed");
        }
    }
    Ok(directory
        .to_str()
        .ok_or("extension_missing")?
        .trim_start_matches(r"\\?\")
        .to_owned())
}

#[test]
fn folder_must_contain_the_matching_extension() {
    let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(packaged(&parent).is_some());
    assert!(packaged(&parent.join("chrome-extension")).is_none());
    let dir = std::env::temp_dir().join(format!("LapraShift-ext-check-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let folder = dir.join("chrome-extension");
    fs::create_dir(&folder).unwrap();
    for &(name, bytes) in FILES {
        fs::write(folder.join(name), bytes).unwrap();
    }
    assert!(packaged(&dir).is_some());
    fs::write(folder.join("popup.js"), b"other").unwrap();
    assert!(packaged(&dir).is_none());
    fs::remove_dir_all(dir).unwrap();
}
