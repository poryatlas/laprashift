//! A Chrome-owned, per-profile stdio relay. No UI, registry writes, browser
//! automation, discovery of existing profiles, or desktop autostart.
#[cfg(windows)]
#[path = "../chrome/transport.rs"]
mod transport;

#[cfg(windows)]
fn main() {
    if relay().is_err() {
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    std::process::exit(1);
}

#[cfg(windows)]
fn relay() -> std::io::Result<()> {
    use std::io::{self, Read, Write};
    use std::time::Duration;
    use tokio::net::windows::named_pipe::ClientOptions;
    use transport::{read_frame, size, write_frame};
    use windows_sys::Win32::Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};

    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(transport::ORIGIN)
        || args.next().is_some_and(|s| {
            s.strip_prefix("--parent-window=")
                .and_then(|v| v.parse::<u64>().ok())
                .is_none()
        })
        || args.next().is_some()
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let name = transport::name()?;
            let mut options = ClientOptions::new();
            options.security_qos_flags(SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT);
            let mut attempts = 0;
            let pipe = loop {
                match options.open(&name) {
                    Ok(p) => break p,
                    Err(e) if e.raw_os_error() == Some(231) && attempts < 20 => {
                        attempts += 1;
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    Err(e) => return Err(e),
                }
            };
            transport::verify_peer(&pipe, true, "LapraShift.exe")?;
            let (mut read, mut write) = tokio::io::split(pipe);
            let (tx, mut rx) = tokio::sync::mpsc::channel(2);
            std::thread::spawn(move || -> io::Result<()> {
                let mut input = io::stdin().lock();
                loop {
                    let mut prefix = [0u8; 4];
                    input.read_exact(&mut prefix)?;
                    let mut data = vec![0; size(u32::from_le_bytes(prefix) as usize)?];
                    input.read_exact(&mut data)?;
                    if tx.blocking_send(data).is_err() {
                        return Ok(());
                    }
                }
            });
            tokio::spawn(async move {
                while let Some(bytes) = rx.recv().await {
                    if write_frame(&mut write, &bytes).await.is_err() {
                        break;
                    }
                }
                // Chrome closed its end. Exiting this relay releases both pipe halves.
                std::process::exit(0)
            });
            loop {
                let bytes = read_frame(&mut read).await?;
                let mut out = io::stdout().lock();
                out.write_all(&(bytes.len() as u32).to_le_bytes())?;
                out.write_all(&bytes)?;
                out.flush()?;
            }
        })
}
