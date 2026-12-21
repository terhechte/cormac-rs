//! Unix process and handle ownership. The Chromium engine only needs async
//! byte streams and a guard that reaps the process before removing its profile.
use command_fds::{CommandFdExt, FdMapping};
use std::{
    io::{Error, Result},
    os::unix::net::UnixStream as Socket,
    path::PathBuf,
    process::{Child, Stdio},
};
use tokio::net::UnixStream;

pub(super) fn executable() -> Result<PathBuf> {
    let candidate = std::env::var_os("CORMAC_CHROMIUM").map(PathBuf::from);
    if let Some(path) = candidate {
        if path.is_absolute() && path.is_file() {
            return Ok(path);
        }
        return Err(Error::other(
            "CORMAC_CHROMIUM must point to a browser executable.",
        ));
    }
    [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/google-chrome",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
    .ok_or_else(|| {
        Error::other(
            "Install Chrome or Chromium on the host, or set CORMAC_CHROMIUM to its executable.",
        )
    })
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

pub(super) fn spawn(profile: super::Profile) -> Result<(Process, UnixStream, UnixStream)> {
    let program = executable()?;
    let (input, read) = Socket::pair()?;
    let (write, output) = Socket::pair()?;
    input.set_nonblocking(true)?;
    output.set_nonblocking(true)?;
    let input = UnixStream::from_std(input)?;
    let output = UnixStream::from_std(output)?;
    let mut command = super::browser_command(program);
    command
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
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
        .fd_mappings(vec![
            FdMapping {
                parent_fd: read.into(),
                child_fd: 3,
            },
            FdMapping {
                parent_fd: write.into(),
                child_fd: 4,
            },
        ])
        .map_err(Error::other)?;

    Ok((
        Process {
            child: command.spawn()?,
            _profile: profile,
        },
        input,
        output,
    ))
}
