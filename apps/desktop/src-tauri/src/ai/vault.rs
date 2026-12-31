//! Only user-supplied LapraShift credentials are managed here. Each version
//! gets a different name so a failed settings commit cannot replace a live key.
use lapra_core::credentials::{CredentialStore, Entry, StoreError};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
use windows_sys::Win32::Security::Credentials::*;

fn name(base: &str, id: u64) -> Vec<u16> {
    let hash = Sha256::digest(base.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    format!("LapraShift/AI/{hash}/{id}")
        .encode_utf16()
        .chain([0])
        .collect()
}

pub(super) struct SystemStore;

fn classify(code: u32) -> StoreError {
    if code == ERROR_NOT_FOUND {
        StoreError::Missing
    } else {
        StoreError::Unavailable
    }
}

impl CredentialStore for SystemStore {
    fn read(&self, entry: Entry<'_>) -> Result<String, StoreError> {
        let mut raw = std::ptr::null_mut();
        let name = name(entry.address, entry.version);
        // CredReadW owns its returned block until the matching CredFree. Copy
        // only this application's bounded UTF-8 blob and never serialize it.
        unsafe {
            if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) == 0 {
                return Err(classify(GetLastError()));
            }
            let record = raw.as_ref().ok_or(StoreError::Unavailable)?;
            let result = if !(1..=2048).contains(&record.CredentialBlobSize)
                || record.CredentialBlob.is_null()
            {
                Err(StoreError::Unavailable)
            } else {
                let bytes = std::slice::from_raw_parts(
                    record.CredentialBlob,
                    record.CredentialBlobSize as usize,
                );
                std::str::from_utf8(bytes)
                    .ok()
                    .filter(|s| s.bytes().all(|b| b.is_ascii_graphic()))
                    .map(str::to_owned)
                    .ok_or(StoreError::Unavailable)
            };
            CredFree(raw.cast());
            result
        }
    }
    fn write(&self, entry: Entry<'_>, key: &str) -> Result<(), StoreError> {
        if !(1..=2048).contains(&key.len()) || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(StoreError::Unavailable);
        }
        let mut target = name(entry.address, entry.version);
        let mut user: Vec<u16> = "LapraShift".encode_utf16().chain([0]).collect();
        let entry = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: user.as_mut_ptr(),
            TargetName: target.as_mut_ptr(),
            CredentialBlob: key.as_ptr().cast_mut(),
            CredentialBlobSize: key.len() as u32,
            ..Default::default()
        };
        if unsafe { CredWriteW(&entry, 0) } == 0 {
            Err(StoreError::Unavailable)
        } else {
            Ok(())
        }
    }
    fn remove(&self, entry: Entry<'_>) -> Result<(), StoreError> {
        let name = name(entry.address, entry.version);
        unsafe {
            if CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) == 0
                && GetLastError() != ERROR_NOT_FOUND
            {
                return Err(StoreError::Unavailable);
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_windows_entries_keep_the_same_target_name() {
        let expected =
            "LapraShift/AI/ced3e0a35be9e21c303bd5e8eaaf8887cff32ad8ac1a9b662ab4e79b3c937718/17\0";
        assert_eq!(
            name("https://fixture.invalid/v1", 17),
            expected.encode_utf16().collect::<Vec<_>>()
        );
    }

    #[test]
    fn only_not_found_can_be_reported_as_a_missing_key() {
        use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NO_SUCH_LOGON_SESSION};
        assert_eq!(classify(ERROR_NOT_FOUND), StoreError::Missing);
        for code in [ERROR_ACCESS_DENIED, ERROR_NO_SUCH_LOGON_SESSION] {
            assert_eq!(classify(code), StoreError::Unavailable);
        }
    }
}
