mod compact;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod devices;
pub(super) mod minimap;
pub(super) mod settings;
mod term;
use super::*;
use Action::*;
use Overlay::*;
use bevy::window::SystemCursorIcon;
use design::{ButtonKind, Icon, metrics, radius, ty};
use hyperui::toolbar::Artwork;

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
    theme: Theme,
    palette: Option<&'a design::ThemeOverrides>,
}
impl Canvas<'_, '_, '_> {
    fn color(&self, token: Tok) -> Color {
        self.palette.map_or_else(
            || self.theme.color(token),
            |p| p.resolve(&self.theme, token),
        )
    }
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
    fn label(&mut self, r: Rect, title: impl Into<String>, color: Tok, font: TextFont) {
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
            design::text(s, font, color),
            TextLayout::no_wrap(),
        ));
    }
    fn popup(&mut self, r: Rect) {
        self.commands
            .spawn((Chrome, design::popup_surface(bounds(r))))
            .insert(GlobalZIndex(self.z));
        self.hits.push((r, Ignore));
    }

    fn row(&mut self, r: Rect, selected: bool, action: Action) {
        self.commands.spawn((
            Chrome,
            GlobalZIndex(self.z),
            design::popup_row(bounds(r), selected),
            design::PressedBg(Tok::FieldPressed),
        ));
        self.hits.push((r, action));
    }

    fn field(&mut self, r: Rect, focused: bool) {
        self.commands.spawn((
            Chrome,
            GlobalZIndex(self.z),
            design::field_surface(bounds(r), focused),
            design::HoverCursor(SystemCursorIcon::Text),
        ));
    }

    fn panel(&mut self, r: Rect, corner: f32, focused: bool) {
        self.commands.spawn((
            Chrome,
            GlobalZIndex(self.z),
            Pickable::IGNORE,
            design::panel_surface(
                Node {
                    border_radius: BorderRadius::all(px(corner)),
                    ..bounds(r)
                },
                focused,
            ),
        ));
    }

    fn tool(
        &mut self,
        r: Rect,
        icon: Option<Icon>,
        title: &str,
        action: Action,
        kind: ButtonKind,
        selected: bool,
    ) {
        // Keep the same region for keyboard, pointer, touch and drag routing.
        self.commands
            .spawn((
                Chrome,
                bounds(r),
                GlobalZIndex(self.z + 1),
                Pickable::IGNORE,
            ))
            .with_children(|p| {
                let id = design::spawn_button_in(
                    p,
                    Node {
                        width: percent(100),
                        height: percent(100),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    icon,
                    title,
                    kind,
                );
                p.commands().entity(id).insert((
                    design::Selected(selected),
                    design::HoverCursor(SystemCursorIcon::Pointer),
                ));
            });
        self.hits.push((r, action));
    }

    fn button(&mut self, r: Rect, name: &str, action: Action, primary: bool) {
        self.tool(
            r,
            None,
            name,
            action,
            if primary {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            },
            false,
        );
    }

    fn icon_button(&mut self, r: Rect, icon: Icon, help: &str, action: Action) {
        self.tool(
            r,
            Some(icon),
            help,
            action,
            ButtonKind::Icon(r.height()),
            false,
        );
    }

    fn artwork(&mut self, r: Rect, artwork: Artwork, tip: &str, action: Action) {
        self.commands.spawn((
            Chrome,
            GlobalZIndex(self.z),
            artwork,
            design::Tooltip::parse(tip),
            design::HoverCursor(SystemCursorIcon::Pointer),
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border_radius: BorderRadius::all(px(radius::LG)),
                ..bounds(r)
            },
        ));
        self.hits.push((r, action));
    }

    fn glyph(&mut self, at: Vec2, icon: Icon, color: Tok) {
        self.commands
            .spawn((
                Chrome,
                bounds(Rect::from_center_size(at, Vec2::splat(16.))),
                GlobalZIndex(self.z + 1),
                Pickable::IGNORE,
            ))
            .with_children(|p| {
                design::spawn_icon(p, icon, 16., color);
            });
    }

    fn segments(
        &mut self,
        area: Rect,
        options: &[&str],
        selected: usize,
        action: impl Fn(usize) -> Action,
    ) {
        let key = design::Key::from("selection");
        let choices: Vec<_> = options
            .iter()
            .enumerate()
            .map(|(i, label)| design::Choice::new(i.to_string(), *label))
            .collect();
        let value = design::Shown::own(design::Value::Text(selected.to_string()));
        let values =
            design::InstanceValues(design::FormValues(HashMap::from([(key.clone(), value)])));
        self.commands
            .spawn((Chrome, bounds(area), GlobalZIndex(self.z), values))
            .with_children(|p| {
                design::spawn_segmented(p, &key, &choices, area.height());
            });
        let pitch = (area.width() - 2.) / options.len() as f32;
        for i in 0..options.len() {
            self.hits.push((
                rect(
                    area.min.x + 1. + pitch * i as f32,
                    area.min.y,
                    pitch,
                    area.height(),
                ),
                action(i),
            ));
        }
    }
}
pub fn layout(
    mut commands: Commands,
    old: Query<Entity, With<Chrome>>,
    mut view: ResMut<View>,
    theme: Option<Res<Theme>>,
    palette: Option<Res<design::ThemeOverrides>>,
) {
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
        theme: theme.as_deref().copied().unwrap_or(Theme {
            dark: !v.state.workspace.settings.light,
        }),
        palette: palette.as_deref(),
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
            design::font_bold(22.),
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
            ty::strong(),
        );
    }
    v.boxes = c.hits;
}
fn pane_icon(doc: Option<&PaneContent>, agent: bool) -> Icon {
    match doc {
        Some(PaneContent::Files(_)) => Icon::Folder,
        Some(PaneContent::Image(_)) => Icon::Image,
        Some(PaneContent::Browser(_)) => Icon::Globe,
        None if agent => Icon::Sparkle,
        None => Icon::Terminal,
    }
}

fn desktop(c: &mut Canvas, v: &mut View) {
    let (w, h) = (v.size.x, v.size.y);
    c.z = -3;
    c.surface(rect(0., 0., w, 50.), Tok::Panel, 0.);
    c.surface(rect(0., 49., w, 1.), Tok::Hairline, 0.);
    c.z = 0;
    let start = if cfg!(target_os = "macos") {
        metrics::TRAFFIC_LIGHTS_W + 8.
    } else {
        12.
    };
    let mut x = start;
    let tabs = &v.state.workspace.projects;
    let count = (((w - start - 300.) / 114.) as usize).max(1);
    let offset = tabs
        .iter()
        .position(|p| p.id == v.project)
        .unwrap_or(0)
        .saturating_sub(count - 1);
    for p in tabs.iter().skip(offset).take(count) {
        let active = v.project == p.id;
        let area = rect(x, 10., 110., 30.);
        c.commands
            .spawn((
                Chrome,
                GlobalZIndex(c.z),
                design::popup_row(bounds(area), active),
                design::PressedBg(Tok::FieldPressed),
                design::Tooltip::new(&p.name),
            ))
            .insert((
                design::SelectedBg(Tok::FieldRaised),
                HoverBg(Tok::FieldHover),
            ));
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
            if active { ty::strong() } else { ty::body() },
        );
        if p.panes()
            .any(|pane| v.state.chats.get(&pane.id).is_some_and(|s| s.attention))
        {
            c.surface(rect(x + 100., 14., 6., 6.), Tok::Warning, 3.);
        }
        c.z = 0;
        x += 114.;
    }
    c.icon_button(
        rect(x, 11., 28., 28.),
        Icon::Plus,
        "Open project",
        NewProject,
    );
    let attention = v.state.chats.values().filter(|s| s.attention).count();
    let agents_tip = if attention > 0 {
        format!("Agent activity · {attention} pending")
    } else {
        "Agent activity".to_owned()
    };
    let mut right = w - 12.;
    for (art, help, action) in [
        (Artwork::New, "New card", Show(Picker(false))),
        (
            Artwork::LightTable,
            "Project minimap",
            Show(Map(MapScope::All(None), None)),
        ),
        (Artwork::Search, "Search sessions", Show(Search)),
        (Artwork::Generate, agents_tip.as_str(), Show(Center)),
    ] {
        right -= 44.;
        c.artwork(rect(right, 10., 44., 30.), art, help, action);
        if art == Artwork::Generate && attention > 0 {
            c.z = 1;
            c.surface(rect(right + 32., 9., 8., 8.), Tok::WarningDot, 4.);
            c.z = 0;
        }
        right -= 6.;
    }
    c.surface(rect(right - 5., 14., 1., 22.), Tok::Hairline, 0.);
    let shortcut = preferences::display(preferences::binding(v, "Command palette", "⌘K"));
    c.icon_button(
        rect(right - 50., 10., 36., 30.),
        Icon::Menu,
        &format!("Command palette|{shortcut}"),
        Show(Palette),
    );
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
            c.panel(rect(12., bottom, w - 24., height), radius::LG, true);
            c.label(
                rect(24., bottom, 200., 26.),
                "Quick Terminal",
                Tok::Text,
                ty::strong(),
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
                .unwrap_or(radius::XL)
                .clamp(0., 24.);
            c.z = -1;
            c.panel(r, radius, active && !v.quick);
            c.z = 0;
            c.hits.push((rect(x, 62., width, 38.), Select(id)));
            c.label(
                rect(x + 14., 62., 32., 38.),
                format!("{:02}", i + 1),
                if active { Tok::AccentFg } else { Tok::Text3 },
                ty::strong(),
            );
            let leaves = card.tree.leaves();
            let name = leaves
                .iter()
                .find_map(|p| v.page_titles.get(&p.id))
                .unwrap_or(&card.title);
            let document = leaves.iter().find_map(|p| p.content.as_ref());
            let icon = pane_icon(document, leaves.iter().any(|p| p.agent.is_some()));
            c.glyph(
                Vec2::new(x + 46., 81.),
                icon,
                if active { Tok::AccentFg } else { Tok::Text2 },
            );
            let indent = 62.;
            c.label(
                rect(x + indent, 62., width - indent - 109., 38.),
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
                ty::strong(),
            );
            for (j, (icon, help, action)) in [
                (
                    Icon::Close,
                    "Close card",
                    Show(Confirm(Edit::CloseCard(id))),
                ),
                (Icon::More, "Card actions", Show(Overlay::Card(id))),
                (
                    Icon::SplitRows,
                    "Split into rows",
                    Change(Edit::Split(id, Axis::Rows)),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                c.icon_button(
                    rect(x + width - 36. - j as f32 * 31., 68., 28., 26.),
                    icon,
                    help,
                    action,
                );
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
            ty::body(),
        );
    }
    c.z = 4;
    c.label(
        rect(w - status_width, h - 32., 152., 28.),
        &v.state.indexing,
        Tok::Text3,
        ty::small(),
    );
    c.tool(
        rect(w - 170., h - 29., 116., 24.),
        Some(Icon::PanelBottom),
        "Quick Terminal",
        Quick,
        ButtonKind::Ghost,
        v.quick,
    );
    c.icon_button(
        rect(w - 52., h - 29., 34., 24.),
        Icon::Settings,
        "Settings",
        Show(Settings),
    );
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
            // The card already shows focus. Keep the terminal inset neutral.
            if p.agent.is_some() || p.content.is_some() {
                c.surface(
                    r,
                    if active { Tok::AccentSoft } else { Tok::Field },
                    metrics::FIELD_RADIUS,
                );
            } else if !active && !path.is_empty() {
                c.surface(r, Tok::Field, metrics::FIELD_RADIUS);
            }
            c.z = 1;
            let mut content = inset(r, 2.);
            if let Some(err) = v.state.errors.get(&id) {
                c.label(
                    rect(r.min.x + 8., r.min.y, r.width() - 90., 30.),
                    err,
                    Tok::Danger,
                    ty::body(),
                );
                c.button(
                    rect(r.max.x - 70., r.min.y, 66., 28.),
                    "Retry",
                    Send(Command::Retry(id)),
                    true,
                );
                content.min.y += 32.;
            } else if let Some(PaneContent::Browser(_)) = &p.content {
                // AppKit and Chromium both sit above this themed navigation strip.
                c.surface(
                    rect(
                        content.min.x,
                        content.min.y,
                        content.width(),
                        content.height().min(38.),
                    ),
                    Tok::Panel,
                    0.,
                );
                c.z += 1;
                #[cfg(not(target_arch = "wasm32"))]
                if use_host_browser(p) {
                    let y = r.min.y + 3.;
                    let x = r.min.x + 4.;
                    for (n, (icon, title, motion)) in [
                        (Icon::ChevronLeft, "Back", vim::Motion::Back),
                        (Icon::ChevronRight, "Forward", vim::Motion::Forward),
                        (Icon::Reset, "Reload", vim::Motion::Reload),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        c.icon_button(
                            rect(x + n as f32 * 30., y, 28., 30.),
                            icon,
                            title,
                            Browse(id, motion),
                        );
                    }
                    let address = p.content.as_ref().unwrap().location();
                    let area = rect(x + 94., y, r.width() - 102., 30.);
                    c.field(area, false);
                    c.label(
                        rect(area.min.x + 8., y, area.width() - 15., 30.),
                        if address.is_empty() {
                            "Enter address or search…"
                        } else {
                            address
                        },
                        Tok::Text,
                        ty::body(),
                    );
                    c.hits.push((area, Browse(id, vim::Motion::Open)));
                    content.min.y += 36.;
                }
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
                    ty::body(),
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
fn command_icon(action: &Action) -> Icon {
    match action {
        NewProject | Show(Recent) | OpenRecent(_) => Icon::Folder,
        NewAgent | Manage(_) | Show(Center | Agents(_) | Options(_)) => Icon::Sparkle,
        OpenPane(_, doc) => pane_icon(Some(doc), false),
        NewCard(_, agent) => pane_icon(None, agent.is_some()),
        Show(Picker(_)) => Icon::Plus,
        Show(Settings | Overlay::Project) => Icon::Settings,
        Show(Palette) => Icon::Menu,
        Show(Confirm(_)) => Icon::Close,
        Show(Map(..)) => Icon::Grid,
        Show(Search | FileSearch) | TerminalTask(terminal::Task::Find) => Icon::Search,
        Show(Help) => Icon::Info,
        Quick => Icon::PanelBottom,
        Max => Icon::Expand,
        Step(-1) | Tab(-1) | Cycle(-1) | Change(Edit::Move(_, -1)) => Icon::ChevronLeft,
        Step(_) | Tab(_) | Cycle(_) | Change(Edit::Move(..)) => Icon::ChevronRight,
        Change(Edit::Split(_, Axis::Columns)) => Icon::SplitColumns,
        Change(Edit::Split(_, Axis::Rows)) => Icon::SplitRows,
        History(_) => Icon::Clock,
        TerminalTask(_) => Icon::Terminal,
        #[cfg(not(target_arch = "wasm32"))]
        PickImage => Icon::Image,
        #[cfg(not(target_arch = "wasm32"))]
        Show(RemoteDevices) | Web(_) => Icon::Share,
        _ => Icon::More,
    }
}

fn overlay(c: &mut Canvas, v: &mut View, o: &Overlay) {
    let (w, h) = (v.size.x, v.size.y);
    c.hits.clear();
    c.z = 8;
    if let ProjectMenu(_, anchor) = o {
        let rows = menus::rows(v);
        let width = 242_f32.min(w - 12.);
        let height = 14. + rows.len() as f32 * 30.;
        let x = anchor.x.min(w - width - 6.).max(6.);
        let y = anchor.y.min(h - height - 6.).max(6.);
        c.popup(rect(x, y, width, height));
        c.z += 1;
        for (i, (name, hint, action)) in rows.into_iter().enumerate() {
            let top = y + 6. + i as f32 * 30.;
            let r = rect(x + 6., top, width - 12., 28.);
            c.row(r, i == v.choice, action);
            c.label(
                rect(x + 16., top, width - 83., 28.),
                name,
                Tok::Text,
                ty::body(),
            );
            c.label(
                rect(x + width - 62., top, 54., 28.),
                hint,
                Tok::Text2,
                ty::body(),
            );
        }
        return;
    }
    if matches!(o, TerminalFind(_)) {
        term::find(c, v);
        return;
    }
    c.commands.spawn((
        Chrome,
        bounds(rect(0., 0., w, h)),
        GlobalZIndex(7),
        BackgroundColor(if matches!(o, Map(..)) {
            c.color(Tok::Scrim).with_alpha(0.18)
        } else {
            c.color(Tok::Scrim)
        }),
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
            | RenameProject(_)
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
    c.popup(rect(x, y, width, height));
    c.z = 10;
    c.label(
        rect(x + 20., y + 10., width - 100., 38.),
        menus::heading(v, o),
        Tok::Text,
        ty::title(),
    );
    c.icon_button(
        rect(x + width - 44., y + 14., 28., 28.),
        Icon::Close,
        "Close|Esc",
        Dismiss,
    );
    if field {
        v.input_rect = Some(rect(x + 15., y + 53., width - 30., 39.));
        c.field(v.input_rect.unwrap(), true);
        let search = matches!(
            o,
            Palette | FileSearch | Search | Recent | Agents(agents::Screen::Catalog)
        );
        if search {
            c.glyph(Vec2::new(x + 34., y + 72.), Icon::Search, Tok::Text2);
        }
        let text = if v.input.is_empty() {
            if matches!(o, Palette) {
                "Search commands…".into()
            } else if matches!(o, Search) {
                "Search messages    project:   agent:   since:YYYY-MM-DD".into()
            } else if matches!(o, Agents(agents::Screen::Catalog)) {
                "Filter agents by name or description…".into()
            } else if matches!(o, FileSearch) {
                "File or folder name…".into()
            } else if matches!(o, Recent) {
                "Filter recent folders…".into()
            } else if matches!(o, MacPath(PathUse::BrowserProfile(_))) {
                "Name to save logins, temporary, or auto".into()
            } else if matches!(o, MacPath(_)) {
                #[cfg(not(target_arch = "wasm32"))]
                let client_url = matches!(o, MacPath(PathUse::ClientUrl));
                #[cfg(target_arch = "wasm32")]
                let client_url = false;
                if client_url {
                    "https://your-site.example/cormac/".into()
                } else {
                    #[cfg(not(target_arch = "wasm32"))]
                    if matches!(o, MacPath(PathUse::Address(_))) {
                        "URL, localhost:3000 or search…".into()
                    } else {
                        "Absolute path on the host".into()
                    }
                    #[cfg(target_arch = "wasm32")]
                    "Absolute path on the host".into()
                }
            } else {
                "Type here…".into()
            }
        } else {
            format!("{}|", v.input)
        };
        c.label(
            rect(
                x + if search { 50. } else { 26. },
                y + 53.,
                width - if search { 80. } else { 55. },
                39.,
            ),
            text,
            if v.input.is_empty() {
                Tok::Text3
            } else {
                Tok::Text
            },
            ty::body(),
        );
    }
    if detail {
        if let Detail(Some(hit)) = o {
            c.label(
                rect(x + 20., y + 49., width - 165., 28.),
                format!("{}    {}    {}", hit.source, hit.date, hit.folder),
                Tok::Text2,
                ty::body(),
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
                ty::body(),
            )
        }
        return;
    }
    if rows.is_empty() {
        c.label(
            rect(x + 20., y + header, width - 40., 28.),
            "No matches",
            Tok::Text3,
            ty::body(),
        )
    }
    for (i, (name, hint, a)) in rows.iter().enumerate().skip(v.skip).take(count) {
        let r = rect(
            x + 12.,
            y + header + (i - v.skip) as f32 * pitch,
            width - 24.,
            pitch - 3.,
        );
        c.row(r, i == v.choice, a.clone());
        let hint_w = if hint.is_empty() {
            0.
        } else {
            (hint.chars().count() as f32 * 7. + 14.).min(width * 0.34)
        };
        let indent = if matches!(
            o,
            Palette | Help | Picker(_) | Overlay::Card(_) | Overlay::Project
        ) {
            let center = Vec2::new(r.min.x + 18., r.center().y);
            c.glyph(
                center,
                command_icon(a),
                if i == v.choice { Tok::Text } else { Tok::Text2 },
            );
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
            ty::body(),
        );
        if !hint.is_empty() {
            c.label(
                rect(r.max.x - hint_w, r.min.y, hint_w - 4., pitch - 3.),
                hint,
                Tok::Text2,
                ty::body(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use preferences::Control::{Section, SetCursor, Width};

    fn hit(view: &View, point: Vec2) -> &Action {
        &view
            .boxes
            .iter()
            .rev()
            .find(|(r, _)| r.contains(point))
            .unwrap()
            .1
    }

    #[test]
    fn settings_controls_take_priority_over_rows_and_workspace() {
        for (width, height, touch) in [
            (1320., 840., false),
            (560., 400., false),
            (320., 640., true),
        ] {
            let mut view = View {
                size: Vec2::new(width, height),
                touch,
                dirty: true,
                ..default()
            };
            let first = view
                .state
                .workspace
                .edit(Edit::Project("/demo".into()))
                .unwrap()
                .unwrap();
            view.select(first);
            let mut app = App::new();
            app.insert_resource(view).add_systems(Update, layout);
            app.update();
            let view = app.world().resource::<View>();
            assert!(view.boxes.iter().any(|(_, a)| matches!(a, Show(Center))));
            if !touch {
                assert!(matches!(
                    hit(view, Vec2::new(width - 34., 25.)),
                    Show(Picker(false))
                ));
                assert!(view.boxes.iter().any(|(_, a)| matches!(a, ProjectTab(_))));
            }
            let mut view = app.world_mut().resource_mut::<View>();
            view.dirty = true;
            view.overlay = Some(Settings);
            app.update();
            let view = app.world().resource::<View>();
            assert!(
                !view
                    .boxes
                    .iter()
                    .any(|(_, a)| matches!(a, ProjectTab(_) | Show(Center)))
            );
            let point = |wanted: fn(&Action) -> bool| {
                view.boxes
                    .iter()
                    .find(|(_, a)| wanted(a))
                    .unwrap()
                    .0
                    .center()
            };
            assert!(matches!(
                hit(view, point(|a| matches!(a, Dismiss))),
                Dismiss
            ));
            assert!(matches!(
                hit(view, point(|a| matches!(a, Preference(Section(2))))),
                Preference(Section(2))
            ));
            let minus = point(|a| matches!(a, Preference(Width(-40))));
            assert_eq!(settings::row_at(view, minus.y), Some(0));
            assert!(matches!(hit(view, minus), Preference(Width(-40))));

            let mut view = app.world_mut().resource_mut::<View>();
            view.preferences.section = 2;
            view.dirty = true;
            app.update();
            let view = app.world().resource::<View>();
            let mut choices = 0;
            for (r, action) in &view.boxes {
                if let Preference(SetCursor(expected)) = action {
                    assert!(r.min.x >= 0. && r.max.x <= width);
                    assert!(
                        matches!(hit(view,r.center()),Preference(SetCursor(actual)) if actual == expected)
                    );
                    assert_eq!(settings::row_at(view, r.center().y), Some(1));
                    choices += 1;
                }
            }
            assert_eq!(choices, 3);
        }
    }
}
