//! A viewer-local layout. Never resize a saved card or edit the split tree on rotation.
use super::*;

pub(super) fn draw(c: &mut Canvas, v: &mut View) {
    let (w, h) = (v.size.x, v.size.y);
    let tight = h < 400.;
    let project = v.current().cloned();
    let name = project.as_ref().map_or("Projects", |p| &p.name);
    c.z = 1;
    c.surface(rect(0., 0., w, 50.), Tok::Panel, 0.);
    let attention = v.state.chats.values().filter(|s| s.attention).count();
    let agents = if attention > 0 {
        format!("Agents {attention}")
    } else {
        "Agents".into()
    };
    c.button(
        rect(6., 5., w - 218., 40.),
        &short(name, ((w - 238.) / 8.).max(3.) as usize),
        Show(Map(MapScope::All(None), None)),
        false,
    );
    c.button(
        rect(w - 206., 5., 74., 40.),
        &agents,
        Show(Center),
        attention > 0,
    );
    c.icon_button(
        rect(w - 126., 5., 56., 40.),
        Icon::Menu,
        "Commands",
        Show(Palette),
    );
    c.button(
        rect(w - 64., 5., 58., 40.),
        "+ Card",
        Show(Picker(false)),
        true,
    );
    let bottom = if tight { h - 4. } else { h - 54. };
    if !tight {
        let span = (w - 12.) / 5.;
        for (i, (icon, name, action, selected)) in [
            (
                Icon::Grid,
                "Map",
                Show(Map(MapScope::All(None), None)),
                false,
            ),
            (Icon::Search, "Find", Show(Search), false),
            (Icon::Terminal, "Quick", Quick, v.quick),
            (Icon::Settings, "Settings", Show(Settings), false),
            (Icon::Folder, "Project", Show(Overlay::Project), false),
        ]
        .into_iter()
        .enumerate()
        {
            c.tool(
                rect(8. + i as f32 * span, h - 48., span - 4., 42.),
                Some(icon),
                name,
                action,
                if span >= 104. {
                    ButtonKind::Ghost
                } else {
                    ButtonKind::Icon(40.)
                },
                selected,
            );
        }
    }
    let Some(p) = project else { return };
    if v.quick
        && let Some(id) = p.quick
    {
        c.label(
            rect(14., 52., w - 160., 42.),
            "Quick Terminal",
            Tok::AccentFg,
            ty::strong(),
        );
        c.button(
            rect(w - 138., 53., 58., 40.),
            "Find",
            TerminalTask(terminal::Task::Find),
            false,
        );
        c.button(rect(w - 74., 53., 68., 40.), "Hide", Quick, false);
        v.positions.insert(id, rect(6., 96., w - 12., bottom - 96.));
        return;
    }
    let Some((i, card)) = p
        .cards
        .iter()
        .enumerate()
        .find(|(_, card)| card.tree.contains(v.pane))
        .or_else(|| p.cards.iter().enumerate().next())
    else {
        return;
    };
    let leaves = card.tree.leaves();
    let n = leaves.iter().position(|p| p.id == v.pane).unwrap_or(0);
    let leaf = leaves[n];
    let id = leaf.id;
    let title = v.page_titles.get(&id).unwrap_or(&card.title);
    let multiple = leaves.len() > 1;
    let end = if multiple { w - 148. } else { w - 97. };
    c.icon_button(
        rect(6., 53., 42., 40.),
        Icon::ChevronLeft,
        "Previous card",
        Step(-1),
    );
    c.label(
        rect(56., 52., end - 60., 42.),
        format!("{}/{}  {}", i + 1, p.cards.len(), title),
        Tok::Text,
        ty::strong(),
    );
    c.hits.push((
        rect(50., 52., end - 52., 42.),
        Show(Map(MapScope::Current, None)),
    ));
    if multiple {
        c.button(
            rect(end, 53., 46., 40.),
            &format!("{}/{}", n + 1, leaves.len()),
            Cycle(1),
            true,
        );
    }
    c.icon_button(
        rect(w - 97., 53., 44., 40.),
        Icon::More,
        "Card actions",
        Show(Overlay::Card(id)),
    );
    c.icon_button(
        rect(w - 48., 53., 42., 40.),
        Icon::ChevronRight,
        "Next card",
        Step(1),
    );
    let r = rect(5., 97., w - 10., bottom - 97.);
    c.z = -1;
    c.panel(r, radius::LG, false);
    if v.single_pane() {
        pane(c, v, &Tree::Leaf(leaf.clone()), inset(r, 2.), &mut vec![]);
    } else {
        pane(c, v, &card.tree, inset(r, 2.), &mut vec![]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn touch_rotation_keeps_selection_and_splits_local() {
        let mut v = View {
            touch: true,
            ..default()
        };
        let first = v
            .state
            .workspace
            .edit(Edit::Project("/demo".into()))
            .unwrap()
            .unwrap();
        let other = v
            .state
            .workspace
            .edit(Edit::Split(first, Axis::Columns))
            .unwrap()
            .unwrap();
        v.select(other);
        let before = v.state.workspace.clone();
        let mut app = App::new();
        app.insert_resource(v).add_systems(Update, layout);
        for (w, h, visible) in [
            (320., 640., 1),
            (820., 1024., 2),
            (844., 390., 1),
            (390., 420., 1),
        ] {
            let mut view = app.world_mut().resource_mut::<View>();
            view.dirty = true;
            view.size = Vec2::new(w, h);
            app.update();
            let view = app.world().resource::<View>();
            assert_eq!(view.positions.len(), visible);
            assert!(view.positions.contains_key(&other));
            assert!(
                view.positions
                    .values()
                    .all(|r| r.min.x >= 0. && r.max.x <= w && r.min.y >= 0. && r.max.y <= h)
            );
            assert!(view.state.workspace == before);
        }
    }
}
