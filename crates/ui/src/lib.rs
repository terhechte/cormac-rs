//! Shared hyperUI workspace. The host owns shells, agents, file listings and image decoding.
#[cfg(not(target_arch = "wasm32"))]
mod access;
mod agents;
#[cfg(not(target_arch = "wasm32"))]
#[path = "browser/desktop.rs"]
mod host_browser;
#[cfg(not(target_arch = "wasm32"))]
fn use_host_browser(pane: &cormac_core::Pane) -> bool {
    !cfg!(all(target_os = "macos", not(feature = "portable"))) || pane.browser_profile.is_some()
}
#[cfg(all(target_os = "macos", not(feature = "portable")))]
mod browser;
#[cfg(target_arch = "wasm32")]
#[path = "browser/web.rs"]
mod browser;
mod documents;
mod draw;
mod files;
mod images;
mod input;
#[cfg(target_os = "macos")]
mod macos;
mod menus;
#[cfg(target_arch = "wasm32")]
mod mobile;
mod preferences;
mod terminal;
mod vim;

use bevy::{
    input::{
        keyboard::KeyboardInput,
        mouse::{MouseScrollUnit, MouseWheel},
    },
    input_focus::{FocusCause, InputFocus, InputFocusSystems},
    prelude::*,
    window::{ExitCondition, WindowCloseRequested},
    winit::{UpdateMode, WinitSettings},
};
use cormac_core::{
    Agent, Axis, Card, Client, Command, Edit, Filter, Hit, Id, PAGE, PaneContent, Project, Reply,
    Request, Snapshot, Tree, VERSION,
};
use hyperui::{
    HyperUiPlugin,
    agent::{composer::Prompt, transcript::Row},
    conversation::{AgentPanel, Conversation, ConversationPlugin, PromptRequest},
    design::{self, Bg, HoverBg, Theme, Tok},
    terminal::{
        NetworkShell, Terminal, TerminalFocus, TerminalGrid, TerminalPlugin, TerminalRenderConfig,
        TerminalSizing,
    },
};
use std::{collections::HashMap, time::Duration};

#[derive(Default, Resource)]
struct View {
    state: Snapshot,
    received_state: bool,
    preferences: preferences::State,
    manager: agents::Manager,
    vim: vim::State,
    #[cfg(not(target_arch = "wasm32"))]
    web_enabled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    browser_motion: Option<(Id, vim::Motion)>,
    #[cfg(not(target_arch = "wasm32"))]
    devices: cormac_core::Devices,
    #[cfg(not(target_arch = "wasm32"))]
    qr: Option<Handle<Image>>,
    project: Id,
    pane: Id,
    quick: bool,
    max: bool,
    scroll: HashMap<Id, f32>,
    size: Vec2,
    touch: bool,
    touch_position: Option<Vec2>,
    typing: bool,
    input_rect: Option<Rect>,
    #[cfg(target_arch = "wasm32")]
    swipe: i32,
    dirty: bool,
    reveal: bool,
    focus: bool,
    id: Id,
    overlay: Option<Overlay>,
    input: String,
    choice: usize,
    skip: usize,
    results: Vec<Hit>,
    found: Option<cormac_core::DirectoryListing>,
    reveal_request: Option<(Id, String)>,
    filter: Filter,
    last_search: Id,
    search_delay: Option<f32>,
    detail: String,
    toast: String,
    boxes: Vec<(Rect, Action)>,
    positions: HashMap<Id, Rect>,
    drag: Option<Action>,
    quick_preview: Option<u16>,
    wheel: f32,
    terminal: terminal::State,
    attachments: HashMap<Id, Vec<String>>,
    drafts: HashMap<Id, PromptRequest>,
    restore: bool,
    titles: HashMap<Id, String>,
    page_titles: HashMap<Id, String>,
    #[cfg(target_arch = "wasm32")]
    paste: Option<(Id, bevy::clipboard::ClipboardRead)>,
    files: files::State,
    images: images::Gallery,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MapScope {
    Current,
    All(Option<Id>),
}
#[derive(Clone, Debug)]
enum Overlay {
    Map(MapScope, Option<Id>),
    Palette,
    Recent,
    FileSearch,
    TerminalFind(Id),
    ReviewPaste(Id),
    Help,
    Picker(bool),
    Settings,
    #[cfg(not(target_arch = "wasm32"))]
    RemoteDevices,
    Profile,
    Project,
    ProjectMenu(Id, Vec2),
    RenameProject(Id),
    MacPath(PathUse),
    Confirm(Edit),
    Center,
    Agents(agents::Screen),
    Options(Id),
    Search,
    Detail(Option<Hit>),
    ToolDetail,
    Permission(Id, Id),
    Card(Id),
}
#[derive(Clone, Copy, Debug)]
enum PathUse {
    Project,
    BrowserProfile(Id),
    Image(bool),
    Attachment(Id),
    #[cfg(not(target_arch = "wasm32"))]
    ClientUrl,
    #[cfg(not(target_arch = "wasm32"))]
    Address(Id),
}
#[derive(Clone, Debug)]
enum Action {
    Show(Overlay),
    Preference(preferences::Control),
    Manage(agents::Task),
    OpenRecent(String),
    FoundFile(usize),
    ProjectTab(Id),
    DragTab(Id, Vec2, Option<Id>),
    QuickHeight,
    ToggleVim,
    #[cfg(not(target_arch = "wasm32"))]
    Browse(Id, vim::Motion),
    NewAgent,
    #[cfg(not(target_arch = "wasm32"))]
    Web(access::WebAction),
    #[cfg(not(target_arch = "wasm32"))]
    Device(cormac_core::DeviceAction),
    #[cfg(not(target_arch = "wasm32"))]
    CopyInvite,
    #[cfg(not(target_arch = "wasm32"))]
    DevicePage(i32),
    OpenPane(bool, PaneContent),
    #[cfg(not(target_arch = "wasm32"))]
    PickImage,
    Dismiss,
    Select(Id),
    Project(Id),
    NewProject,
    NewCard(bool, Option<String>),
    Change(Edit),
    Commit,
    Quick,
    Step(i32),
    Tab(i32),
    Cycle(i32),
    Max,
    Attach(Id),
    Detach(Id, usize),
    Send(Command),
    History(Id),
    TerminalTask(terminal::Task),
    Hit(usize),
    Resume(Hit),
    Page(i32),
    Quit,
    Resize(Id, f32),
    Divide(Id, Vec<bool>, Axis, Rect),
    SelectText(Id),
    Ignore,
}
#[derive(Resource)]
struct Port(Box<dyn Client<Shell = NetworkShell>>);
#[derive(Component)]
struct Panel(Id);
#[derive(Component)]
struct Chrome;
impl View {
    fn compact(&self) -> bool {
        self.touch || (cfg!(target_arch = "wasm32") && self.size.x < 700.)
    }
    fn single_pane(&self) -> bool {
        self.size.x < 700. || self.size.y < 460.
    }
    fn current(&self) -> Option<&Project> {
        self.state.workspace.project(self.project)
    }
    fn card(&self) -> Option<&Card> {
        self.current()?.card(self.pane)
    }
    fn active(&self) -> Id {
        if self.quick {
            self.current().and_then(|p| p.quick).unwrap_or(self.pane)
        } else {
            self.pane
        }
    }
    fn select(&mut self, id: Id) {
        if let Some(p) = self.state.workspace.parent(id) {
            if id != self.active() {
                self.vim = default();
            }
            self.quick = p.quick == Some(id);
            if !self.quick {
                if self.project != p.id {
                    self.max = false
                }
                self.pane = id
            }
            self.project = p.id;
            self.reveal = true;
            self.focus = true;
            self.dirty = true;
        }
    }
    fn switch(&mut self, p: Id) {
        if let Some(project) = self.state.workspace.project(p) {
            self.vim = default();
            self.project = p;
            self.pane = project.selected;
            self.max = false;
            self.quick = false;
            self.reveal = true;
            self.focus = true;
            self.dirty = true;
        }
    }
    fn request(&mut self, client: &mut Port, command: Command) -> Id {
        self.id += 1;
        if let Err(e) = client.0.send(Request {
            version: VERSION,
            id: self.id,
            command,
        }) {
            self.error(e);
            return 0;
        }
        self.id
    }
    fn edit(&mut self, client: &mut Port, edit: Edit) {
        self.request(
            client,
            Command::Change {
                revision: self.state.workspace.revision,
                edit,
            },
        );
    }
    fn error(&mut self, message: String) {
        self.toast = message;
        self.dirty = true;
    }
    fn close(&mut self) {
        self.search_delay = None;
        self.found = None;
        #[cfg(target_arch = "wasm32")]
        {
            self.paste = None;
        }
        self.preferences.recording = None;
        self.preferences.color = None;
        self.preferences.confirm_reset = false;
        self.terminal.review = None;
        self.overlay = None;
        self.input.clear();
        self.dirty = true;
        self.focus = true;
        self.choice = 0;
        self.skip = 0;
    }
    fn open(&mut self, m: Overlay) {
        self.close();
        #[cfg(target_os = "macos")]
        if matches!(m, Overlay::Settings) && !self.preferences.embedded {
            self.toast.clear();
            self.preferences.present = true;
            return;
        }
        self.focus = false;
        if matches!(m, Overlay::FileSearch) {
            self.last_search = 0;
        }
        self.toast.clear();
        #[cfg(not(target_arch = "wasm32"))]
        if matches!(m, Overlay::MacPath(PathUse::ClientUrl)) {
            self.input = self.devices.client_url.clone();
        }
        if let Overlay::MacPath(PathUse::BrowserProfile(id)) = m {
            self.input = self
                .state
                .workspace
                .pane(id)
                .and_then(|p| p.browser_profile.clone())
                .unwrap_or_default();
        }
        if let Overlay::RenameProject(id) = m {
            self.input = self
                .state
                .workspace
                .project(id)
                .map_or_else(String::new, |p| p.name.clone())
        }
        if matches!(m, Overlay::Map(MapScope::Current, None))
            && let Some(p) = self.current()
        {
            let index = p
                .cards
                .iter()
                .position(|c| c.tree.contains(self.pane))
                .unwrap_or(0);
            let visible = draw::minimap::current_capacity(self.size.x);
            self.skip = index
                .saturating_sub(visible / 2)
                .min(p.cards.len().saturating_sub(visible));
        }
        if let Overlay::Agents(s) = &m {
            self.input = agents::prefill(self, s);
        }
        self.overlay = Some(m);
    }
    fn scroll_by(&mut self, amount: f32) {
        let Some(p) = self.current() else { return };
        let end = (p.cards.iter().map(|c| c.width + 12.).sum::<f32>() + 16. - self.size.x).max(0.);
        let offset = self.scroll.entry(self.project).or_default();
        *offset = (*offset + amount).clamp(0., end);
        self.dirty = true;
    }
}

pub fn run(client: impl Client<Shell = NetworkShell>) {
    workspace_app(client).run();
}

/// Keep preferences inside the render target for offscreen visual fixtures.
#[cfg(target_os = "macos")]
pub fn use_embedded_settings(app: &mut App) {
    app.world_mut().resource_mut::<View>().preferences.embedded = true;
}

/// The same window, panels and input systems used for interactive and fixture runs.
pub fn workspace_app(client: impl Client<Shell = NetworkShell>) -> App {
    let mut window = hyperui::platform::window("Cormac", Some("#cormac"));
    window.resolution = bevy::window::WindowResolution::new(1320, 840);
    window.resize_constraints.min_width = 560.;
    window.resize_constraints.min_height = 400.;
    let mut app = App::new();
    #[cfg(target_arch = "wasm32")]
    {
        window.resize_constraints.min_width = 280.;
        window.resize_constraints.min_height = 160.;
        app.add_plugins(mobile::Plugin);
    }
    app.insert_resource(Port(Box::new(client)))
        .init_resource::<View>()
        .insert_resource(WinitSettings {
            focused_mode: UpdateMode::reactive(Duration::from_millis(32)),
            unfocused_mode: UpdateMode::reactive_low_power(Duration::from_millis(110)),
        })
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(window),
                exit_condition: ExitCondition::DontExit,
                close_when_requested: false,
                ..default()
            }),
            HyperUiPlugin,
            hyperui::platform::PlatformPlugin,
            TerminalPlugin,
            ConversationPlugin,
        ))
        .insert_resource(Theme { dark: true })
        .insert_resource(hyperui::toolbar::ToolbarStyle { grayscale: true })
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn((Camera2d, IsDefaultUiCamera));
        })
        .add_systems(
            PreUpdate,
            (
                receive,
                input::keys,
                vim::scroll,
                input::pointer,
                documents::drops,
                terminal::sync,
                update_titles,
                draw::layout,
                images::update,
                sync_panels,
                focus,
            )
                .chain()
                .after(bevy::input::InputSystems)
                .before(InputFocusSystems::Dispatch),
        )
        .add_systems(Update, (prompts, copy_message, close_window))
        .add_systems(Last, shutdown);
    #[cfg(target_os = "macos")]
    macos::install(&mut app);
    #[cfg(not(target_arch = "wasm32"))]
    app.add_systems(
        PreUpdate,
        (draw::devices::sync
            .after(input::pointer)
            .before(draw::layout),),
    );
    #[cfg(any(
        target_arch = "wasm32",
        all(target_os = "macos", not(feature = "portable"))
    ))]
    app.add_plugins(browser::BrowserPlugin);
    #[cfg(not(target_arch = "wasm32"))]
    app.add_plugins(host_browser::BrowserPlugin);
    files::install(&mut app);
    app
}

fn update_titles(
    mut v: ResMut<View>,
    terms: Query<(&Panel, &Terminal)>,
    time: Res<Time>,
    mut next: Local<f32>,
) {
    if !matches!(v.overlay, Some(Overlay::Map(..))) {
        *next = 0.;
        return;
    }
    if time.elapsed_secs() < *next {
        return;
    }
    *next = time.elapsed_secs() + 0.333;
    let titles = terms
        .iter()
        .map(|(p, t)| (p.0, t.title()))
        .collect::<HashMap<_, _>>();
    if titles != v.titles {
        v.titles = titles;
        v.dirty = true
    }
}

fn receive(
    mut commands: Commands,
    mut view: ResMut<View>,
    mut port: ResMut<Port>,
    panels: Query<&Panel>,
    w: Single<&Window>,
    (mut theme, mut palette): (ResMut<Theme>, ResMut<design::ThemeOverrides>),
    time: Res<Time>,
) {
    let v = &mut *view;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let enabled = port.0.web_access().is_some_and(|access| access.running());
        if v.web_enabled != enabled {
            v.web_enabled = enabled;
            v.dirty = true;
        }
    }
    if let Some(delay) = &mut v.search_delay {
        *delay -= time.delta_secs();
        if *delay <= 0. {
            v.search_delay = None;
            v.search(&mut port, 0);
        }
    }
    if v.size != w.size() {
        v.size = w.size();
        v.dirty = true;
        v.reveal = true
    }
    let replies = std::iter::from_fn(|| port.0.reply()).collect::<Vec<_>>();
    v.received_state = false;
    if let Some(s) = port.0.snapshot() {
        v.received_state = true;
        if v.state.workspace != s.workspace
            || v.state.chats.len() != s.chats.len()
            || s.chats.iter().any(|(id, chat)| {
                v.state.chats.get(id).is_none_or(|old| {
                    old.status != chat.status
                        || old.attention != chat.attention
                        || old.permission != chat.permission
                        || old.models != chat.models
                        || old.modes != chat.modes
                        || old.efforts != chat.efforts
                        || (matches!(v.overlay, Some(Overlay::Agents(_) | Overlay::Options(_)))
                            && old.lines != chat.lines)
                        || old.mode != chat.mode
                })
            })
            || v.state.errors != s.errors
            || v.state.activity != s.activity
            || v.state.indexing != s.indexing
        {
            v.dirty = true
        }
        if v.state.workspace.settings != s.workspace.settings {
            palette.set_if_neq(preferences::palette(&s.workspace.settings));
        }
        v.terminal
            .sizes
            .retain(|id, _| s.workspace.parent(*id).is_some());
        v.state = s;
        if !vim::eligible(v) {
            v.vim = default();
        }
        if theme.dark == v.state.workspace.settings.light {
            theme.dark = !theme.dark
        }
        if v.current().is_none() {
            v.switch(v.state.workspace.selected)
        }
        if v.card().is_none()
            && let Some(p) = v.current()
        {
            v.pane = p.selected
        }
    }
    if let Some(id) = port.0.desktop_focus() {
        v.close();
        v.select(id);
    }
    for mut r in replies {
        if agents::receive(v, &mut r) || files::receive(v, &mut r) || images::reply(v, &mut r) {
            continue;
        }
        if let Some(prompt) = v.drafts.remove(&r.id)
            && r.error.is_none()
        {
            if let PromptRequest::Submit { panel, .. } = &prompt
                && let Ok(p) = panels.get(*panel)
            {
                v.attachments.remove(&p.0);
                v.dirty = true;
            }
            prompt.accept(&mut commands);
        }
        if let Some(e) = r.error {
            v.error(e)
        }
        if let Some(id) = r.focus {
            v.select(id)
        }
        if v.reveal_request
            .as_ref()
            .is_some_and(|(request, _)| *request == r.id)
            && let Some((_, path)) = v.reveal_request.take()
            && let Some(id) = r.focus
        {
            v.files.reveal(id, path);
        }
        if r.id == v.last_search {
            if matches!(v.overlay, Some(Overlay::FileSearch)) {
                v.found = r.listing;
                v.last_search = 0;
                v.dirty = true;
            }
            if let Some(hits) = r.hits {
                v.results = hits;
                v.choice = 0;
                v.skip = 0;
                v.dirty = true
            }
            if let Some(text) = r.transcript {
                v.detail = text;
                v.dirty = true
            }
        }
    }
}
type PanelComponents<'a> = (
    Entity,
    &'a Panel,
    &'a mut Node,
    Option<&'a mut Conversation>,
    Option<&'a Terminal>,
);
fn sync_panels(
    mut commands: Commands,
    mut port: ResMut<Port>,
    v: Res<View>,
    w: Single<&Window>,
    mut panels: Query<PanelComponents<'_>>,
    mut configs: Query<(&Panel, &mut TerminalRenderConfig, &mut BackgroundColor), With<Terminal>>,
    mut appearance: Local<Option<(cormac_core::Settings, TerminalRenderConfig)>>,
) {
    let settings = &v.state.workspace.settings;
    let desired = TerminalSizing::FromFont {
        font_size: settings.font as f32,
        line_height: 1.15,
    };
    if appearance.as_ref().is_none_or(|(s, _)| s != settings) {
        *appearance = Some((settings.clone(), preferences::terminal(settings)));
    }
    let (_, style) = appearance.as_mut().unwrap();
    style.raster.scale = w.scale_factor();
    for (panel, mut config, mut bg) in &mut configs {
        style.sizing = match v.terminal.sizes.get(&panel.0) {
            Some(size) => TerminalSizing::FromFont {
                font_size: *size as f32,
                line_height: 1.15,
            },
            None => desired,
        };
        if *config != *style {
            *config = style.clone();
        }
        if bg.0 != style.theme.background {
            bg.0 = style.theme.background;
        }
    }
    style.sizing = desired;
    let mut existing = HashMap::new();
    for (entity, p, mut node, chat, term) in &mut panels {
        if v.state.workspace.parent(p.0).is_none()
            || term.is_some_and(|t| t.error().is_some() && !v.state.errors.contains_key(&p.0))
        {
            commands.entity(entity).despawn();
            continue;
        }
        existing.insert(p.0, entity);
        let target = panel_node(&v, p.0);
        let was_hidden = node.display == Display::None;
        if *node != target {
            *node = target
        }
        // Keep composers and scroll positions alive while offscreen. The host
        // snapshot still advances, but rebuilding invisible transcripts for
        // every streamed token is expensive. Catch up on the first visible frame.
        if let Some(mut view) = chat
            && node.display != Display::None
            && (was_hidden || v.received_state || view.is_added())
            && let Some(c) = v.state.chats.get(&p.0)
        {
            let working = c.busy.then(|| c.status.clone());
            if view.working != working {
                view.working = working;
            }
            // Preserve earlier rows and their allocations while the last
            // message grows. Coalesced tool updates can also edit older rows.
            if view.rows.len() > c.lines.len() {
                view.rows.truncate(c.lines.len());
            }
            for (i, line) in c.lines.iter().enumerate() {
                let edit = line.tool.as_ref().is_some_and(|t| t.edit());
                let detail = line.tool.as_ref().map_or_else(String::new, |t| {
                    let output = if t.output.is_empty() {
                        &t.input
                    } else {
                        &t.output
                    };
                    let mut preview = output.chars().take(360).collect::<String>();
                    if preview.len() < output.len() {
                        preview.push('…')
                    }
                    format!("{} · {}\n{}", t.kind, t.status, preview)
                });
                if let Some(row) = view.rows.get(i) {
                    if row.label != line.label
                        || row.text != line.text
                        || row.detail != detail
                        || row.edit != edit
                    {
                        let row = &mut view.rows[i];
                        row.detail = detail;
                        row.edit = edit;
                        row.label.clone_from(&line.label);
                        row.text.clone_from(&line.text);
                    }
                } else {
                    view.rows.push(Row {
                        id: (p.0 << 32) + i as u64,
                        label: line.label.clone(),
                        text: line.text.clone(),
                        detail,
                        edit,
                        streamed: 0,
                    });
                }
            }
        }
    }
    for p in &v.state.workspace.projects {
        for id in p
            .panes()
            .filter(|p| p.content.is_none())
            .map(|p| p.id)
            .chain(p.quick)
        {
            if existing.contains_key(&id) {
                continue;
            }
            let base = (Panel(id), panel_node(&v, id), GlobalZIndex(2));
            if v.state.chats.contains_key(&id) {
                commands.spawn((base, AgentPanel, Bg(Tok::Panel)));
            } else if let Some(shell) = port.0.shell(id)
                && let Ok(term) = Terminal::new(shell)
            {
                // Only the PTY owner's headless Rio parser sends device replies.
                let term = term.as_mirror();
                commands.spawn((
                    base,
                    term,
                    style.clone(),
                    BackgroundColor(style.theme.background),
                ));
            }
        }
    }
}
fn panel_node(v: &View, id: Id) -> Node {
    let Some(rect) = v.positions.get(&id) else {
        return Node {
            display: Display::None,
            ..default()
        };
    };
    Node {
        flex_direction: FlexDirection::Column,
        overflow: Overflow::clip(),
        padding: UiRect::all(px(if v.state.chats.contains_key(&id) {
            10.
        } else {
            0.
        })),
        ..draw::bounds(*rect)
    }
}
fn focus(
    mut view: ResMut<View>,
    mut term: ResMut<TerminalFocus>,
    mut focus: ResMut<InputFocus>,
    panels: Query<(Entity, &Panel)>,
    prompts: Query<Entity, With<Prompt>>,
    parents: Query<&ChildOf>,
    window: Single<&Window>,
) {
    if !window.focused && !view.typing {
        view.focus = true;
    }
    if view.overlay.is_some()
        || (!window.focused && !view.typing)
        || view.restore
        || vim::active(&view)
    {
        term.0 = None;
        focus.clear();
        view.restore = false;
        return;
    }
    let Some((entity, Panel(id))) = panels.iter().find(|(_, p)| p.0 == view.active()) else {
        term.0 = None;
        focus.clear();
        return;
    };
    if view.state.chats.contains_key(id) {
        term.0 = None;
        if view.focus
            && let Some(field) = prompts
                .iter()
                .find(|field| parents.iter_ancestors(*field).any(|e| e == entity))
        {
            focus.set(field, FocusCause::Auto);
            view.focus = false;
        }
    } else {
        focus.clear();
        term.0 = Some(entity);
        view.focus = false;
    }
}
fn prompts(
    mut requests: MessageReader<PromptRequest>,
    mut view: ResMut<View>,
    mut port: ResMut<Port>,
    panels: Query<&Panel>,
) {
    for req in requests.read() {
        let cmd = match req {
            PromptRequest::Submit { panel, text, .. } => {
                let Ok(p) = panels.get(*panel) else { continue };
                Command::Prompt(
                    p.0,
                    text.clone(),
                    view.attachments.get(&p.0).cloned().unwrap_or_default(),
                )
            }
            PromptRequest::Cancel { panel } => {
                let Ok(p) = panels.get(*panel) else { continue };
                Command::Cancel(p.0)
            }
        };
        let request = view.request(&mut port, cmd);
        if request != 0 {
            view.drafts.insert(request, req.clone());
        }
    }
}
fn copy_message(mut events: MessageReader<hyperui::agent::Action>, v: Res<View>) {
    for event in events.read() {
        if let hyperui::agent::Action::CopyMessage(id) = event
            && let Some(l) = v
                .state
                .chats
                .get(&(id >> 32))
                .and_then(|c| c.lines.get((*id as u32) as usize))
        {
            input::copy(l.text.clone())
        }
    }
}
fn close_window(
    _main: bevy::ecs::system::NonSendMarker,
    mut requests: MessageReader<WindowCloseRequested>,
    mut exit: MessageWriter<AppExit>,
) {
    if requests.read().count() == 0 {
        return;
    }
    #[cfg(target_os = "macos")]
    if let Some(marker) = objc2_foundation::MainThreadMarker::new() {
        objc2_app_kit::NSApplication::sharedApplication(marker).hide(None);
        return;
    }
    exit.write(AppExit::Success);
}
fn shutdown(mut exit: MessageReader<AppExit>, panels: Query<(&Panel, &Terminal)>, port: Res<Port>) {
    if exit.read().next().is_some() {
        for (p, t) in &panels {
            port.0.save_output(p.0, t.dump());
        }
    }
}
