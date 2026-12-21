use super::*;
use preferences::Control::*;

pub fn capacity(h: f32) -> usize {
    ((((h - 48.).min(566.) - 156.) / 44.).floor() as usize).max(2)
}

pub(crate) fn row_at(v: &View, pointer_y: f32) -> Option<usize> {
    let count = capacity(v.size.y);
    let first = (v.size.y - count as f32 * 44. - 156.) / 2. + 106.;
    let start = v.skip.min(preferences::rows(v).len().saturating_sub(count));
    (pointer_y >= first).then(|| start + ((pointer_y - first) / 44.) as usize)
}

pub(super) fn draw(c: &mut Canvas, v: &View) {
    let section = v.preferences.section;
    let width = (v.size.x - if v.compact() { 12. } else { 48. }).min(780.);
    let count = capacity(v.size.y);
    let height = count as f32 * 44. + 156.;
    let x = (v.size.x - width) / 2.;
    let y = (v.size.y - height) / 2.;
    let pane = rect(x, y, width, height);
    c.z = 9;
    c.surface(pane, Tok::Panel, 16.);
    c.hits.push((pane, Ignore));
    c.z = 10;
    c.label(
        rect(x + 24., y + 10., 180., 38.),
        "Settings",
        Tok::Text,
        19.,
        true,
    );
    c.button(
        rect(pane.max.x - 72., y + 14., 50., 26.),
        "Done",
        Dismiss,
        true,
    );
    let tabs = (width - 40.) / 5.;
    c.surface(rect(x + 20., y + 56., width - 40., 36.), Tok::Field, 9.);
    c.z = 11;
    for (i, name) in preferences::SECTIONS.iter().enumerate() {
        let r = rect(x + 23. + tabs * i as f32, y + 59., tabs - 6., 30.);
        let title = if width < 510. {
            ["Main", "Style", "Term", "Keys", "ACP"][i]
        } else {
            name
        };
        c.button(r, title, Preference(Section(i)), i == section);
    }
    let rows = preferences::rows(v);
    let start = v.skip.min(rows.len().saturating_sub(count));
    let p = &v.state.workspace.settings.preferences;
    for (i, (name, hint, action)) in rows.iter().enumerate().skip(start).take(count) {
        let r = rect(
            x + 20.,
            y + 106. + (i - start) as f32 * 44.,
            width - 40.,
            41.,
        );
        c.z = 11;
        let node = c.surface(
            r,
            if v.choice == i {
                Tok::AccentSoft
            } else {
                Tok::Panel
            },
            7.,
        );
        c.commands
            .entity(node)
            .remove::<Pickable>()
            .insert(HoverBg(Tok::FieldHover));
        c.hits.push((r, action.clone()));
        let mut left = r.min.x + 12.;
        let right = r.max.x - 12.;
        let top = r.min.y + 7.;
        let mut end = right - 134.;
        c.z = 12;
        match action {
            Preference(Width(_) | Height(_) | Font(_)) => {
                let (dec, reset, inc) = match action {
                    Preference(Width(_)) => (Width(-40), Width(0), Width(40)),
                    Preference(Font(_)) => (Font(-1), Font(0), Font(1)),
                    _ => (Height(-5), Height(0), Height(5)),
                };
                end = right - 209.;
                c.button(
                    rect(right - 196., top, 52., 26.),
                    "Reset",
                    Preference(reset),
                    false,
                );
                c.button(
                    rect(right - 130., top, 27., 26.),
                    "−",
                    Preference(dec),
                    false,
                );
                c.label(rect(right - 91., top, 64., 26.), hint, Tok::Text, 13., true);
                c.button(
                    rect(right - 27., top, 27., 26.),
                    "+",
                    Preference(inc),
                    false,
                );
            }
            Preference(Vim | preferences::Control::Confirm | Blink) => {
                let on = hint == "On";
                c.surface(
                    rect(right - 40., top + 2., 40., 22.),
                    if on { Tok::Accent } else { Tok::BorderStrong },
                    11.,
                );
                c.z += 1;
                c.surface(
                    rect(right - if on { 20. } else { 38. }, top + 4., 18., 18.),
                    Tok::OnAccent,
                    9.,
                );
                end = right - 53.;
            }
            Preference(Preset(n)) => {
                let scheme = match *n {
                    0 => ["#111114", "#333338", "#3075FF"],
                    1 => ["#E5E8F0", "#FFFFFF", "#3075FF"],
                    n => {
                        let t = preferences::preset(n - 2);
                        [
                            "color.appBackground",
                            "color.activeCardHeaderBackground",
                            "color.sidebarControlActive",
                        ]
                        .map(|key| t.colors[key].as_str())
                    }
                };
                for (i, col) in scheme.iter().enumerate() {
                    dot(c, left + i as f32 * 15., top + 5., col);
                }
                left += 64.;
                if !hint.is_empty() {
                    c.label(
                        rect(right - 68., top, 70., 26.),
                        "Selected",
                        Tok::AccentFg,
                        13.,
                        true,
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
                dot(c, left, top + 5., hint);
                left += 30.;
                c.button(
                    rect(right - 108., top, 108., 26.),
                    hint,
                    action.clone(),
                    false,
                );
            }
            _ => c.label(
                rect(right - 112., top, 112., 26.),
                hint,
                Tok::Text2,
                13.,
                false,
            ),
        }
        c.label(
            rect(left, r.min.y, end - left, 41.),
            name,
            Tok::Text,
            13.,
            false,
        );
    }
    c.z = 13;
    let bottom = pane.max.y - 38.;
    c.surface(rect(x + 20., bottom - 6., width - 40., 1.), Tok::Border, 0.);
    let info = match section {
        0 => "Ctrl + ; toggles Vim mode outside terminals.",
        1 => "Choose a preset or edit a color below. Changes apply immediately.",
        2 => "Use − and + to adjust size. Press 0 to reset.",
        3 => "Select a command and press a key combination.",
        _ => "ACP profiles run on the Mac that owns this workspace.",
    };
    c.label(
        rect(x + 24., bottom, width - 180., 25.),
        info,
        Tok::Text2,
        12.,
        false,
    );
    if rows.len() > count {
        c.label(
            rect(pane.max.x - 135., bottom, 110., 25.),
            format!("{}–{} of {}", start + 1, start + count, rows.len()),
            Tok::Text2,
            12.,
            false,
        );
        let track = count as f32 * 44.;
        let unit = track / rows.len() as f32;
        c.surface(
            rect(
                pane.max.x - 12.,
                y + 106. + unit * start as f32,
                4.,
                unit * count as f32,
            ),
            Tok::BorderStrong,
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
        c.z = 15;
        let w = (width - 28.).min(416.);
        let x = pane.center().x - w / 2.;
        let y = pane.center().y - 76.;
        c.surface(rect(x - 2., y - 2., w + 4., 156.), Tok::Accent, 14.);
        c.z = 16;
        c.surface(rect(x, y, w, 152.), Tok::Panel, 12.);
        c.z = 17;
        c.label(
            rect(x + 20., y + 12., w - 40., 32.),
            name,
            Tok::Text,
            15.,
            true,
        );
        c.surface(rect(x + 18., y + 50., w - 36., 46.), Tok::Field, 8.);
        c.z = 18;
        c.label(
            rect(x + 30., y + 50., w - 60., 46.),
            value,
            Tok::AccentFg,
            17.,
            true,
        );
        c.label(
            rect(x + 20., y + 106., w - 40., 26.),
            help,
            Tok::Text2,
            12.,
            false,
        );
    }
}
fn dot(c: &mut Canvas, x: f32, y: f32, hex: &str) {
    if let Ok(color) = Srgba::hex(hex) {
        c.commands.spawn((
            Chrome,
            Node {
                border_radius: BorderRadius::all(px(8.)),
                ..bounds(rect(x, y, 16., 16.))
            },
            GlobalZIndex(c.z),
            BackgroundColor(Color::Srgba(color)),
            Pickable::IGNORE,
        ));
    }
}
