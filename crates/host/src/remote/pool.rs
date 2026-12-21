use super::*;
use std::io::{self, Error};
use tokio::task::JoinHandle;

pub(super) enum Profile {
    Temporary(tempfile::TempDir),
    Saved(PathBuf),
}
impl Profile {
    fn open(root: &Path, name: Option<&str>) -> io::Result<Self> {
        let Some(name) = name.filter(|s| *s != "temporary") else {
            let mut builder = tempfile::Builder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                builder.permissions(fs::Permissions::from_mode(0o700));
            }
            return builder
                .prefix("cormac-browser-")
                .tempdir()
                .map(Self::Temporary);
        };
        if !browser::valid_profile(name) {
            return Err(Error::other("Invalid Host profile"));
        }
        let mut path = root.to_path_buf();
        #[cfg(unix)]
        check_owner(&fs::metadata(root)?, 0o022)?;
        for part in ["browser-profiles", &format!("profile-{name}")] {
            path.push(part);
            let mut builder = fs::DirBuilder::new();
            builder.recursive(false);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            if let Err(e) = builder.create(&path)
                && e.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(e);
            }
            let meta = fs::symlink_metadata(&path)?;
            #[cfg(unix)]
            check_owner(&meta, 0o077)?;
            if !meta.file_type().is_dir() {
                return Err(Error::other("Invalid Host profile folder"));
            }
        }
        Ok(Self::Saved(path.canonicalize()?))
    }
    pub(super) fn path(&self) -> &Path {
        match self {
            Self::Temporary(dir) => dir.path(),
            Self::Saved(path) => path,
        }
    }
}
struct Running {
    generation: u64,
    profile: Option<String>,
    tx: mpsc::Sender<Work>,
    job: JoinHandle<()>,
}
const MAX_BROWSERS: usize = 4;
pub(crate) struct Pool {
    slots: Arc<tokio::sync::Semaphore>,
    next: u64,
    running: HashMap<Id, Running>,
    closing: Vec<(Option<String>, JoinHandle<()>)>,
}
impl Default for Pool {
    fn default() -> Self {
        Self {
            slots: Arc::new(tokio::sync::Semaphore::new(MAX_BROWSERS)),
            next: 0,
            running: HashMap::new(),
            closing: Vec::new(),
        }
    }
}
impl Pool {
    pub(crate) fn check_capacity(&self) -> Result<(), String> {
        if self
            .running
            .values()
            .filter(|s| !s.job.is_finished())
            .count()
            >= MAX_BROWSERS
        {
            return Err("Four Host browsers are running. Close one of their panes first.".into());
        }
        Ok(())
    }
    pub(crate) fn clean(&mut self, workspace: &Workspace) {
        self.closing.retain(|(_, handle)| !handle.is_finished());
        for id in self.running.keys().copied().collect::<Vec<_>>() {
            let item = &self.running[&id];
            if item.job.is_finished()
                || workspace
                    .pane(id)
                    .is_none_or(|p| p.browser_profile != item.profile)
            {
                let Running { profile, job, .. } = self.running.remove(&id).unwrap();
                self.closing.push((profile, job));
            }
        }
    }
    pub(crate) fn current(&self, id: Id, generation: u64) -> bool {
        self.running
            .get(&id)
            .is_some_and(|s| s.generation == generation)
    }
    pub(crate) fn live(&self, id: Id) -> bool {
        self.running.get(&id).is_some_and(|s| !s.job.is_finished())
    }
    pub(crate) fn navigate(&self, id: Id, url: String) {
        if let Some(item) = self.running.get(&id)
            && web_address(&url).is_some()
        {
            let _ = item.tx.try_send(Work::Navigate(url));
        }
    }
    pub(crate) async fn shutdown(&mut self) {
        for (_, Running { job, profile, .. }) in self.running.drain() {
            self.closing.push((profile, job));
        }
        for (_, job) in self.closing.drain(..) {
            let _ = job.await;
        }
    }
}

impl Actor {
    pub(crate) fn open_browser(
        &mut self,
        project: Id,
        after: Option<Id>,
        url: String,
        name: &str,
    ) -> Result<Id, String> {
        let mut next = self.state.workspace.clone();
        next.check_browser_profile(0, name)?;
        self.browsers.check_capacity()?;
        let id = next
            .edit(Edit::Open {
                project,
                after,
                content: PaneContent::Browser(url),
            })?
            .ok_or("Missing browser pane")?;
        next.pane_mut(id).unwrap().browser_profile = Some(name.into());
        // Browser panes need no terminal or agent launch. Publish the card and
        // its profile together in one revision, only after preflight succeeds.
        #[cfg(unix)]
        unix::executable().map_err(|e| e.to_string())?;
        #[cfg(windows)]
        windows::executable().map_err(|e| e.to_string())?;
        self.state.workspace = next;
        self.renderer(id)?;
        self.dirty();
        self.control.focus.send_replace(id);
        Ok(id)
    }
    fn renderer(&mut self, id: Id) -> Result<&mpsc::Sender<Work>, String> {
        let w = &self.state.workspace;
        let pane = w.pane(id).ok_or("Unknown pane")?;
        let Some(PaneContent::Browser(url)) = &pane.content else {
            return Err("Select a web pane".into());
        };
        let pool = &mut self.browsers;
        pool.clean(w);
        if !pool.running.contains_key(&id) {
            pool.check_capacity()?;
            let profile = pane.browser_profile.clone();
            let previous = if profile.as_deref().is_some_and(|n| n != "temporary") {
                pool.closing
                    .iter()
                    .position(|(name, _)| name == &profile)
                    .map(|pos| pool.closing.swap_remove(pos).1)
            } else {
                None
            };
            let dir = self.dir.clone();
            let initial = web_address(url).map(|u| u.to_string());
            let (tx, rx) = mpsc::channel(32);
            pool.next += 1;
            let generation = pool.next;
            let mut hub = Hub::new(rx, id, generation, self.service.tx.clone());
            let name = profile.clone();
            let slots = pool.slots.clone();
            let job = tokio::spawn(async move {
                if let Some(previous) = previous {
                    let _ = previous.await;
                }
                // Closing processes still count until their profile has been flushed.
                let Ok(_permit) = slots.acquire_owned().await else {
                    return;
                };
                if hub.stopped() {
                    return;
                }
                let result = async {
                    let data = Profile::open(&dir, name.as_deref())?;
                    #[cfg(unix)]
                    let (mut process, input, output) = unix::spawn(data)?;
                    #[cfg(windows)]
                    let (mut process, input, output) = windows::spawn(data)?;
                    chromium::run(&mut hub, input, output, initial).await?;
                    // Browser.close disconnects the debugging pipe before the
                    // browser finishes flushing its cookies. Give it time to
                    // release the profile lock before the guard's kill fallback.
                    let _ = timeout(Duration::from_secs(3), async {
                        while let Ok(None) = process.child.try_wait() {
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                    })
                    .await;
                    Ok::<(), io::Error>(())
                }
                .await;
                if let Err(error) = result {
                    hub.fail(error.to_string())
                }
            });
            pool.running.insert(
                id,
                Running {
                    generation,
                    profile,
                    tx,
                    job,
                },
            );
        }
        Ok(&pool.running[&id].tx)
    }

    pub(crate) fn attach_browser(&mut self, id: Id, session: Session) {
        match self.renderer(id) {
            Ok(tx) => {
                if let Err(err) = tx.try_send(Work::Attach(session)) {
                    err.into_inner().fail("Browser busy. Try again.")
                }
            }
            Err(e) => session.error(e),
        }
    }
    pub(crate) fn automate(
        &mut self,
        id: Id,
        op: Automation,
        reply: &mut Option<ReplyTx>,
    ) -> Result<(), String> {
        if self
            .state
            .workspace
            .pane(id)
            .is_none_or(|p| p.browser_profile.is_none())
            && !self.browsers.live(id)
        {
            return Err("Choose a Host profile first or use browser open URL".into());
        }
        let tx = self.renderer(id)?;
        let permit = tx.try_reserve().map_err(|_| "Browser busy. Try again.")?;
        permit.send(Work::Local(op, reply.take().unwrap()));
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod profile_tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn private_profiles_reject_shared_directories_and_symlinks() {
        let root = tempfile::tempdir().unwrap();
        for name in [None, Some("work")] {
            let profile = Profile::open(root.path(), name).unwrap();
            assert_eq!(
                profile.path().metadata().unwrap().permissions().mode() & 0o077,
                0
            );
        }
        let parent = root.path().join("browser-profiles");
        symlink(parent.join("profile-work"), parent.join("profile-alias")).unwrap();
        assert!(Profile::open(root.path(), Some("alias")).is_err());
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Profile::open(root.path(), Some("work")).is_err());
    }
}
