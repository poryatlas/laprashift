//! Only user-supplied LapraShift credentials are managed here. Each version
//! gets a different name so a failed settings commit cannot replace a live key.
use super::Result;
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
pub(super) fn get(base: &str, id: u64) -> Result<String> {
    let mut raw = std::ptr::null_mut();
    let name = name(base, id);
    // CredReadW owns its returned block until the matching CredFree. Copy
    // only this application's bounded UTF-8 blob and never serialize it.
    unsafe {
        if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) == 0 {
            return Err("missing_key");
        }
        let record = &*raw;
        let result = if !(1..=2048).contains(&record.CredentialBlobSize)
            || record.CredentialBlob.is_null()
        {
            Err("vault")
        } else {
            let bytes = std::slice::from_raw_parts(
                record.CredentialBlob,
                record.CredentialBlobSize as usize,
            );
            std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|_| "vault")
        };
        CredFree(raw.cast());
        result
    }
}
pub(super) fn put(base: &str, id: u64, key: &str) -> Result<()> {
    let mut target = name(base, id);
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
        Err("vault")
    } else {
        Ok(())
    }
}
pub(super) fn remove(base: &str, id: u64) -> Result<()> {
    let name = name(base, id);
    unsafe {
        if CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) == 0
            && GetLastError() != ERROR_NOT_FOUND
        {
            return Err("vault");
        }
    }
    Ok(())
}
