use cormac_core::{Id, TerminalFrame, TerminalOp};
use hyperui::terminal::{NativeShell, NetworkShell, ShellBridge, ShellEngine, ShellRequest};
use std::{
    collections::{HashMap, VecDeque},
    io,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TrySendError},
    },
    time::Duration,
};
use tokio::sync::broadcast;

pub struct Terminal {
    pane: Id,
    streams: Streams,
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
        self.streams.tails.lock().unwrap().remove(&self.pane);
    }
}

const REPLAY_LIMIT: usize = 256 * 1024;
#[derive(Default)]
struct Tail {
    sequence: u64,
    bytes: VecDeque<u8>,
}

/// Subscribing and capturing the tail share a lock with publication. A racing
/// write belongs to either replay or live output, never both.
#[derive(Clone)]
pub struct Streams {
    live: broadcast::Sender<TerminalFrame>,
    tails: Arc<Mutex<HashMap<Id, Tail>>>,
}
impl Streams {
    pub fn new() -> Self {
        Self {
            live: broadcast::channel(256).0,
            tails: Default::default(),
        }
    }
    fn publish(&self, id: Id, bytes: &[u8]) {
        let mut all = self.tails.lock().unwrap();
        let tail = all.entry(id).or_default();
        tail.sequence += 1;
        tail.bytes.extend(bytes);
        let over = tail.bytes.len().saturating_sub(REPLAY_LIMIT);
        tail.bytes.drain(..over);
        if self.live.receiver_count() > 0 {
            let _ = self.live.send(TerminalFrame {
                pane: id,
                sequence: tail.sequence,
                op: TerminalOp::Output(bytes.to_vec()),
            });
        }
    }
    pub fn subscribe(&self) -> (Vec<TerminalFrame>, broadcast::Receiver<TerminalFrame>) {
        let all = self.tails.lock().unwrap();
        let rx = self.live.subscribe();
        let replay = all
            .iter()
            .map(|(&pane, tail)| TerminalFrame {
                pane,
                sequence: tail.sequence,
                op: TerminalOp::Output(tail.bytes.iter().copied().collect()),
            })
            .collect();
        (replay, rx)
    }
}
pub fn spawn(
    id: Id,
    root: &Path,
    frames: Streams,
    exit: impl FnOnce(String) + Send + 'static,
) -> io::Result<(Terminal, NetworkShell)> {
    let mut native = NativeShell::spawn_in(root)?;
    let (ui, ShellBridge { requests, output }) = NetworkShell::channel();
    let (commands, remote) = mpsc::sync_channel(64);
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    let streams = frames.clone();
    let thread = std::thread::Builder::new()
        .name(format!("terminal-{id}"))
        .spawn(move || {
            let mut pending = None;
            let mut queued = VecDeque::new();
            let mut local_size = None;
            let mut active_size = None;
            let mut end = None;
            while !cancelled.load(Ordering::Acquire) {
                let mut active = false;
                // Restore the Mac grid when typing switches back from the browser.
                if queued.is_empty() {
                    if let Ok(request) = requests.try_recv() {
                        if let ShellRequest::Resize(size) = request {
                            local_size = Some(size)
                        }
                        if let Some(size) = local_size
                            && active_size != local_size
                            && matches!(request, ShellRequest::Input(_))
                        {
                            queued.push_back(ShellRequest::Resize(size));
                        }
                        queued.push_back(request);
                    } else if let Ok(request) = remote.try_recv() {
                        queued.push_back(request);
                    }
                }
                if let Some(request) = queued.pop_front() {
                    if let ShellRequest::Resize(size) = request
                        && active_size == Some(size)
                    {
                        continue;
                    }
                    let retry = match &request {
                        ShellRequest::Input(v) => ShellRequest::Input(v.clone()),
                        ShellRequest::Resize(s) => ShellRequest::Resize(*s),
                    };
                    match native.send(request) {
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => queued.push_front(retry),
                        Err(e) => {
                            exit(e.to_string());
                            break;
                        }
                        Ok(()) => {
                            if let ShellRequest::Resize(size) = retry {
                                active_size = Some(size)
                            }
                            active = true;
                        }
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
                            frames.publish(id, &data);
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
                        Ok(()) => {
                            active = true;
                        }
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
            pane: id,
            streams,
            thread: Some(thread),
            stop,
            commands,
        },
        ui,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_starts_immediately_after_bounded_replay() {
        let streams = Streams::new();
        streams.publish(7, b"discard");
        streams.publish(7, &vec![42; REPLAY_LIMIT]);
        let (replay, mut live) = streams.subscribe();
        streams.publish(7, b"next");

        assert_eq!(
            replay,
            vec![TerminalFrame {
                pane: 7,
                sequence: 2,
                op: TerminalOp::Output(vec![42; REPLAY_LIMIT]),
            }]
        );
        assert_eq!(
            live.try_recv().unwrap(),
            TerminalFrame {
                pane: 7,
                sequence: 3,
                op: TerminalOp::Output(b"next".to_vec()),
            }
        );
        assert!(live.try_recv().is_err());
    }
}
