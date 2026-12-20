use cormac_core::Id;
use hyperui::terminal::{
    GridSize, NativeShell, NetworkShell, ShellBridge, ShellEngine, ShellRequest,
};
use std::{
    io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TrySendError},
    },
    time::Duration,
};
use tokio::sync::broadcast;

pub struct Terminal {
    thread: Option<std::thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    pub commands: mpsc::SyncSender<ShellRequest>,
}
impl Drop for Terminal {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub pane: Id,
    pub sequence: u64,
    pub data: Vec<u8>,
}
impl Frame {
    pub fn encode(self) -> Vec<u8> {
        let mut bytes = vec![0];
        bytes.extend(self.pane.to_be_bytes());
        bytes.extend(self.sequence.to_be_bytes());
        bytes.extend(self.data);
        bytes
    }
    pub fn request(bytes: &[u8]) -> Option<(Id, u64, ShellRequest)> {
        let id = u64::from_be_bytes(bytes.get(1..9)?.try_into().ok()?);
        let seq = u64::from_be_bytes(bytes.get(9..17)?.try_into().ok()?);
        let data = &bytes[17..];
        let op = match bytes[0] {
            1 if data.len() <= 65536 => ShellRequest::Input(data.to_vec()),
            2 if data.len() == 4 => ShellRequest::Resize(GridSize {
                width: u16::from_be_bytes([data[0], data[1]]).clamp(2, 512),
                height: u16::from_be_bytes([data[2], data[3]]).clamp(1, 256),
            }),
            _ => return None,
        };
        Some((id, seq, op))
    }
}
pub fn spawn(
    id: Id,
    root: &Path,
    frames: broadcast::Sender<Frame>,
    exit: impl FnOnce(String) + Send + 'static,
) -> io::Result<(Terminal, NetworkShell)> {
    let mut native = NativeShell::spawn_in(root)?;
    let (ui, ShellBridge { requests, output }) = NetworkShell::channel();
    let (commands, remote) = mpsc::sync_channel(64);
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    let thread = std::thread::Builder::new()
        .name(format!("terminal-{id}"))
        .spawn(move || {
            let mut seq = 0;
            let mut pending = None;
            let mut queued = None;
            let mut end = None;
            while !cancelled.load(Ordering::Acquire) {
                let mut active = false;
                if let Some(request) = queued
                    .take()
                    .or_else(|| requests.try_recv().ok())
                    .or_else(|| remote.try_recv().ok())
                {
                    let retry = match &request {
                        ShellRequest::Input(v) => ShellRequest::Input(v.clone()),
                        ShellRequest::Resize(s) => ShellRequest::Resize(*s),
                    };
                    match native.send(request) {
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => queued = Some(retry),
                        Err(e) => {
                            exit(e.to_string());
                            break;
                        }
                        Ok(()) => active = true,
                    }
                }
                if pending.is_none() {
                    if let Some(error) = end.take() {
                        let e: io::Error = error;
                        exit(e.to_string());
                        let _ = output.try_send(Err(e));
                        break;
                    }
                    match native.try_read() {
                        Ok(Some(mut data)) => {
                            // macOS may split one write into hundreds of tiny reads.
                            // Batch for at most 1 ms so hidden windows can keep up.
                            let deadline = std::time::Instant::now() + Duration::from_millis(1);
                            while data.len() < 56 * 1024 && std::time::Instant::now() < deadline {
                                match native.try_read() {
                                    Ok(Some(more)) => data.extend(more),
                                    Ok(None) => std::thread::sleep(Duration::from_micros(80)),
                                    Err(error) => {
                                        end = Some(error);
                                        break;
                                    }
                                }
                            }
                            seq += 1;
                            if frames.receiver_count() > 0 {
                                let _ = frames.send(Frame {
                                    pane: id,
                                    sequence: seq,
                                    data: data.clone(),
                                });
                            }
                            pending = Some(Ok(data));
                        }
                        Ok(None) => {}
                        Err(e) => {
                            exit(e.to_string());
                            let _ = output.try_send(Err(e));
                            break;
                        }
                    }
                }
                if let Some(data) = pending.take() {
                    match output.try_send(data) {
                        Err(TrySendError::Full(data)) => pending = Some(data),
                        Err(TrySendError::Disconnected(_)) => break,
                        Ok(()) => active = true,
                    }
                }
                if !active {
                    std::thread::sleep(Duration::from_millis(6))
                }
            }
            if !native.shutdown(Duration::from_millis(500)) {
                eprintln!("Terminal {id} is still shutting down");
            }
        })?;
    Ok((
        Terminal {
            thread: Some(thread),
            stop,
            commands,
        },
        ui,
    ))
}
