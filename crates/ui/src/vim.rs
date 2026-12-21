//! Modal navigation is client-local. A terminal (including Quick Terminal)
//! never participates, even if a different pane was left in Normal mode.
use super::*;

#[derive(Default)]
pub struct State {
    pane: Option<Id>,
    visual: bool,
    count: usize,
    g: bool,
    scroll: Option<(Id, Motion, usize)>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Up,
    Down,
    Left,
    Right,
    Top,
    Bottom,
    Start,
    End,
    PageUp,
    PageDown,
    Open,
    Search,
    Copy,
    Reload,
    Back,
    Forward,
    ZoomIn,
    ZoomOut,
}

pub fn eligible(v: &View) -> bool {
    v.state.workspace.settings.preferences.vim
        && v.state
            .workspace
            .pane(v.active())
            .is_some_and(|p| p.agent.is_some() || p.content.is_some())
}
pub fn active(v: &View) -> bool {
    v.vim.pane == Some(v.active()) && eligible(v)
}
pub fn toggle(v: &mut View) {
    if !eligible(v) {
        return;
    }
    let enter = !active(v);
    v.vim = State {
        pane: enter.then_some(v.active()),
        ..default()
    };
    v.dirty = true;
    v.restore = true;
    v.focus = true;
}
pub fn indicator(v: &View) -> Option<String> {
    if !eligible(v) {
        return None;
    }
    if !active(v) {
        return Some("INSERT".into());
    }
    let mut label = if v.vim.visual { "VISUAL" } else { "NORMAL" }.to_owned();
    if v.vim.count > 0 {
        label.push_str(&format!("  {}", v.vim.count));
    }
    if v.vim.g {
        label.push_str(" g");
    }
    Some(label)
}
pub fn key(v: &mut View, port: &mut Port, k: KeyCode, shift: bool) {
    use KeyCode::*;
    use Motion::Open;
    use Motion::*;
    v.restore = true;
    v.dirty = true;
    if matches!(k, ShiftLeft | ShiftRight) {
        return;
    }
    let id = v.active();
    let content = v.state.workspace.pane(id).and_then(|p| p.content.clone());
    if !shift
        && let Some(n) = [
            Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
        ]
        .iter()
        .position(|key| k == *key)
        && (n > 0 || v.vim.count > 0)
    {
        v.vim.count = (v.vim.count * 10 + n).min(999);
        return;
    }
    let g = std::mem::take(&mut v.vim.g);
    if k == KeyG && !shift && !g {
        v.vim.g = true;
        return;
    }
    let n = std::mem::take(&mut v.vim.count).max(1);
    let motion = match k {
        Escape => {
            v.vim.visual = false;
            return;
        }
        KeyI => {
            toggle(v);
            return;
        }
        KeyV if matches!(content, Some(PaneContent::Files(_))) => {
            v.vim.visual = !v.vim.visual;
            return;
        }
        KeyH | KeyL if shift && !matches!(content, Some(PaneContent::Browser(_))) => {
            if let Some(project) = v.current() {
                let cards = &project.cards;
                if let Some(i) = cards.iter().position(|c| c.tree.contains(id)) {
                    let step = if k == KeyL { n as i32 } else { -(n as i32) };
                    let dest = (i as i32 + step).rem_euclid(cards.len() as i32) as usize;
                    let pane = cards[dest].tree.first();
                    v.select(pane);
                    v.request(port, Command::Remember(v.project, pane));
                    if eligible(v) {
                        v.vim.pane = Some(pane);
                    }
                }
            }
            return;
        }
        KeyH if shift => Back,
        KeyL if shift => Forward,
        KeyH | ArrowLeft => Left,
        KeyL | ArrowRight => Right,
        KeyJ | ArrowDown => Down,
        KeyK | ArrowUp => Up,
        KeyG if shift => Bottom,
        KeyG => Top,
        Digit4 if shift => Motion::End,
        Digit0 => Start,
        KeyD | KeyCode::PageDown => Motion::PageDown,
        KeyU | KeyCode::PageUp => Motion::PageUp,
        KeyO | Enter | NumpadEnter => Open,
        KeyY => Motion::Copy,
        KeyR => Reload,
        Slash => Search,
        Equal => ZoomIn,
        Minus => ZoomOut,
        _ => return,
    };
    match content {
        Some(PaneContent::Files(_)) => {
            files::navigate(v, port, id, motion, n, v.vim.visual);
            if motion == Search {
                toggle(v);
            }
            if matches!(motion, Open | Motion::Copy | Left | Right | Start) {
                v.vim.visual = false;
            }
        }
        Some(PaneContent::Image(_)) => images::navigate(&mut v.images, id, motion, n),
        Some(PaneContent::Browser(_)) => {
            if motion == Open {
                toggle(v);
            }
            #[cfg(target_arch = "wasm32")]
            browser::navigate(id, motion, n);
            #[cfg(all(target_os = "macos", not(feature = "portable")))]
            if v.state
                .workspace
                .pane(id)
                .is_some_and(|p| !use_host_browser(p))
            {
                browser::navigate(id, motion, n);
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            if motion == Open {
                v.open(Overlay::MacPath(PathUse::Address(id)));
            } else {
                v.browser_motion = Some((id, motion));
            }
        }
        None if motion == Open => toggle(v),
        None => v.vim.scroll = Some((id, motion, n)),
    }
}

pub(super) fn scroll(
    mut v: ResMut<View>,
    panels: Query<&Panel>,
    mut history: Query<(&ChildOf, &ComputedNode, &mut ScrollPosition), With<design::Scrollable>>,
) {
    let Some((id, motion, n)) = v.vim.scroll.take() else {
        return;
    };
    for (parent, node, mut scroll) in &mut history {
        if panels.get(parent.parent()).is_ok_and(|p| p.0 == id) {
            let scale = node.inverse_scale_factor();
            let page = node.size().y * scale;
            let max = (node.content_size().y * scale - page).max(0.);
            let delta = match motion {
                Motion::Up => -38.,
                Motion::Down => 38.,
                Motion::PageUp => -page,
                Motion::PageDown => page,
                Motion::Top | Motion::Start => -max,
                Motion::Bottom | Motion::End => max,
                _ => return,
            };
            scroll.0.y = (scroll.0.y + delta * n as f32).clamp(0., max);
        }
    }
}
