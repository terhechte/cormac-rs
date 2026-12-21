//! Serializable workspace and the protocol shared by native and web clients.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use url::Url;
pub mod browser;
mod sync;
pub use sync::{Delta, WIRE_VERSION};

/// Workspace paths belong to the host, even in a WASM viewer. Accept drive
/// roots and UNC shares as well as Unix paths, never drive-relative locations.
pub fn absolute_location(path: &str) -> bool {
    if path.contains('\0') {
        return false;
    }
    if path.starts_with('/') {
        return true;
    }
    let extended = path.strip_prefix(r"\\?\");
    let share = match extended {
        Some(path) => path.strip_prefix(r"UNC\"),
        None => path.strip_prefix(r"\\"),
    };
    if let Some(share) = share {
        let mut parts = share.split(['/', '\\']);
        return parts.next().is_some_and(|s| !matches!(s, "" | "." | ".."))
            && parts.next().is_some_and(|s| !s.is_empty());
    }
    let path = extended.unwrap_or(path);
    matches!(path.as_bytes(),[d,b':',b'\\'|b'/',..] if d.is_ascii_alphabetic())
}

/// Resolve address bar input consistently across native and embedded browsers.
pub fn browser_address(input: &str) -> Result<Url, &'static str> {
    let s = input.trim();
    if s.is_empty() {
        return Err("Enter a web address or a search.");
    }
    #[cfg(target_arch = "wasm32")]
    if absolute_location(s) || s.starts_with("~/") {
        return Err("Serve local files over HTTP and open the server in Host mode.");
    }
    #[cfg(not(target_arch = "wasm32"))]
    if absolute_location(s) || s.starts_with("~/") {
        let path = if let Some(part) = s.strip_prefix("~/") {
            std::env::home_dir()
                .ok_or("Home directory unavailable")?
                .join(part)
        } else {
            s.into()
        };
        return Url::from_file_path(path).map_err(|_| "Invalid file path");
    }
    let authority = s.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.split(':').next().unwrap_or_default();
    let local = host.eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::Ipv4Addr>().is_ok()
        || authority.starts_with("[::1]");
    let url = if s.contains("://") {
        Url::parse(s)
    } else if !authority.contains(char::is_whitespace) && (local || host.contains('.')) {
        Url::parse(&format!("{}://{s}", if local { "http" } else { "https" }))
    } else if s.contains(':') && !s.contains(char::is_whitespace) {
        return Err("Use an HTTP, HTTPS or file URL.");
    } else {
        Url::parse_with_params("https://duckduckgo.com/", [("q", s)])
    }
    .map_err(|_| "Invalid address")?;
    if !matches!(url.scheme(), "http" | "https" | "file")
        || (url.scheme() == "file" && url.host_str().is_some())
        || url.password().is_some()
        || !url.username().is_empty()
    {
        return Err("Use an HTTP, HTTPS or local file URL without credentials.");
    }
    Ok(url)
}

/// Only canonical HTTP(S) addresses can cross the remote browser boundary.
/// Never interpret a search, a path or a browser-internal URL as a navigation.
pub fn web_address(input: &str) -> Option<Url> {
    if input.len() > 16384 || !input.starts_with("https://") && !input.starts_with("http://") {
        return None;
    }
    let url = Url::parse(input).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.as_str() == input)
        .then_some(url)
}

pub type Id = u64;
pub const VERSION: u32 = 1;
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "tiff", "tif", "bmp", "heic", "heif", "avif", "ico",
    "icns", "svg", "pdf",
];
pub fn is_image_path(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| IMAGE_EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Agent {
    pub launch: String,
    pub session: Option<String>,
    pub model: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub effort: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentDefaults {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    pub model: String,
    pub mode: String,
    pub effort: String,
}
impl Settings {
    /// Old profiles and deleted selections fall back to the first configured agent.
    pub fn active_profile(&self) -> Option<&str> {
        self.preferences
            .active_agent
            .as_ref()
            .filter(|key| self.profiles.contains(key))
            .or_else(|| self.profiles.first())
            .map(String::as_str)
    }
    pub fn profile_name<'a>(&'a self, key: &'a str) -> &'a str {
        self.preferences
            .agents
            .get(key)
            .map(|p| p.name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(key)
    }
    pub fn agent(&self, launch: String) -> Agent {
        let p = self
            .preferences
            .agents
            .get(&launch)
            .cloned()
            .unwrap_or_default();
        Agent {
            launch,
            session: None,
            model: p.model,
            mode: p.mode,
            effort: p.effort,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegistryEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub source: String,
    pub requirement: Option<String>,
    pub installed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub website: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub input: String,
    pub output: String,
}
impl Tool {
    pub fn edit(&self) -> bool {
        matches!(self.kind.as_str(), "Edit" | "Delete" | "Move")
    }
    pub fn detail(&self) -> String {
        format!(
            "{} · {}\n\n{}\n\n{}",
            self.kind, self.status, self.input, self.output
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Pane {
    pub id: Id,
    pub agent: Option<Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<PaneContent>,
    /// None selects the platform default. An explicit name pins this pane to Host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_profile: Option<String>,
    /// An explicit working directory for a terminal launched from a file browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum PaneContent {
    Files(String),
    Image(String),
    Browser(String),
}
impl PaneContent {
    pub fn location(&self) -> &str {
        match self {
            Self::Files(path) | Self::Image(path) | Self::Browser(path) => path,
        }
    }
    fn validate(&self) -> Result<(), String> {
        let path = self.location();
        if path.contains('\0') {
            return Err("Invalid pane location".into());
        }
        match self {
            Self::Files(_) if !absolute_location(path) => {
                Err("Choose an absolute folder path".into())
            }
            Self::Image(_)
                if !path.is_empty() && (!absolute_location(path) || !is_image_path(path)) =>
            {
                Err("Choose a supported image file".into())
            }
            Self::Browser(_)
                if !path.is_empty()
                    && !["https://", "http://", "file:///"]
                        .iter()
                        .any(|s| path.starts_with(s)) =>
            {
                Err("Unsupported browser address".into())
            }
            _ => Ok(()),
        }
    }
    pub fn title(&self) -> String {
        let name = match self {
            Self::Files(path) | Self::Image(path) => path
                .trim_end_matches(['/', '\\'])
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default(),
            Self::Browser(url) => url
                .split_once("://")
                .map_or(url.as_str(), |(_, part)| part)
                .split(['/', '?', '#'])
                .next()
                .unwrap_or_default()
                .rsplit('@')
                .next()
                .unwrap_or_default(),
        };
        match self {
            Self::Files(_) => {
                if name.is_empty() {
                    "Files".into()
                } else {
                    format!("Files · {name}")
                }
            }
            Self::Browser(url) if url.starts_with("file:///") => {
                url.rsplit(['/', '\\']).next().unwrap_or("Browser").into()
            }
            Self::Browser(_) if name.is_empty() => "Browser".into(),
            Self::Image(_) if name.is_empty() => "Image preview".into(),
            _ => name.into(),
        }
    }
    pub fn width(&self) -> f32 {
        match self {
            Self::Files(_) => 490.,
            Self::Image(_) => 720.,
            Self::Browser(_) => 880.,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Tree {
    Leaf(Pane),
    Split {
        axis: Axis,
        ratio: f32,
        first: Box<Tree>,
        second: Box<Tree>,
    },
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum Axis {
    Rows,
    Columns,
}
impl Tree {
    pub fn first(&self) -> Id {
        match self {
            Self::Leaf(p) => p.id,
            Self::Split { first, .. } => first.first(),
        }
    }
    pub fn leaves(&self) -> Vec<&Pane> {
        let mut out = vec![];
        self.collect(&mut out);
        out
    }
    fn collect<'a>(&'a self, out: &mut Vec<&'a Pane>) {
        match self {
            Self::Leaf(p) => out.push(p),
            Self::Split { first, second, .. } => {
                first.collect(out);
                second.collect(out)
            }
        }
    }
    pub fn contains(&self, id: Id) -> bool {
        self.pane(id).is_some()
    }
    fn pane(&self, id: Id) -> Option<&Pane> {
        match self {
            Self::Leaf(p) => (p.id == id).then_some(p),
            Self::Split { first, second, .. } => first.pane(id).or_else(|| second.pane(id)),
        }
    }
    pub fn pane_mut(&mut self, id: Id) -> Option<&mut Pane> {
        match self {
            Self::Leaf(p) => (p.id == id).then_some(p),
            Self::Split { first, second, .. } => first.pane_mut(id).or_else(|| second.pane_mut(id)),
        }
    }
    fn split(&mut self, id: Id, axis: Axis, new: Id) {
        match self {
            Self::Leaf(p) if p.id == id => {
                *self = Self::Split {
                    axis,
                    ratio: 0.5,
                    first: Box::new(self.clone()),
                    second: Box::new(Self::Leaf(Pane {
                        id: new,
                        agent: None,
                        content: None,
                        browser_profile: None,
                        cwd: None,
                    })),
                }
            }
            Self::Split { first, second, .. } => {
                if first.contains(id) {
                    first.split(id, axis, new)
                } else {
                    second.split(id, axis, new)
                }
            }
            _ => {}
        }
    }
    fn remove(&mut self, id: Id) {
        if let Self::Split { first, second, .. } = self {
            if matches!(**first,Self::Leaf(ref p) if p.id==id) {
                *self = *second.clone()
            } else if matches!(**second,Self::Leaf(ref p) if p.id==id) {
                *self = *first.clone()
            } else if first.contains(id) {
                first.remove(id)
            } else {
                second.remove(id)
            }
        }
    }
    fn divider(&mut self, path: &[bool], value: f32) -> Result<(), String> {
        let Self::Split {
            first,
            second,
            ratio,
            ..
        } = self
        else {
            return Err("Split no longer exists".into());
        };
        if let Some((&right, tail)) = path.split_first() {
            (if right { second } else { first }).divider(tail, value)
        } else {
            *ratio = value.clamp(0.1, 0.9);
            Ok(())
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Card {
    pub id: Id,
    pub title: String,
    pub width: f32,
    pub tree: Tree,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Project {
    pub id: Id,
    pub name: String,
    pub root: String,
    pub color: usize,
    pub cards: Vec<Card>,
    pub quick: Option<Id>,
    pub selected: Id,
}
impl Project {
    pub fn card(&self, id: Id) -> Option<&Card> {
        self.cards.iter().find(|c| c.tree.contains(id))
    }
    pub fn panes(&self) -> impl Iterator<Item = &Pane> {
        self.cards.iter().flat_map(|c| c.tree.leaves())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default)]
    pub preferences: Box<Preferences>,
    pub profiles: Vec<String>,
    pub font: u16,
    pub light: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Cursor {
    #[default]
    Block,
    Bar,
    Underline,
}

/// Swift Cormac theme interchange. Retain unrecognized tokens on export.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ThemeFile {
    #[serde(rename = "formatVersion")]
    pub version: u32,
    pub name: String,
    pub colors: BTreeMap<String, String>,
    #[serde(default)]
    pub numbers: BTreeMap<String, f32>,
}
impl ThemeFile {
    pub fn valid(&self) -> bool {
        self.version == 1
            && !self.name.trim().is_empty()
            && self.name.len() <= 128
            && !self.colors.is_empty()
            && self.colors.len() <= 512
            && self.numbers.len() <= 512
            && self.colors.iter().all(|(k, v)| {
                k.len() <= 128
                    && v.strip_prefix('#').is_some_and(|s| {
                        matches!(s.len(), 6 | 8) && s.bytes().all(|c| c.is_ascii_hexdigit())
                    })
            })
            && self
                .numbers
                .iter()
                .all(|(k, n)| k.len() <= 128 && n.is_finite())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preferences {
    pub card_width: u16,
    pub quick_height: u16,
    pub vim: bool,
    pub skip_confirm: bool,
    pub cursor: Cursor,
    pub blink: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_agent: Option<String>,
    pub agents: BTreeMap<String, AgentDefaults>,
    pub bindings: BTreeMap<String, String>,
    pub theme: Option<ThemeFile>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            card_width: 640,
            quick_height: 32,
            vim: false,
            skip_confirm: false,
            cursor: Cursor::Block,
            blink: true,
            active_agent: None,
            agents: BTreeMap::new(),
            bindings: BTreeMap::new(),
            theme: None,
        }
    }
}
impl Preferences {
    fn valid(&self) -> bool {
        (320..=2560).contains(&self.card_width)
            && (15..=70).contains(&self.quick_height)
            && self
                .active_agent
                .as_ref()
                .is_none_or(|key| key.len() <= 4096)
            && self.agents.len() <= 256
            && self.agents.iter().all(|(k, p)| {
                k.len() <= 4096
                    && p.website.as_ref().is_none_or(|url| url.len() <= 4096)
                    && [&p.name, &p.mode, &p.model, &p.effort]
                        .iter()
                        .all(|v| v.len() <= 512)
            })
            && self.bindings.len() <= 128
            && self
                .bindings
                .iter()
                .all(|(k, v)| k.len() <= 64 && v.len() <= 32)
            && self.theme.as_ref().is_none_or(ThemeFile::valid)
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            preferences: Box::default(),
            profiles: vec![
                "codex-acp".into(),
                "claude-agent-acp".into(),
                "opencode acp".into(),
            ],
            font: 15,
            light: false,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Workspace {
    pub version: u32,
    pub revision: u64,
    pub next: Id,
    pub projects: Vec<Project>,
    pub selected: Id,
    pub settings: Settings,
    #[serde(default)]
    pub recent: Vec<String>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            version: VERSION,
            revision: 0,
            next: 1,
            projects: vec![],
            selected: 0,
            settings: Settings::default(),
            recent: Vec::new(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Edit {
    Project(String),
    ClearRecent,
    Rename(Id, String),
    Color(Id, usize),
    MoveProject(Id, i32),
    CloseProject(Id),
    Card {
        project: Id,
        after: Option<Id>,
        agent: Option<Agent>,
    },
    Open {
        project: Id,
        after: Option<Id>,
        content: PaneContent,
    },
    TerminalAt {
        project: Id,
        after: Option<Id>,
        cwd: String,
    },
    Quick(Id),
    Split(Id, Axis),
    BrowserProfile(Id, Option<String>),
    ClosePane(Id),
    CloseCard(Id),
    Move(Id, i32),
    Width(Id, f32),
    Divider(Id, Vec<bool>, f32),
    Settings(Settings),
}
fn shift<T>(list: &mut [T], index: usize, by: i32) {
    let dest = index.saturating_add_signed(by as isize).min(list.len() - 1);
    if dest > index {
        list[index..=dest].rotate_left(1)
    }
    if dest < index {
        list[dest..=index].rotate_right(1)
    }
}
impl Workspace {
    pub fn project(&self, id: Id) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }
    pub fn parent(&self, id: Id) -> Option<&Project> {
        self.projects
            .iter()
            .find(|p| p.quick == Some(id) || p.card(id).is_some())
    }
    pub fn pane(&self, id: Id) -> Option<&Pane> {
        self.projects
            .iter()
            .flat_map(|p| &p.cards)
            .find_map(|c| c.tree.pane(id))
    }
    pub fn check_browser_profile(&self, id: Id, name: &str) -> Result<(), String> {
        if !browser::valid_profile(name) {
            return Err("Use 1–32 lowercase letters, digits, - or _ for the Host profile".into());
        }
        if name != "temporary"
            && self
                .projects
                .iter()
                .flat_map(|p| p.panes())
                .any(|p| p.id != id && p.browser_profile.as_deref() == Some(name))
        {
            return Err("That profile is already assigned to another browser pane".into());
        }
        Ok(())
    }
    /// Navigation changes the content of a pane without invalidating layout edits.
    pub fn navigate(&mut self, id: Id, to: PaneContent) -> Result<(), String> {
        to.validate()?;
        let card = self
            .projects
            .iter_mut()
            .flat_map(|p| &mut p.cards)
            .find(|c| c.tree.contains(id))
            .ok_or("Pane closed")?;
        let current = card
            .tree
            .pane_mut(id)
            .and_then(|p| p.content.as_mut())
            .ok_or("Wrong pane type")?;
        if std::mem::discriminant(current) != std::mem::discriminant(&to) {
            return Err("Wrong pane type".into());
        }
        card.title = to.title();
        *current = to;
        Ok(())
    }
    pub fn pane_mut(&mut self, id: Id) -> Option<&mut Pane> {
        self.projects
            .iter_mut()
            .flat_map(|p| &mut p.cards)
            .find_map(|c| c.tree.pane_mut(id))
    }
    pub fn valid(&self) -> bool {
        let mut profiles = HashSet::new();
        let mut ids = HashSet::new();
        let mut add = |id| id != 0 && id < self.next && ids.insert(id);
        self.version == VERSION
            && self.settings.preferences.valid()
            && self.recent.len() <= 8
            && self.next < u64::MAX - 4
            && (self.projects.is_empty() || self.project(self.selected).is_some())
            && self.projects.iter().all(|p| {
                add(p.id)
                    && p.quick.is_none_or(&mut add)
                    && (p.cards.is_empty() || p.card(p.selected).is_some())
                    && p.cards.iter().all(|c| {
                        let leaves = c.tree.leaves();
                        add(c.id)
                            && leaves.iter().all(|l| {
                                add(l.id)
                                    && l.browser_profile.as_deref().is_none_or(|name| {
                                        matches!(l.content, Some(PaneContent::Browser(_)))
                                            && browser::valid_profile(name)
                                            && (name == "temporary" || profiles.insert(name))
                                    })
                                    && match (&l.content, &l.agent, &l.cwd) {
                                        (Some(doc), None, None) => doc.validate().is_ok(),
                                        (None, None, Some(path)) => absolute_location(path),
                                        (None, _, None) => true,
                                        _ => false,
                                    }
                            })
                            && leaves
                                .iter()
                                .filter(|l| l.agent.is_some() || l.content.is_some())
                                .count()
                                <= 1
                    })
            })
    }
    pub fn remember(&mut self, project: Id, pane: Id) {
        if let Some(p) = self.projects.iter_mut().find(|p| p.id == project) {
            self.selected = project;
            if p.card(pane).is_some() {
                p.selected = pane;
            }
        }
    }
    /// Mutate a candidate snapshot. The host commits it only after resource creation succeeds.
    pub fn edit(&mut self, e: Edit) -> Result<Option<Id>, String> {
        use Edit::*;
        let missing = "The target no longer exists";
        let new = self.next;
        let mut focus = None;
        match e {
            BrowserProfile(id, profile) => {
                if let Some(name) = profile.as_deref() {
                    self.check_browser_profile(id, name)?;
                }
                let pane = self.pane_mut(id).ok_or(missing)?;
                if !matches!(pane.content, Some(PaneContent::Browser(_))) {
                    return Err("Select a web pane".into());
                }
                pane.browser_profile = profile;
            }
            ClearRecent => self.recent.clear(),
            Project(root) => {
                self.recent.retain(|p| p != &root);
                self.recent.insert(0, root.clone());
                self.recent.truncate(8);
                let name = root
                    .trim_end_matches(['/', '\\'])
                    .rsplit(['/', '\\'])
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Home")
                    .to_string();
                self.projects.push(crate::Project {
                    id: new,
                    name,
                    root,
                    color: self.projects.len() % 6,
                    cards: vec![],
                    selected: 0,
                    quick: None,
                });
                self.next += 1;
                return self.edit(Card {
                    project: new,
                    after: None,
                    agent: self
                        .settings
                        .active_profile()
                        .map(|key| self.settings.agent(key.to_owned())),
                });
            }
            Settings(mut s) => {
                if !s.preferences.valid() {
                    return Err("Invalid workspace preferences".into());
                }
                s.font = s.font.clamp(10, 32);
                s.profiles.retain(|p| !p.trim().is_empty());
                if s.preferences
                    .active_agent
                    .as_ref()
                    .is_some_and(|key| !s.profiles.contains(key))
                {
                    s.preferences.active_agent = None;
                }
                self.settings = s;
            }
            Rename(id, _)
            | Color(id, _)
            | MoveProject(id, _)
            | CloseProject(id)
            | Quick(id)
            | Open { project: id, .. }
            | TerminalAt { project: id, .. }
            | Card { project: id, .. } => {
                let index = self
                    .projects
                    .iter()
                    .position(|p| p.id == id)
                    .ok_or(missing)?;
                let p = &mut self.projects[index];
                match e {
                    Rename(_, title) => {
                        if title.trim().is_empty() {
                            return Err("Enter a name".into());
                        }
                        p.name = title
                    }
                    Color(_, color) => p.color = color % 6,
                    MoveProject(_, by) => shift(&mut self.projects, index, by),
                    CloseProject(_) => {
                        self.projects.remove(index);
                        if self.selected == id {
                            self.selected = self.projects.first().map_or(0, |p| p.id)
                        }
                    }
                    Quick(_) => {
                        if p.quick.is_none() {
                            self.next += 1;
                            p.quick = Some(new)
                        }
                        focus = p.quick
                    }
                    Card { after, .. } | Open { after, .. } | TerminalAt { after, .. } => {
                        let (agent, content, cwd) = match e {
                            Card { agent, .. } => (agent, None, None),
                            Open { content, .. } => {
                                content.validate()?;
                                (None, Some(content), None)
                            }
                            TerminalAt { cwd, .. } => {
                                if !absolute_location(&cwd) {
                                    return Err("Choose an absolute folder path".into());
                                }
                                (None, None, Some(cwd))
                            }
                            _ => unreachable!(),
                        };
                        let at = match after {
                            Some(key) => {
                                p.cards.iter().position(|c| c.id == key).ok_or(missing)? + 1
                            }
                            None => p.cards.len(),
                        };
                        let title = if let Some(content) = &content {
                            content.title()
                        } else {
                            agent
                                .as_ref()
                                .and_then(|a| {
                                    let label = self.settings.profile_name(&a.launch);
                                    if label != a.launch {
                                        Some(label)
                                    } else {
                                        label.split_whitespace().next()
                                    }
                                })
                                .and_then(|s| s.rsplit(['/', '\\']).next())
                                .unwrap_or("Terminal")
                                .to_string()
                        };
                        p.cards.insert(
                            at,
                            crate::Card {
                                id: new,
                                title,
                                width: if let Some(content) = &content {
                                    content.width()
                                } else if agent.is_some() {
                                    760.
                                } else {
                                    self.settings.preferences.card_width as f32
                                },
                                tree: Tree::Leaf(Pane {
                                    id: new + 1,
                                    agent,
                                    content,
                                    browser_profile: None,
                                    cwd,
                                }),
                            },
                        );
                        self.next += 2;
                        focus = Some(new + 1)
                    }
                    _ => unreachable!(),
                }
            }
            Split(id, _)
            | ClosePane(id)
            | CloseCard(id)
            | Move(id, _)
            | Width(id, _)
            | Divider(id, _, _) => {
                let p = self
                    .projects
                    .iter_mut()
                    .find(|p| p.card(id).is_some())
                    .ok_or(missing)?;
                let i = p.cards.iter().position(|c| c.tree.contains(id)).unwrap();
                let c = &mut p.cards[i];
                match e {
                    Split(_, axis) => {
                        if c.tree.leaves().len() >= 48 {
                            return Err("Too many panes".into());
                        }
                        c.tree.split(id, axis, new);
                        self.next += 1;
                        focus = Some(new)
                    }
                    ClosePane(_) if !matches!(c.tree, Tree::Leaf(_)) => {
                        c.tree.remove(id);
                        if c.tree
                            .leaves()
                            .iter()
                            .all(|p| p.agent.is_none() && p.content.is_none())
                        {
                            c.title = "Terminal".into();
                        }
                        focus = Some(c.tree.first())
                    }
                    ClosePane(_) => return Err("Use Close Card for the last pane".into()),
                    CloseCard(_) => {
                        p.cards.remove(i);
                        focus = p
                            .cards
                            .get(i)
                            .or_else(|| p.cards.last())
                            .map(|c| c.tree.first());
                        if focus.is_none() {
                            p.selected = 0
                        }
                    }
                    Move(_, by) => shift(&mut p.cards, i, by),
                    Width(_, w) => c.width = w.clamp(320., 2560.),
                    Divider(_, path, r) => c.tree.divider(&path, r)?,
                    _ => unreachable!(),
                }
            }
        }
        if let Some(id) = focus
            && let Some(p) = self.parent(id)
        {
            self.remember(p.id, id)
        }
        self.revision += 1;
        Ok(focus)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Line {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<Box<Tool>>,
    pub label: String,
    pub text: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Permission {
    pub id: Id,
    pub title: String,
    pub choices: Vec<(String, String)>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Chat {
    pub status: String,
    pub busy: bool,
    pub ready: bool,
    pub attention: bool,
    pub lines: Vec<Line>,
    pub permission: Option<Permission>,
    #[serde(default)]
    pub efforts: Vec<(String, String)>,
    pub models: Vec<(String, String)>,
    pub images: bool,
    pub modes: Vec<(String, String)>,
    pub mode: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Snapshot {
    /// Negotiated on the initial snapshot so older v3 hosts keep working.
    #[serde(default)]
    pub heartbeat: bool,
    pub workspace: Workspace,
    pub chats: BTreeMap<Id, Chat>,
    pub errors: BTreeMap<Id, String>,
    pub indexing: String,
    pub activity: Vec<(Id, String)>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Filter {
    pub query: String,
    pub project: String,
    pub provider: String,
    pub since: String,
    pub page: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Hit {
    pub key: String,
    pub source: String,
    pub date: String,
    pub folder: String,
    pub snippet: String,
    pub session: String,
    pub launch: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Command {
    Change { revision: u64, edit: Edit },
    Remember(Id, Id),
    Prompt(Id, String, Vec<String>),
    Cancel(Id),
    Approve(Id, Id, String),
    Model(Id, String),
    Mode(Id, String),
    Effort(Id, String),
    RestartAgent { pane: Id, fresh: bool },
    Registry,
    InstallAgent { id: String, version: String },
    ProbeAgent(String),
    DiscoverAgent(String),
    Navigate(Id, PaneContent),
    List(Id),
    Image(Id),
    PdfPage(Id, usize),
    FindFiles(Id, String),
    Retry(Id),
    Read(Id),
    Search(Filter),
    Transcript(String),
    History(Id),
    Snapshot,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub version: u32,
    pub id: Id,
    pub command: Command,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentChoices {
    pub profile: String,
    pub model: String,
    pub models: Vec<(String, String)>,
    pub efforts: Vec<(String, String)>,
}
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Reply {
    pub id: Id,
    pub error: Option<String>,
    pub focus: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<Vec<RegistryEntry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<AgentChoices>,
    pub hits: Option<Vec<Hit>>,
    pub transcript: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImagePreview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listing: Option<DirectoryListing>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_image: bool,
    pub bytes: u64,
    pub modified: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryListing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<FileEntry>,
    pub truncated: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagePreview {
    #[serde(with = "pixels")]
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub original_width: u32,
    pub original_height: u32,
    pub bytes: u64,
    pub format: String,
    pub previous: Option<String>,
    pub next: Option<String>,
    pub position: usize,
    pub total: usize,
}
mod pixels {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(bytes))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        STANDARD
            .decode(String::deserialize(d)?)
            .map_err(serde::de::Error::custom)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum TerminalOp {
    Input(Vec<u8>),
    Resize(u16, u16),
    Output(Vec<u8>),
    /// Replace the emulator at the PTY's dimensions before applying live bytes.
    Restore(u16, u16, Vec<u8>),
}
pub const PAGE: usize = 25;
/// Terminal packets are binary to keep keystrokes and output out of JSON.
#[derive(Clone, Debug, PartialEq)]
pub struct TerminalFrame {
    pub pane: Id,
    pub sequence: u64,
    pub op: TerminalOp,
}
impl TerminalFrame {
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.push(match &self.op {
            TerminalOp::Output(_) => 0,
            TerminalOp::Input(_) => 1,
            TerminalOp::Resize(..) => 2,
            TerminalOp::Restore(..) => 3,
        });
        bytes.extend(self.pane.to_be_bytes());
        bytes.extend(self.sequence.to_be_bytes());
        match &self.op {
            TerminalOp::Input(data) | TerminalOp::Output(data) => bytes.extend_from_slice(data),
            TerminalOp::Resize(w, h) | TerminalOp::Restore(w, h, _) => {
                bytes.extend(w.to_be_bytes());
                bytes.extend(h.to_be_bytes());
                if let TerminalOp::Restore(_, _, data) = &self.op {
                    bytes.extend_from_slice(data);
                }
            }
        }
        bytes
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let pane = u64::from_be_bytes(bytes.get(1..9)?.try_into().ok()?);
        let sequence = u64::from_be_bytes(bytes.get(9..17)?.try_into().ok()?);
        let data = &bytes[17..];
        let op = match bytes[0] {
            0 => TerminalOp::Output(data.to_vec()),
            3 if data.len() >= 4 => {
                let w = u16::from_be_bytes([data[0], data[1]]);
                let h = u16::from_be_bytes([data[2], data[3]]);
                if !(2..=512).contains(&w) || !(1..=256).contains(&h) {
                    return None;
                }
                TerminalOp::Restore(w, h, data[4..].to_vec())
            }
            1 if data.len() <= 65536 => TerminalOp::Input(data.to_vec()),
            2 if data.len() == 4 => TerminalOp::Resize(
                u16::from_be_bytes([data[0], data[1]]),
                u16::from_be_bytes([data[2], data[3]]),
            ),
            _ => return None,
        };
        Some(Self { pane, sequence, op })
    }
}
/// Local controls are deliberately absent from the serializable workspace protocol.
#[derive(Clone, Default, PartialEq)]
pub struct Devices {
    pub enabled: bool,
    pub online: bool,
    pub status: String,
    pub client_url: String,
    pub invite: Option<String>,
    pub seconds: u64,
    pub pending: Option<Approval>,
    pub trusted: Vec<TrustedDevice>,
}
#[derive(Clone, PartialEq)]
pub struct Approval {
    pub request: String,
    pub name: String,
    pub code: String,
}
#[derive(Clone, PartialEq)]
pub struct TrustedDevice {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub temporary: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairingDecision {
    Deny,
    Once,
    Remember,
}
#[derive(Clone, Debug)]
pub enum DeviceAction {
    Enable,
    Disable,
    Invite,
    Cancel,
    Decide(String, PairingDecision),
    Revoke(String),
    SetUrl(String),
}

/// Only native client implementations can control the listener. These are never wire commands.
pub trait WebAccess: Send + Sync {
    fn running(&self) -> bool;
    fn link(&mut self) -> Result<String, String>;
    fn stop(&mut self);
    fn devices(&self) -> Devices;
    fn device_action(&mut self, action: DeviceAction) -> Result<(), String>;
}
/// Transient browser state reported to the same-user CLI.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DesktopPage {
    pub title: String,
    pub loading: bool,
    pub back: bool,
    pub forward: bool,
}

/// Native and remote clients implement this interface without platform dependencies in core.
pub trait Client: Send + Sync + 'static {
    fn desktop_browser(&mut self, _pane: Id) -> Option<Box<dyn browser::Channel>> {
        None
    }
    type Shell;
    fn web_access(&mut self) -> Option<&mut dyn WebAccess> {
        None
    }
    fn desktop_pages(&mut self, _pages: std::collections::HashMap<Id, DesktopPage>) {}
    fn desktop_focus(&mut self) -> Option<Id> {
        None
    }
    fn snapshot(&mut self) -> Option<Snapshot>;
    fn send(&mut self, request: Request) -> Result<(), String>;
    fn reply(&mut self) -> Option<Reply>;
    fn shell(&mut self, id: Id) -> Option<Self::Shell>;
    fn save_output(&self, _id: Id, _text: String) {}
    fn history(&self, _id: Id) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_projects_use_active_agent_defaults_and_leave_old_panes_alone() {
        let mut w = Workspace::default();
        let first = w.edit(Edit::Project("/first".into())).unwrap().unwrap();
        assert_eq!(
            w.pane(first).unwrap().agent.as_ref().unwrap().launch,
            "codex-acp"
        );
        let mut s = w.settings.clone();
        let key = s.profiles[1].clone();
        s.preferences.active_agent = Some(key.clone());
        s.preferences.agents.entry(key.clone()).or_default().model = "test".into();
        w.edit(Edit::Settings(s.clone())).unwrap();
        let next = w.edit(Edit::Project("/next".into())).unwrap().unwrap();
        assert_eq!(w.pane(next).unwrap().agent.as_ref().unwrap().model, "test");
        assert_eq!(w.pane(next).unwrap().agent.as_ref().unwrap().launch, key);
        s.profiles.clear();
        w.edit(Edit::Settings(s)).unwrap();
        let last = w.edit(Edit::Project("/last".into())).unwrap().unwrap();
        assert!(w.pane(last).unwrap().agent.is_none());
        assert_eq!(
            w.pane(first).unwrap().agent.as_ref().unwrap().launch,
            "codex-acp"
        );
    }

    #[test]
    fn recent_and_tab_order_are_independent() {
        let mut w = Workspace::default();
        for n in 0..10 {
            w.edit(Edit::Project(format!("/demo/{n}"))).unwrap();
        }
        let first = w.projects[0].id;
        w.edit(Edit::MoveProject(first, 3)).unwrap();
        assert_eq!(
            w.projects
                .iter()
                .take(4)
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["1", "2", "3", "0"]
        );
        w.edit(Edit::MoveProject(first, -9)).unwrap();
        assert_eq!(w.projects[0].id, first);
        w.edit(Edit::Project("/demo/5".into())).unwrap();
        assert_eq!(w.recent.len(), 8);
        assert_eq!(w.recent[0], "/demo/5");
        assert_eq!(w.recent[1], "/demo/9");
        assert_eq!(
            w.recent.iter().filter(|s| s.as_str() == "/demo/5").count(),
            1
        );
        w.edit(Edit::ClearRecent).unwrap();
        assert!(w.recent.is_empty());
        assert_eq!(w.projects.len(), 11);
    }

    #[test]
    fn old_workspaces_get_defaults_and_only_valid_settings_are_saved() {
        let mut json = serde_json::to_value(Workspace::default()).unwrap();
        json.as_object_mut().unwrap().remove("recent");
        json["settings"]
            .as_object_mut()
            .unwrap()
            .remove("preferences");
        let mut w: Workspace = serde_json::from_value(json).unwrap();
        assert_eq!(w, Workspace::default());
        let mut settings = w.settings.clone();
        settings.preferences.quick_height = 99;
        assert!(w.edit(Edit::Settings(settings)).is_err());
        assert_eq!(w.settings, Settings::default());
        let mut settings = w.settings.clone();
        settings.preferences.card_width = 840;
        settings.preferences.vim = true;
        settings
            .preferences
            .bindings
            .insert("Minimap".into(), "⌘B".into());
        w.edit(Edit::Settings(settings)).unwrap();
        w.edit(Edit::Project("/demo".into())).unwrap();
        let terminal = w
            .edit(Edit::Card {
                project: w.selected,
                after: None,
                agent: None,
            })
            .unwrap()
            .unwrap();
        assert_eq!(
            w.project(w.selected).unwrap().card(terminal).unwrap().width,
            840.
        );
        assert_eq!(
            serde_json::from_slice::<Workspace>(&serde_json::to_vec(&w).unwrap()).unwrap(),
            w
        );
    }

    #[test]
    fn host_profiles_are_opt_in_and_exclusive_across_the_workspace() {
        let mut w = Workspace::default();
        w.edit(Edit::Project("/test".into())).unwrap();
        let mut open = || {
            w.edit(Edit::Open {
                project: 1,
                after: None,
                content: PaneContent::Browser(String::new()),
            })
            .unwrap()
            .unwrap()
        };
        let first = open();
        let second = open();
        let legacy = serde_json::to_string(&w).unwrap();
        assert!(!legacy.contains("browser_profile"));
        assert_eq!(serde_json::from_str::<Workspace>(&legacy).unwrap(), w);
        for bad in [
            "",
            "auto",
            ".",
            "../work",
            "a/b",
            "a b",
            "WORK",
            "123456789012345678901234567890123",
        ] {
            assert!(
                w.edit(Edit::BrowserProfile(first, Some(bad.into())))
                    .is_err()
            );
        }
        let set = |id, name: &str| Edit::BrowserProfile(id, Some(name.into()));
        assert!(w.edit(set(3, "name")).is_err());
        w.edit(set(first, "work-1")).unwrap();
        assert!(w.edit(set(second, "work-1")).is_err());
        assert!(w.valid());
        let mut damaged = w.clone();
        damaged.pane_mut(second).unwrap().browser_profile = Some("work-1".into());
        assert!(!damaged.valid());
        w.edit(set(first, "temporary")).unwrap();
        w.edit(set(second, "temporary")).unwrap();
        assert!(w.valid());
        w.edit(Edit::BrowserProfile(first, None)).unwrap();
        w.edit(set(second, "work-1")).unwrap();
        assert!(w.valid());
    }
    #[test]
    fn only_validated_web_urls_can_reach_a_host_browser() {
        for input in [
            "",
            "file:///etc/hosts",
            "javascript:void(0)",
            "http://user:pass@localhost/",
            "data:text/html,hi",
            "chrome://settings",
            "http://host/\nother",
        ] {
            assert!(web_address(input).is_none());
        }
        let url = browser_address("localhost:3000/demo?q=hello world").unwrap();
        assert_eq!(web_address(url.as_str()), Some(url));
    }

    #[test]
    fn terminal_frames_round_trip_and_reject_invalid_packets() {
        let frame = |op| TerminalFrame {
            pane: 0x1234,
            sequence: u64::MAX,
            op,
        };
        for op in [
            TerminalOp::Input(vec![0xff; 65536]),
            TerminalOp::Output(vec![0; 256 * 1024]),
            TerminalOp::Resize(512, 38),
            TerminalOp::Restore(80, 24, vec![0, 255, 42]),
        ] {
            let packet = frame(op);
            assert_eq!(TerminalFrame::decode(&packet.encode()), Some(packet));
        }
        let mut resize = frame(TerminalOp::Resize(80, 24)).encode();
        for len in 0..resize.len() {
            assert!(TerminalFrame::decode(&resize[..len]).is_none());
        }
        resize[0] = 255;
        assert!(TerminalFrame::decode(&resize).is_none());
        let oversized = frame(TerminalOp::Input(vec![0; 65537]));
        assert!(TerminalFrame::decode(&oversized.encode()).is_none());
    }

    #[test]
    fn documents_survive_navigation_and_splits() {
        let old: Pane = serde_json::from_str(r#"{"id":3,"agent":null}"#).unwrap();
        assert_eq!((old.content, old.cwd), (None, None));
        let mut w = Workspace::default();
        w.edit(Edit::Project("/tmp".into())).unwrap();
        let image = w
            .edit(Edit::Open {
                project: 1,
                after: None,
                content: PaneContent::Image(String::new()),
            })
            .unwrap()
            .unwrap();
        let revision = w.revision;
        assert!(
            w.navigate(image, PaneContent::Browser("https://example.com".into()))
                .is_err()
        );
        w.navigate(image, PaneContent::Image("/tmp/Artwork.HEIC".into()))
            .unwrap();
        assert_eq!(w.revision, revision);
        assert!(is_image_path("/tmp/Artwork.HEIC"));
        assert_eq!(
            w.parent(image).unwrap().card(image).unwrap().title,
            "Artwork.HEIC"
        );
        let term = w.edit(Edit::Split(image, Axis::Columns)).unwrap().unwrap();
        assert!(w.pane(term).unwrap().content.is_none());
        assert!(w.valid());
        assert_eq!(
            serde_json::from_slice::<Workspace>(&serde_json::to_vec(&w).unwrap()).unwrap(),
            w
        );
        w.edit(Edit::ClosePane(image)).unwrap();
        assert_eq!(
            w.parent(term).unwrap().card(term).unwrap().title,
            "Terminal"
        );
        assert!(w.valid());
    }

    #[test]
    fn split_close_restore() {
        let mut w = Workspace::default();
        w.edit(Edit::Project("/tmp".into())).unwrap();
        let a = w
            .edit(Edit::Card {
                project: 1,
                after: None,
                agent: Some(Agent {
                    launch: "test".into(),
                    session: None,
                    model: String::new(),
                    mode: String::new(),
                    effort: String::new(),
                }),
            })
            .unwrap()
            .unwrap();
        let t = w.edit(Edit::Split(a, Axis::Rows)).unwrap().unwrap();
        let b = w.edit(Edit::Split(t, Axis::Columns)).unwrap().unwrap();
        w.edit(Edit::Divider(t, vec![true], 0.3)).unwrap();
        w.edit(Edit::ClosePane(a)).unwrap();
        assert_eq!(
            w.parent(b)
                .unwrap()
                .card(t)
                .unwrap()
                .tree
                .leaves()
                .iter()
                .map(|l| l.id)
                .collect::<Vec<_>>(),
            [t, b]
        );
        assert!(w.valid());
        assert_eq!(
            serde_json::from_slice::<Workspace>(&serde_json::to_vec(&w).unwrap()).unwrap(),
            w
        );
        w.version += 1;
        assert!(!w.valid());
    }
}

#[test]
fn host_paths_round_trip_across_viewers() {
    for s in [
        r"C:\Users\demo",
        r"\\?\C:\Users\demo",
        "D:/demo",
        r"\\machine\share\demo",
        r"\\?\UNC\machine\share\demo",
        "/home/demo",
    ] {
        assert!(absolute_location(s));
        let mut w = Workspace::default();
        w.edit(Edit::Project(s.into())).unwrap();
        assert_eq!(w.projects[0].name, "demo");
        assert!(PaneContent::Files(s.into()).validate().is_ok());
    }
    for s in [
        "relative",
        "C:relative",
        r"\rooted",
        r"\\machine",
        r"UNC\machine\share",
        r"\\?\relative",
        r"\\.\pipe\demo",
        "/bad\0path",
    ] {
        assert!(!absolute_location(s));
    }
}
