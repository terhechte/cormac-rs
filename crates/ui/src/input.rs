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
    use KeyCode::*;
    if ctrl && key == Space {
        return Some(Max);
    }
    if alt && key == KeyCode::Tab {
        return Some(Cycle(if shift { -1 } else { 1 }));
    }
    if !cmd {
        return None;
    }
    if let Some(i) = digit(key) {
        return v
            .state
            .workspace
            .projects
            .get(i)
            .map(|p| Action::Project(p.id));
    }
    Some(match key {
        KeyQ => Quit,
        KeyN if alt => NewProject,
        KeyN => Show(Picker(shift)),
        KeyC if shift => NewAgent,
        KeyK => Show(Palette),
        KeyF if alt => OpenPane(false, PaneContent::Files(String::new())),
        KeyF => Show(Search),
        #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
        KeyT => OpenPane(false, PaneContent::Browser(String::new())),
        #[cfg(not(target_arch = "wasm32"))]
        KeyO => PickImage,
        KeyA if shift => Show(Center),
        Period => Show(Map(
            if shift {
                MapScope::All(None)
            } else {
                MapScope::Current
            },
            None,
        )),
        Comma => Show(Settings),
        Slash => Show(Overlay::Help),
        KeyD => Change(Edit::Split(
            v.pane,
            if shift { Axis::Columns } else { Axis::Rows },
        )),
        KeyW if shift => Show(Confirm(Edit::CloseProject(v.project))),
        KeyW if ctrl => Show(Confirm(Edit::ClosePane(v.pane))),
        KeyW => Show(Confirm(Edit::CloseCard(v.pane))),
        BracketRight if shift => Action::Tab(1),
        BracketLeft if shift => Action::Tab(-1),
        BracketRight => Step(1),
        BracketLeft => Step(-1),
        ArrowRight if ctrl => Change(Edit::Move(v.pane, 1)),
        ArrowLeft if ctrl => Change(Edit::Move(v.pane, -1)),
        Backquote => Quick,
        _ => return None,
    })
}
pub fn keys(
    mut events: MessageReader<KeyboardInput>,
    keys: Res<ButtonInput<KeyCode>>,
    mut view: ResMut<View>,
    mut port: ResMut<Port>,
    mut exit: MessageWriter<AppExit>,
    terms: Query<(&Panel, &Terminal)>,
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
                    if matches!(o, Palette | Search | RenameProject | Profile | MacPath(_)) {
                        v.input.push_str(&text);
                        v.dirty = true;
                        if matches!(o, Search) {
                            v.search_delay = Some(0.12)
                        }
                    }
                } else if let Some((_, term)) = terms.iter().find(|(p, _)| p.0 == id) {
                    term.paste(&text)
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
        #[cfg(target_arch = "wasm32")]
        if (cmd || ctrl && shift)
            && k == KeyV
            && (v.overlay.is_some() || !v.state.chats.contains_key(&v.active()))
        {
            v.paste = Some((
                v.active(),
                bevy::clipboard::Clipboard::default().fetch_text(),
            ));
            v.restore = true;
            continue;
        }
        if cmd && k == KeyQ {
            action = Some(Quit)
        } else if let Some(o) = v.overlay.clone() {
            v.restore = true;
            if k == Escape || cmd && k == Period {
                action = Some(Dismiss)
            } else if let Map(project, card) = o {
                if !e.repeat {
                    action = map_key(v, project, card, e)
                }
            } else if matches!(o, Detail(_)) {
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
                    v.skip = v
                        .choice
                        .saturating_sub((((v.size.y - 200.) / 38.) as usize).clamp(2, 6) - 1);
                    v.dirty = true
                } else if matches!(k, Enter | NumpadEnter) {
                    action = rows.get(v.choice).map(|r| r.2.clone())
                } else if matches!(o, Picker(_)) && digit(k).is_some() {
                    action = rows.get(digit(k).unwrap()).map(|r| r.2.clone())
                } else if matches!(o, Palette | Search | RenameProject | Profile | MacPath(_)) {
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
                    if matches!(o, Search) {
                        v.last_search = 0;
                        v.results.clear();
                        v.search_delay = Some(0.12);
                    }
                }
            }
        } else if let Some(a) = shortcut(v, k, cmd, ctrl, shift, alt) {
            if !e.repeat {
                action = Some(a)
            }
            v.restore = true
        } else if cmd && let Some((_, t)) = terms.iter().find(|(p, _)| p.0 == v.active()) {
            if k == KeyC {
                if let Some(s) = t.selection_text() {
                    copy(s)
                }
                v.restore = true
            }
            if k == KeyV {
                t.paste(&paste());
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
#[allow(clippy::too_many_arguments)]
pub fn pointer(
    mut events: MessageReader<MouseWheel>,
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
    let Some(pos) = w.cursor_position() else {
        if !buttons.pressed(MouseButton::Left) {
            v.drag = None;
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
            let max = match o {
                Detail(_) => draw::lines(&v.detail, v.size.x).len(),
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
    if buttons.just_pressed(MouseButton::Left) {
        let hit = v
            .boxes
            .iter()
            .rev()
            .find(|(r, _)| r.contains(pos))
            .map(|(_, a)| a.clone());
        if let Some(a) = hit {
            v.restore = true;
            match a {
                Resize(..) | Divide(..) => v.drag = Some(a),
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
                    t.pointer_down(x, y, shift);
                    v.drag = Some(SelectText(id))
                }
            }
        }
    }
    if let Some(a) = v.drag.clone() {
        let released = buttons.just_released(MouseButton::Left);
        match a {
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
    fn current_digits_target_the_active_card_and_all_keeps_its_scope() {
        let mut v = View::default();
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
    fn fast_minimap_chord_selects_nested_pane_without_shell_input() {
        let mut v = View::default();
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
        let cmd = event(KeyCode::SuperLeft, Key::Super, "");
        let shift = event(KeyCode::ShiftLeft, Key::Shift, "");
        for mut key in [
            cmd.clone(),
            shift.clone(),
            event(KeyCode::Period, Key::Character(">".into()), ">"),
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
