//! Windows Chromium accepts inherited pipe handles instead of Unix fd 3/4.
//! No DevTools TCP port is opened.
use std::{
    fs::File,
    io::{Error, Result},
    os::windows::{
        io::{AsRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::PathBuf,
    process::{Child, Stdio},
};
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};

pub(super) fn executable() -> Result<PathBuf> {
    if let Some(value) = std::env::var_os("CORMAC_CHROMIUM") {
        let path = PathBuf::from(value);
        return (path.is_absolute() && path.is_file())
            .then_some(path)
            .ok_or_else(|| Error::other("CORMAC_CHROMIUM must point to a browser executable."));
    }
    for dir in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
    {
        for name in [
            r"Google\Chrome\Application\chrome.exe",
            r"Microsoft\Edge\Application\msedge.exe",
            r"Chromium\Application\chrome.exe",
        ] {
            let path = PathBuf::from(&dir).join(name);
            if path.is_file() {
                return Ok(path);
            }
        }
    }
    Err(Error::other(
        "Install Chrome or Edge, or set CORMAC_CHROMIUM to the browser executable.",
    ))
}

pub(super) struct Process {
    pub(super) child: Child,
    _profile: super::Profile,
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) fn spawn(
    profile: super::Profile,
) -> Result<(Process, tokio::fs::File, tokio::fs::File)> {
    let program = executable()?;
    let (read, input) = std::io::pipe()?;
    let (output, write) = std::io::pipe()?;
    let mut command = super::browser_command(program);
    command
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .args([
            "--headless",
            // The headless compositor otherwise produces 1x frames even
            // when the page itself reports devicePixelRatio == 2.
            "--force-device-scale-factor=2",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-sync",
            "--disable-extensions",
            "--disable-component-update",
            "--remote-debugging-pipe",
        ])
        .arg(format!(
            "--remote-debugging-io-pipes={},{}",
            read.as_raw_handle() as usize,
            write.as_raw_handle() as usize
        ))
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for handle in [read.as_raw_handle(), write.as_raw_handle()] {
        // SAFETY: both owned child ends outlive spawn. The parent ends are
        // never marked inheritable and the child ends are closed immediately.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(Error::last_os_error());
        }
    }
    let child = command.spawn()?;
    drop((read, write));
    let input = File::from(OwnedHandle::from(input));
    let output = File::from(OwnedHandle::from(output));
    Ok((
        Process {
            child,
            _profile: profile,
        },
        input.into(),
        output.into(),
    ))
}
