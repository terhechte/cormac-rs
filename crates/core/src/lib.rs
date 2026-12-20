//! Serializable workspace and the protocol shared by native and web clients.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub type Id = u64;
pub const VERSION: u32 = 1;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Agent {
    pub launch: String,
    pub session: Option<String>,
    pub model: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Pane {
    pub id: Id,
    pub agent: Option<Agent>,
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
        match self {
            Self::Leaf(p) => p.id == id,
            Self::Split { first, second, .. } => first.contains(id) || second.contains(id),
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
    pub profiles: Vec<String>,
    pub font: u16,
    pub light: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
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
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Edit {
    Project(String),
    Rename(Id, String),
    Color(Id, usize),
    MoveProject(Id, i32),
    CloseProject(Id),
    Card {
        project: Id,
        after: Option<Id>,
        agent: Option<Agent>,
    },
    Quick(Id),
    Split(Id, Axis),
    ClosePane(Id),
    CloseCard(Id),
    Move(Id, i32),
    Width(Id, f32),
    Divider(Id, Vec<bool>, f32),
    Settings(Settings),
}
fn shift<T>(list: &mut [T], index: usize, by: i32) {
    list.swap(
        index,
        index.saturating_add_signed(by as isize).min(list.len() - 1),
    )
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
    pub fn pane_mut(&mut self, id: Id) -> Option<&mut Pane> {
        self.projects
            .iter_mut()
            .flat_map(|p| &mut p.cards)
            .find_map(|c| c.tree.pane_mut(id))
    }
    pub fn valid(&self) -> bool {
        let mut ids = HashSet::new();
        let mut add = |id| id != 0 && id < self.next && ids.insert(id);
        self.version == VERSION
            && self.next < u64::MAX - 4
            && (self.projects.is_empty() || self.project(self.selected).is_some())
            && self.projects.iter().all(|p| {
                add(p.id)
                    && p.quick.is_none_or(&mut add)
                    && (p.cards.is_empty() || p.card(p.selected).is_some())
                    && p.cards.iter().all(|c| {
                        add(c.id)
                            && c.tree.leaves().iter().all(|l| add(l.id))
                            && c.tree.leaves().iter().filter(|l| l.agent.is_some()).count() <= 1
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
            Project(root) => {
                let name = root
                    .trim_end_matches('/')
                    .rsplit('/')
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
                    agent: None,
                });
            }
            Settings(mut s) => {
                s.font = s.font.clamp(10, 32);
                s.profiles.retain(|p| !p.trim().is_empty());
                self.settings = s;
            }
            Rename(id, _)
            | Color(id, _)
            | MoveProject(id, _)
            | CloseProject(id)
            | Quick(id)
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
                    Card { after, agent, .. } => {
                        let at = match after {
                            Some(key) => {
                                p.cards.iter().position(|c| c.id == key).ok_or(missing)? + 1
                            }
                            None => p.cards.len(),
                        };
                        let title = agent
                            .as_ref()
                            .and_then(|a| a.launch.split_whitespace().next())
                            .and_then(|s| s.rsplit('/').next())
                            .unwrap_or("Terminal")
                            .to_string();
                        p.cards.insert(
                            at,
                            crate::Card {
                                id: new,
                                title,
                                width: if agent.is_some() { 760. } else { 640. },
                                tree: Tree::Leaf(Pane { id: new + 1, agent }),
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
    pub models: Vec<(String, String)>,
    pub images: bool,
    pub modes: Vec<(String, String)>,
    pub mode: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Snapshot {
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
    Retry(Id),
    Read(Id),
    Search(Filter),
    Transcript(String),
    Snapshot,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub version: u32,
    pub id: Id,
    pub command: Command,
}
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Reply {
    pub id: Id,
    pub error: Option<String>,
    pub focus: Option<Id>,
    pub hits: Option<Vec<Hit>>,
    pub transcript: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum TerminalOp {
    Input(Vec<u8>),
    Resize(u16, u16),
    Output(Vec<u8>),
}
pub const PAGE: usize = 25;
/// Native and fixture clients implement this interface without platform dependencies in core.
pub trait Client: Send + Sync + 'static {
    type Shell;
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
