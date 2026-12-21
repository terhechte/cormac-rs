use super::*;
use preferences::Control::*;

pub fn capacity(h: f32) -> usize {
    ((((h - 48.).min(566.) - 156.) / metrics::PANE_ROW_H).floor() as usize).max(2)
}

pub(crate) fn row_at(v: &View, pointer_y: f32) -> Option<usize> {
    let rows = preferences::rows(v);
    let count = capacity(v.size.y).min(rows.len());
    let first = (v.size.y - count as f32 * metrics::PANE_ROW_H - 156.) / 2. + 106.;
    let start = v.skip.min(rows.len().saturating_sub(count));
    (pointer_y >= first && pointer_y < first + count as f32 * metrics::PANE_ROW_H)
        .then(|| start + ((pointer_y - first) / metrics::PANE_ROW_H) as usize)
}

pub(super) fn draw(c: &mut Canvas, v: &View) {
    let section = v.preferences.section;
    let width = (v.size.x - if v.compact() { 12. } else { 48. }).min(644.);
    let rows = preferences::rows(v);
    let count = capacity(v.size.y).min(rows.len());
    let height = count as f32 * metrics::PANE_ROW_H + 156.;
    let x = (v.size.x - width) / 2.;
    let y = (v.size.y - height) / 2.;
    let pane = rect(x, y, width, height);
    c.z = 9;
    c.popup(pane);
    c.z = 10;
    c.surface(inset(pane, 1.), Tok::Panel, radius::LG);
    c.z = 11;
    c.surface(
        rect(x + 1., y + 98., width - 2., height - 142.),
        Tok::Editor,
        0.,
    );
    c.glyph(Vec2::new(x + 32., y + 29.), Icon::Settings, Tok::Text2);
    c.label(
        rect(x + 48., y + 10., 156., 38.),
        "Settings",
        Tok::Text,
        ty::title(),
    );
    c.button(
        rect(pane.max.x - 72., y + 14., 50., 26.),
        "Done",
        Dismiss,
        true,
    );
    let names = if width < 510. {
        ["Main", "Style", "Term", "Keys", "ACP"]
    } else {
        preferences::SECTIONS
    };
    c.z = 11;
    c.segments(
        rect(x + 20., y + 56., width - 40., 30.),
        &names,
        section,
        |i| Preference(Section(i)),
    );
    let start = v.skip.min(rows.len().saturating_sub(count));
    let p = &v.state.workspace.settings.preferences;
    for (i, (name, hint, action)) in rows.iter().enumerate().skip(start).take(count) {
        let r = rect(
            x + 20.,
            y + 106. + (i - start) as f32 * metrics::PANE_ROW_H,
            width - 40.,
            41.,
        );
        c.z = 12;
        c.commands
            .spawn((
                Chrome,
                GlobalZIndex(c.z),
                design::popup_row(bounds(r), v.choice == i),
            ))
            .insert(design::SelectedBg(Tok::AccentSoft));
        c.hits.push((r, action.clone()));
        let mut left = r.min.x + 12.;
        let right = r.max.x - 12.;
        let top = r.min.y + 7.;
        let mut end = right - 134.;
        c.z = 13;
        match action {
            Preference(Width(_) | Height(_) | Font(_)) => {
                let (dec, reset, inc) = match action {
                    Preference(Width(_)) => (Width(-40), Width(0), Width(40)),
                    Preference(Font(_)) => (Font(-1), Font(0), Font(1)),
                    _ => (Height(-5), Height(0), Height(5)),
                };
                end = right - 168.;
                c.icon_button(
                    rect(right - 154., top, 26., 26.),
                    Icon::Reset,
                    "Reset to default",
                    Preference(reset),
                );
                c.field(rect(right - 124., top, 124., 26.), false);
                c.z += 1;
                c.icon_button(
                    rect(right - 124., top, 26., 26.),
                    Icon::Minus,
                    "Decrease",
                    Preference(dec),
                );
                c.label(
                    rect(right - 94., top, 68., 26.),
                    hint,
                    Tok::Text,
                    design::tabular(ty::body()),
                );
                c.icon_button(
                    rect(right - 26., top, 26., 26.),
                    Icon::Plus,
                    "Increase",
                    Preference(inc),
                );
            }
            Preference(Vim | preferences::Control::Confirm | Blink) => {
                let key = design::Key::from("enabled");
                let value = design::Shown::own(design::Value::Bool(hint == "On"));
                let row = design::RowSpec::new(name, key.clone(), design::Control::Switch);
                let values =
                    design::InstanceValues(design::FormValues(HashMap::from([(key, value)])));
                c.commands
                    .spawn((
                        Chrome,
                        GlobalZIndex(c.z),
                        values,
                        Node {
                            align_items: AlignItems::Center,
                            ..bounds(rect(right - metrics::SWITCH_W, top, metrics::SWITCH_W, 26.))
                        },
                    ))
                    .with_children(|p| design::spawn_control(p, &row));
                end = right - 44.;
            }
            Preference(CursorShape) => {
                use cormac_core::Cursor;
                let choices = [Cursor::Block, Cursor::Bar, Cursor::Underline];
                let selected = choices
                    .iter()
                    .position(|shape| *shape == p.cursor)
                    .unwrap_or_default();
                let span = (width - 166.).clamp(144., 240.);
                let labels = if span < 204. {
                    ["Block", "Bar", "Line"]
                } else {
                    ["Block", "Bar", "Underline"]
                };
                end = right - span - 8.;
                c.segments(rect(right - span, top, span, 26.), &labels, selected, |i| {
                    Preference(SetCursor(choices[i]))
                });
            }
            Preference(Preset(n)) => {
                let scheme = match *n {
                    0 | 1 => [Tok::Canvas, Tok::FieldRaised, Tok::Accent]
                        .map(|t| design::tok(t, *n == 0)),
                    n => {
                        let t = preferences::preset(n - 2);
                        [
                            "color.appBackground",
                            "color.activeCardHeaderBackground",
                            "color.sidebarControlActive",
                        ]
                        .map(|key| {
                            Srgba::hex(&t.colors[key])
                                .map(Color::Srgba)
                                .unwrap_or_default()
                        })
                    }
                };
                for (i, col) in scheme.iter().enumerate() {
                    dot(c, left + i as f32 * 15., top + 5., *col);
                }
                left += 64.;
                if !hint.is_empty() {
                    c.label(
                        rect(right - 68., top, 70., 26.),
                        "Selected",
                        Tok::AccentFg,
                        ty::strong(),
                    );
                }
            }
            Preference(Record(id)) => {
                if p.bindings.contains_key(*id) {
                    c.button(
                        rect(right - 169., top, 53., 26.),
                        "Reset",
                        Preference(Reset(id)),
                        false,
                    );
                }
                c.button(
                    rect(right - 103., top, 103., 26.),
                    hint,
                    action.clone(),
                    false,
                );
                end = right - 180.;
            }
            Preference(EditColor(_)) => {
                if let Ok(color) = Srgba::hex(hint) {
                    dot(c, left, top + 5., Color::Srgba(color));
                }
                left += 30.;
                c.button(
                    rect(right - 108., top, 108., 26.),
                    hint,
                    action.clone(),
                    false,
                );
            }
            _ => {
                if matches!(action, Show(..) | Manage(..)) {
                    c.glyph(
                        Vec2::new(right - 9., r.center().y),
                        Icon::ChevronRight,
                        Tok::Text3,
                    );
                }
                let span = (hint.chars().count() as f32 * 8. + 8.).min(150.);
                end = right - span - 30.;
                c.label(
                    rect(right - span - 21., top, span, 26.),
                    hint,
                    Tok::Text2,
                    ty::body(),
                );
            }
        }
        let label = match action {
            Preference(Width(_)) if width < 400. => "Width",
            Preference(Height(_)) if width < 400. => "Quick height",
            Preference(Font(_)) if width < 400. => "Font",
            Preference(CursorShape) if width < 400. => "Cursor",
            Preference(Vim) if width < 400. => "Vim keys",
            _ => name.as_str(),
        };
        c.label(
            rect(left, r.min.y, end - left, 41.),
            label,
            Tok::Text,
            ty::body(),
        );
    }
    c.z = 14;
    let bottom = pane.max.y - 38.;
    c.surface(rect(x + 20., bottom - 6., width - 40., 1.), Tok::Border, 0.);
    let info = match section {
        0 => "Ctrl + ; toggles Vim mode outside terminals.",
        1 => "Choose a preset or edit a color below. Changes apply immediately.",
        2 => "Use − and + to adjust size. Press 0 to reset.",
        3 => "Select a command and press a key combination.",
        _ => "ACP profiles run on the Mac that owns this workspace.",
    };
    let footer_width = width - if rows.len() > count { 180. } else { 48. };
    if footer_width >= 360. {
        c.label(
            rect(x + 24., bottom, footer_width, 25.),
            info,
            Tok::Text2,
            ty::small(),
        );
    }
    if rows.len() > count {
        c.label(
            rect(pane.max.x - 135., bottom, 110., 25.),
            format!("{}–{} of {}", start + 1, start + count, rows.len()),
            Tok::Text2,
            ty::body(),
        );
        let track = count as f32 * metrics::PANE_ROW_H;
        let unit = track / rows.len() as f32;
        c.surface(
            rect(
                pane.max.x - 12.,
                y + 106. + unit * start as f32,
                4.,
                unit * count as f32,
            ),
            Tok::ScrollThumb,
            2.,
        );
    }
    let editor = if let Some(action) = v.preferences.recording {
        Some((
            action,
            "Press a shortcut".to_owned(),
            "Esc cancels    ·    Delete resets",
        ))
    } else {
        v.preferences.color.map(|i| {
            (
                preferences::COLORS[i].0,
                format!("{}|", v.input),
                "Enter saves    ·    Esc cancels    ·    Empty inherits",
            )
        })
    };
    if let Some((name, value, help)) = editor {
        c.hits.clear();
        c.hits.push((pane, Ignore));
        c.z = 16;
        let w = (width - 28.).min(416.);
        let x = pane.center().x - w / 2.;
        let y = pane.center().y - 76.;
        c.popup(rect(x, y, w, 152.));
        c.z = 17;
        c.label(
            rect(x + 20., y + 12., w - 40., 32.),
            name,
            Tok::Text,
            ty::title(),
        );
        c.field(rect(x + 18., y + 50., w - 36., 46.), true);
        c.z = 18;
        c.label(
            rect(x + 30., y + 50., w - 60., 46.),
            value,
            Tok::AccentFg,
            ty::title(),
        );
        c.label(
            rect(x + 20., y + 106., w - 40., 26.),
            help,
            Tok::Text2,
            ty::body(),
        );
    }
}
fn dot(c: &mut Canvas, x: f32, y: f32, color: Color) {
    c.commands.spawn((
        Chrome,
        Node {
            border_radius: BorderRadius::MAX,
            border: UiRect::all(px(1)),
            ..bounds(rect(x, y, 16., 16.))
        },
        GlobalZIndex(c.z),
        BackgroundColor(color),
        design::BorderTok(Tok::SwatchBorder),
        Pickable::IGNORE,
    ));
}
