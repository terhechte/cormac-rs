//! Windows has no socket half-close for named pipes. Prefix each message with
//! a big-endian size and acknowledge receipt before the server drops its end.
use super::*;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
};
const PREFIX: &str = r"\\.\pipe\cormac-";

fn create(path: &Path, first: bool) -> io::Result<NamedPipeServer> {
    // Protected DACL with full access for the owner only. Do not inherit the
    // server handle in children or accept requests through the network redirector.
    let descriptor = windows_sys::core::w!("D:P(A;;GA;;;OW)");
    let mut raw = std::ptr::null_mut();
    // SAFETY: the string is NUL terminated. The descriptor returned on success
    // remains alive until CreateNamedPipe has copied it, then is freed once.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            &mut raw,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: raw,
            bInheritHandle: 0,
        };
        let result = ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(path, (&raw mut attrs).cast());
        LocalFree(raw);
        result
    }
}
pub(super) fn bind() -> io::Result<(tempfile::TempDir, PathBuf, NamedPipeServer)> {
    let directory = tempfile::Builder::new().prefix("cormac-").tempdir()?;
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
    let nonce = u128::from_le_bytes(random);
    let path = PathBuf::from(format!("{PREFIX}{nonce:032x}"));
    let listener = create(&path, true)?;
    fs::write(
        directory.path().join("cormac-rs.cmd"),
        "@echo off\r\n\"%CORMAC_BIN%\" --ctl %*\r\n",
    )?;
    fs::write(
        directory.path().join("cormac-browser.cmd"),
        "@echo off\r\n\"%CORMAC_BIN%\" --ctl browser %*\r\n",
    )?;
    Ok((directory, path, listener))
}
pub(super) fn listen(
    path: PathBuf,
    mut server: NamedPipeServer,
    tx: mpsc::UnboundedSender<Signal>,
) {
    tokio::spawn(async move {
        let slots = Arc::new(tokio::sync::Semaphore::new(16));
        while server.connect().await.is_ok() {
            let Ok(next) = create(&path, false) else {
                break;
            };
            dispatch(server, &slots, &tx);
            server = next;
        }
    });
}
pub(super) fn invoke(path: &Path, request: &[u8]) -> io::Result<Vec<u8>> {
    use std::os::windows::fs::OpenOptionsExt;
    if !path
        .to_str()
        .and_then(|p| p.strip_prefix(PREFIX))
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(io::Error::other("Invalid local control pipe"));
    }
    let mut stream = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION)
        .open(path)?;
    stream.write_all(&(request.len() as u32).to_be_bytes())?;
    stream.write_all(request)?;
    let mut size = [0; 4];
    stream.read_exact(&mut size)?;
    let len = u32::from_be_bytes(size);
    if u64::from(len) > MAX_RESPONSE {
        return Err(io::Error::other("Response too large"));
    }
    let mut bytes = vec![0; len as usize];
    stream.read_exact(&mut bytes)?;
    stream.write_all(&[1])?;
    Ok(bytes)
}
