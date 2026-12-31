//! Both ends are pinned to the sibling executable in this installation.
//! Only local pipe instances in the same interactive Windows session are used.
use std::ffi::OsString;
use std::io::{self, Error, ErrorKind};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

pub const ORIGIN: &str = "chrome-extension://jldompnopfdbbabpbapnhgcdhlmhnemb/";
pub const MAX_FRAME: usize = 1024 * 1024;
pub fn name() -> io::Result<String> {
    let mut session = 0;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 {
        return Err(Error::last_os_error());
    }
    use std::hash::{DefaultHasher, Hash, Hasher};
    let path = std::env::current_exe()?;
    let folder = path
        .parent()
        .ok_or(ErrorKind::InvalidData)?
        .canonicalize()?;
    let mut installation = DefaultHasher::new();
    folder
        .as_os_str()
        .to_ascii_lowercase()
        .hash(&mut installation);
    Ok(format!(
        r"\\.\pipe\io.github.poryatlas.laprashift.chrome.v1.{session}.{:016x}",
        installation.finish()
    ))
}

pub fn verify_peer(pipe: &impl AsRawHandle, server: bool, sibling: &str) -> io::Result<()> {
    let mut pid = 0;
    let identify = if server {
        GetNamedPipeServerProcessId
    } else {
        GetNamedPipeClientProcessId
    };
    if unsafe { identify(pipe.as_raw_handle(), &mut pid) } == 0 || pid == 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(Error::last_os_error());
    }
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    if unsafe {
        QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut len)
    } == 0
    {
        return Err(Error::last_os_error());
    }
    let actual = PathBuf::from(OsString::from_wide(&path[..len as usize])).canonicalize()?;
    let expected = std::env::current_exe()?
        .with_file_name(sibling)
        .canonicalize()?;
    if !actual
        .as_os_str()
        .eq_ignore_ascii_case(expected.as_os_str())
    {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

pub fn size(bytes: usize) -> io::Result<usize> {
    if !(1..=MAX_FRAME).contains(&bytes) {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}
pub async fn read_frame(reader: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let len = size(reader.read_u32_le().await? as usize)?;
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes).await?;
    Ok(bytes)
}
pub async fn write_frame(writer: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) -> io::Result<()> {
    writer.write_u32_le(size(bytes.len())? as u32).await?;
    writer.write_all(bytes).await?;
    writer.flush().await
}
