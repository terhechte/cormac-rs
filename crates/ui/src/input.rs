use super::*;
use Action::*;
use Overlay::*;

pub fn copy(s: String) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = cb.set_text(s);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = bevy::clipboard::Clipboard::default().set_text(s);
}
pub(super) fn paste() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(mut cb) = arboard::Clipboard::new() {
        return cb.get_text().unwrap_or_default();
    }
    String::new()
}
fn digit(k: KeyCode) -> Option<usize> {
    use KeyCode::*;
    [
        Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0,
    ]
    .iter()
    .position(|v| *v == k)
}
fn map_key(
    v: &mut View,
    scope: MapScope,
    pending: Option<Id>,
    event: &KeyboardInput,
) -> Option<Action> {
    let d = digit(event.key_code);
    if let MapScope::All(_) = scope
        && pending.is_none()
        && let Some(n) = d
    {
        let project = v.state.workspace.projects.get(n)?;
        if project.cards.is_empty() {
            return Some(Action::Project(project.id));
        }
        let selected = project.id;
        let old_skip = v.skip;
        v.open(Map(MapScope::All(Some(selected)), None));
        let capacity = draw::minimap::rows_visible(v.size.y);
        v.skip = old_skip.min(n).max((n + 1).saturating_sub(capacity));
        return None;
    }
    let project = match scope {
        MapScope::Current => v.current()?,
        MapScope::All(selected) => v.state.workspace.project(selected?)?,
    };
    if let Some(n) = d {
        let card = match pending {
            Some(id) => project.cards.iter().find(|c| c.id == id)?,
            None => project.card(v.pane)?,
        };
        return Some(Select(card.tree.leaves().get(n)?.id));
    }
    let ch = event.text.as_ref()?.chars().next()?;
    let i = draw::minimap::LETTERS.find(ch)?;
    let card = project.cards.get(i)?;
    if card.tree.leaves().len() == 1 {
        return Some(Select(card.tree.first()));
    }
    let id = card.id;
    let old_skip = v.skip;
    v.open(Map(scope, Some(id)));
    v.skip = if scope == MapScope::Current {
        i.saturating_sub(1)
    } else {
        old_skip
    };
    None
}
pub(super) fn shortcut(
    v: &View,
    key: KeyCode,
    cmd: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> Option<Action> {
    if ((cmd && !ctrl && !shift)
        || (cfg!(any(windows, target_os = "linux")) && ctrl && shift && !cmd))
        && !alt
        && let Some(i) = digit(key)
    {
        return v
            .state
            .workspace
            .projects
            .get(i)
            .map(|p| Action::Project(p.id));
    }
    if !cmd && !ctrl && !alt {
        return None;
    }
    let chord = preferences::chord(key, cmd, ctrl, shift, alt)?;
    if (chord == "⌘R" || cfg!(any(windows, target_os = "linux")) && chord == "⌃⇧R")
        && matches!(
            v.state
                .workspace
                .pane(v.active())
                .and_then(|p| p.content.as_ref()),
            Some(PaneContent::Files(_) | PaneContent::Browser(_))
        )
    {
        return None;
    }
    // Preserve the alternate Swift shortcuts and the unshifted help key.
    let alias = match chord.as_str() {
        "⇧⌘L" => Some(("Web browser", "⌘T")),
        "⇧⌘F" => Some(("File browser", "⌥⌘F")),
        "⌘/" => Some(("Shortcuts", "⌘?")),
        "⇧⌘=" => Some(("Larger terminal text", "⌘=")),
        _ => None,
    };
    menus::catalog(v)
        .into_iter()
        .find(|(name, default, _)| {
            let binding = preferences::binding(v, name, default);
            binding == chord || alias == Some((*name, binding))
        })
        .map(|(_, _, a)| a)
        .filter(|action| !matches!(action, TerminalTask(_)) || terminal::eligible(v))
}
pub fn keys(
    mut events: MessageReader<KeyboardInput>,
    keys: Res<ButtonInput<KeyCode>>,
    mut view: ResMut<View>,
    mut port: ResMut<Port>,
    mut exit: MessageWriter<AppExit>,
    terms: Query<(Entity, &Panel, &Terminal)>,
    _main: bevy::ecs::system::NonSendMarker,
) {
    use KeyCode::*;
    let v = &mut *view;
    #[cfg(target_arch = "wasm32")]
    if let Some((id, mut read)) = v.paste.take()
        && id == v.active()
    {
        match read.poll_result() {
            None => v.paste = Some((id, read)),
            Some(Err(_)) => {
                v.error("Clipboard unavailable. Allow clipboard access in this browser.".into())
            }
            Some(Ok(text)) => {
                if let Some(o) = &v.overlay {
                    if matches!(o, TerminalFind(_)) {
                        terminal::append(v, &text);
                    } else if matches!(o, Settings) && v.preferences.color.is_some() {
                        v.input = text;
                        v.dirty = true;
                    } else if matches!(
                        o,
                        Palette
                            | Recent
                            | FileSearch
                            | Search
                            | RenameProject(_)
                            | Agents(agents::Screen::Catalog | agents::Screen::Field(..))
                            | Profile
                            | MacPath(_)
                    ) {
                        v.input.push_str(&text);
                        v.dirty = true;
                        if matches!(o, Search | FileSearch) {
                            v.found = None;
                            v.last_search = 0;
                            v.skip = 0;
                            v.choice = 0;
                            v.search_delay = Some(0.12)
                        }
                    }
                } else if let Some((entity, _, term)) = terms.iter().find(|(_, p, _)| p.0 == id) {
                    terminal::paste(v, entity, term, text)
                } else {
                    v.files.paste(id, &text)
                }
            }
        }
    }
    for (e, mods) in design::keyboard::key_presses(events.read(), &keys) {
        let cmd = mods.command();
        let ctrl = mods.control();
        let shift = mods.shift();
        let alt = mods.alt();
        let k = e.key_code;
        let mut action = None;
        #[cfg(any(windows, target_os = "linux"))]
        let (cmd, ctrl, shift) = if ctrl
            && !alt
            && (v.overlay.is_some() && matches!(k, KeyA | KeyC | KeyV)
                || shift && matches!(k, KeyC | KeyV))
        {
            (true, false, false)
        } else {
            (cmd, ctrl, shift)
        };
        #[cfg(target_arch = "wasm32")]
        if !v.typing
            && (cmd || ctrl && shift)
            && k == KeyV
            && v.preferences.recording.is_none()
            && (v.overlay.is_some() || !v.state.chats.contains_key(&v.active()))
        {
            v.paste = Some((
                v.active(),
                bevy::clipboard::Clipboard::default().fetch_text(),
            ));
            v.restore = true;
            continue;
        }
        if matches!(v.overlay, Some(Settings))
            && ((e.repeat && v.preferences.recording.is_some())
                || preferences::key(v, &mut port, e, cmd, ctrl, shift, alt))
        {
            v.restore = true;
            continue;
        }
        if cmd && k == KeyQ {
            action = Some(Quit)
        } else if let Some(o) = v.overlay.clone() {
            v.restore = true;
            if k == Escape || matches!(shortcut(v, k, cmd, ctrl, shift, alt), Some(Show(Map(..)))) {
                action = Some(Dismiss)
            } else if matches!(o, ReviewPaste(_)) {
                match k {
                    KeyCode::Tab | ArrowLeft | ArrowRight => v.choice = 1 - v.choice.min(1),
                    Enter | NumpadEnter if !e.repeat => {
                        action = Some(if v.choice == 0 {
                            Dismiss
                        } else {
                            TerminalTask(terminal::Task::Paste)
                        });
                    }
                    ArrowUp | PageUp => {
                        v.skip = v.skip.saturating_sub(if k == PageUp { 6 } else { 1 })
                    }
                    ArrowDown | PageDown => v.skip += if k == PageDown { 6 } else { 1 },
                    _ => {}
                }
                v.dirty = true;
            } else if matches!(o, TerminalFind(_)) {
                if matches!(k, Enter | NumpadEnter | ArrowUp | ArrowDown)
                    || k == KeyG && (cmd || ctrl && shift)
                {
                    let backwards = k == ArrowUp || shift && !ctrl && k != ArrowDown;
                    action = Some(TerminalTask(terminal::Task::Step(if backwards {
                        -1
                    } else {
                        1
                    })));
                } else if cmd && k == KeyA {
                    action = Some(TerminalTask(terminal::Task::Clear));
                } else if cmd && k == KeyV {
                    terminal::append(v, &paste());
                } else if cmd && k == KeyC {
                    copy(v.input.clone());
                } else if k == Backspace {
                    v.input.pop();
                    v.terminal.refresh = 0.;
                    v.dirty = true;
                } else if !cmd
                    && !ctrl
                    && let Some(s) = &e.text
                {
                    terminal::append(v, s);
                }
            } else if let Map(project, card) = o {
                if !e.repeat {
                    action = map_key(v, project, card, e)
                }
            } else if matches!(o, Detail(_) | ToolDetail) {
                if k == ArrowDown {
                    v.skip =
                        (v.skip + 1).min(draw::lines(&v.detail, v.size.x).len().saturating_sub(1))
                } else if k == ArrowUp {
                    v.skip = v.skip.saturating_sub(1)
                } else if cmd && k == KeyC {
                    copy(v.detail.clone())
                }
                v.dirty = true;
            } else {
                let rows = menus::rows(v);
                let items = rows.len();
                if k == ArrowDown || k == ArrowUp || ctrl && matches!(k, KeyP | KeyN) {
                    let down = k == ArrowDown || k == KeyN;
                    v.choice = if items == 0 {
                        0
                    } else {
                        (v.choice + if down { 1 } else { items - 1 }) % items
                    };
                    let capacity = if matches!(o, Settings) {
                        draw::settings::capacity(v.size.y)
                    } else {
                        (((v.size.y - 200.) / 38.) as usize).clamp(2, 6)
                    };
                    v.skip = v
                        .skip
                        .clamp(v.choice.saturating_sub(capacity - 1), v.choice);
                    v.dirty = true
                } else if matches!(k, Enter | NumpadEnter) {
                    action = rows.get(v.choice).map(|r| r.2.clone())
                } else if matches!(o, Picker(_)) && digit(k).is_some() {
                    action = rows.get(digit(k).unwrap()).map(|r| r.2.clone())
                } else if matches!(
                    o,
                    Palette
                        | Recent
                        | FileSearch
                        | Search
                        | RenameProject(_)
                        | Agents(agents::Screen::Catalog | agents::Screen::Field(..))
                        | Profile
                        | MacPath(_)
                ) {
                    if k == Backspace {
                        v.input.pop();
                    } else if cmd && k == KeyV {
                        v.input.push_str(&paste())
                    } else if cmd && k == KeyA {
                        v.input.clear()
                    } else if !cmd
                        && !ctrl
                        && let Some(s) = &e.text
                    {
                        v.input.extend(s.chars().filter(|c| !c.is_control()))
                    } else {
                        continue;
                    }
                    v.choice = 0;
                    v.skip = 0;
                    v.dirty = true;
                    if matches!(o, Search | FileSearch) {
                        v.found = None;
                        v.last_search = 0;
                        v.results.clear();
                        v.search_delay = Some(0.12);
                    }
                }
            }
        } else if ctrl && !cmd && !alt && k == Semicolon && vim::eligible(v) {
            if !e.repeat {
                vim::toggle(v);
            }
            continue;
        } else if !cmd && !alt && !ctrl && vim::active(v) {
            vim::key(v, &mut port, k, shift);
            continue;
        } else if let Some(a) = shortcut(v, k, cmd, ctrl, shift, alt) {
            if !e.repeat {
                action = Some(a)
            }
            v.restore = true
        } else if !ctrl
            && !alt
            && (cmd || shift)
            && let Some((entity, _, t)) = terms.iter().find(|(_, p, _)| p.0 == v.active())
        {
            if shift && !cmd && matches!(k, PageUp | PageDown | Home | End)
                || cmd && !shift && matches!(k, ArrowUp | ArrowDown)
            {
                let page = t.page_size();
                t.scroll(match k {
                    Home | ArrowUp => t.history_size() as i32,
                    End | ArrowDown => -i32::MAX,
                    PageUp => page,
                    _ => -page,
                });
                v.restore = true;
            }
            if cmd && k == KeyC {
                if let Some(s) = t.selection_text() {
                    copy(s)
                }
                v.restore = true
            }
            if cmd && k == KeyV {
                terminal::paste(v, entity, t, paste());
                v.restore = true
            }
        } else if k == Escape && !v.toast.is_empty() {
            v.toast.clear();
            v.dirty = true
        }
        if let Some(a) = action {
            v.act(a, &mut port, &mut exit);
            v.restore = true
        }
    }
}
// ImageNode centers and scales the host texture to fit. A spectating
// window can have a very different aspect ratio from the current typist.
fn terminal_rect(area: Rect, texture: Vec2) -> Rect {
    if texture.min_element() <= 0. {
        return area;
    }
    let scale = (area.size() / texture).min_element();
    Rect::from_center_size(area.center(), texture * scale)
}
fn cell(r: Rect, pos: Vec2, grid: &TerminalGrid) -> (u16, u16) {
    let size = grid.size();
    let p = ((pos - r.min) / r.size()).clamp(Vec2::ZERO, Vec2::splat(0.99999));
    (
        (p.x * size.width as f32) as u16,
        (p.y * size.height as f32) as u16,
    )
}
#[derive(Default)]
pub(super) struct Clicks {
    last: Option<(Id, Vec2, f64, u8)>,
}
impl Clicks {
    fn press(&mut self, id: Id, pos: Vec2, now: f64) -> u8 {
        let count = self
            .last
            .filter(|(pane, point, when, count)| {
                *pane == id && pos.distance(*point) < 5. && now - when < 0.4 && *count < 3
            })
            .map_or(1, |(_, _, _, count)| count + 1);
        self.last = Some((id, pos, now, count));
        count
    }
}
#[allow(clippy::too_many_arguments)]
pub fn pointer(
    mut events: MessageReader<MouseWheel>,
    time: Res<Time<Real>>,
    mut clicks: Local<Clicks>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut w: Single<&mut Window>,
    mut view: ResMut<View>,
    mut port: ResMut<Port>,
    mut exit: MessageWriter<AppExit>,
    terms: Query<(
        &Panel,
        &Terminal,
        &TerminalGrid,
        &bevy::ui::widget::ImageNodeSize,
    )>,
    _main: bevy::ecs::system::NonSendMarker,
) {
    let v = &mut *view;
    let Some(pos) = v.touch_position.or_else(|| w.cursor_position()) else {
        if !buttons.pressed(MouseButton::Left) {
            v.dirty |= v.drag.take().is_some();
            v.quick_preview = None;
        }
        events.clear();
        return;
    };
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let target = v
        .positions
        .iter()
        .find(|(_, r)| r.contains(pos))
        .map(|(id, r)| (*id, *r));
    for e in events.read() {
        let scale = if e.unit == MouseScrollUnit::Line {
            32.
        } else {
            1.
        };
        if let Some(o) = &v.overlay {
            if let TerminalFind(id) = o {
                if let Some((_, t, _, _)) = terms.iter().find(|(p, _, _, _)| p.0 == *id) {
                    v.wheel += e.y * scale / 16.;
                    let lines = v.wheel.trunc() as i32;
                    v.wheel -= lines as f32;
                    if lines != 0 {
                        t.scroll(lines);
                    }
                }
                continue;
            }
            let max = match o {
                ReviewPaste(_) => usize::MAX,
                Detail(_) | ToolDetail => draw::lines(&v.detail, v.size.x).len(),
                Map(MapScope::Current, _) => v.current().map_or(0, |p| {
                    p.cards
                        .len()
                        .saturating_sub(draw::minimap::current_capacity(v.size.x))
                        + 1
                }),
                Map(MapScope::All(_), _) => {
                    v.state
                        .workspace
                        .projects
                        .len()
                        .saturating_sub(draw::minimap::rows_visible(v.size.y))
                        + 1
                }
                Settings => {
                    menus::rows(v)
                        .len()
                        .saturating_sub(draw::settings::capacity(v.size.y))
                        + 1
                }
                _ => menus::rows(v).len(),
            }
            .saturating_sub(1);
            if e.y != 0. {
                v.skip = v
                    .skip
                    .saturating_add_signed(if e.y > 0. { -1 } else { 1 })
                    .min(max);
                v.dirty = true
            }
        } else if keys.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ]) && target.is_some_and(|(id, _)| {
            v.state
                .workspace
                .pane(id)
                .is_some_and(|p| matches!(p.content, Some(PaneContent::Image(_))))
        }) {
            continue;
        } else if e.x.abs() > e.y.abs() || shift || target.is_none() {
            if !v.max {
                v.scroll_by(-if e.x.abs() > e.y.abs() { e.x } else { e.y } * scale)
            }
        } else if let Some((id, r)) = target
            && let Some((_, t, g, image)) = terms.iter().find(|(p, _, _, _)| p.0 == id)
        {
            v.wheel += e.y * scale / 16.;
            let lines = v.wheel.trunc() as i32;
            v.wheel -= lines as f32;
            let (x, y) = cell(terminal_rect(r, image.size().as_vec2()), pos, g);
            if lines != 0 {
                t.scroll_wheel(lines, x, y, shift)
            }
        }
    }
    let secondary = buttons.just_pressed(MouseButton::Right)
        || (cfg!(target_os = "macos")
            && buttons.just_pressed(MouseButton::Left)
            && keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]));
    if secondary
        && let Some((tab, ProjectTab(id))) = v
            .boxes
            .iter()
            .rev()
            .find(|(r, a)| r.contains(pos) && matches!(a, ProjectTab(_)))
    {
        let menu = ProjectMenu(*id, Vec2::new(tab.min.x, tab.max.y + 4.));
        v.drag = None;
        v.open(menu);
        v.restore = true;
        return;
    }
    if secondary && matches!(v.overlay, Some(ProjectMenu(..))) {
        v.close();
        return;
    }
    if buttons.just_pressed(MouseButton::Left) {
        let hit = v
            .boxes
            .iter()
            .rev()
            .find(|(r, _)| r.contains(pos))
            .map(|(_, a)| a.clone());
        if let Some(a) = hit {
            v.restore = true;
            if matches!(v.overlay, Some(Overlay::Settings))
                && matches!(a, Action::Preference(_))
                && let Some(row) = draw::settings::row_at(v, pos.y)
            {
                v.choice = row;
            }
            match a {
                ProjectTab(id) => v.drag = Some(DragTab(id, pos, None)),
                Resize(..) | Divide(..) | QuickHeight => v.drag = Some(a),
                _ => v.act(a, &mut port, &mut exit),
            }
        } else if v.overlay.is_some() {
            v.restore = true;
            v.close()
        } else if pos.y < 50. {
            w.start_drag_move();
        } else if let Some((id, r)) = target {
            if id != v.active() {
                v.select(id);
                v.request(&mut port, Command::Remember(v.project, v.pane));
            }
            if let Some((_, t, g, image)) = terms.iter().find(|(p, _, _, _)| p.0 == id) {
                let content = terminal_rect(r, image.size().as_vec2());
                if content.contains(pos) {
                    let (x, y) = cell(content, pos, g);
                    let count = clicks.press(id, pos, time.elapsed_secs_f64());
                    t.pointer_click(x, y, shift, count);
                    v.drag = Some(SelectText(id))
                }
            }
        }
    }
    if let Some(a) = v.drag.clone() {
        let released = buttons.just_released(MouseButton::Left);
        match a {
            DragTab(id, origin, previous) => {
                if previous.is_none() && origin.distance(pos) < 5. {
                    if released {
                        let action = if id == v.project {
                            Show(Overlay::Project)
                        } else {
                            Action::Project(id)
                        };
                        v.act(action, &mut port, &mut exit);
                    }
                } else {
                    let target = v
                        .boxes
                        .iter()
                        .filter_map(|(r, a)| match a {
                            ProjectTab(id) => Some((*id, (r.center().x - pos.x).abs() as u32)),
                            _ => None,
                        })
                        .min_by_key(|(_, d)| *d)
                        .map(|(id, _)| id);
                    if released && (0.0..=60.).contains(&pos.y) {
                        let tabs = &v.state.workspace.projects;
                        if let Some(from) = tabs.iter().position(|p| p.id == id)
                            && let Some(to) = tabs.iter().position(|p| Some(p.id) == target)
                            && from != to
                        {
                            v.edit(&mut port, Edit::MoveProject(id, to as i32 - from as i32));
                        }
                    } else {
                        v.drag = Some(DragTab(id, origin, target));
                    }
                    v.dirty = true;
                }
            }
            QuickHeight => {
                let percent = ((v.size.y - 40. - pos.y) * 100. / v.size.y)
                    .round()
                    .clamp(15., 70.) as u16;
                v.dirty = true;
                v.quick_preview = (!released).then_some(percent);
                if released {
                    let mut settings = v.state.workspace.settings.clone();
                    settings.preferences.quick_height = percent;
                    v.edit(&mut port, Edit::Settings(settings));
                }
            }
            Resize(id, x) => {
                let width = (pos.x - x).clamp(320., 2560.);
                if released {
                    v.edit(&mut port, Edit::Width(id, width))
                } else if let Some(c) = v
                    .state
                    .workspace
                    .projects
                    .iter_mut()
                    .flat_map(|p| &mut p.cards)
                    .find(|c| c.tree.contains(id))
                {
                    c.width = width;
                    v.dirty = true
                }
            }
            Divide(id, path, axis, r) => {
                let rel = (pos - r.min) / r.size();
                let ratio = if axis == Axis::Rows { rel.y } else { rel.x };
                let edit = Edit::Divider(id, path, ratio);
                if released {
                    v.edit(&mut port, edit)
                } else {
                    let revision = v.state.workspace.revision;
                    let _ = v.state.workspace.edit(edit);
                    v.state.workspace.revision = revision;
                    v.dirty = true
                }
            }
            SelectText(id) => {
                if let Some(r) = v.positions.get(&id)
                    && let Some((_, t, g, image)) = terms.iter().find(|(p, _, _, _)| p.0 == id)
                {
                    let (x, y) = cell(terminal_rect(*r, image.size().as_vec2()), pos, g);
                    if released {
                        t.pointer_up(x, y)
                    } else if !buttons.just_pressed(MouseButton::Left) {
                        t.pointer_drag(x, y, shift)
                    }
                }
            }
            _ => {}
        }
        if released {
            v.drag = None
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cursor_mapping_accounts_for_a_letterboxed_terminal() {
        let grid = TerminalGrid::new((80, 24));
        let area = Rect::from_corners(Vec2::ZERO, Vec2::splat(500.));
        let r = terminal_rect(area, Vec2::new(1000., 500.));
        assert_eq!(r.min, Vec2::new(0., 125.));
        assert_eq!(cell(r, Vec2::new(250., 126.), &grid), (40, 0));
        assert_eq!(cell(r, Vec2::new(499., 374.), &grid), (79, 23));
        assert_eq!(terminal_rect(area, Vec2::ZERO), area);
    }
    struct TestClient;
    impl Client for TestClient {
        type Shell = NetworkShell;
        fn snapshot(&mut self) -> Option<Snapshot> {
            None
        }
        fn send(&mut self, _: Request) -> Result<(), String> {
            Ok(())
        }
        fn reply(&mut self) -> Option<Reply> {
            None
        }
        fn shell(&mut self, _: Id) -> Option<NetworkShell> {
            None
        }
    }
    use super::*;
    use bevy::input::{ButtonState, keyboard::Key};
    use hyperui::terminal::ShellRequest;

    #[test]
    fn background_tab_menu_targets_that_project_without_switching() {
        let mut v = View {
            size: Vec2::new(900., 600.),
            dirty: true,
            ..default()
        };
        v.state
            .workspace
            .edit(Edit::Project("/one".into()))
            .unwrap();
        let other = v
            .state
            .workspace
            .edit(Edit::Project("/two".into()))
            .unwrap()
            .unwrap();
        v.select(other);
        let active = v.project;
        let mut app = App::new();
        app.insert_resource(v)
            .insert_resource(Port(Box::new(TestClient)))
            .init_resource::<Time<Real>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<MouseWheel>()
            .add_systems(Update, (pointer, draw::layout).chain());
        app.world_mut().spawn(Window::default());
        app.update();
        let mut v = app.world_mut().resource_mut::<View>();
        let tab = v
            .boxes
            .iter()
            .find(|(_, a)| matches!(a, ProjectTab(1)))
            .unwrap()
            .0;
        v.touch_position = Some(tab.center());
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Right);
        app.update();
        let mut v = app.world_mut().resource_mut::<View>();
        assert_eq!(v.project, active);
        assert!(matches!(v.overlay, Some(ProjectMenu(1, _))));
        assert_eq!(menus::rows(&v).len(), 5);
        let rename = v
            .boxes
            .iter()
            .find(|(_, a)| matches!(a, Show(RenameProject(1))))
            .unwrap()
            .0;
        assert!((tab.max.y..tab.max.y + 20.).contains(&rename.min.y));
        assert!(
            v.boxes
                .iter()
                .any(|(_, a)| matches!(a, Show(Confirm(Edit::CloseProject(1)))))
        );
        v.open(RenameProject(1));
        assert_eq!(v.input, "one");
        v.open(Overlay::Project);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
        app.update();
        let v = app.world().resource::<View>();
        assert!(
            v.boxes.iter().any(
                |(r, a)| matches!(a, Show(RenameProject(id)) if *id == active) && r.min.y > 150.
            )
        );
    }

    fn event(code: KeyCode, key: Key, text: &str) -> KeyboardInput {
        KeyboardInput {
            key_code: code,
            logical_key: key,
            text: Some(text.into()),
            state: ButtonState::Pressed,
            repeat: false,
            window: Entity::PLACEHOLDER,
        }
    }
    #[test]
    fn shortcuts_follow_the_recorder_and_keep_contextual_reload() {
        use KeyCode::*;
        let mut v = View::default();
        v.state.workspace.settings.profiles.clear();
        let mut port = Port(Box::new(TestClient));
        let id = v
            .state
            .workspace
            .edit(Edit::Project("/tmp".into()))
            .unwrap()
            .unwrap();
        v.select(id);
        let pc = cfg!(any(windows, target_os = "linux"));
        assert!(matches!(
            shortcut(&v, KeyR, !pc, pc, pc, false),
            Some(Show(Recent))
        ));
        assert!(matches!(
            shortcut(
                &v,
                if pc { ArrowUp } else { KeyCode::Tab },
                false,
                pc,
                true,
                !pc
            ),
            Some(Cycle(-1))
        ));
        v.preferences.recording = Some("Minimap");
        let e = event(KeyK, Key::Character("k".into()), "k");
        preferences::key(&mut v, &mut port, &e, !pc, pc, pc, false);
        assert!(v.toast.contains("Command palette"));
        assert_eq!(v.preferences.recording, Some("Minimap"));
        v.state
            .workspace
            .settings
            .preferences
            .bindings
            .insert("Minimap".into(), "⇧⌘B".into());
        assert!(matches!(
            shortcut(&v, KeyB, true, false, true, false),
            Some(Show(Map(..)))
        ));
        assert!(shortcut(&v, Period, true, false, false, false).is_none());
        let id = v
            .state
            .workspace
            .edit(Edit::Open {
                project: 1,
                after: None,
                content: PaneContent::Files("/tmp".into()),
            })
            .unwrap()
            .unwrap();
        v.select(id);
        assert!(shortcut(&v, KeyR, !pc, pc, pc, false).is_none());
    }

    #[test]
    fn vim_is_local_to_nonterminal_panes() {
        let mut v = View::default();
        v.state.workspace.settings.profiles.clear();
        let mut port = Port(Box::new(TestClient));
        let term = v
            .state
            .workspace
            .edit(Edit::Project("/tmp".into()))
            .unwrap()
            .unwrap();
        v.select(term);
        v.state.workspace.settings.preferences.vim = true;
        vim::toggle(&mut v);
        assert!(!vim::active(&v));
        let files = v
            .state
            .workspace
            .edit(Edit::Open {
                project: 1,
                after: None,
                content: PaneContent::Files("/tmp".into()),
            })
            .unwrap()
            .unwrap();
        v.select(files);
        vim::toggle(&mut v);
        vim::key(&mut v, &mut port, KeyCode::KeyV, false);
        assert_eq!(vim::indicator(&v).as_deref(), Some("VISUAL"));
        vim::key(&mut v, &mut port, KeyCode::KeyH, true);
        assert_eq!(v.active(), term);
        assert!(!vim::eligible(&v));
    }

    #[test]
    fn current_digits_target_the_active_card_and_all_keeps_its_scope() {
        let mut v = View::default();
        v.state.workspace.settings.profiles.clear();
        let first = v
            .state
            .workspace
            .edit(Edit::Project("/one".into()))
            .unwrap()
            .unwrap();
        let next = v
            .state
            .workspace
            .edit(Edit::Split(first, Axis::Rows))
            .unwrap()
            .unwrap();
        v.select(first);
        let second = event(KeyCode::Digit2, Key::Character("2".into()), "2");
        assert!(
            matches!(map_key(&mut v,MapScope::Current,None,&second),Some(Select(id)) if id==next)
        );
        let one = event(KeyCode::Digit1, Key::Character("1".into()), "1");
        assert!(map_key(&mut v, MapScope::All(None), None, &one).is_none());
        assert!(matches!(v.overlay, Some(Map(MapScope::All(Some(1)), None))));
        v.close();
        assert_eq!(v.active(), first);
    }

    #[test]
    fn find_on_quick_terminal_keeps_text_local_and_restores_focus() {
        let mut v = View::default();
        v.state.workspace.settings.profiles.clear();
        let first = v
            .state
            .workspace
            .edit(Edit::Project("/tmp".into()))
            .unwrap()
            .unwrap();
        v.select(first);
        v.state.workspace.edit(Edit::Quick(v.project)).unwrap();
        v.quick = true;
        let quick = v.active();
        assert_ne!(first, quick);
        let mut app = App::new();
        app.insert_resource(v)
            .insert_resource(Port(Box::new(TestClient)))
            .init_resource::<InputFocus>()
            .init_resource::<Time>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<KeyboardInput>()
            .add_plugins(TerminalPlugin)
            .add_systems(PreUpdate, (keys, terminal::sync, focus).chain());
        let w = app
            .world_mut()
            .spawn(Window {
                focused: true,
                ..default()
            })
            .id();
        let (shell, bridge) = NetworkShell::channel();
        let panel = app
            .world_mut()
            .spawn((Panel(quick), Terminal::new(shell).unwrap()))
            .id();
        bridge
            .output
            .send(Ok(
                format!("needle\r\n{}NEEDLE", "row\r\n".repeat(45)).into_bytes()
            ))
            .unwrap();
        app.update();
        let send = |app: &mut App, mut key: KeyboardInput| {
            key.window = w;
            app.world_mut().write_message(key);
        };
        let pc = cfg!(any(windows, target_os = "linux"));
        let cmd = if pc {
            event(KeyCode::ControlLeft, Key::Control, "")
        } else {
            event(KeyCode::SuperLeft, Key::Super, "")
        };
        let shift = event(KeyCode::ShiftLeft, Key::Shift, "");
        send(&mut app, cmd.clone());
        if pc {
            send(&mut app, shift.clone());
        }
        send(
            &mut app,
            event(KeyCode::KeyG, Key::Character("g".into()), "g"),
        );
        if pc {
            send(
                &mut app,
                KeyboardInput {
                    state: ButtonState::Released,
                    ..shift
                },
            );
        }
        send(
            &mut app,
            KeyboardInput {
                state: ButtonState::Released,
                ..cmd
            },
        );
        send(
            &mut app,
            event(KeyCode::KeyN, Key::Character("n".into()), "needle"),
        );
        app.update();
        let v = app.world().resource::<View>();
        assert!(matches!(v.overlay,Some(TerminalFind(id)) if id == quick));
        assert_eq!((v.terminal.result.current, v.terminal.result.total), (2, 2));
        send(&mut app, event(KeyCode::Enter, Key::Enter, "\r"));
        app.update();
        assert_eq!(app.world().resource::<View>().terminal.result.current, 1);
        assert!(app.world().get::<Terminal>(panel).unwrap().display_offset() > 0);
        send(&mut app, event(KeyCode::Escape, Key::Escape, ""));
        app.update();
        app.update();
        assert!(
            bridge
                .requests
                .try_iter()
                .all(|op| matches!(op, ShellRequest::Resize(_)))
        );
        send(
            &mut app,
            event(KeyCode::KeyX, Key::Character("x".into()), "x"),
        );
        app.update();
        assert_eq!(
            bridge.requests.try_recv().unwrap(),
            ShellRequest::Input(b"x".to_vec())
        );
        assert_eq!(
            app.world().get::<Terminal>(panel).unwrap().display_offset(),
            0
        );
    }

    #[test]
    fn fast_minimap_chord_selects_nested_pane_without_shell_input() {
        let mut v = View::default();
        v.state.workspace.settings.profiles.clear();
        let first = v
            .state
            .workspace
            .edit(Edit::Project("/one".into()))
            .unwrap()
            .unwrap();
        let second = v
            .state
            .workspace
            .edit(Edit::Project("/two".into()))
            .unwrap()
            .unwrap();
        let split = v
            .state
            .workspace
            .edit(Edit::Split(second, Axis::Columns))
            .unwrap()
            .unwrap();
        let target = v
            .state
            .workspace
            .edit(Edit::Split(split, Axis::Rows))
            .unwrap()
            .unwrap();
        v.select(first);
        let mut app = App::new();
        app.insert_resource(v)
            .insert_resource(Port(Box::new(TestClient)))
            .init_resource::<InputFocus>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<KeyboardInput>()
            .add_plugins(TerminalPlugin)
            .add_systems(PreUpdate, (keys, focus).chain());
        let w = app
            .world_mut()
            .spawn(Window {
                focused: true,
                ..default()
            })
            .id();
        let mut outputs = vec![];
        for id in [first, second, split, target] {
            let (shell, bridge) = NetworkShell::channel();
            app.world_mut()
                .spawn((Panel(id), Terminal::new(shell).unwrap()));
            outputs.push(bridge);
        }
        app.update();
        let pc = cfg!(any(windows, target_os = "linux"));
        let cmd = if pc {
            event(KeyCode::ControlLeft, Key::Control, "")
        } else {
            event(KeyCode::SuperLeft, Key::Super, "")
        };
        let shift = event(KeyCode::ShiftLeft, Key::Shift, "");
        for mut key in [
            cmd.clone(),
            shift.clone(),
            if pc {
                event(KeyCode::KeyM, Key::Character("M".into()), "M")
            } else {
                event(KeyCode::Period, Key::Character(">".into()), ">")
            },
            KeyboardInput {
                state: ButtonState::Released,
                ..shift
            },
            KeyboardInput {
                state: ButtonState::Released,
                ..cmd
            },
            event(KeyCode::Digit2, Key::Character("2".into()), "2"),
            event(KeyCode::KeyA, Key::Character("a".into()), "a"),
            event(KeyCode::Digit3, Key::Character("3".into()), "3"),
        ] {
            key.window = w;
            app.world_mut().write_message(key);
        }
        app.update();
        assert_eq!(app.world().resource::<View>().active(), target);
        app.update();
        for bridge in &outputs {
            assert!(
                bridge
                    .requests
                    .try_iter()
                    .all(|op| matches!(op, ShellRequest::Resize(_)))
            )
        }
        let mut k = event(KeyCode::KeyX, Key::Character("x".into()), "x");
        k.window = w;
        app.world_mut().write_message(k);
        app.update();
        assert_eq!(
            outputs.last().unwrap().requests.try_recv().unwrap(),
            ShellRequest::Input(b"x".to_vec())
        );
    }
}
