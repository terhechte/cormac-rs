mod compact;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod devices;
pub(super) mod minimap;
pub(super) mod settings;
mod term;
use super::*;
use Action::*;
use Overlay::*;

pub fn bounds(r: Rect) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(r.min.x),
        top: px(r.min.y),
        width: px(r.width()),
        height: px(r.height()),
        ..default()
    }
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, x + w.max(0.), y + h.max(0.))
}
fn inset(r: Rect, d: f32) -> Rect {
    rect(
        r.min.x + d,
        r.min.y + d,
        r.width() - 2. * d,
        r.height() - 2. * d,
    )
}
fn short(s: &str, n: usize) -> String {
    let mut chars = s.chars();
    let mut out: String = chars.by_ref().take(n).collect();
    if chars.next().is_some() {
        out.push('…')
    }
    out
}
pub fn lines(text: &str, width: f32) -> Vec<String> {
    let n = ((width.min(780.) - 80.) / 8.4).max(15.) as usize;
    let mut result = vec![];
    for line in text.lines() {
        let mut chars = line.chars().peekable();
        if chars.peek().is_none() {
            result.push(String::new())
        }
        while chars.peek().is_some() {
            result.push(chars.by_ref().take(n).collect())
        }
    }
    result
}
struct Canvas<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    hits: Vec<(Rect, Action)>,
    z: i32,
}
impl Canvas<'_, '_, '_> {
    fn surface(&mut self, r: Rect, color: Tok, radius: f32) -> Entity {
        self.commands
            .spawn((
                Chrome,
                Node {
                    border_radius: BorderRadius::all(px(radius)),
                    overflow: Overflow::clip(),
                    align_items: AlignItems::Center,
                    ..bounds(r)
                },
                GlobalZIndex(self.z),
                Bg(color),
                Pickable::IGNORE,
            ))
            .id()
    }
    fn label(&mut self, r: Rect, title: impl Into<String>, color: Tok, size: f32, bold: bool) {
        let s = title.into();
        let e = self
            .commands
            .spawn((
                Chrome,
                Node {
                    overflow: Overflow::clip(),
                    align_items: AlignItems::Center,
                    ..bounds(r)
                },
                GlobalZIndex(self.z + 1),
                Pickable::IGNORE,
            ))
            .id();
        self.commands.spawn((
            ChildOf(e),
            design::text(
                s,
                if bold {
                    design::font_bold(size)
                } else {
                    design::font(size)
                },
                color,
            ),
            TextLayout::no_wrap(),
        ));
    }
    fn button(&mut self, r: Rect, name: &str, a: Action, selected: bool) {
        let id = self.surface(r, if selected { Tok::Accent } else { Tok::Field }, 7.);
        self.commands
            .entity(id)
            .remove::<Pickable>()
            .insert(HoverBg(if selected {
                Tok::AccentHover
            } else {
                Tok::FieldHover
            }));
        self.commands.entity(id).insert(Node {
            border_radius: BorderRadius::all(px(7)),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            overflow: Overflow::clip(),
            ..bounds(r)
        });
        self.commands.spawn((
            ChildOf(id),
            design::text(
                name.to_owned(),
                design::font_bold(12.),
                if selected { Tok::OnAccent } else { Tok::Text },
            ),
            TextLayout::no_wrap(),
        ));
        self.hits.push((r, a));
    }
}
pub fn layout(mut commands: Commands, old: Query<Entity, With<Chrome>>, mut view: ResMut<View>) {
    let v = &mut *view;
    if !v.dirty {
        return;
    }
    v.dirty = false;
    for entity in &old {
        commands.entity(entity).despawn();
    }
    let mut c = Canvas {
        commands: &mut commands,
        hits: vec![],
        z: -4,
    };
    v.positions.clear();
    v.input_rect = None;
    let (w, h) = (v.size.x, v.size.y);
    c.surface(rect(0., 0., w, h), Tok::Canvas, 0.);
    if v.compact() {
        compact::draw(&mut c, v);
    } else {
        desktop(&mut c, v);
    }
    let project = v.current();
    if project.as_ref().is_none_or(|p| p.cards.is_empty()) {
        c.label(
            rect(w / 2. - 120., h / 2. - 58., 300., 35.),
            "Your workspace",
            Tok::Text,
            22.,
            true,
        );
        c.button(
            rect(w / 2. - 120., h / 2., 110., 34.),
            "Open project",
            NewProject,
            true,
        );
        if project.is_some() {
            c.button(
                rect(w / 2., h / 2., 120., 34.),
                "Create card",
                Show(Picker(false)),
                false,
            );
        }
    }
    if let Some(o) = v.overlay.clone() {
        overlay(&mut c, v, &o)
    } else if v.terminal.scrolled
        && let Some(area) = v.positions.get(&v.active())
    {
        let visible = area.intersect(rect(0., 0., w, h));
        let height = if v.compact() { 38. } else { 28. };
        if visible.width() > 137. && visible.height() > height + 12. {
            c.z = 5;
            c.button(
                rect(
                    visible.max.x - 132.,
                    visible.max.y - height - 8.,
                    124.,
                    height,
                ),
                "↓  Live output",
                TerminalTask(terminal::Task::Live),
                true,
            );
        }
    }
    if !v.toast.is_empty() {
        c.z = 31;
        c.surface(rect(12., h - 37., w - 24., 33.), Tok::DangerSoft, 8.);
        c.label(
            rect(23., h - 37., w - 48., 33.),
            &v.toast,
            Tok::Danger,
            13.,
            true,
        );
    }
    v.boxes = c.hits;
}
fn desktop(c: &mut Canvas, v: &mut View) {
    let (w, h) = (v.size.x, v.size.y);
    c.z = -3;
    c.surface(rect(0., 0., w, 50.), Tok::Panel, 0.);
    c.surface(rect(0., 49., w, 1.), Tok::Border, 0.);
    c.z = 0;
    let start = if cfg!(target_os = "macos") { 84. } else { 12. };
    let mut x = start;
    let tabs = &v.state.workspace.projects;
    let count = (((w - start - 336.) / 114.) as usize).max(1);
    let offset = tabs
        .iter()
        .position(|p| p.id == v.project)
        .unwrap_or(0)
        .saturating_sub(count - 1);
    for p in tabs.iter().skip(offset).take(count) {
        let active = v.project == p.id;
        let area = rect(x, 10., 110., 30.);
        let e = c.surface(area, if active { Tok::FieldRaised } else { Tok::Panel }, 8.);
        c.commands
            .entity(e)
            .remove::<Pickable>()
            .insert(HoverBg(Tok::FieldHover));
        c.hits.push((area, ProjectTab(p.id)));
        if let Some(DragTab(source, _, Some(dest))) = v.drag
            && dest == p.id
            && source != dest
        {
            let from = tabs.iter().position(|t| t.id == source);
            let to = tabs.iter().position(|t| t.id == dest);
            let line = if from < to {
                area.max.x + 1.
            } else {
                area.min.x - 3.
            };
            c.surface(rect(line, 9., 3., 32.), Tok::Accent, 1.5);
        }
        c.z = 1;
        minimap::swatch(c, rect(x + 9., 21., 8., 8.), p.color);
        c.label(
            rect(x + 23., 10., 79., 30.),
            short(&p.name, 11),
            if active { Tok::Text } else { Tok::Text2 },
            13.,
            active,
        );
        if p.panes()
            .any(|pane| v.state.chats.get(&pane.id).is_some_and(|s| s.attention))
        {
            c.surface(rect(x + 100., 14., 6., 6.), Tok::Warning, 3.);
        }
        c.z = 0;
        x += 114.;
    }
    c.button(rect(x, 11., 28., 28.), "+", NewProject, false);
    let attention = v.state.chats.values().filter(|chat| chat.attention).count();
    let mut right = w - 12.;
    for (name, width, action, selected) in [
        ("+ Card".to_string(), 68., Show(Picker(false)), true),
        (
            "Map".into(),
            48.,
            Show(Map(MapScope::All(None), None)),
            false,
        ),
        ("Find".into(), 50., Show(Search), false),
        (
            if attention > 0 {
                format!("Agents {attention}")
            } else {
                "Agents".into()
            },
            72.,
            Show(Center),
            attention > 0,
        ),
        (
            if cfg!(any(windows, target_os = "linux")) {
                "Menu".into()
            } else {
                preferences::binding(v, "Command palette", "⌘K").into()
            },
            56.,
            Show(Palette),
            false,
        ),
    ] {
        if right - width < x + 31. {
            break;
        }
        right -= width;
        c.button(rect(right, 11., width, 28.), &name, action, selected);
        right -= 6.;
    }
    let mut bottom = h - 32.;
    let project = v.current().cloned();
    let status_width = 330.;
    #[cfg(not(target_arch = "wasm32"))]
    let status_width = if v.web_enabled {
        c.z = 4;
        c.button(
            rect(w - 281., h - 29., 115., 23.),
            "Web on · Stop",
            Web(access::WebAction::Stop),
            true,
        );
        c.z = 0;
        status_width + 120.
    } else {
        status_width
    };
    if let Some(p) = &project {
        if v.quick
            && let Some(id) = p.quick
        {
            let height = (h * v
                .quick_preview
                .unwrap_or(v.state.workspace.settings.preferences.quick_height)
                as f32
                / 100.)
                .max(90.)
                .min((h - 205.).max(90.));
            bottom -= height + 8.;
            c.hits
                .push((rect(12., bottom - 6., w - 24., 10.), QuickHeight));
            c.surface(
                rect(w / 2. - 23., bottom - 4., 46., 3.),
                Tok::BorderStrong,
                1.5,
            );
            c.surface(rect(12., bottom, w - 24., height), Tok::Accent, 9.);
            c.label(
                rect(24., bottom, 200., 26.),
                "Quick Terminal",
                Tok::OnAccent,
                12.,
                true,
            );
            c.button(
                rect(w - 151., bottom + 2., 62., 22.),
                "Find",
                TerminalTask(terminal::Task::Find),
                false,
            );
            c.button(rect(w - 83., bottom + 2., 62., 22.), "Hide", Quick, false);
            v.positions
                .insert(id, rect(15., bottom + 26., w - 30., height - 29.));
        }
        let mut left = 12.;
        if v.reveal && !v.max {
            let mut offset = *v.scroll.get(&p.id).unwrap_or(&0.);
            for card in &p.cards {
                if card.tree.contains(v.pane) {
                    if left + card.width - offset > w - 12. {
                        offset = left + card.width - w + 12.
                    }
                    if left - offset < 12. {
                        offset = left - 12.
                    }
                    break;
                }
                left += card.width + 12.;
            }
            v.scroll.insert(p.id, offset.max(0.));
        }
        v.reveal = false;
        left = 12. - v.scroll.get(&p.id).copied().unwrap_or_default();
        for (i, card) in p.cards.iter().enumerate() {
            let active = card.tree.contains(v.pane);
            if v.max && !active {
                continue;
            }
            let width = if v.max { w - 24. } else { card.width };
            let x = if v.max { 12. } else { left };
            left += width + 12.;
            if x + width < 0. || x > w {
                continue;
            }
            let id = if active { v.pane } else { card.tree.first() };
            let r = rect(x, 62., width, bottom - 72.);
            let radius = v
                .state
                .workspace
                .settings
                .preferences
                .theme
                .as_ref()
                .and_then(|t| t.numbers.get("cornerRadius.card"))
                .copied()
                .unwrap_or(12.)
                .clamp(0., 24.);
            c.z = -2;
            c.surface(
                r,
                if active && !v.quick {
                    Tok::Accent
                } else {
                    Tok::BorderStrong
                },
                radius,
            );
            c.z = -1;
            c.surface(inset(r, 1.5), Tok::Panel, (radius - 1.).max(0.));
            c.z = 0;
            c.hits.push((rect(x, 62., width, 38.), Select(id)));
            c.label(
                rect(x + 14., 62., 32., 38.),
                format!("{:02}", i + 1),
                if active { Tok::AccentFg } else { Tok::Text3 },
                12.,
                true,
            );
            let leaves = card.tree.leaves();
            let name = leaves
                .iter()
                .find_map(|p| v.page_titles.get(&p.id))
                .unwrap_or(&card.title);
            let document = leaves.iter().find_map(|p| p.content.as_ref());
            let indent = if let Some(doc) = document {
                c.document_icon(Vec2::new(x + 52., 81.), doc);
                67.
            } else {
                45.
            };
            c.label(
                rect(x + indent, 62., width - indent - 155., 38.),
                name,
                if card
                    .tree
                    .leaves()
                    .iter()
                    .any(|l| v.state.chats.get(&l.id).is_some_and(|chat| chat.attention))
                {
                    Tok::Warning
                } else {
                    Tok::Text
                },
                14.,
                true,
            );
            for (j, (s, a)) in [
                ("×", Show(Confirm(Edit::CloseCard(id)))),
                ("•••", Show(Overlay::Card(id))),
                ("Split", Change(Edit::Split(id, Axis::Rows))),
            ]
            .into_iter()
            .enumerate()
            {
                c.button(
                    rect(x + width - 43. - j as f32 * 42., 69., 36., 24.),
                    s,
                    a,
                    false,
                )
            }
            let inside = rect(x + 4., 100., width - 8., r.height() - 42.);
            pane(c, v, &card.tree, inside, &mut vec![]);
            if !v.max {
                c.hits
                    .push((rect(x + width - 4., 62., 10., r.height()), Resize(id, x)))
            }
        }
        c.label(
            rect(
                15.,
                h - 32.,
                w - status_width - if vim::eligible(v) { 130. } else { 20. },
                28.,
            ),
            &p.root,
            Tok::Text2,
            12.,
            false,
        );
    }
    c.z = 4;
    c.label(
        rect(w - status_width, h - 32., 152., 28.),
        &v.state.indexing,
        Tok::Text3,
        11.,
        false,
    );
    c.button(
        rect(w - 160., h - 29., 100., 23.),
        "Quick Terminal",
        Quick,
        v.quick,
    );
    c.button(rect(w - 54., h - 29., 41., 23.), "⚙", Show(Settings), false);
    if let Some(mode) = vim::indicator(v) {
        c.button(
            rect(w - status_width - 110., h - 29., 100., 23.),
            &mode,
            ToggleVim,
            vim::active(v),
        );
    }
}
fn parts(r: Rect, axis: Axis, ratio: f32, gap: f32) -> (Rect, Rect, Rect) {
    let mut a = r;
    let mut b = r;
    let mut divider = r;
    let i = if axis == Axis::Rows { 1 } else { 0 };
    let mid = r.min[i] + r.size()[i] * ratio;
    a.max[i] = mid - gap / 2.;
    b.min[i] = mid + gap / 2.;
    divider.min[i] = a.max[i];
    divider.max[i] = b.min[i];
    (a, b, divider)
}
fn pane(c: &mut Canvas, v: &mut View, tree: &Tree, r: Rect, path: &mut Vec<bool>) {
    if r.width() < 4. || r.height() < 4. {
        return;
    }
    match tree {
        Tree::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let (a, b, d) = parts(r, *axis, *ratio, 6.);
            c.hits
                .push((d, Divide(tree.first(), path.clone(), *axis, r)));
            path.push(false);
            pane(c, v, first, a, path);
            path.pop();
            path.push(true);
            pane(c, v, second, b, path);
            path.pop();
        }
        Tree::Leaf(p) => {
            let id = p.id;
            let active = id == v.active();
            c.z = 0;
            c.surface(r, if active { Tok::AccentSoft } else { Tok::Field }, 6.);
            c.z = 1;
            let mut content = inset(r, 2.);
            if let Some(err) = v.state.errors.get(&id) {
                c.label(
                    rect(r.min.x + 8., r.min.y, r.width() - 90., 30.),
                    err,
                    Tok::Danger,
                    12.,
                    false,
                );
                c.button(
                    rect(r.max.x - 70., r.min.y, 66., 28.),
                    "Retry",
                    Send(Command::Retry(id)),
                    true,
                );
                content.min.y += 32.;
            } else if let Some(PaneContent::Browser(_)) = &p.content {
                #[cfg(any(
                    windows,
                    target_os = "linux",
                    all(target_os = "macos", feature = "portable")
                ))]
                {
                    let y = r.min.y + 3.;
                    let x = r.min.x + 4.;
                    for (n, (title, motion)) in [
                        ("‹", vim::Motion::Back),
                        ("›", vim::Motion::Forward),
                        ("Reload", vim::Motion::Reload),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        c.button(
                            rect(x + n as f32 * 32., y, if n == 2 { 56. } else { 29. }, 30.),
                            title,
                            Browse(id, motion),
                            false,
                        );
                    }
                    let address = p.content.as_ref().unwrap().location();
                    let area = rect(x + 124., y, r.width() - 132., 30.);
                    c.surface(area, Tok::FieldRaised, 7.);
                    c.label(
                        rect(area.min.x + 8., y, area.width() - 15., 30.),
                        if address.is_empty() {
                            "Enter address or search…"
                        } else {
                            address
                        },
                        Tok::Text,
                        13.,
                        false,
                    );
                    c.hits.push((area, Browse(id, vim::Motion::Open)));
                    content.min.y += 36.;
                }
                c.label(
                    rect(
                        content.min.x + 16.,
                        content.center().y - 16.,
                        content.width() - 32.,
                        32.,
                    ),
                    "Web browser",
                    Tok::Text2,
                    13.,
                    true,
                );
            } else if let Some(agent) = &p.agent {
                let chat = v.state.chats.get(&id);
                let permission = chat.and_then(|c| c.permission.as_ref());
                let pending = permission.is_some();
                let text = chat.map_or("Starting", |c| &c.status);
                let files = v.attachments.get(&id).map_or(0, Vec::len);
                let status = if files > 0 {
                    format!("{text} · {files} attached")
                } else {
                    [text, &agent.model, &agent.mode, &agent.effort]
                        .into_iter()
                        .filter(|v| !v.is_empty())
                        .collect::<Vec<_>>()
                        .join("   ·   ")
                };
                c.label(
                    rect(r.min.x + 9., r.min.y, r.width() - 170., 30.),
                    status,
                    Tok::Text2,
                    12.,
                    false,
                );
                c.button(
                    rect(r.max.x - 140., r.min.y + 2., 70., 25.),
                    if pending { "Review" } else { "Agent" },
                    if let Some(permission) = permission {
                        Show(Permission(id, permission.id))
                    } else {
                        Show(Options(id))
                    },
                    pending,
                );
                c.button(
                    rect(r.max.x - 65., r.min.y + 2., 61., 25.),
                    "Attach",
                    Attach(id),
                    false,
                );
                content.min.y += 31.;
            }
            if content.height() > 5. {
                v.positions.insert(id, content);
            }
        }
    }
}
fn overlay(c: &mut Canvas, v: &mut View, o: &Overlay) {
    let (w, h) = (v.size.x, v.size.y);
    c.hits.clear();
    c.z = 8;
    if matches!(o, TerminalFind(_)) {
        term::find(c, v);
        return;
    }
    c.commands.spawn((
        Chrome,
        bounds(rect(0., 0., w, h)),
        GlobalZIndex(7),
        BackgroundColor(Color::srgba(
            0.015,
            0.02,
            0.04,
            if matches!(o, Map(..)) { 0.12 } else { 0.52 },
        )),
    ));
    #[cfg(not(target_arch = "wasm32"))]
    if matches!(o, RemoteDevices) {
        devices::draw(c, v);
        return;
    }
    if matches!(o, ReviewPaste(_)) {
        term::paste_review(c, v);
        return;
    }
    if let Map(scope, pending) = o {
        minimap::draw(c, v, *scope, *pending);
        return;
    }
    if matches!(o, Settings) {
        settings::draw(c, v);
        return;
    }
    let field = matches!(
        o,
        Palette
            | Recent
            | FileSearch
            | Search
            | Agents(agents::Screen::Catalog | agents::Screen::Field(..))
            | Profile
            | RenameProject
            | MacPath(_)
    );
    let detail = matches!(o, Detail(_) | ToolDetail);
    let width = (w - if v.compact() { 16. } else { 48. }).min(
        if detail || matches!(o, Search | FileSearch | Agents(_) | Options(_) | Center) {
            780.
        } else {
            550.
        },
    );
    let rows = menus::rows(v);
    let header = if field { 110. } else { 60. };
    let pitch = if v.compact() { 46. } else { 38. };
    let count =
        (((h - header - if v.compact() { 36. } else { 90. }) / pitch) as usize).clamp(1, 12);
    let height = if detail {
        h - 80.
    } else {
        header + rows.len().clamp(1, count) as f32 * pitch + 16.
    };
    let x = (w - width) / 2.;
    let y = ((h - height) * 0.3).max(if v.compact() { 6. } else { 24. });
    c.surface(rect(x, y, width, height), Tok::Panel, 15.);
    c.z = 10;
    c.hits.push((rect(x, y, width, height), Ignore));
    c.label(
        rect(x + 20., y + 10., width - 100., 38.),
        menus::heading(v, o),
        Tok::Text,
        17.,
        true,
    );
    c.button(
        rect(x + width - 62., y + 14., 44., 26.),
        "Esc",
        Dismiss,
        false,
    );
    if field {
        v.input_rect = Some(rect(x + 15., y + 53., width - 30., 39.));
        c.surface(v.input_rect.unwrap(), Tok::Field, 8.);
        let text = if v.input.is_empty() {
            if matches!(o, Search) {
                "Search messages    project:   agent:   since:YYYY-MM-DD".into()
            } else if matches!(o, Agents(agents::Screen::Catalog)) {
                "Filter agents by name or description…".into()
            } else if matches!(o, FileSearch) {
                "File or folder name…".into()
            } else if matches!(o, Recent) {
                "Filter recent folders…".into()
            } else if matches!(o, MacPath(_)) {
                #[cfg(not(target_arch = "wasm32"))]
                let client_url = matches!(o, MacPath(PathUse::ClientUrl));
                #[cfg(target_arch = "wasm32")]
                let client_url = false;
                if client_url {
                    "https://your-site.example/cormac/".into()
                } else {
                    #[cfg(any(
                        windows,
                        target_os = "linux",
                        all(target_os = "macos", feature = "portable")
                    ))]
                    if matches!(o, MacPath(PathUse::Address(_))) {
                        "URL, localhost:3000 or search…".into()
                    } else {
                        "Absolute path on the host".into()
                    }
                    #[cfg(any(
                        target_arch = "wasm32",
                        all(target_os = "macos", not(feature = "portable"))
                    ))]
                    "Absolute path on the host".into()
                }
            } else {
                "Type here…".into()
            }
        } else {
            format!("{}|", v.input)
        };
        c.label(
            rect(x + 26., y + 53., width - 55., 39.),
            text,
            Tok::Text,
            14.,
            false,
        );
    }
    if detail {
        if let Detail(Some(hit)) = o {
            c.label(
                rect(x + 20., y + 49., width - 165., 28.),
                format!("{}    {}    {}", hit.source, hit.date, hit.folder),
                Tok::Text2,
                12.,
                false,
            );
            if !hit.launch.is_empty() && !hit.session.is_empty() {
                c.button(
                    rect(x + width - 141., y + 48., 122., 26.),
                    "Resume ACP",
                    Resume(hit.clone()),
                    true,
                )
            }
        }
        for (i, line) in lines(&v.detail, w)
            .iter()
            .skip(v.skip)
            .take(((height - 110.) / 21.) as usize)
            .enumerate()
        {
            c.label(
                rect(x + 22., y + 85. + i as f32 * 21., width - 44., 21.),
                line,
                Tok::Text,
                13.,
                false,
            )
        }
        return;
    }
    if rows.is_empty() {
        c.label(
            rect(x + 20., y + header, width - 40., 28.),
            "No matches",
            Tok::Text3,
            13.,
            false,
        )
    }
    for (i, (name, hint, a)) in rows.iter().enumerate().skip(v.skip).take(count) {
        let r = rect(
            x + 12.,
            y + header + (i - v.skip) as f32 * pitch,
            width - 24.,
            pitch - 3.,
        );
        let e = c.surface(
            r,
            if i == v.choice {
                Tok::AccentSoft
            } else {
                Tok::Panel
            },
            7.,
        );
        c.commands
            .entity(e)
            .remove::<Pickable>()
            .insert(HoverBg(Tok::FieldHover));
        c.hits.push((r, a.clone()));
        let hint_w = if hint.is_empty() {
            0.
        } else {
            (hint.chars().count() as f32 * 7. + 14.).min(width * 0.34)
        };
        let indent = if matches!(o, Picker(_)) && matches!(a, OpenPane(..) | NewCard(..)) {
            let center = Vec2::new(r.min.x + 18., r.center().y);
            match a {
                OpenPane(_, doc) => c.document_icon(center, doc),
                NewCard(_, agent) => c.kind_icon(
                    center,
                    agent.is_some(),
                    if agent.is_some() {
                        Color::srgb_u8(140, 126, 255)
                    } else {
                        Color::srgb_u8(48, 192, 104)
                    },
                ),
                _ => unreachable!(),
            }
            36.
        } else {
            10.
        };
        c.label(
            rect(
                r.min.x + indent,
                r.min.y,
                width - hint_w - 38. - indent,
                pitch - 3.,
            ),
            name,
            Tok::Text,
            13.,
            false,
        );
        if !hint.is_empty() {
            c.label(
                rect(r.max.x - hint_w, r.min.y, hint_w - 4., pitch - 3.),
                hint,
                Tok::Text2,
                12.,
                false,
            );
        }
    }
}
