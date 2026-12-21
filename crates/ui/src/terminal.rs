//! Terminal controls operate on the viewer's local emulator, including web mirrors.
use super::*;
use hyperui::terminal::FindStatus;

#[derive(Clone, Copy, Debug)]
pub enum Task {
    Find,
    Step(isize),
    Case,
    Clear,
    Top,
    Live,
    CopyOutput,
    Zoom(i16),
    Paste,
}

#[derive(Default)]
pub struct State {
    pub result: FindStatus,
    pub exact: bool,
    pub sizes: HashMap<Id, u16>,
    pub scrolled: bool,
    pub review: Option<(Entity, String)>,
    pending: Option<Task>,
    step: isize,
    pub refresh: f32,
}

pub fn eligible(v: &View) -> bool {
    v.current().is_some_and(|p| p.quick == Some(v.active()))
        || v.state
            .workspace
            .pane(v.active())
            .is_some_and(|p| p.agent.is_none() && p.content.is_none())
}

pub fn act(v: &mut View, task: Task) {
    use Task::*;
    if !eligible(v) {
        v.close();
        v.error("Select a terminal first".into());
        return;
    }
    v.dirty = true;
    match task {
        Find => {
            v.open(Overlay::TerminalFind(v.active()));
            v.terminal.refresh = 0.;
            v.terminal.result = default();
        }
        Step(n) => v.terminal.step += n,
        Case => {
            v.terminal.exact = !v.terminal.exact;
            v.terminal.refresh = 0.;
        }
        Clear => {
            v.input.clear();
            v.terminal.refresh = 0.;
        }
        Zoom(delta) => {
            let id = v.active();
            if delta == 0 {
                v.terminal.sizes.remove(&id);
            } else {
                let size = v
                    .terminal
                    .sizes
                    .entry(id)
                    .or_insert(v.state.workspace.settings.font);
                *size = size.saturating_add_signed(delta).clamp(10, 32);
            }
            v.close();
        }
        Paste => v.terminal.pending = Some(task),
        _ => {
            v.close();
            v.terminal.pending = Some(task);
        }
    }
}

pub fn paste(v: &mut View, entity: Entity, term: &Terminal, text: String) {
    if term.paste_is_safe(&text) {
        term.paste(&text);
    } else {
        v.open(Overlay::ReviewPaste(v.active()));
        v.terminal.review = Some((entity, text));
    }
}

pub fn append(v: &mut View, text: &str) {
    let remaining = 256usize.saturating_sub(v.input.chars().count());
    v.input
        .extend(text.chars().filter(|ch| !ch.is_control()).take(remaining));
    v.terminal.refresh = 0.;
    v.dirty = true;
}

pub fn sync(
    mut view: ResMut<View>,
    mut terms: Query<(Entity, &Panel, &mut Terminal)>,
    mut previous: Local<Option<Entity>>,
    time: Res<Time>,
) {
    let v = &mut *view;
    let active = v.active();
    let mut finding = matches!(v.overlay, Some(Overlay::TerminalFind(_)));
    let reviewing = matches!(v.overlay, Some(Overlay::ReviewPaste(_)));
    if matches!(v.overlay, Some(Overlay::TerminalFind(id) | Overlay::ReviewPaste(id)) if id != active || !eligible(v))
    {
        v.close();
        finding = false;
    }
    if let Some(old) = *previous
        && let Ok((_, panel, mut term)) = terms.get_mut(old)
        && (!finding || panel.0 != active)
    {
        term.clear_find();
    }
    let old = previous.take();
    let task = v.terminal.pending.take();
    let step = std::mem::take(&mut v.terminal.step);
    let Some((entity, _, mut term)) = terms.iter_mut().find(|(_, p, _)| p.0 == active) else {
        if finding || reviewing || task.is_some() {
            v.close();
            v.error("Terminal unavailable".into());
        }
        if v.terminal.scrolled {
            v.terminal.scrolled = false;
            v.dirty = true;
        }
        return;
    };
    if reviewing {
        if v.terminal
            .review
            .as_ref()
            .is_none_or(|(target, _)| *target != entity)
        {
            v.close();
        } else if matches!(task, Some(Task::Paste)) {
            if let Some((_, text)) = v.terminal.review.take() {
                term.paste(&text);
            }
            v.close();
        }
    }
    match task {
        Some(Task::Top) => term.scroll(term.history_size() as i32),
        Some(Task::Live) => term.scroll(-i32::MAX),
        Some(Task::CopyOutput) => input::copy(term.dump()),
        _ => {}
    }
    let scrolled = term.display_offset() != 0;
    if v.terminal.scrolled != scrolled {
        v.terminal.scrolled = scrolled;
        v.dirty = true;
    }
    if finding {
        *previous = Some(entity);
        if old != Some(entity)
            && v.input.is_empty()
            && let Some(s) = term.selection_text()
            && !s.trim().is_empty()
            && s.lines().count() == 1
        {
            append(v, s.trim_end());
        }
        // Keep the search live without rescanning a busy PTY every frame.
        v.terminal.refresh -= time.delta_secs();
        if v.terminal.refresh <= 0. || step != 0 || old != Some(entity) {
            let result = term.find(&v.input, v.terminal.exact, step);
            v.dirty |= result != v.terminal.result;
            v.terminal.result = result;
            v.terminal.refresh = 0.18;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyperui::terminal::{ShellRequest, TerminalPlugin};

    #[test]
    fn paste_review_requires_the_original_terminal_and_explicit_confirmation() {
        let mut app = App::new();
        let mut v = View::default();
        v.state.workspace.settings.profiles.clear();
        let id = v
            .state
            .workspace
            .edit(Edit::Project("/tmp".into()))
            .unwrap()
            .unwrap();
        v.select(id);
        let (shell, bridge) = NetworkShell::channel();
        let term = Terminal::new(shell).unwrap();
        let entity = app.world_mut().spawn_empty().id();
        let text = "one\ntwo";
        paste(&mut v, entity, &term, text.into());
        assert!(matches!(v.overlay, Some(Overlay::ReviewPaste(_))));
        app.world_mut().entity_mut(entity).insert((Panel(id), term));
        app.insert_resource(v)
            .init_resource::<Time>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<KeyboardInput>()
            .add_plugins(TerminalPlugin)
            .add_systems(PreUpdate, sync);
        app.update();
        assert!(
            bridge
                .requests
                .try_iter()
                .all(|op| matches!(op, ShellRequest::Resize(_)))
        );
        act(&mut app.world_mut().resource_mut::<View>(), Task::Paste);
        app.update();
        assert_eq!(
            bridge.requests.try_recv().unwrap(),
            ShellRequest::Input(b"one\rtwo".to_vec())
        );
        {
            let mut v = app.world_mut().resource_mut::<View>();
            assert!(v.terminal.review.is_none());
            v.open(Overlay::ReviewPaste(id));
            v.terminal.review = Some((Entity::PLACEHOLDER, text.into()));
            act(&mut v, Task::Paste);
        }
        app.update();
        assert!(bridge.requests.try_recv().is_err());
        assert!(app.world().resource::<View>().overlay.is_none());
    }

    #[test]
    fn zoom_is_per_pane_and_never_mutates_workspace_settings() {
        let mut v = View::default();
        v.state.workspace.settings.profiles.clear();
        let first = v
            .state
            .workspace
            .edit(Edit::Project("/tmp".into()))
            .unwrap()
            .unwrap();
        let second = v
            .state
            .workspace
            .edit(Edit::Split(first, Axis::Rows))
            .unwrap()
            .unwrap();
        let workspace = v.state.workspace.clone();
        v.select(first);
        act(&mut v, Task::Zoom(1));
        assert_eq!(v.terminal.sizes[&first], 16);
        assert!(!v.terminal.sizes.contains_key(&second));
        act(&mut v, Task::Zoom(0));
        assert!(v.terminal.sizes.is_empty());
        assert_eq!(v.state.workspace, workspace);
    }
}
