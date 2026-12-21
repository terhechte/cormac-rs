//! Same-user control channel for scripts and Cormac-launched processes.
//! It never starts the web listener or publishes the socket to remote clients.
use super::*;
use serde_json::{Value, json};
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::{
    fs::{MetadataExt, PermissionsExt},
    net::{UnixListener, UnixStream},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

mod actions;
#[cfg(windows)]
mod windows;
const MAX_REQUEST: u64 = 128 * 1024;
const MAX_RESPONSE: u64 = 8 * 1024 * 1024;
pub(super) struct Endpoint {
    directory: tempfile::TempDir,
    path: PathBuf,
    #[cfg(unix)]
    listener: Option<UnixListener>,
    #[cfg(windows)]
    listener: Option<tokio::net::windows::named_pipe::NamedPipeServer>,
    discovery: PathBuf,
    pub focus: watch::Sender<Id>,
    pub pages: Arc<Mutex<HashMap<Id, DesktopPage>>>,
}

impl Endpoint {
    pub fn bind(profile: &Path) -> io::Result<Self> {
        #[cfg(unix)]
        let (directory, path, listener) = {
            // macOS socket names have a short length limit. A private random
            // directory also keeps two profiles or two app versions independent.
            let directory = tempfile::Builder::new()
                .prefix("cormac-")
                .tempdir_in("/tmp")?;
            fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700))?;
            let path = directory.path().join("control.sock");
            let listener = UnixListener::bind(&path)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
            listener.set_nonblocking(true)?;
            let wrapper = directory.path().join("cormac");
            fs::write(&wrapper, "#!/bin/sh\nexec \"$CORMAC_BIN\" --ctl \"$@\"\n")?;
            fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700))?;
            // A login shell can put the Swift installation ahead of the session PATH.
            fs::hard_link(&wrapper, directory.path().join("cormac-rs"))?;
            let browser = directory.path().join("cormac-browser");
            fs::write(
                &browser,
                "#!/bin/sh\nexec \"$CORMAC_BIN\" --ctl browser \"$@\"\n",
            )?;
            fs::set_permissions(&browser, fs::Permissions::from_mode(0o700))?;
            (directory, path, listener)
        };
        #[cfg(windows)]
        let (directory, path, listener) = windows::bind()?;
        let discovery = profile.join("control.json");
        save(&discovery, &path)?;
        Ok(Self {
            directory,
            path,
            listener: Some(listener),
            discovery,
            focus: watch::channel(0).0,
            pages: Default::default(),
        })
    }
    pub fn environment(&self, id: Id) -> Vec<(String, String)> {
        let path = self.directory.path();
        let paths = std::env::var_os("PATH").unwrap_or_default();
        let paths = std::env::join_paths(
            std::iter::once(path.to_owned()).chain(std::env::split_paths(&paths)),
        )
        .unwrap_or(paths);
        vec![
            ("CORMAC_SOCKET".into(), self.path.display().to_string()),
            (
                "CORMAC_BIN".into(),
                std::env::current_exe()
                    .unwrap_or_default()
                    .display()
                    .to_string(),
            ),
            ("CORMAC_PANE_ID".into(), id.to_string()),
            (
                "CORMAC_CTL".into(),
                path.join(if cfg!(windows) {
                    "cormac-rs.cmd"
                } else {
                    "cormac-rs"
                })
                .display()
                .to_string(),
            ),
            ("PATH".into(), paths.to_string_lossy().into_owned()),
        ]
    }
    #[cfg(unix)]
    pub fn start(&mut self, tx: mpsc::UnboundedSender<Signal>) {
        let Some(socket) = self.listener.take() else {
            return;
        };
        let Ok(listener) = tokio::net::UnixListener::from_std(socket) else {
            return;
        };
        let uid = self.directory.path().metadata().unwrap().uid();
        tokio::spawn(async move {
            let slots = Arc::new(tokio::sync::Semaphore::new(16));
            while let Ok((stream, _)) = listener.accept().await {
                if !stream.peer_cred().is_ok_and(|c| c.uid() == uid) {
                    continue;
                }
                dispatch(stream, &slots, &tx);
            }
        });
    }
    #[cfg(windows)]
    pub fn start(&mut self, tx: mpsc::UnboundedSender<Signal>) {
        if let Some(server) = self.listener.take() {
            windows::listen(self.path.clone(), server, tx);
        }
    }
}

fn dispatch(
    mut stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    slots: &Arc<tokio::sync::Semaphore>,
    tx: &mpsc::UnboundedSender<Signal>,
) {
    let Ok(permit) = slots.clone().try_acquire_owned() else {
        return;
    };
    let tx = tx.clone();
    tokio::spawn(async move {
        let _permit = permit;
        let _ = tokio::time::timeout(Duration::from_secs(10), async {
            let mut buf = Vec::new();
            #[cfg(unix)]
            (&mut stream)
                .take(MAX_REQUEST + 1)
                .read_to_end(&mut buf)
                .await?;
            #[cfg(windows)]
            {
                let len = stream.read_u32().await? as u64;
                if len > MAX_REQUEST {
                    return Err(io::Error::other("Command too large"));
                }
                buf.resize(len as usize, 0);
                stream.read_exact(&mut buf).await?;
            }
            let result = if buf.len() as u64 > MAX_REQUEST {
                Err("Command exceeds 128 KiB".to_owned())
            } else if let Ok(args) = serde_json::from_slice::<Vec<String>>(&buf) {
                let (send, recv) = oneshot::channel();
                let _ = tx.send(Signal::Control(args, send));
                recv.await.unwrap_or_else(|_| Err("Host stopped".into()))
            } else {
                Err("Invalid command".into())
            };
            let mut bytes = serde_json::to_vec(&envelope(result))?;
            if bytes.len() as u64 > MAX_RESPONSE {
                bytes = serde_json::to_vec(&envelope(Err("Response too large".into())))?;
            }
            #[cfg(windows)]
            stream.write_u32(bytes.len() as u32).await?;
            stream.write_all(&bytes).await?;
            // Windows can discard buffered pipe bytes on disconnect.
            #[cfg(windows)]
            stream.read_u8().await?;
            Ok::<_, io::Error>(())
        })
        .await;
    });
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.discovery);
    }
}
fn envelope(result: Result<Value, String>) -> Value {
    match result {
        Ok(value) => json!({"ok":true,"result":value,"error":null}),
        Err(e) => json!({"ok":false,"result":null,"error":e}),
    }
}
pub fn invoke(profile: &Path, args: Vec<String>) -> Value {
    invoke_at(profile, None, args)
}
pub fn invoke_at(profile: &Path, socket: Option<PathBuf>, mut args: Vec<String>) -> Value {
    if args.is_empty()
        || matches!(
            args[0].as_str(),
            "help" | "-h" | "--help" | "actions" | "list_actions"
        )
    {
        return envelope(Ok(actions::help()));
    }
    if args.len() == 1 && matches!(args[0].as_str(), "new_workspace" | "new-workspace") {
        args.extend(["--path".into(), ".".into()]);
    }
    for i in 1..args.len() {
        if matches!(
            args[i - 1].as_str(),
            "--path" | "--folder" | "--cwd" | "--root" | "--file" | "--attach"
        ) && !Path::new(&args[i]).is_absolute()
            && let Ok(cwd) = std::env::current_dir()
        {
            args[i] = cwd.join(&args[i]).display().to_string();
        }
    }
    let run = || -> io::Result<Value> {
        let path = match socket {
            Some(path) => path,
            None => serde_json::from_slice(&fs::read(profile.join("control.json"))?)?,
        };
        let request = serde_json::to_vec(&args)?;
        if request.len() as u64 > MAX_REQUEST {
            return Err(io::Error::other("Command exceeds 128 KiB"));
        }
        #[cfg(windows)]
        let bytes = windows::invoke(&path, &request)?;
        #[cfg(unix)]
        let bytes = {
            let mut stream = UnixStream::connect(path)?;
            stream.set_read_timeout(Some(Duration::from_secs(12)))?;
            stream.set_write_timeout(Some(Duration::from_secs(5)))?;
            stream.write_all(&request)?;
            stream.shutdown(std::net::Shutdown::Write)?;
            let mut bytes = Vec::new();
            stream.take(MAX_RESPONSE + 1).read_to_end(&mut bytes)?;
            bytes
        };
        Ok(serde_json::from_slice(&bytes)?)
    };
    let response = run()
        .unwrap_or_else(|e| envelope(Err(format!("Cannot contact Cormac for this profile: {e}"))));
    if args.first().is_some_and(|s| s == "browser")
        && args.get(1).is_some_and(|s| s == "screenshot")
        && response["ok"] == true
    {
        return envelope(actions::save_screenshot(args, &response["result"]));
    }
    response
}
