//! File list state belongs to this client. Only the current folder lives on the host.
mod draw;
use super::*;
use cormac_core::{DirectoryListing, FileEntry};
pub(super) use draw::size;
use std::collections::{BTreeSet, HashSet};

const ROW: f32 = 28.;
const TOOLBAR: f32 = 40.;
const BREADCRUMBS: f32 = 30.;
const HEADER: f32 = 26.;
const FOOTER: f32 = 30.;
const TOP: f32 = TOOLBAR + BREADCRUMBS + HEADER;

#[derive(Default)]
pub(super) struct State(HashMap<Id, Browser>);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Sort {
    #[default]
    Name,
    Size,
    Modified,
}

#[derive(Clone)]
enum Target {
    Back,
    Forward,
    Up,
    Folder(String),
    Reload,
    Terminal,
    ShowHidden,
    Search,
    Clear,
    Sort(Sort),
    Row(usize),
    Open,
    Copy,
    Preview,
    #[cfg(not(target_arch = "wasm32"))]
    Reveal,
    Scroll(f32),
}

#[derive(Default)]
struct Browser {
    path: String,
    listing: Option<DirectoryListing>,
    pending: Option<Id>,
    reveal: Option<String>,
    error: Option<String>,
    back: Vec<String>,
    forward: Vec<String>,
    query: String,
    editing: bool,
    hidden: bool,
    sort: Sort,
    reverse: bool,
    // Both visible and selected refer to indices in the original host listing.
    visible: Vec<usize>,
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    cursor: Option<usize>,
    scroll: f32,
    dragging: Option<f32>,
    last_click: Option<(usize, f64)>,
    dirty: bool,
    size: Vec2,
    hits: Vec<(Rect, Target)>,
}

impl State {
    pub(super) fn reveal(&mut self, id: Id, path: String) {
        let b = self.0.entry(id).or_default();
        b.reveal = Some(path);
        b.reveal_result();
    }
    #[cfg(target_arch = "wasm32")]
    pub(super) fn paste(&mut self, id: Id, text: &str) {
        if let Some(b) = self.0.get_mut(&id) {
            b.filter(text)
        }
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (
            interact.after(input::pointer).before(super::draw::layout),
            present.after(super::draw::layout),
        ),
    );
}

pub(super) fn receive(v: &mut View, r: &mut Reply) -> bool {
    let Some(b) = v.files.0.values_mut().find(|b| b.pending == Some(r.id)) else {
        return false;
    };
    b.pending = None;
    b.dirty = true;
    if let Some(message) = r.error.take() {
        b.error = Some(message)
    }
    if let Some(listing) = r.listing.take()
        && listing.path == b.path
    {
        b.error = None;
        b.install_listing(listing);
    }
    true
}

impl Browser {
    fn change_path(&mut self, path: String) {
        if !self.path.is_empty() {
            if self.back.last() == Some(&path) {
                self.back.pop();
                self.forward.push(std::mem::take(&mut self.path));
            } else {
                if self.forward.last() == Some(&path) {
                    self.forward.pop();
                } else {
                    self.forward.clear();
                }
                self.back.push(std::mem::take(&mut self.path));
            }
        }
        self.path = path;
        self.listing = None;
        self.pending = None;
        self.error = None;
        self.query.clear();
        self.editing = false;
        self.visible.clear();
        self.clear_selection();
        self.scroll = 0.;
        self.dirty = true;
    }

    fn install_listing(&mut self, listing: DirectoryListing) {
        let previous_scroll = self.scroll;
        // Preserve selections across a refresh by path, even if enumeration order changes.
        let paths = self
            .selected
            .iter()
            .filter_map(|&i| self.entry(i))
            .map(|e| e.path.as_str())
            .collect::<HashSet<_>>();
        let selection = listing
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| paths.contains(e.path.as_str()).then_some(i))
            .collect();
        self.listing = Some(listing);
        self.clear_selection();
        self.selected = selection;
        self.cursor = self.selected.first().copied();
        self.refresh_visible();
        self.scroll = previous_scroll.min(self.max_scroll());
        self.reveal_result();
        // Incoming rows can reuse indices. Invalidate previous hit targets until repaint.
        self.hits.clear();
    }

    fn reveal_result(&mut self) {
        let Some(listing) = &self.listing else { return };
        let Some(path) = self.reveal.take() else {
            return;
        };
        if let Some(i) = listing.entries.iter().position(|e| e.path == path) {
            self.hidden |= listing.entries[i].name.starts_with('.');
            self.refresh_visible();
            self.select(i, false, false);
            self.reveal_cursor();
        }
    }

    fn entry(&self, index: usize) -> Option<&FileEntry> {
        self.listing.as_ref()?.entries.get(index)
    }
    fn parent(&self) -> Option<&str> {
        if let Some(listing) = &self.listing {
            return listing.parent.as_deref();
        }
        // Keep Up available if the current folder was deleted or became unreadable.
        std::path::Path::new(&self.path).parent()?.to_str()
    }
    fn clear_selection(&mut self) {
        self.last_click = None;
        self.selected.clear();
        self.anchor = None;
        self.cursor = None;
    }

    fn refresh_visible(&mut self) {
        self.dirty = true;
        self.last_click = None;
        let Some(listing) = &self.listing else { return };
        let files = &listing.entries;
        let needle = self.query.to_lowercase();
        self.visible = (0..files.len())
            .filter(|&i| {
                let name = &files[i].name;
                (self.hidden || !name.starts_with('.'))
                    && (needle.is_empty() || name.to_lowercase().contains(&needle))
            })
            .collect();
        self.visible
            .sort_by_cached_key(|&i| files[i].name.to_lowercase());
        match self.sort {
            Sort::Name => {}
            Sort::Size => self.visible.sort_by_key(|&i| files[i].bytes),
            Sort::Modified => self.visible.sort_by_key(|&i| files[i].modified),
        }
        if self.reverse {
            self.visible.reverse();
        }
        if self.sort == Sort::Name {
            self.visible.sort_by_key(|&i| !files[i].is_dir);
        }
        self.scroll = 0.;
        self.reveal_cursor();
    }

    fn body_height(&self) -> f32 {
        (self.size.y - TOP - FOOTER).max(0.)
    }
    fn max_scroll(&self) -> f32 {
        (ROW * self.visible.len() as f32 - self.body_height()).max(0.)
    }
    fn reveal_cursor(&mut self) {
        let Some(row) = self
            .cursor
            .and_then(|id| self.visible.iter().position(|&i| i == id))
        else {
            return;
        };
        let top = row as f32 * ROW;
        self.scroll = self
            .scroll
            .min(top)
            .max(top + ROW - self.body_height())
            .clamp(0., self.max_scroll());
    }

    fn select(&mut self, index: usize, extend: bool, toggle: bool) {
        if extend
            && let Some(from) = self
                .anchor
                .and_then(|a| self.visible.iter().position(|&id| id == a))
            && let Some(to) = self.visible.iter().position(|&id| id == index)
        {
            self.selected = self.visible[from.min(to)..=from.max(to)]
                .iter()
                .copied()
                .collect();
        } else {
            self.anchor = Some(index);
            if !toggle {
                self.selected.clear();
            }
            if !self.selected.insert(index) {
                self.selected.remove(&index);
            }
        }
        self.cursor = Some(index);
        self.dirty = true;
    }

    fn move_by(&mut self, delta: isize, extend: bool) {
        if self.visible.is_empty() {
            return;
        }
        let current = self
            .cursor
            .and_then(|id| self.visible.iter().position(|&i| i == id));
        let next = current.map_or(
            if delta == isize::MAX {
                self.visible.len() - 1
            } else {
                0
            },
            |n| n.saturating_add_signed(delta).min(self.visible.len() - 1),
        );
        self.select(self.visible[next], extend, false);
        self.reveal_cursor();
    }

    fn filter(&mut self, text: &str) {
        self.query
            .extend(text.chars().filter(|c| !c.is_control()).take(255));
        self.editing = true;
        self.clear_selection();
        self.refresh_visible();
        if let Some(&first) = self.visible.first() {
            self.select(first, false, false);
        }
    }

    fn key(&mut self, e: &KeyboardInput, cmd: bool, ctrl: bool, shift: bool) -> Option<Target> {
        use KeyCode::*;
        let page = (self.body_height() / ROW).floor().max(1.) as isize;
        if cmd {
            return match e.key_code {
                #[cfg(not(target_arch = "wasm32"))]
                KeyR if shift => Some(Target::Reveal),
                KeyR => Some(Target::Reload),
                ArrowUp => Some(Target::Up),
                ArrowDown => Some(Target::Open),
                KeyC => Some(Target::Copy),
                KeyV => {
                    self.filter(&input::paste());
                    None
                }
                KeyA => {
                    self.selected = self.visible.iter().copied().collect();
                    self.dirty = true;
                    None
                }
                _ => None,
            };
        }
        if ctrl {
            return None;
        }
        match e.key_code {
            ArrowDown => self.move_by(1, shift),
            ArrowUp => self.move_by(-1, shift),
            PageDown => self.move_by(page, shift),
            PageUp => self.move_by(-page, shift),
            Home => self.move_by(isize::MIN, shift),
            End => self.move_by(isize::MAX, shift),
            ArrowLeft => return Some(Target::Up),
            Enter | NumpadEnter => return Some(Target::Open),
            ArrowRight if self.selected_entry().is_some_and(|e| e.is_dir) => {
                return Some(Target::Open);
            }
            Space if !self.editing => {
                return self
                    .selected_entry()
                    .is_some_and(|e| e.is_image)
                    .then_some(Target::Preview);
            }
            Escape if self.editing || !self.query.is_empty() => return Some(Target::Clear),
            Escape => {
                self.clear_selection();
                self.dirty = true;
            }
            Slash if !self.editing => return Some(Target::Search),
            Backspace if !self.editing => return Some(Target::Up),
            _ => {
                if e.key_code == Backspace {
                    self.query.pop();
                    self.filter("");
                } else if let Some(s) = &e.text
                    && s.chars().any(|c| !c.is_control())
                {
                    self.filter(s);
                }
            }
        }
        None
    }

    fn activate(&mut self, target: Target, shift: bool, cmd: bool, time: f64) -> Option<Target> {
        self.dirty = true;
        self.editing = matches!(target, Target::Search);
        let last = self.last_click.take();
        match target {
            Target::Back => return self.back.last().cloned().map(Target::Folder),
            Target::Forward => return self.forward.last().cloned().map(Target::Folder),
            Target::Up => return self.parent().map(|p| Target::Folder(p.to_owned())),
            Target::Folder(_) | Target::Terminal | Target::Reload => return Some(target),
            Target::Search => {}
            Target::Clear => {
                self.query.clear();
                self.clear_selection();
                self.refresh_visible();
            }
            Target::ShowHidden => {
                self.hidden = !self.hidden;
                self.clear_selection();
                self.refresh_visible();
            }
            Target::Sort(order) => {
                self.reverse = if self.sort == order {
                    !self.reverse
                } else {
                    order != Sort::Name
                };
                self.sort = order;
                self.refresh_visible()
            }
            Target::Row(index) => {
                self.select(index, shift, cmd);
                if !shift && !cmd {
                    if last.is_some_and(|(previous, at)| previous == index && time - at < 0.4) {
                        return Some(Target::Open);
                    }
                    self.last_click = Some((index, time));
                }
            }
            Target::Scroll(offset) => self.dragging = Some(offset),
            Target::Copy => input::copy(self.paths().join("\n")),
            #[cfg(any(windows, target_os = "linux"))]
            Target::Reveal => return Some(target),
            #[cfg(target_os = "macos")]
            Target::Reveal => {
                use objc2_app_kit::NSWorkspace;
                use objc2_foundation::{NSArray, NSString, NSURL};
                let urls = self
                    .paths()
                    .into_iter()
                    .map(|path| NSURL::fileURLWithPath(&NSString::from_str(path)))
                    .collect::<Vec<_>>();
                NSWorkspace::sharedWorkspace()
                    .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&urls));
            }
            Target::Open | Target::Preview => return Some(target),
        }
        None
    }

    fn paths(&self) -> Vec<&str> {
        if self.selected.is_empty() {
            return vec![&self.path];
        }
        self.visible
            .iter()
            .filter(|i| self.selected.contains(i))
            .filter_map(|&i| self.entry(i))
            .map(|e| e.path.as_str())
            .collect()
    }
    fn selected_entry(&self) -> Option<&FileEntry> {
        if self.selected.len() == 1 {
            self.entry(*self.selected.first()?)
        } else {
            None
        }
    }

    fn dispatch(&mut self, id: Id, action: Target, v: &mut View, port: &mut Port) {
        let path = match action {
            #[cfg(any(windows, target_os = "linux"))]
            Target::Reveal => {
                if let Err(e) = open::that(&self.path) {
                    v.error(format!("Cannot open folder: {e}"))
                }
                return;
            }
            Target::Folder(path) => path,
            Target::Preview => {
                if let Some(entry) = self.selected_entry() {
                    v.preview_beside(port, id, &entry.path);
                }
                return;
            }
            Target::Open => {
                let Some(entry) = self.selected_entry() else {
                    return;
                };
                if !entry.is_dir {
                    v.open_file(port, id, entry.path.clone(), entry.is_image);
                    return;
                }
                entry.path.clone()
            }
            Target::Terminal => {
                v.terminal_here(port, id, self.path.clone());
                return;
            }
            Target::Reload => {
                self.fetch(id, v, port);
                return;
            }
            _ => return,
        };
        if path != self.path && self.pending.is_none() {
            self.error = None;
            let req = v.request(port, Command::Navigate(id, PaneContent::Files(path)));
            self.pending = (req != 0).then_some(req);
        }
    }

    fn fetch(&mut self, id: Id, v: &mut View, port: &mut Port) {
        let req = v.request(port, Command::List(id));
        self.pending = (req != 0).then_some(req);
        self.error = (req == 0).then(|| "Unable to request this folder".into());
        self.dirty = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn interact(
    mut v: ResMut<View>,
    mut port: ResMut<Port>,
    w: Single<&Window>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut wheel: MessageReader<MouseWheel>,
    time: Res<Time>,
    _main: bevy::ecs::system::NonSendMarker,
) {
    if v.overlay.is_some() || v.restore || !w.focused || v.drag.is_some() {
        typed.clear();
        wheel.clear();
        return;
    }
    let pointer = v.touch_position.or_else(|| w.cursor_position());
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let cmd = keys.any_pressed([KeyCode::SuperLeft, KeyCode::SuperRight])
        || cfg!(any(windows, target_os = "linux"))
            && keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    let events = wheel.read().collect::<Vec<_>>();
    let mut panes = std::mem::take(&mut v.files.0);
    for (&id, b) in &mut panes {
        let Some(r) = v.positions.get(&id).copied() else {
            continue;
        };
        if !buttons.pressed(MouseButton::Left) {
            b.dragging = None
        }
        let mut target = None;
        if let Some(pos) = pointer {
            let point = pos - r.min;
            if r.contains(pos) {
                for e in &events {
                    if !shift && e.y.abs() > e.x.abs() {
                        let scale = if e.unit == MouseScrollUnit::Line {
                            ROW
                        } else {
                            1.
                        };
                        b.scroll = (b.scroll - e.y * scale).clamp(0., b.max_scroll());
                        b.dirty = true;
                    }
                }
                if buttons.just_pressed(MouseButton::Left) {
                    target = b
                        .hits
                        .iter()
                        .rev()
                        .find(|(area, _)| area.contains(point))
                        .map(|(_, a)| a.clone());
                    if target.is_none() {
                        b.editing = false;
                        b.clear_selection();
                        b.dirty = true;
                    }
                    if let Some(Target::Scroll(ref mut offset)) = target {
                        *offset = point.y - *offset
                    }
                }
            }
            if let Some(offset) = b.dragging {
                let track = b.body_height() - b.thumb_height();
                if track > 0. {
                    b.scroll = ((point.y - TOP - offset) / track).clamp(0., 1.) * b.max_scroll();
                    b.dirty = true;
                }
            }
        }
        if id == v.active() && !vim::active(&v) {
            for (event, mods) in design::keyboard::key_presses(typed.read(), &keys) {
                if let Some(a) = b.key(
                    event,
                    mods.command() || cfg!(any(windows, target_os = "linux")) && mods.control(),
                    mods.control(),
                    mods.shift(),
                ) {
                    target = Some(a)
                }
            }
        }
        if let Some(t) = target
            && let Some(a) = b.activate(t, shift, cmd, time.elapsed_secs_f64())
        {
            b.dispatch(id, a, &mut v, &mut port)
        }
    }
    typed.clear();
    v.files.0 = panes;
}

pub(super) fn navigate(
    v: &mut View,
    port: &mut Port,
    id: Id,
    motion: vim::Motion,
    n: usize,
    visual: bool,
) {
    use vim::Motion::*;
    let Some(mut b) = v.files.0.remove(&id) else {
        return;
    };
    let count = n as isize;
    let page = (b.body_height() / ROW).floor().max(1.) as isize;
    if b.cursor.is_none() && !b.visible.is_empty() {
        b.select(b.visible[0], false, false);
    }
    let action = match motion {
        Left | Start => Some(Target::Up),
        Open | Right => Some(Target::Open),
        Search => Some(Target::Search),
        Copy => Some(Target::Copy),
        Reload => Some(Target::Reload),
        _ => {
            let delta = match motion {
                Up => -count,
                Down => count,
                PageUp => -page * count,
                PageDown => page * count,
                Top => isize::MIN,
                Bottom | End => isize::MAX,
                _ => 0,
            };
            b.move_by(delta, visual);
            None
        }
    };
    if let Some(target) = action
        && let Some(a) = b.activate(target, false, false, 0.)
    {
        b.dispatch(id, a, v, port);
    }
    v.files.0.insert(id, b);
}

#[derive(Component)]
struct Surface(Id);

fn present(
    mut commands: Commands,
    mut v: ResMut<View>,
    mut port: ResMut<Port>,
    mut surfaces: Query<(Entity, &Surface, &mut Node)>,
) {
    let mut panes = std::mem::take(&mut v.files.0);
    panes.retain(|&id, _| {
        v.state
            .workspace
            .pane(id)
            .is_some_and(|p| matches!(p.content, Some(PaneContent::Files(_))))
    });
    let mut retained = HashSet::new();
    for (entity, panel, mut node) in &mut surfaces {
        if let Some(r) = v.positions.get(&panel.0)
            && let Some(b) = panes.get(&panel.0)
            && !b.dirty
            && b.size == r.size()
            && matches!(v.state.workspace.pane(panel.0).and_then(|p|p.content.as_ref()),Some(PaneContent::Files(path)) if *path==b.path)
        {
            if node.left != px(r.min.x) {
                node.left = px(r.min.x)
            }
            if node.top != px(r.min.y) {
                node.top = px(r.min.y)
            }
            retained.insert(panel.0);
        } else {
            commands.entity(entity).despawn();
        }
    }
    let visible = v
        .positions
        .iter()
        .filter_map(|(&id, &r)| {
            if retained.contains(&id) {
                return None;
            }
            if let Some(PaneContent::Files(path)) = v.state.workspace.pane(id)?.content.as_ref() {
                Some((id, r, path.clone()))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    for (id, r, path) in visible {
        let b = panes.entry(id).or_default();
        if path != b.path {
            b.change_path(path)
        }
        if b.listing.is_none() && b.pending.is_none() && b.error.is_none() {
            b.fetch(id, &mut v, &mut port)
        }
        b.size = r.size();
        b.scroll = b.scroll.clamp(0., b.max_scroll());
        b.draw(id, r, &mut commands);
        b.dirty = false;
    }
    v.files.0 = panes;
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::input::{ButtonState, keyboard::Key};

    fn sample() -> Browser {
        let mut b = Browser {
            size: Vec2::new(500., TOP + FOOTER + 2. * ROW),
            ..default()
        };
        b.change_path("/project".into());
        b.install_listing(DirectoryListing {
            path: b.path.clone(),
            parent: Some("/".into()),
            entries: [
                ("a.rs", false, 500, 300),
                ("B.md", false, 1000, 100),
                (".local", true, 0, 200),
                ("src", true, 0, 400),
            ]
            .into_iter()
            .map(|(name, is_dir, bytes, modified)| FileEntry {
                name: name.to_string(),
                path: format!("/project/{name}"),
                is_dir,
                bytes,
                modified,
                ..default()
            })
            .collect(),
            ..default()
        });
        b
    }

    #[test]
    fn folders_first_name_sort_size_date_and_hidden_filter() {
        let mut b = sample();
        assert_eq!(b.visible, [3, 0, 1]);
        b.activate(Target::ShowHidden, false, false, 0.);
        assert_eq!(b.visible, [2, 3, 0, 1]);
        b.activate(Target::Sort(Sort::Name), false, false, 0.);
        assert_eq!(b.visible, [3, 2, 1, 0]);
        b.activate(Target::Sort(Sort::Size), false, false, 0.);
        assert_eq!(b.visible[..2], [1, 0]);
        b.activate(Target::Sort(Sort::Modified), false, false, 0.);
        assert_eq!(b.visible, [3, 0, 2, 1]);
    }

    #[test]
    fn keyboard_filter_selection_and_scroll_use_display_order() {
        let mut b = sample();
        let event = KeyboardInput {
            key_code: KeyCode::KeyM,
            logical_key: Key::Character("M".into()),
            text: Some("M".into()),
            state: ButtonState::Pressed,
            repeat: false,
            window: Entity::PLACEHOLDER,
        };
        b.key(&event, false, false, false);
        assert!(b.editing);
        assert_eq!(b.visible, [1]);
        assert_eq!(b.selected_entry().unwrap().name, "B.md");
        b.activate(Target::Clear, false, false, 0.);
        b.move_by(1, false);
        b.move_by(2, true);
        assert_eq!(b.selected, BTreeSet::from([0, 1, 3]));
        assert_eq!(b.scroll, ROW);
        b.activate(Target::Row(0), false, true, 0.);
        assert_eq!(b.selected, BTreeSet::from([1, 3]));
    }

    #[test]
    fn refresh_tracks_paths_and_resets_double_click() {
        let mut b = sample();
        let mut listing = b.listing.clone().unwrap();
        listing.entries.swap(0, 1);
        assert!(b.activate(Target::Row(0), false, false, 1.).is_none());
        b.scroll = ROW;
        b.install_listing(listing);
        assert_eq!(b.selected_entry().unwrap().name, "a.rs");
        assert_eq!(b.scroll, ROW);
        assert!(b.activate(Target::Row(0), false, false, 1.1).is_none());
        assert!(matches!(
            b.activate(Target::Row(0), false, false, 1.2),
            Some(Target::Open)
        ));
    }

    #[test]
    fn virtualized_rows_follow_partial_scroll_without_covering_the_header_or_footer() {
        let mut world = World::new();
        let mut b = sample();
        let area = Rect::from_corners(Vec2::ZERO, b.size);
        for (scroll, expected) in [
            (0., vec![3, 0]),
            (ROW / 2., vec![3, 0, 1]),
            (ROW, vec![0, 1]),
        ] {
            b.scroll = scroll;
            b.draw(1, area, &mut world.commands());
            world.flush();
            let rows = b
                .hits
                .iter()
                .filter_map(|(area, target)| {
                    if let Target::Row(index) = target {
                        assert!(area.min.y >= TOP && area.max.y <= b.size.y - FOOTER);
                        return Some(*index);
                    }
                    None
                })
                .collect::<Vec<_>>();
            assert_eq!(rows, expected);
        }
    }

    #[test]
    fn navigation_ignores_old_replies_and_restores_forward_history() {
        let mut b = sample();
        b.pending = Some(27);
        let mut stale = Reply {
            id: 27,
            listing: b.listing.clone(),
            ..default()
        };
        b.change_path("/project/src".into());
        assert!(b.pending.is_none());
        assert!(
            matches!(b.activate(Target::Back,false,false,0.),Some(Target::Folder(path)) if path=="/project")
        );
        b.change_path("/project".into());
        assert!(
            matches!(b.activate(Target::Forward,false,false,0.),Some(Target::Folder(path)) if path=="/project/src")
        );
        b.change_path("/other".into());
        assert!(b.forward.is_empty());
        b.pending = Some(28);
        let mut view = View::default();
        view.files.0.insert(1, b);
        assert!(!receive(&mut view, &mut stale));
        assert_eq!(view.files.0[&1].pending, Some(28));
        assert!(view.files.0[&1].listing.is_none());
    }
}
