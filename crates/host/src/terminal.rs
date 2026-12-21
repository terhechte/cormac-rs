use cormac_core::{Id, TerminalFrame, TerminalOp};
use hyperui::terminal::{
    GridSize, NativeShell, NetworkShell, ShellBridge, ShellEngine, ShellEvent, ShellRequest,
};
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
    pub commands: mpsc::SyncSender<Input>,
}
impl Drop for Terminal {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.streams.screens.lock().unwrap().remove(&self.pane);
    }
}

mod screen;
use screen::Screen;

pub struct Input {
    pub source: u64,
    pub size: Option<GridSize>,
    pub bytes: Vec<u8>,
}

type Screens = HashMap<Id, Arc<Mutex<Screen>>>;
#[derive(Clone)]
pub struct Streams {
    live: broadcast::Sender<Arc<TerminalFrame>>,
    screens: Arc<Mutex<Screens>>,
}

pub struct Subscription {
    live: broadcast::Receiver<Arc<TerminalFrame>>,
    through: HashMap<Id, u64>,
}
impl Subscription {
    pub async fn recv(&mut self) -> Result<Arc<TerminalFrame>, broadcast::error::RecvError> {
        loop {
            let frame = self.live.recv().await?;
            // Subscription precedes capture. Skip writes already represented by
            // this pane's checkpoint. A restarted PTY begins with a fresh Restore.
            if let Some(seq) = self.through.get(&frame.pane) {
                if !matches!(frame.op, TerminalOp::Restore(..)) && frame.sequence <= *seq {
                    continue;
                }
                self.through.remove(&frame.pane);
            }
            return Ok(frame);
        }
    }
}

impl Streams {
    pub fn new() -> Self {
        Self {
            live: broadcast::channel(256).0,
            screens: Default::default(),
        }
    }
    pub fn text(&self, id: Id) -> Option<String> {
        let screen = self.screens.lock().unwrap().get(&id)?.clone();
        Some(screen.lock().unwrap().text())
    }
    fn register(&self, id: Id) -> Arc<Mutex<Screen>> {
        let screen = Screen::new();
        let mut screens = self.screens.lock().unwrap();
        if self.live.receiver_count() > 0 {
            let _ = self.live.send(Arc::new(screen.checkpoint(id)));
        }
        let screen = Arc::new(Mutex::new(screen));
        screens.insert(id, screen.clone());
        screen
    }
    fn publish(&self, id: Id, screen: &Mutex<Screen>, event: &ShellEvent) {
        let mut screen = screen.lock().unwrap();
        let sequence = screen.apply(event);
        if self.live.receiver_count() > 0 {
            let op = match event {
                ShellEvent::Resize(s) => TerminalOp::Resize(s.width, s.height),
                ShellEvent::Output(bytes) => TerminalOp::Output(bytes.clone()),
                ShellEvent::Restore(..) => unreachable!(),
            };
            let _ = self.live.send(Arc::new(TerminalFrame {
                pane: id,
                sequence,
                op,
            }));
        }
    }
    pub async fn subscribe(&self) -> (Vec<TerminalFrame>, Subscription) {
        let (screens, live) = {
            let screens = self.screens.lock().unwrap();
            (screens.clone(), self.live.subscribe())
        };
        // Serialization locks only one pane at a time, off the Tokio worker.
        tokio::task::spawn_blocking(move || {
            let mut through = HashMap::new();
            let replay = screens
                .into_iter()
                .map(|(pane, screen)| {
                    let frame = screen.lock().unwrap().checkpoint(pane);
                    through.insert(pane, frame.sequence);
                    frame
                })
                .collect();
            (replay, Subscription { live, through })
        })
        .await
        .expect("terminal checkpoint worker")
    }
}
// The local GUI can be suspended independently from the host. Once its
// FIFO fills, retain one event as a probe for free capacity. Continue parsing
// and broadcasting live PTY data. Only serialize a checkpoint after the
// probe succeeds, then resume deltas strictly after that checkpoint.
#[derive(Default)]
struct Mirror {
    pending: Option<ShellEvent>,
    skipped: bool,
}
impl Mirror {
    fn push(&mut self, event: ShellEvent) {
        if self.pending.is_some() {
            self.skipped = true
        } else {
            self.pending = Some(event)
        }
    }
    fn flush(
        &mut self,
        output: &mpsc::SyncSender<io::Result<ShellEvent>>,
        screen: &Mutex<Screen>,
    ) -> Result<bool, ()> {
        let mut sent = false;
        while let Some(event) = self.pending.take() {
            match output.try_send(Ok(event)) {
                Ok(()) => {
                    sent = true;
                    if std::mem::take(&mut self.skipped) {
                        self.pending = Some(screen.lock().unwrap().restore());
                    }
                }
                Err(TrySendError::Full(Ok(event))) => {
                    self.pending = Some(event);
                    break;
                }
                Err(_) => return Err(()),
            }
        }
        Ok(sent)
    }
}
pub fn spawn(
    id: Id,
    root: &Path,
    env: &[(String, String)],
    frames: Streams,
    exit: impl FnOnce(String) + Send + 'static,
) -> io::Result<(Terminal, NetworkShell)> {
    let mut native = NativeShell::spawn_in_with_env(root, env)?;
    let (ui, ShellBridge { requests, output }) = NetworkShell::synchronized();
    let (commands, remote) = mpsc::sync_channel::<Input>(64);
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    let streams = frames.clone();
    let thread = std::thread::Builder::new()
        .name(format!("terminal-{id}"))
        .spawn(move || {
            let screen = frames.register(id);
            let mut mirror = Mirror::default();
            let mut queued = VecDeque::new();
            let mut local_size = None;
            let mut active_size = Some((80, 24).into());
            let mut owner = None;
            let mut end = None;
            while !cancelled.load(Ordering::Acquire) {
                let mut active = false;
                let mut resized = false;
                // Restore the Mac grid when typing switches back from the browser.
                if queued.is_empty() {
                    if let Ok(request) = requests.try_recv() {
                        match request {
                            ShellRequest::Resize(size) => {
                                let size =
                                    (size.width.clamp(2, 512), size.height.clamp(1, 256)).into();
                                local_size = Some(size);
                                if owner.is_none() {
                                    queued.push_back(ShellRequest::Resize(size));
                                }
                            }
                            ShellRequest::Input(_) => {
                                owner = None;
                                if let Some(size) = local_size {
                                    queued.push_back(ShellRequest::Resize(size));
                                }
                                queued.push_back(request);
                            }
                        }
                    } else if let Ok(input) = remote.try_recv() {
                        if !input.bytes.is_empty() {
                            owner = Some(input.source);
                        }
                        if owner == Some(input.source)
                            && let Some(size) = input.size
                        {
                            queued.push_back(ShellRequest::Resize(size));
                        }
                        if !input.bytes.is_empty() {
                            queued.push_back(ShellRequest::Input(input.bytes));
                        }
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
                                active_size = Some(size);
                                let event = ShellEvent::Resize(size);
                                frames.publish(id, &screen, &event);
                                mirror.push(event);
                                resized = true;
                            }
                            active = true;
                        }
                    }
                }
                if end.is_none() && !resized {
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
                            active = true;
                            let event = ShellEvent::Output(data);
                            frames.publish(id, &screen, &event);
                            let replies = screen.lock().unwrap().take_replies();
                            if !replies.is_empty() {
                                // A device response is not a change of active typist.
                                queued.push_back(ShellRequest::Input(replies));
                            }
                            mirror.push(event);
                        }
                        Ok(None) => {}
                        Err(e) => end = Some(e),
                    }
                }
                match mirror.flush(&output, &screen) {
                    Ok(sent) => active |= sent,
                    Err(()) => break,
                }
                if let Some(error) = end.take() {
                    if mirror.pending.is_some() {
                        end = Some(error)
                    } else {
                        exit(error.to_string());
                        let _ = output.try_send(Err(error));
                        break;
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
    fn paused_desktop_restores_geometry_then_continues_with_live_bytes() {
        let mut mirror = Mirror::default();
        let screen = Mutex::new(Screen::new());
        let (output, rx) = mpsc::sync_channel(1);
        for event in [
            ShellEvent::Output(b"first".to_vec()),
            ShellEvent::Resize((92, 35).into()),
            ShellEvent::Output(b" two".to_vec()),
            ShellEvent::Output(b" three".to_vec()),
        ] {
            screen.lock().unwrap().apply(&event);
            mirror.push(event);
            mirror.flush(&output, &screen).unwrap();
        }
        let recv = || rx.try_recv().unwrap().unwrap();
        assert!(matches!(recv(),ShellEvent::Output(b) if b==b"first"));
        mirror.flush(&output, &screen).unwrap();
        assert!(matches!(recv(), ShellEvent::Resize(size) if size.width==92));
        mirror.flush(&output, &screen).unwrap();
        assert!(
            matches!(recv(),ShellEvent::Restore(size,b) if size.width==92 && size.height==35 && String::from_utf8_lossy(&b).contains("two three"))
        );
        mirror.push(ShellEvent::Output(b"next".to_vec()));
        mirror.flush(&output, &screen).unwrap();
        assert!(matches!(recv(),ShellEvent::Output(b) if b==b"next"));
    }
    #[tokio::test]
    async fn checkpoints_end_exactly_where_live_output_begins() {
        let streams = Streams::new();
        let screen = streams.register(7);
        streams.publish(7, &screen, &ShellEvent::Output(b"before".to_vec()));
        let (replay, mut live) = streams.subscribe().await;
        streams.publish(7, &screen, &ShellEvent::Output(b"after".to_vec()));
        assert!(
            matches!(&replay[0].op,TerminalOp::Restore(80,24,b) if b.windows(6).any(|s|s==b"before"))
        );
        assert_eq!(live.recv().await.unwrap().sequence, 2);
        for _ in 0..300 {
            streams.publish(7, &screen, &ShellEvent::Output(b"x".to_vec()));
        }
        assert!(matches!(
            live.recv().await,
            Err(broadcast::error::RecvError::Lagged(_))
        ));
        let (latest, mut live) = streams.subscribe().await;
        assert_eq!(latest[0].sequence, 302);
        let fresh = streams.register(7);
        streams.publish(7, &fresh, &ShellEvent::Output(b"restart".to_vec()));
        assert!(matches!(
            live.recv().await.unwrap().op,
            TerminalOp::Restore(..)
        ));
        assert_eq!(live.recv().await.unwrap().sequence, 1);
    }
}
