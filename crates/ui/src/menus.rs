use super::*;
use Action::*;
use Overlay::*;

pub type Menu = Vec<(String, String, Action)>;
pub(super) fn catalog(v: &View) -> Vec<(&'static str, &'static str, Action)> {
    let id = v.pane;
    let mut items = vec![
        ("New project", "⌥⌘N", NewProject),
        ("Open recent folder", "⌘R", Show(Recent)),
        ("Command palette", "⌘K", Show(Palette)),
        ("New terminal", "", NewCard(false, None)),
        ("Project settings", "", Show(Overlay::Project)),
        ("New card", "⌘N", Show(Picker(false))),
        ("Append card", "⇧⌘N", Show(Picker(true))),
        ("New agent", "⇧⌘C", NewAgent),
        (
            "File browser",
            "⌥⌘F",
            OpenPane(false, PaneContent::Files(String::new())),
        ),
        (
            "Image preview",
            "⇧⌘I",
            OpenPane(false, PaneContent::Image(String::new())),
        ),
        #[cfg(not(target_arch = "wasm32"))]
        ("Open image or PDF…", "⌘O", PickImage),
        (
            "Web browser",
            "⌘T",
            OpenPane(false, PaneContent::Browser(String::new())),
        ),
        ("Previous card", "⌘[", Step(-1)),
        ("Next card", "⌘]", Step(1)),
        ("Previous project", "⇧⌘[", Tab(-1)),
        ("Next project", "⇧⌘]", Tab(1)),
        ("Move card left", "⌃⌘←", Change(Edit::Move(id, -1))),
        ("Move card right", "⌃⌘→", Change(Edit::Move(id, 1))),
        ("Maximize card", "⌃Space", Max),
        (
            "Split top / bottom",
            "⌘D",
            Change(Edit::Split(id, Axis::Rows)),
        ),
        (
            "Split side by side",
            "⇧⌘D",
            Change(Edit::Split(id, Axis::Columns)),
        ),
        ("Next pane", "⌥Tab", Cycle(1)),
        ("Previous pane", "⇧⌥Tab", Cycle(-1)),
        ("Minimap", "⌘.", Show(Map(MapScope::Current, None))),
        ("All projects", "⇧⌘.", Show(Map(MapScope::All(None), None))),
        ("Quick Terminal", "⌘`", Quick),
        ("Find project files", "⌘P", Show(FileSearch)),
        ("Search sessions", "⌘F", Show(Search)),
        ("Browse ACP Registry", "", Manage(agents::Task::Browse)),
        ("Agent Control Center", "⇧⌘A", Show(Center)),
        ("Find in terminal", "⌘G", TerminalTask(terminal::Task::Find)),
        (
            "Copy terminal output",
            "",
            TerminalTask(terminal::Task::CopyOutput),
        ),
        (
            "Larger terminal text",
            "⌘=",
            TerminalTask(terminal::Task::Zoom(1)),
        ),
        (
            "Smaller terminal text",
            "⌘-",
            TerminalTask(terminal::Task::Zoom(-1)),
        ),
        (
            "Reset terminal text size",
            "⌥⌘0",
            TerminalTask(terminal::Task::Zoom(0)),
        ),
        ("Scroll to top", "", TerminalTask(terminal::Task::Top)),
        (
            "Back to live output",
            "",
            TerminalTask(terminal::Task::Live),
        ),
        ("Terminal history", "", History(v.active())),
        ("Close pane", "⌃⌘W", Show(Confirm(Edit::ClosePane(id)))),
        ("Close card", "⌘W", Show(Confirm(Edit::CloseCard(id)))),
        (
            "Close project",
            "⇧⌘W",
            Show(Confirm(Edit::CloseProject(v.project))),
        ),
        ("Settings", "⌘,", Show(Settings)),
        ("Shortcuts", "⌘?", Show(Help)),
        #[cfg(not(target_arch = "wasm32"))]
        ("Remote Devices", "", Show(RemoteDevices)),
        #[cfg(not(target_arch = "wasm32"))]
        ("Open Web Client", "", Web(access::WebAction::Open)),
        #[cfg(not(target_arch = "wasm32"))]
        ("Copy Web Link", "", Web(access::WebAction::Copy)),
        #[cfg(not(target_arch = "wasm32"))]
        ("Stop Web Access", "", Web(access::WebAction::Stop)),
        #[cfg(not(target_arch = "wasm32"))]
        ("Quit Cormac", "⌘Q", Quit),
    ];
    if cfg!(any(windows, target_os = "linux")) {
        // Preserve plain Ctrl sequences for the shell. Keep profile
        // overrides portable by retaining the common internal chord notation.
        for (name, chord, _) in &mut items {
            *chord = match *name {
                "New project" => "⌃⇧⌥N",
                "Open recent folder" => "⌃⇧R",
                "Command palette" => "⌃⇧K",
                "New card" => "⌃⇧N",
                "Append card" => "⌃⇧E",
                "New agent" => "⌃⇧J",
                "File browser" => "⌃⇧B",
                "Image preview" => "⌃⇧I",
                "Open image or PDF…" => "⌃⇧O",
                "Web browser" => "⌃⇧T",
                "Previous card" => "⌃⇧[",
                "Next card" => "⌃⇧]",
                "Previous project" => "⌃⇧⌥[",
                "Next project" => "⌃⇧⌥]",
                "Move card left" => "⌃⇧←",
                "Move card right" => "⌃⇧→",
                "Maximize card" => "⌃⇧Space",
                "Split top / bottom" => "⌃⇧D",
                "Split side by side" => "⌃⇧⌥D",
                "Next pane" => "⌃⇧↓",
                "Previous pane" => "⌃⇧↑",
                "Minimap" => "⌃⇧.",
                "All projects" => "⌃⇧M",
                "Quick Terminal" => "⌃⇧`",
                "Find project files" => "⌃⇧P",
                "Search sessions" => "⌃⇧F",
                "Find in terminal" => "⌃⇧G",
                "Larger terminal text" => "⌃⇧=",
                "Smaller terminal text" => "⌃⇧-",
                "Reset terminal text size" => "⌃⇧⌥0",
                "Agent Control Center" => "⌃⇧A",
                "Close pane" => "⌃⇧W",
                "Close card" => "⌃⇧⌥W",
                "Close project" => "",
                "Settings" => "⌃⇧,",
                "Shortcuts" => "⌃?",
                "Quit Cormac" => "⌃⇧Q",
                _ => *chord,
            };
        }
    }
    items
}

pub fn commands(v: &View) -> Menu {
    let query = v.input.to_lowercase();
    catalog(v)
        .into_iter()
        .filter(|(name, _, _)| name.to_lowercase().contains(&query))
        .map(|(name, default, action)| {
            (
                name.into(),
                preferences::display(preferences::binding(v, name, default)),
                action,
            )
        })
        .collect()
}
pub fn rows(v: &View) -> Menu {
    let mut rows = vec![];
    let mut add = |name: &str, hint: &str, action| rows.push((name.into(), hint.into(), action));
    let settings = &v.state.workspace.settings;
    match v.overlay.as_ref() {
        Some(Agents(s)) => return agents::rows(v, s),
        Some(Palette | Help) => return commands(v),
        Some(FileSearch) => {
            if let Some(list) = &v.found {
                for (i, e) in list.entries.iter().enumerate() {
                    let hint = if e.is_dir {
                        "Open folder"
                    } else if e.is_image {
                        "Preview"
                    } else {
                        "Show in Files"
                    };
                    add(&e.name, hint, FoundFile(i));
                }
                if list.truncated {
                    add(
                        "Partial results. Refine the path to narrow the search.",
                        "",
                        Ignore,
                    );
                }
            } else if v.input.trim().is_empty() {
                add("Search by file name or relative path", "", Ignore);
            } else if v.search_delay.is_some() || v.last_search != 0 {
                add("Searching…", "", Ignore);
            }
        }
        Some(Recent) => {
            let query = v.input.to_lowercase();
            for path in &v.state.workspace.recent {
                if path.to_lowercase().contains(&query) {
                    let open = v.state.workspace.projects.iter().any(|p| p.root == *path);
                    add(
                        path,
                        if open { "Open" } else { "" },
                        OpenRecent(path.clone()),
                    );
                }
            }
            if query.is_empty() {
                add("Browse for a folder…", "", NewProject);
                if !v.state.workspace.recent.is_empty() {
                    add("Clear recent folders", "", Change(Edit::ClearRecent));
                }
            }
        }
        Some(Picker(end)) => {
            add("Terminal", "1", NewCard(*end, None));
            for (i, p) in settings.profiles.iter().enumerate() {
                add(
                    settings.profile_name(p),
                    &(i + 2).to_string(),
                    NewCard(*end, Some(p.clone())),
                )
            }
            for (slot, (name, content)) in (settings.profiles.len() + 2..).zip([
                ("File browser", PaneContent::Files(String::new())),
                ("Image or PDF preview", PaneContent::Image(String::new())),
                ("Web browser", PaneContent::Browser(String::new())),
            ]) {
                add(
                    name,
                    &if slot <= 10 {
                        (slot % 10).to_string()
                    } else {
                        String::new()
                    },
                    OpenPane(*end, content),
                );
            }
            add("Add ACP profile…", "", Show(Profile));
            add(
                "Browse ACP Registry…",
                "Install",
                Manage(agents::Task::Browse),
            );
        }
        Some(Card(id)) => {
            if let Some(pane) = v.state.workspace.pane(*id)
                && matches!(pane.content, Some(PaneContent::Browser(_)))
            {
                add(
                    "Host browser profile…",
                    pane.browser_profile.as_deref().unwrap_or("Auto"),
                    Show(MacPath(PathUse::BrowserProfile(*id))),
                );
            }
            for (name, action) in [
                ("Split top / bottom", Change(Edit::Split(*id, Axis::Rows))),
                (
                    "Split side by side",
                    Change(Edit::Split(*id, Axis::Columns)),
                ),
                ("Maximize or restore", Max),
                ("Move left", Change(Edit::Move(*id, -1))),
                ("Move right", Change(Edit::Move(*id, 1))),
                ("Find in terminal", TerminalTask(terminal::Task::Find)),
                (
                    "Copy terminal output",
                    TerminalTask(terminal::Task::CopyOutput),
                ),
                ("Previous terminal output", History(*id)),
                ("Close pane", Show(Confirm(Edit::ClosePane(*id)))),
                ("Close card", Show(Confirm(Edit::CloseCard(*id)))),
            ] {
                if matches!(action, History(_) | TerminalTask(_))
                    && v.state
                        .workspace
                        .pane(*id)
                        .is_some_and(|p| p.content.is_some() || p.agent.is_some())
                {
                    continue;
                }
                add(name, "", action)
            }
        }
        Some(Overlay::Project | ProjectMenu(..)) => {
            let id = match v.overlay {
                Some(ProjectMenu(id, _)) => id,
                _ => v.project,
            };
            if let Some(p) = v.state.workspace.project(id) {
                add("Rename project", "", Show(RenameProject(p.id)));
                add("Change color", "", Change(Edit::Color(p.id, p.color + 1)));
                add("Move left", "", Change(Edit::MoveProject(p.id, -1)));
                add("Move right", "", Change(Edit::MoveProject(p.id, 1)));
                let close = catalog(v)
                    .into_iter()
                    .find(|row| row.0 == "Close project")
                    .map(|(name, default, _)| {
                        preferences::display(preferences::binding(v, name, default))
                    })
                    .unwrap_or_default();
                add(
                    "Close project",
                    &close,
                    Show(Confirm(Edit::CloseProject(p.id))),
                );
            }
        }
        Some(Settings) => return preferences::rows(v),
        Some(Options(id)) => {
            if let Some(c) = v.state.chats.get(id) {
                add("Attach file…", "", Attach(*id));
                if let Some(paths) = v.attachments.get(id) {
                    for (n, file) in paths.iter().enumerate() {
                        add(
                            file.rsplit(['/', '\\']).next().unwrap_or(file),
                            "Remove",
                            Detach(*id, n),
                        );
                    }
                }
                if let Some(a) = v.state.workspace.pane(*id).and_then(|p| p.agent.as_ref()) {
                    let tools = c.lines.iter().filter(|l| l.tool.is_some()).count();
                    if tools > 0 {
                        add(
                            "Tool calls and results",
                            &tools.to_string(),
                            Show(Agents(agents::Screen::Tools(*id))),
                        );
                    }
                    if c.busy {
                        add("Stop current turn", "", Send(Command::Cancel(*id)));
                    } else {
                        add(
                            "Reconnect agent",
                            "Resume session",
                            Send(Command::RestartAgent {
                                pane: *id,
                                fresh: false,
                            }),
                        );
                        add(
                            "Start new session…",
                            "",
                            Show(Agents(agents::Screen::Fresh(*id))),
                        );
                        if settings.profiles.contains(&a.launch) {
                            add(
                                "Use current choices for new cards",
                                "Save defaults",
                                Manage(agents::Task::Defaults(*id)),
                            );
                        }
                        for (key, name) in &c.models {
                            add(
                                name,
                                if *key == a.model {
                                    "Current model"
                                } else {
                                    "Model"
                                },
                                Send(Command::Model(*id, key.clone())),
                            )
                        }
                        for (key, name) in &c.efforts {
                            add(
                                name,
                                if *key == a.effort {
                                    "Current effort"
                                } else {
                                    "Effort"
                                },
                                Send(Command::Effort(*id, key.clone())),
                            )
                        }
                        for (key, name) in &c.modes {
                            add(
                                name,
                                if *key == c.mode {
                                    "Current mode"
                                } else {
                                    "Mode"
                                },
                                Send(Command::Mode(*id, key.clone())),
                            )
                        }
                    }
                }
            }
        }
        Some(Confirm(e)) => {
            add("Cancel", "Esc", Dismiss);
            add("Close and stop running work", "", Change(e.clone()))
        }
        Some(Permission(id, token)) => {
            if let Some(p) = v
                .state
                .chats
                .get(id)
                .and_then(|c| c.permission.as_ref())
                .filter(|p| p.id == *token)
            {
                for (k, name) in &p.choices {
                    add(name, "", Send(Command::Approve(*id, p.id, k.clone())))
                }
            }
        }
        Some(Center) => {
            add(
                "New agent card…",
                preferences::binding(v, "New agent", "⇧⌘C"),
                NewAgent,
            );
            add(
                "Browse ACP Registry…",
                "Install",
                Manage(agents::Task::Browse),
            );
            for project in &v.state.workspace.projects {
                for p in project.panes() {
                    if let Some(c) = v.state.chats.get(&p.id) {
                        let name = &project.card(p.id).unwrap().title;
                        if let Some(approval) = &c.permission {
                            add(
                                &format!("Review · {}", approval.title),
                                &project.name,
                                Show(Permission(p.id, approval.id)),
                            );
                        }
                        add(
                            &format!("{}  /  {name}", project.name),
                            &c.status,
                            Select(p.id),
                        );
                    }
                }
            }
            for (id, event) in &v.state.activity {
                if let Some(project) = v.state.workspace.parent(*id)
                    && let Some(card) = project.card(*id)
                {
                    add(
                        &format!("{} · {} / {}", event, project.name, card.title),
                        "Recent",
                        Select(*id),
                    );
                }
            }
        }
        Some(Search) => {
            for (i, h) in v.results.iter().enumerate() {
                add(
                    &h.snippet.replace(['\n', '\r'], " "),
                    &format!(
                        "{}  {}",
                        h.source,
                        h.date.chars().take(10).collect::<String>()
                    ),
                    Hit(i),
                )
            }
            if v.filter.page > 0 {
                add("Previous page", "", Page(-1))
            }
            if v.results.len() == PAGE {
                add("Next page", "", Page(1))
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        Some(MacPath(PathUse::ClientUrl)) => add("Save trusted client URL", "Return", Commit),
        Some(MacPath(PathUse::BrowserProfile(id))) => {
            add("Apply profile and restart page", "Return", Commit);
            add(
                "Temporary Host session",
                "Until closed",
                Change(Edit::BrowserProfile(*id, Some("temporary".into()))),
            );
            add(
                "Use platform default",
                "Auto",
                Change(Edit::BrowserProfile(*id, None)),
            );
        }
        Some(MacPath(purpose)) => add(
            if matches!(purpose, PathUse::Attachment(_)) {
                "Attach"
            } else {
                "Open"
            },
            "Return",
            Commit,
        ),
        Some(RenameProject(_) | Profile) => add("Save", "Return", Commit),
        _ => {}
    }
    rows
}
pub fn heading(v: &View, o: &Overlay) -> String {
    match o {
        Recent => "Recent folders",
        TerminalFind(_) => "Find in terminal",
        ReviewPaste(_) => "Paste may run commands",
        FileSearch => "Find project files",
        Palette => "Commands",
        Help => "Keyboard shortcuts",
        Picker(_) => "New card",
        Settings => "Settings",
        #[cfg(not(target_arch = "wasm32"))]
        RemoteDevices => "Remote Devices",
        #[cfg(not(target_arch = "wasm32"))]
        MacPath(PathUse::ClientUrl) => "Trusted HTTPS client directory",
        Profile => "ACP executable and arguments",
        Overlay::Project | ProjectMenu(..) => "Project",
        RenameProject(_) => "Project name",
        #[cfg(not(target_arch = "wasm32"))]
        MacPath(PathUse::Address(_)) => "Address or search",
        MacPath(PathUse::BrowserProfile(_)) => "Host browser profile",
        MacPath(PathUse::Project) => "Open folder on host",
        MacPath(PathUse::Image(_)) => "Preview image on host",
        MacPath(PathUse::Attachment(_)) => "Attach file from host",
        Agents(s) => return agents::heading(v, s),
        Center => "Agent Control Center",
        Options(_) => "Agent controls",
        Search => "Search sessions",
        ToolDetail => "Tool input and result",
        Detail(_) => "Session history",
        Card(_) => "Card actions",
        Confirm(_) => "Close and stop running work?",
        Permission(id, token) => {
            return v
                .state
                .chats
                .get(id)
                .and_then(|c| c.permission.as_ref())
                .filter(|p| p.id == *token)
                .map(|p| p.title.clone())
                .unwrap_or("Request expired".into());
        }
        Map(..) => "Minimap",
    }
    .into()
}
impl View {
    fn attach(&mut self, id: Id, path: String) {
        let files = self.attachments.entry(id).or_default();
        if files.len() >= 8 {
            self.error("Attach up to eight files per prompt".into())
        } else if !files.contains(&path) {
            files.push(path)
        }
    }
    pub fn search(&mut self, port: &mut Port, page: u32) {
        if matches!(self.overlay, Some(FileSearch)) {
            self.last_search = if self.input.trim().is_empty() {
                0
            } else {
                self.request(port, Command::FindFiles(self.project, self.input.clone()))
            };
            self.dirty = true;
            return;
        }
        let mut f = Filter {
            page,
            ..Default::default()
        };
        let mut words = vec![];
        for word in self.input.split_whitespace() {
            if let Some(p) = word.strip_prefix("project:") {
                f.project = p.into()
            } else if let Some(p) = word.strip_prefix("agent:") {
                f.provider = p.into()
            } else if let Some(p) = word.strip_prefix("since:") {
                f.since = p.into()
            } else {
                words.push(word)
            }
        }
        f.query = words.join(" ");
        self.filter = f.clone();
        self.last_search = self.request(port, Command::Search(f))
    }
    pub fn act(&mut self, action: Action, port: &mut Port, exit: &mut MessageWriter<AppExit>) {
        let mut remember = false;
        self.dirty = true;
        match action {
            #[cfg(not(target_arch = "wasm32"))]
            Browse(id, motion) => {
                if motion == vim::Motion::Open {
                    self.open(MacPath(PathUse::Address(id)));
                    return;
                }
                self.browser_motion = Some((id, motion));
            }
            TerminalTask(task) => {
                terminal::act(self, task);
                return;
            }
            Manage(task) => {
                agents::act(self, port, task);
                return;
            }
            ToggleVim => {
                vim::toggle(self);
                return;
            }
            Preference(control) => {
                preferences::activate(self, port, control);
                return;
            }
            ProjectTab(_) | DragTab(..) | QuickHeight => return,
            FoundFile(i) => {
                let Some(list) = &self.found else { return };
                if !self.current().is_some_and(|p| p.root == list.path) {
                    self.close();
                    return;
                }
                let Some(e) = list.entries.get(i) else { return };
                let mut reveal = None;
                let content = if e.is_image {
                    PaneContent::Image(e.path.clone())
                } else if e.is_dir {
                    PaneContent::Files(e.path.clone())
                } else {
                    let Some(parent) = std::path::Path::new(&e.path).parent() else {
                        return;
                    };
                    reveal = Some(e.path.clone());
                    PaneContent::Files(parent.to_string_lossy().into_owned())
                };
                let edit = Edit::Open {
                    project: self.project,
                    after: self.card().map(|c| c.id),
                    content,
                };
                let request = self.request(
                    port,
                    Command::Change {
                        revision: self.state.workspace.revision,
                        edit,
                    },
                );
                self.reveal_request = reveal.map(|path| (request, path));
            }
            OpenRecent(path) => {
                if let Some(p) = self
                    .state
                    .workspace
                    .projects
                    .iter()
                    .find(|p| p.root == path)
                {
                    self.switch(p.id);
                    remember = true;
                } else {
                    self.edit(port, Edit::Project(path));
                }
            }
            Show(Confirm(
                e @ (Edit::CloseCard(_) | Edit::ClosePane(_) | Edit::CloseProject(_)),
            )) if self.state.workspace.settings.preferences.skip_confirm => self.edit(port, e),
            Ignore | Resize(..) | Divide(..) | SelectText(..) => return,
            #[cfg(not(target_arch = "wasm32"))]
            Device(action) => {
                self.toast.clear();
                if let Some(access) = port.0.web_access()
                    && let Err(e) = access.device_action(action)
                {
                    self.error(e);
                }
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            DevicePage(n) => {
                self.skip = self.skip.saturating_add_signed(n as isize);
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            CopyInvite => {
                if let Some(invite) = port.0.web_access().and_then(|a| a.devices().invite) {
                    input::copy(invite);
                }
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            Web(action) => {
                if let Err(error) = access::web_access(port, action) {
                    self.error(error);
                }
            }
            NewAgent => {
                if self.state.workspace.settings.profiles.is_empty() {
                    self.open(Profile)
                } else {
                    self.open(Picker(false));
                    let s = &self.state.workspace.settings;
                    self.choice = 1 + s
                        .profiles
                        .iter()
                        .position(|key| Some(key.as_str()) == s.active_profile())
                        .unwrap_or_default();
                }
                return;
            }
            Show(m) => {
                if let Overlay::Card(id) = m {
                    self.select(id);
                    self.request(port, Command::Remember(self.project, self.pane));
                }
                let search = matches!(m, Search);
                self.open(m);
                if search {
                    self.results.clear();
                    self.search(port, 0)
                }
                return;
            }
            Dismiss => {}
            Quit => {
                exit.write(AppExit::Success);
            }
            Action::Project(id) => {
                self.switch(id);
                remember = true
            }
            Select(id) => {
                self.select(id);
                remember = true;
                if self.state.chats.contains_key(&id) {
                    self.request(port, Command::Read(id));
                }
            }
            NewProject => {
                if cfg!(target_arch = "wasm32") {
                    self.open(MacPath(PathUse::Project));
                    return;
                }
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    self.edit(port, Edit::Project(path.display().to_string()))
                }
            }
            OpenPane(end, mut content) => {
                if cfg!(target_arch = "wasm32")
                    && matches!(&content,PaneContent::Image(path) if path.is_empty())
                {
                    self.open(MacPath(PathUse::Image(end)));
                    return;
                }
                if let PaneContent::Files(path) = &mut content
                    && let Some(p) = self.current()
                {
                    path.clone_from(&p.root);
                }
                let after = if end { None } else { self.card().map(|c| c.id) };
                self.edit(
                    port,
                    Edit::Open {
                        project: self.project,
                        after,
                        content,
                    },
                );
            }
            #[cfg(not(target_arch = "wasm32"))]
            PickImage => {
                if let Some(path) = images::pick_image() {
                    self.show_document(port, self.pane, PaneContent::Image(path));
                }
            }
            NewCard(end, agent) => {
                let after = if end { None } else { self.card().map(|c| c.id) };
                self.edit(
                    port,
                    Edit::Card {
                        project: self.project,
                        after,
                        agent: agent.map(|launch| self.state.workspace.settings.agent(launch)),
                    },
                );
            }
            Change(e) => self.edit(port, e),
            Send(cmd) => {
                self.request(port, cmd);
            }
            Commit => {
                if let Some(MacPath(purpose)) = self.overlay {
                    #[cfg(not(target_arch = "wasm32"))]
                    if matches!(purpose, PathUse::ClientUrl) {
                        if let Some(access) = port.0.web_access() {
                            match access.device_action(cormac_core::DeviceAction::SetUrl(
                                self.input.clone(),
                            )) {
                                Ok(()) => self.open(RemoteDevices),
                                Err(e) => self.error(e),
                            }
                        }
                        return;
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    if let PathUse::Address(id) = purpose {
                        match cormac_core::browser_address(&self.input) {
                            Ok(url) if cormac_core::web_address(url.as_str()).is_some() => {
                                self.request(
                                    port,
                                    Command::Navigate(id, PaneContent::Browser(url.into())),
                                );
                                self.close()
                            }
                            _ => self.error("Enter an HTTP or HTTPS address or a search.".into()),
                        }
                        return;
                    }
                    if let PathUse::BrowserProfile(id) = purpose {
                        let name = self.input.trim();
                        let profile = (!matches!(name, "" | "auto")).then(|| name.to_owned());
                        if let Some(name) = &profile
                            && let Err(e) = self.state.workspace.check_browser_profile(id, name)
                        {
                            self.error(e);
                            return;
                        }
                        self.edit(port, Edit::BrowserProfile(id, profile));
                        self.close();
                        return;
                    }
                    let path = self.input.clone();
                    if !cormac_core::absolute_location(&path) {
                        self.error("Enter the full path on the host".into());
                        return;
                    }
                    match purpose {
                        #[cfg(not(target_arch = "wasm32"))]
                        PathUse::ClientUrl => unreachable!(),
                        #[cfg(not(target_arch = "wasm32"))]
                        PathUse::Address(_) => unreachable!(),
                        PathUse::BrowserProfile(_) => unreachable!(),
                        PathUse::Project => self.edit(port, Edit::Project(path)),
                        PathUse::Attachment(id) => self.attach(id, path),
                        PathUse::Image(end) => {
                            self.act(OpenPane(end, PaneContent::Image(path)), port, exit)
                        }
                    }
                } else if matches!(self.overlay, Some(Profile)) {
                    let key = self.input.trim().to_owned();
                    self.toast.clear();
                    if agents::add_custom(self, port, key.clone()) {
                        self.open(Agents(agents::Screen::Profile(key)));
                    }
                    return;
                } else if let Some(RenameProject(id)) = self.overlay {
                    self.edit(port, Edit::Rename(id, self.input.clone()))
                }
            }
            Max => {
                self.max = !self.max;
                self.reveal = true;
            }
            Quick => {
                if self.quick {
                    self.quick = false
                } else if let Some(id) = self.current().and_then(|p| p.quick) {
                    self.select(id)
                } else {
                    self.edit(port, Edit::Quick(self.project))
                }
            }
            Step(n) | Cycle(n) | Tab(n) => {
                let ids: Vec<_> = match action {
                    Step(_) => self
                        .current()
                        .map(|p| p.cards.iter().map(|c| c.tree.first()).collect())
                        .unwrap_or_default(),
                    Cycle(_) => self
                        .card()
                        .map(|c| c.tree.leaves().iter().map(|p| p.id).collect())
                        .unwrap_or_default(),
                    _ => self.state.workspace.projects.iter().map(|p| p.id).collect(),
                };
                if !ids.is_empty() {
                    let current = match action {
                        Tab(_) => self.project,
                        Step(_) => self.card().map_or(0, |c| c.tree.first()),
                        _ => self.pane,
                    };
                    let i = ids.iter().position(|v| *v == current).unwrap_or(0);
                    let dest = ids[(i as i32 + n).rem_euclid(ids.len() as i32) as usize];
                    if matches!(action, Tab(_)) {
                        self.switch(dest)
                    } else {
                        self.select(dest)
                    }
                    remember = true;
                }
            }
            Detach(id, n) => {
                if let Some(files) = self.attachments.get_mut(&id)
                    && n < files.len()
                {
                    files.remove(n);
                }
            }
            Attach(id) => {
                if cfg!(target_arch = "wasm32") {
                    self.open(MacPath(PathUse::Attachment(id)));
                    return;
                }
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(file) = rfd::FileDialog::new().pick_file() {
                    self.attach(id, file.display().to_string());
                }
            }
            History(id) => {
                if cfg!(target_arch = "wasm32") {
                    self.detail = "Loading terminal history…".into();
                    self.last_search = self.request(port, Command::History(id));
                    self.open(Detail(None));
                    return;
                }
                self.detail = port
                    .0
                    .history(id)
                    .unwrap_or_else(|| "No output saved from the previous session.".into());
                self.open(Detail(None));
                return;
            }
            Hit(i) => {
                if let Some(h) = self.results.get(i).cloned() {
                    self.detail = String::new();
                    self.last_search = self.request(port, Command::Transcript(h.key.clone()));
                    self.open(Detail(Some(h)));
                    return;
                }
            }
            Resume(h) => {
                let live = self
                    .state
                    .workspace
                    .projects
                    .iter()
                    .filter(|p| p.root == h.folder)
                    .flat_map(|p| p.panes())
                    .find(|p| {
                        p.agent.as_ref().is_some_and(|a| {
                            a.launch == h.launch && a.session.as_ref() == Some(&h.session)
                        })
                    })
                    .map(|p| p.id);
                if let Some(id) = live {
                    self.select(id);
                    remember = true;
                } else if !self.state.workspace.settings.profiles.contains(&h.launch) {
                    self.error("Add the original ACP profile in Settings before resuming".into());
                    return;
                } else if let Some(p) = self
                    .state
                    .workspace
                    .projects
                    .iter()
                    .find(|p| p.root == h.folder)
                {
                    self.edit(
                        port,
                        Edit::Card {
                            project: p.id,
                            after: None,
                            agent: Some(Agent {
                                launch: h.launch,
                                session: Some(h.session),
                                model: String::new(),
                                mode: String::new(),
                                effort: String::new(),
                            }),
                        },
                    )
                } else {
                    self.error("Open the original project before resuming".into());
                    return;
                }
            }
            Page(n) => {
                self.search(port, self.filter.page.saturating_add_signed(n));
                return;
            }
        }
        if remember {
            self.request(port, Command::Remember(self.project, self.pane));
        }
        self.close();
    }
}
