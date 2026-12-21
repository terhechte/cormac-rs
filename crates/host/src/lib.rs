//! Single owner of the running workspace. Both transports use the same dispatcher.
mod agents;
mod catalog;
mod control;
pub use control::{invoke, invoke_at};
mod devices;
mod media;
mod recovery;
pub use recovery::{backups, restore};
mod remote;
mod terminal;
mod web;
mod wire;
use agents::Worker;
use cormac_core::*;
use cormac_history::{Archive, Index};
use hui_acp::session::Event;
use hyperui::terminal::NetworkShell;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, watch};
pub use web::WebServer;

/// Existing profile entries can come from backups or a custom CORMAC_PROFILE.
/// Never change permissions on user-selected paths implicitly.
#[cfg(unix)]
fn check_owner(meta: &fs::Metadata, forbidden: u32) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no arguments or preconditions.
    if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & forbidden != 0 {
        return Err(std::io::Error::other(
            "Unsafe Cormac profile permissions. Check ownership and restrict access to your account.",
        ));
    }
    Ok(())
}

type Shells = Arc<Mutex<HashMap<Id, NetworkShell>>>;
type Saved = Arc<Mutex<BTreeMap<Id, String>>>;
enum Signal {
    Browser(Id, remote::Session),
    BrowserUrl(Id, u64, String),
    Control(
        Vec<String>,
        oneshot::Sender<Result<serde_json::Value, String>>,
    ),
    Catalog(catalog::Finished),
    Agent(Id, u64, Box<Event>),
    Exit(Id, u64, String),
    Status(String),
    Call(String, Request, oneshot::Sender<Reply>),
    Input(Id, terminal::Input, oneshot::Sender<bool>),
    Quit,
}
#[derive(Clone)]
pub struct Service {
    tx: mpsc::UnboundedSender<Signal>,
    states: watch::Receiver<Arc<Snapshot>>,
    frames: terminal::Streams,
}
pub struct Local {
    focus: watch::Receiver<Id>,
    pages: Arc<Mutex<HashMap<Id, DesktopPage>>>,
    profile: PathBuf,
    devices: Option<devices::Server>,
    web: Option<WebServer>,
    web_assets: Option<PathBuf>,
    service: Service,
    shells: Shells,
    saved: Saved,
    replies: VecDeque<oneshot::Receiver<Reply>>,
    first: bool,
}
impl Client for Local {
    type Shell = NetworkShell;
    fn desktop_browser(&mut self, pane: Id) -> Option<Box<dyn cormac_core::browser::Channel>> {
        Some(remote::desktop(&self.service, pane))
    }
    fn desktop_focus(&mut self) -> Option<Id> {
        self.focus
            .has_changed()
            .ok()
            .filter(|v| *v)
            .map(|_| *self.focus.borrow_and_update())
    }
    fn desktop_pages(&mut self, pages: HashMap<Id, DesktopPage>) {
        *self.pages.lock().unwrap() = pages;
    }
    fn web_access(&mut self) -> Option<&mut dyn WebAccess> {
        Some(self)
    }
    fn snapshot(&mut self) -> Option<Snapshot> {
        if self.first || self.service.states.has_changed().unwrap_or(false) {
            self.first = false;
            Some((**self.service.states.borrow_and_update()).clone())
        } else {
            None
        }
    }
    fn shell(&mut self, id: Id) -> Option<NetworkShell> {
        self.shells.lock().unwrap().remove(&id)
    }
    fn reply(&mut self) -> Option<Reply> {
        for i in 0..self.replies.len() {
            match self.replies[i].try_recv() {
                Ok(reply) => {
                    self.replies.remove(i);
                    return Some(reply);
                }
                Err(oneshot::error::TryRecvError::Closed) => {
                    self.replies.remove(i);
                    return Some(Reply {
                        error: Some("Host disconnected".into()),
                        ..Default::default()
                    });
                }
                _ => {}
            }
        }
        None
    }
    fn send(&mut self, r: Request) -> Result<(), String> {
        if self.replies.len() > 128 {
            return Err("Too many pending commands".into());
        }
        let (tx, rx) = oneshot::channel();
        self.service
            .tx
            .send(Signal::Call(String::new(), r, tx))
            .map_err(|e| e.to_string())?;
        self.replies.push_back(rx);
        Ok(())
    }
    fn save_output(&self, id: Id, text: String) {
        if !text.trim().is_empty() {
            let start = text.floor_char_boundary(text.len().saturating_sub(256 * 1024));
            self.saved
                .lock()
                .unwrap()
                .insert(id, text[start..].to_string());
        }
    }
    fn history(&self, id: Id) -> Option<String> {
        self.saved.lock().unwrap().get(&id).cloned()
    }
}
pub struct Host {
    pub service: Service,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.service.tx.send(Signal::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
fn save(path: &Path, value: &impl serde::Serialize) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    serde_json::to_writer(&mut f, value)?;
    f.flush()?;
    f.as_file().sync_all()?;
    f.persist(path).map(|_| ()).map_err(|e| e.error)
}
fn load_workspace(path: &Path, root: &Path) -> Result<Workspace, String> {
    match fs::read(path) {
        Ok(bytes) => {
            let mut w: Workspace = match serde_json::from_slice(&bytes) {
                Ok(w) => w,
                Err(e) if e.is_syntax() || e.is_eof() => {
                    return recovery::recover(path.parent().unwrap())?.ok_or_else(|| e.to_string());
                }
                Err(e) => return Err(e.to_string()),
            };
            if !w.valid() {
                return Err("Unsupported or damaged workspace. Original file left intact.".into());
            }
            // Migrate old profiles without repopulating a deliberately cleared list.
            if w.recent.is_empty()
                && serde_json::from_slice::<serde_json::Value>(&bytes)
                    .is_ok_and(|value| value.get("recent").is_none())
            {
                for project in w.projects.iter().rev().take(8) {
                    if !w.recent.contains(&project.root) {
                        w.recent.push(project.root.clone());
                    }
                }
            }
            Ok(w)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(w) = recovery::recover(path.parent().unwrap())? {
                return Ok(w);
            }
            let mut w = Workspace::default();
            w.edit(Edit::Project(root.display().to_string()))?;
            Ok(w)
        }
        Err(e) => Err(e.to_string()),
    }
}
struct ProfileLock(fs::File);
impl Drop for ProfileLock {
    fn drop(&mut self) {
        // A concurrent PTY fork may still hold a duplicate descriptor until
        // exec. Release the lock at shutdown so an immediate restart can open it.
        if let Err(e) = self.0.unlock() {
            eprintln!("Could not release Cormac profile lock: {e}");
        }
    }
}

fn lock_profile(dir: &Path) -> Result<ProfileLock, String> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("host.lock"))
        .map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|e| format!("Cannot lock Cormac profile {}: {e}", dir.display()))?;
    Ok(ProfileLock(lock))
}
pub fn start(dir: PathBuf, root: PathBuf, scan: bool) -> Result<(Host, Local), String> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .recursive(true)
        .create(&dir)
        .map_err(|e| e.to_string())?;
    let lock = lock_profile(&dir)?;
    let workspace = load_workspace(&dir.join("workspace.json"), &root)?;
    let saved: Saved = Arc::new(Mutex::new(
        fs::read(dir.join("history.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default(),
    ));
    let initial = Snapshot {
        heartbeat: true,
        workspace,
        ..Default::default()
    };
    let (state_tx, states) = watch::channel(Arc::new(initial.clone()));
    let (tx, rx) = mpsc::unbounded_channel();
    let frames = terminal::Streams::new();
    let service = Service { tx, states, frames };
    let shells = Shells::default();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let guard = rt.enter();
    let control =
        control::Endpoint::bind(&dir).map_err(|e| format!("Cannot start Cormac CLI: {e}"))?;
    drop(guard);
    let local = Local {
        focus: control.focus.subscribe(),
        pages: control.pages.clone(),
        profile: dir.clone(),
        devices: None,
        web: None,
        web_assets: None,
        service: service.clone(),
        shells: shells.clone(),
        saved: saved.clone(),
        replies: VecDeque::new(),
        first: true,
    };
    let (archive, mut records) = mpsc::unbounded_channel::<(Hit, String)>();
    let actor = Actor {
        control,
        catalog: catalog::Catalog::new(&dir),
        archive,
        dir,
        service: service.clone(),
        state: initial,
        states: state_tx,
        shells,
        saved,
        browsers: remote::Pool::default(),
        agents: HashMap::new(),
        terminals: HashMap::new(),
        serial: 1,
        recent: VecDeque::new(),
        media_slots: Arc::new(tokio::sync::Semaphore::new(2)),
        checkpoints: recovery::Checkpoints::default(),
        dirty: None,
    };
    let thread = std::thread::Builder::new()
        .name("Cormac host".into())
        .spawn(move || {
            let _lock = lock;
            let tasks = tokio::task::LocalSet::new();
            let dir = actor.dir.clone();
            let events = actor.service.tx.clone();
            let writer = rt.spawn_blocking(move || {
                let archive = match Archive::open(&dir) {
                    Ok(db) => db,
                    Err(e) => {
                        let _ = events
                            .send(Signal::Status(format!("Could not open conversations: {e}")));
                        return;
                    }
                };
                while let Some((hit, body)) = records.blocking_recv() {
                    if let Err(e) = archive.save(hit, &body) {
                        let _ = events.send(Signal::Status(format!(
                            "Could not archive conversation: {e}"
                        )));
                    }
                }
            });
            tasks.block_on(&rt, actor.run(rx, scan));
            rt.block_on(async {
                let _ = tokio::time::timeout(Duration::from_secs(4), async {
                    tokio::join!(tasks, async {
                        let _ = writer.await;
                    });
                })
                .await;
            });
            rt.shutdown_timeout(Duration::from_millis(200));
        })
        .map_err(|e| e.to_string())?;
    Ok((
        Host {
            service,
            thread: Some(thread),
        },
        local,
    ))
}
struct Actor {
    control: control::Endpoint,
    catalog: catalog::Catalog,
    archive: mpsc::UnboundedSender<(Hit, String)>,
    dir: PathBuf,
    service: Service,
    state: Snapshot,
    states: watch::Sender<Arc<Snapshot>>,
    shells: Shells,
    saved: Saved,
    browsers: remote::Pool,
    agents: HashMap<Id, Worker>,
    terminals: HashMap<Id, (u64, terminal::Terminal)>,
    serial: u64,
    recent: VecDeque<(String, Reply)>,
    media_slots: Arc<tokio::sync::Semaphore>,
    checkpoints: recovery::Checkpoints,
    dirty: Option<Instant>,
}
impl Actor {
    fn publish(&self) {
        self.states.send_replace(Arc::new(self.state.clone()));
    }
    fn dirty(&mut self) {
        self.dirty.get_or_insert_with(Instant::now);
    }
    fn flush(&mut self, quitting: bool) {
        if let Err(e) = save(&self.dir.join("workspace.json"), &self.state.workspace) {
            self.state.indexing = format!("Save failed: {e}");
            self.publish()
        } else {
            self.dirty = None;
            self.checkpoint(quitting);
        }
    }
    fn checkpoint(&mut self, quitting: bool) {
        if let Err(e) = self
            .checkpoints
            .record(&self.dir, &self.state.workspace, quitting)
        {
            eprintln!("Could not checkpoint workspace: {e}");
        }
    }
    fn launch(&mut self, id: Id, root: String, pane: Option<Pane>) -> Result<(), String> {
        if pane.as_ref().is_some_and(|p| p.content.is_some()) {
            return Ok(());
        }
        let root = pane.as_ref().and_then(|p| p.cwd.clone()).unwrap_or(root);
        let agent = pane.and_then(|p| p.agent);
        self.serial += 1;
        let generation = self.serial;
        let tx = self.service.tx.clone();
        if let Some(a) = agent {
            let launch = self
                .catalog
                .launch(&a.launch)
                .map(|l| agents::environment(l, &self.control.environment(id)));
            self.agents
                .insert(id, Worker::spawn(id, generation, root, a, launch, tx));
            self.state.chats.insert(
                id,
                Chat {
                    status: "Starting…".into(),
                    ..Default::default()
                },
            );
        } else {
            let (shell, ui) = terminal::spawn(
                id,
                Path::new(&root),
                &self.control.environment(id),
                self.service.frames.clone(),
                move |err| {
                    let _ = tx.send(Signal::Exit(id, generation, err));
                },
            )
            .map_err(|e| format!("{root}: {e}"))?;
            self.shells.lock().unwrap().insert(id, ui);
            self.terminals.insert(id, (generation, shell));
        }
        self.state.errors.remove(&id);
        Ok(())
    }
    fn clean(&mut self) {
        self.browsers.clean(&self.state.workspace);
        let keep = |id: &Id| self.state.workspace.parent(*id).is_some();
        self.shells.lock().unwrap().retain(|id, _| keep(id));
        self.saved.lock().unwrap().retain(|id, _| keep(id));
        self.agents.retain(|id, _| keep(id));
        self.terminals.retain(|id, _| keep(id));
        self.state.chats.retain(|id, _| keep(id));
        self.state.errors.retain(|id, _| keep(id));
        self.state.activity.retain(|(id, _)| keep(id));
    }
    fn change(&mut self, revision: u64, edit: Edit) -> Result<Option<Id>, String> {
        let mut next = self.state.workspace.clone();
        if next.revision != revision {
            return Err("Workspace changed. Try again.".into());
        }
        // Agent startup runs asynchronously, unlike opening a PTY. Reject missing
        // project folders before committing either kind of first pane.
        if let Edit::Project(path) = &edit
            && !Path::new(path).is_dir()
        {
            return Err(format!("Project folder unavailable: {path}"));
        }
        let first = next.next;
        let focus = next.edit(edit)?;
        if let Some(id) = focus.filter(|v| *v >= first) {
            let root = next.parent(id).ok_or("Unknown project")?.root.clone();
            let a = next.pane(id).cloned();
            self.launch(id, root, a)?;
        }
        self.state.workspace = next;
        self.clean();
        self.dirty();
        Ok(focus)
    }
    fn handle(&mut self, cmd: Command) -> Result<Option<Id>, String> {
        match cmd {
            Command::Change { revision, edit } => return self.change(revision, edit),
            Command::Navigate(id, to) => {
                self.state.workspace.navigate(id, to.clone())?;
                if let PaneContent::Browser(url) = to {
                    self.browsers.navigate(id, url);
                }
                self.dirty();
            }
            Command::Remember(p, id) => {
                self.state.workspace.remember(p, id);
                self.dirty();
            }
            Command::Retry(id) => {
                if !self.state.errors.contains_key(&id) {
                    return Err("Session is already running".into());
                }
                let root = self
                    .state
                    .workspace
                    .parent(id)
                    .ok_or("Missing project")?
                    .root
                    .clone();
                let a = self.state.workspace.pane(id).cloned();
                self.launch(id, root, a)?;
            }
            Command::RestartAgent { pane: id, fresh } => {
                if self.state.chats.get(&id).is_some_and(|c| c.busy) {
                    return Err("Stop the running turn before restarting".into());
                }
                let root = self
                    .state
                    .workspace
                    .parent(id)
                    .ok_or("Unknown project")?
                    .root
                    .clone();
                let pane = self.state.workspace.pane_mut(id).ok_or("Unknown pane")?;
                let agent = pane.agent.as_mut().ok_or("Not an agent")?;
                if fresh {
                    agent.session = None;
                }
                let pane = pane.clone();
                self.launch(id, root, Some(pane))?;
                self.dirty();
            }
            Command::Read(id) => {
                if let Some(chat) = self.state.chats.get_mut(&id) {
                    chat.attention = chat.permission.is_some()
                }
            }
            Command::Prompt(id, ..)
            | Command::Cancel(id)
            | Command::Approve(id, ..)
            | Command::Model(id, _)
            | Command::Effort(id, _)
            | Command::Mode(id, _) => {
                let chat = self.state.chats.get_mut(&id).ok_or("No such agent")?;
                self.agents
                    .get_mut(&id)
                    .ok_or("Agent unavailable")?
                    .act(chat, cmd)?;
            }
            _ => {}
        }
        Ok(None)
    }
    fn call(&mut self, client: String, req: Request, reply: oneshot::Sender<Reply>) {
        let mut result = Reply {
            id: req.id,
            ..Default::default()
        };
        if req.version != VERSION {
            result.error = Some("Incompatible protocol version".into());
            let _ = reply.send(result);
            return;
        }
        if let Some((_, done)) = self
            .recent
            .iter()
            .find(|(peer, r)| *peer == client && r.id == req.id)
        {
            let _ = reply.send(done.clone());
            return;
        }
        if matches!(
            &req.command,
            Command::Registry
                | Command::InstallAgent { .. }
                | Command::ProbeAgent(_)
                | Command::DiscoverAgent(_)
        ) {
            self.registry_command(req, reply);
            return;
        }
        // Keep large, transient replies off the workspace watch channel and replay cache.
        if let Command::Image(id)
        | Command::PdfPage(id, _)
        | Command::List(id)
        | Command::FindFiles(id, _) = req.command
        {
            let ws = &self.state.workspace;
            let content = match req.command {
                Command::FindFiles(..) => {
                    ws.project(id).map(|p| PaneContent::Files(p.root.clone()))
                }
                _ => ws.pane(id).and_then(|p| p.content.clone()),
            };
            let slots = self.media_slots.clone();
            tokio::spawn(async move {
                let Ok(permit) = slots.acquire_owned().await else {
                    return;
                };
                if reply.is_closed() {
                    return;
                }
                let task = tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    match (req.command, content) {
                        (Command::Image(_), Some(PaneContent::Image(path))) => {
                            media::preview(&path).map(|p| result.image = Some(p))
                        }
                        (Command::PdfPage(_, page), Some(PaneContent::Image(path))) => {
                            media::preview_page(&path, page).map(|p| result.image = Some(p))
                        }
                        (Command::FindFiles(_, query), Some(PaneContent::Files(root))) => {
                            media::find(&root, &query).map(|d| result.listing = Some(d))
                        }
                        (Command::List(_), Some(PaneContent::Files(path))) => {
                            media::list(&path).map(|d| result.listing = Some(d))
                        }
                        _ => Err("Pane is missing or has changed type".into()),
                    }
                    .map(|_| result)
                });
                let response = task
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r)
                    .unwrap_or_else(|error| Reply {
                        id: req.id,
                        error: Some(error),
                        ..Default::default()
                    });
                let _ = reply.send(response);
            });
            return;
        }
        if let Command::History(id) = req.command {
            result.transcript = Some(
                self.saved
                    .lock()
                    .unwrap()
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| "No output saved from the previous session.".into()),
            );
            let _ = reply.send(result);
            return;
        }
        if matches!(req.command, Command::Search(_) | Command::Transcript(_)) {
            let path = self.dir.join("sessions.db");
            tokio::task::spawn_blocking(move || {
                let query = Index::open(&path).and_then(|db| match req.command {
                    Command::Search(f) => db.search(&f).map(|h| result.hits = Some(h)),
                    Command::Transcript(k) => {
                        db.transcript(&k).map(|t| result.transcript = Some(t))
                    }
                    _ => unreachable!(),
                });
                if let Err(e) = query {
                    result.error = Some(e.to_string())
                }
                let _ = reply.send(result);
            });
            return;
        }
        match self.handle(req.command) {
            Ok(f) => result.focus = f,
            Err(e) => result.error = Some(e),
        }
        self.recent.push_back((client, result.clone()));
        if self.recent.len() > 256 {
            self.recent.pop_front();
        }
        self.publish();
        let _ = reply.send(result);
    }
    fn record(&mut self, id: Id, text: String) {
        self.state.activity.insert(0, (id, text));
        self.state.activity.truncate(80);
    }
    fn agent_event(&mut self, id: Id, generation: u64, event: Event) {
        let Some(worker) = self
            .agents
            .get_mut(&id)
            .filter(|w| w.generation == generation)
        else {
            return;
        };
        let done = matches!(event, Event::Finished(_) | Event::Error(_));
        self.serial += 1;
        let chat = self.state.chats.get_mut(&id).unwrap();
        let agent = self
            .state
            .workspace
            .pane_mut(id)
            .unwrap()
            .agent
            .as_mut()
            .unwrap();
        let persist = matches!(
            event,
            Event::Ready { .. }
                | Event::Model(_)
                | Event::Mode(_)
                | Event::Effort(_)
                | Event::Update(hui_acp::schema::SessionUpdate::CurrentModeUpdate(_))
        );
        worker.handle(chat, agent, event, self.serial);
        if done && let Some(sid) = agent.session.clone() {
            let launch = agent.launch.clone();
            let folder = self.state.workspace.parent(id).unwrap().root.clone();
            let body = chat
                .lines
                .iter()
                .map(|l| format!("{}  {}", l.label, l.text))
                .collect::<Vec<_>>()
                .join("\n\n");

            let source = launch
                .split_whitespace()
                .next()
                .unwrap_or("ACP")
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("ACP")
                .to_string();
            let hit = Hit {
                key: format!("acp:{launch}:{folder}:{sid}"),
                source,
                session: sid,
                launch,
                folder,
                ..Default::default()
            };
            if self.archive.send((hit, body)).is_err() {
                self.state.indexing = "Conversation archive unavailable".into();
            }
        }
        if done {
            self.record(id, self.state.chats[&id].status.clone());
        }
        if persist {
            self.dirty();
        }
    }
    fn refresh_sessions(&mut self, stop: Arc<AtomicBool>, scanning: Arc<AtomicBool>) {
        let tx = self.service.tx.clone();
        let path = self.dir.join("sessions.db");
        let roots = self
            .state
            .workspace
            .projects
            .iter()
            .map(|p| PathBuf::from(&p.root))
            .collect::<Vec<_>>();
        self.state.indexing = "Indexing sessions…".into();
        tokio::task::spawn_blocking(move || {
            let result = Index::open(&path).and_then(|db| {
                db.refresh(
                    &std::env::home_dir().unwrap_or_default(),
                    &roots,
                    || stop.load(Ordering::Relaxed),
                    |n| {
                        let _ = tx.send(Signal::Status(format!("Indexed {n} sessions")));
                    },
                )
            });
            let status = match result {
                Ok(0) => String::new(),
                Ok(n) => format!("{n} history warnings"),
                Err(e) => e.to_string(),
            };
            let _ = tx.send(Signal::Status(status));
            scanning.store(false, Ordering::Relaxed);
        });
    }

    fn session_exited(&mut self, id: Id, generation: u64, error: String) {
        if self
            .agents
            .get(&id)
            .is_some_and(|w| w.generation == generation)
            || self
                .terminals
                .get(&id)
                .is_some_and(|(v, _)| *v == generation)
        {
            if self.agents.contains_key(&id) {
                self.record(id, error.clone());
            }
            self.state.errors.insert(id, error);
            self.agents.remove(&id);
            self.terminals.remove(&id);
            if let Some(c) = self.state.chats.get_mut(&id) {
                c.busy = false;
                c.ready = false;
                c.attention = true;
                c.permission = None;
                c.status = "Disconnected".into();
            }
        }
    }

    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Signal>, scan: bool) {
        // An older restored layout may reuse IDs from a later terminal history.
        self.clean();
        self.control.start(self.service.tx.clone());
        let stop = Arc::new(AtomicBool::new(false));
        for p in self.state.workspace.projects.clone() {
            for (id, a) in p
                .panes()
                .map(|p| (p.id, Some(p.clone())))
                .chain(p.quick.map(|id| (id, None)))
            {
                if let Err(e) = self.launch(id, p.root.clone(), a) {
                    self.state.errors.insert(id, e);
                }
            }
        }
        self.flush(false);
        self.publish();
        let mut tick = tokio::time::interval(Duration::from_millis(33));
        let mut refresh = tokio::time::interval(Duration::from_secs(300));
        let scanning = Arc::new(AtomicBool::new(false));
        let mut changed = false;
        loop {
            tokio::select! {
                _ = refresh.tick(), if scan => {
                    if !scanning.swap(true,Ordering::Relaxed) {
                        self.refresh_sessions(stop.clone(), scanning.clone());
                        changed=true;
                    }
                }
                _=tick.tick()=>{
                    if self.dirty.is_some_and(|t|t.elapsed()>Duration::from_millis(450)){self.flush(false)}
                    if self.dirty.is_none() && self.checkpoints.due(){self.checkpoint(false)}
                    if changed{self.publish();changed=false}
                }
                signal=rx.recv()=>match signal{
                    Some(Signal::Browser(id,session))=>self.attach_browser(id,session),
                    Some(Signal::BrowserUrl(id, generation, url))=>{
                        let to=PaneContent::Browser(url);
                        if self.browsers.current(id,generation) && self.state.workspace.pane(id).and_then(|p|p.content.as_ref())!=Some(&to) && self.state.workspace.navigate(id,to).is_ok(){
                            self.dirty();
                            changed=true;
                        }
                    }
                    Some(Signal::Control(args,result))=>{
                        let mut result=Some(result);
                        let response=self.dispatch_inner(args,&mut result);
                        if response.is_ok(){self.publish();}
                        if let Some(result)=result {let _=result.send(response);}
                    }
                    Some(Signal::Catalog(done))=>self.finish_catalog(done),
                    Some(Signal::Call(client,req,reply))=>self.call(client,req,reply),
                    Some(Signal::Input(id,op,reply))=>{let _=reply.send(self.terminals.get(&id).is_some_and(|(_,t)|t.commands.try_send(op).is_ok()));}
                    Some(Signal::Status(status))=>{self.state.indexing=status;changed=true}
                    Some(Signal::Agent(id,g,e))=>{self.agent_event(id,g,*e);changed=true}
                    Some(Signal::Exit(id,g,error)) => {
                        self.session_exited(id,g,error);
                        changed=true;
                    }
                    Some(Signal::Quit)|None=>break
                }
            }
        }
        stop.store(true, Ordering::Relaxed);
        self.browsers.shutdown().await;
        self.agents.clear();
        self.terminals.clear();
        self.flush(true);
        if let Err(e) = save(&self.dir.join("history.json"), &*self.saved.lock().unwrap()) {
            eprintln!("Could not save terminal history: {e}")
        }
    }
}
