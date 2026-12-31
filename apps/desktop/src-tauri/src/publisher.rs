//! Offline Authenticode and executable resource checks for supported updates.
use std::{
    fs::File,
    mem::{size_of, size_of_val},
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
    ptr::{from_mut, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE},
    Security::{
        Cryptography::{
            szOID_COMMON_NAME, szOID_ORGANIZATION_NAME, CertGetNameStringW, CERT_NAME_ATTR_TYPE,
        },
        WinTrust::{
            WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
            WTHelperProvDataFromStateData, WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2,
            WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL,
            WTD_CHOICE_FILE, WTD_DISABLE_MD2_MD4, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY,
            WTD_UI_NONE,
        },
    },
    Storage::FileSystem::{
        GetFileVersionInfoExW, GetFileVersionInfoSizeExW, VerQueryValueW, VS_FFI_SIGNATURE,
        VS_FIXEDFILEINFO,
    },
};

#[derive(Clone, Copy)]
pub(crate) enum Product {
    Discord([u32; 3]),
    T3,
    Chrome,
}

impl Product {
    fn matches_publisher(self, value: &[u16]) -> bool {
        let publisher = match self {
            Self::Discord(_) => "Discord Inc.",
            Self::T3 => "T3 Tools Inc",
            Self::Chrome => "Google LLC",
        };
        value
            .iter()
            .copied()
            .eq(publisher.encode_utf16().chain([0]))
    }

    fn matches(self, version: [u32; 4], name: &str, original: Option<&str>) -> bool {
        match self {
            Self::Chrome => {
                name == "Google Chrome"
                    && original.is_some_and(|s| s.eq_ignore_ascii_case("chrome.exe"))
            }
            Self::Discord([major, minor, build]) => {
                version >= [1, 0, 9275, 0]
                    && version == [major, minor, build, 0]
                    && name == "Discord"
                    && original == Some("Discord.exe")
            }
            Self::T3 => {
                version >= [0, 1, 18, 0]
                    && name == "T3 Code (Beta)"
                    // The signed beta ships without an OriginalFilename.
                    && matches!(original, None | Some("" | "T3 Code (Beta).exe"))
            }
        }
    }
}

/// The caller keeps the canonical image locked against writes and replacement.
pub(crate) fn verified(image: &File, path: &Path, product: Product) -> bool {
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        hFile: image.as_raw_handle(),
        ..Default::default()
    };
    let mut trust = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // The file and path live across both calls. Close even a failed verification.
    let trusted = unsafe {
        let status = WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut action,
            from_mut(&mut trust).cast(),
        );
        let valid = status == 0 && signed_by(trust.hWVTStateData, product);
        trust.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut action,
            from_mut(&mut trust).cast(),
        );
        valid
    };
    trusted && matches_resources(&path, product) == Some(true)
}

/// # Safety
/// State must belong to a successful WinVerifyTrust call and remain open here.
unsafe fn signed_by(state: HANDLE, product: Product) -> bool {
    if state.is_null() {
        return false;
    }
    // Only use the verified primary signer and its leaf, never a timestamp signer.
    let provider = unsafe { WTHelperProvDataFromStateData(state) };
    if provider.is_null() {
        return false;
    }
    let signer = unsafe { WTHelperGetProvSignerFromChain(provider, 0, 0, 0) };
    if signer.is_null() || unsafe { (*signer).dwError } != 0 {
        return false;
    }
    let Some(leaf) = (unsafe { WTHelperGetProvCertFromChain(signer, 0).as_ref() }) else {
        return false;
    };
    if leaf.pCert.is_null() || leaf.dwError != 0 {
        return false;
    }
    [szOID_COMMON_NAME, szOID_ORGANIZATION_NAME]
        .into_iter()
        .all(|oid| {
            let mut name = [0u16; 128];
            let count = unsafe {
                CertGetNameStringW(
                    leaf.pCert,
                    CERT_NAME_ATTR_TYPE,
                    0,
                    oid.cast(),
                    name.as_mut_ptr(),
                    name.len() as u32,
                )
            } as usize;
            name.get(..count)
                .is_some_and(|value| product.matches_publisher(value))
        })
}

fn matches_resources(path: &[u16], product: Product) -> Option<bool> {
    // Zero flags keep localized .mui files out of the executable's metadata.
    let size = unsafe { GetFileVersionInfoSizeExW(0, path.as_ptr(), null_mut()) };
    if size == 0 || size > 1024 * 1024 {
        return None;
    }
    let mut data = vec![0u16; (size as usize).div_ceil(2)];
    if unsafe { GetFileVersionInfoExW(0, path.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let root = query(&data, r"\")?;
    if size_of_val(root) != size_of::<VS_FIXEDFILEINFO>() {
        return None;
    }
    // The checked fixed-size record contains only DWORD fields.
    let fixed = unsafe { root.as_ptr().cast::<VS_FIXEDFILEINFO>().read_unaligned() };
    if fixed.dwSignature != VS_FFI_SIGNATURE as u32
        || fixed.dwFileVersionMS != fixed.dwProductVersionMS
        || fixed.dwFileVersionLS != fixed.dwProductVersionLS
    {
        return None;
    }
    let (ms, ls) = (fixed.dwFileVersionMS, fixed.dwFileVersionLS);
    let version = [ms >> 16, ms & 0xffff, ls >> 16, ls & 0xffff];
    let translations = query(&data, r"\VarFileInfo\Translation")?;
    if translations.is_empty() || !translations.len().is_multiple_of(2) {
        return None;
    }
    for pair in translations.as_chunks::<2>().0 {
        let text = |key: &str| {
            let key = format!(r"\StringFileInfo\{:04x}{:04x}\{key}", pair[0], pair[1]);
            let value = query(&data, &key)?;
            // A malformed value must not look like an absent optional field.
            Some(String::from_utf16_lossy(
                value.strip_suffix(&[0]).unwrap_or(value),
            ))
        };
        if !product.matches(
            version,
            &text("ProductName")?,
            text("OriginalFilename").as_deref(),
        ) {
            return Some(false);
        }
    }
    Some(true)
}

fn query<'a>(data: &'a [u16], key: &str) -> Option<&'a [u16]> {
    let field: Vec<_> = key.encode_utf16().chain([0]).collect();
    let mut ptr = null_mut();
    let mut len = 0;
    // VerQueryValue returns a pointer into data. Check the offset and length
    // using the original slice before reading anything from the result.
    if unsafe { VerQueryValueW(data.as_ptr().cast(), field.as_ptr(), &mut ptr, &mut len) } == 0 {
        return None;
    }
    let offset = ptr.addr().checked_sub(data.as_ptr().addr())?;
    if !offset.is_multiple_of(2) {
        return None;
    }
    // String lengths are UTF-16 code units. Binary entries use byte counts.
    if !key.starts_with(r"\StringFileInfo\") {
        if !len.is_multiple_of(2) {
            return None;
        }
        len /= 2;
    }
    data.get(offset / 2..)?.get(..len as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publisher_must_match_the_product_and_the_entire_attribute() {
        let discord = Product::Discord([1, 0, 9275]);
        let attr = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        assert!(discord.matches_publisher(&attr("Discord Inc.")));
        assert!(Product::T3.matches_publisher(&attr("T3 Tools Inc")));
        assert!(!discord.matches_publisher(&attr("T3 Tools Inc")));
        assert!(!discord.matches_publisher(&attr("Discord Inc. other")));
        assert!(!Product::T3.matches_publisher(&attr("T3 Tools Inc\0other")));
        assert!(!Product::T3.matches_publisher(&[]));
    }

    #[test]
    fn stable_requires_matching_directory_and_product() {
        let discord = Product::Discord([1, 0, 9275]);
        let version = [1, 0, 9275, 0];
        let original = Some("Discord.exe");
        assert!(discord.matches(version, "Discord", original));
        assert!(!discord.matches(version, "Discord Canary", original));
        assert!(!discord.matches(version, "Discord", Some("Update.exe")));
        assert!(!discord.matches(version, "Discord", None));
        assert!(!discord.matches([1, 0, 9275, 1], "Discord", original));
        assert!(!discord.matches([1, 0, 10000, 0], "Discord", original));
        assert!(Product::Discord([1, 0, 10000]).matches([1, 0, 10000, 0], "Discord", original));
        assert!(!Product::Discord([1, 0, 9274]).matches([1, 0, 9274, 0], "Discord", original));
    }

    #[test]
    fn chrome_requires_the_release_browser_product() {
        let chrome = Product::Chrome;
        let version = [159, 0, 8154, 113];
        assert!(chrome.matches(version, "Google Chrome", Some("CHROME.EXE")));
        assert!(!chrome.matches(version, "Google Chrome", Some("setup.exe")));
        assert!(!chrome.matches(version, "Google Chrome for Testing", Some("chrome.exe")));
        assert!(!chrome.matches(version, "Google Chrome", None));
    }

    #[test]
    fn t3_accepts_beta_updates_without_original_filename() {
        let t3 = Product::T3;
        let name = "T3 Code (Beta)";
        assert!(t3.matches([0, 1, 18, 0], name, None));
        assert!(t3.matches([0, 2, 0, 0], name, Some("")));
        assert!(!t3.matches([0, 1, 17, 9], name, None));
        assert!(!t3.matches([0, 2, 0, 0], "T3 Code (Beta) Setup", None));
        assert!(!t3.matches([0, 2, 0, 0], name, Some("other.exe")));
    }
}
