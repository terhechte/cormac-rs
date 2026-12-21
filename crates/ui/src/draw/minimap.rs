//! Keep Swift Cormac's project swatches and split previews. The surrounding
//! surfaces, focus states, type and shadows follow the workspace theme.
use super::*;
use crate::{Card, Project};
use bevy::text::FontWeight;

const ROW: f32 = 130.;
const GAP: f32 = 10.;
const TOP: f32 = 44.;
const FOOT: f32 = 12.;
pub(crate) const LETTERS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

fn document_color(doc: &PaneContent) -> Tok {
    match doc {
        PaneContent::Files(_) => Tok::SyntaxString,
        PaneContent::Image(_) => Tok::SyntaxKeyword,
        PaneContent::Browser(_) => Tok::SyntaxFunction,
    }
}

fn accent(index: usize) -> Color {
    const COLORS: [Color; 6] = [
        Color::srgb(0.16, 0.70, 0.52),
        Color::srgb(0.18, 0.54, 0.94),
        Color::srgb(0.94, 0.52, 0.18),
        Color::srgb(0.78, 0.30, 0.60),
        Color::srgb(0., 0.67, 0.78),
        Color::srgb(0.92, 0.73, 0.09),
    ];
    COLORS[index % COLORS.len()]
}

fn pill_number(n: usize) -> String {
    if n < 10 {
        ((n + 1) % 10).to_string()
    } else {
        String::new()
    }
}
fn compact(title: &str) -> String {
    let words = title
        .split_whitespace()
        .enumerate()
        .map(|(i, word)| {
            if !word.starts_with('-')
                && let Some((_, base)) = word.trim_end_matches('/').rsplit_once('/')
                && !base.is_empty()
            {
                if i == 0 {
                    return base.to_owned();
                }
                return format!("…{base}");
            }
            word.to_owned()
        })
        .collect::<Vec<_>>()
        .join(" ");
    short(&words, 27)
}
fn path_label(path: &str, limit: usize) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    let home = std::env::home_dir();
    #[cfg(not(target_arch = "wasm32"))]
    let path = home
        .as_ref()
        .and_then(|h| std::path::Path::new(path).strip_prefix(h).ok())
        .map(|p| {
            if p.as_os_str().is_empty() {
                "~".into()
            } else {
                format!("~/{}", p.display())
            }
        })
        .unwrap_or_else(|| path.to_owned());
    if path.chars().count() <= limit {
        return path.to_string();
    }
    let left = limit.saturating_sub(1) / 2;
    let end = path.chars().count().saturating_sub(left);
    format!(
        "{}…{}",
        path.chars().take(left).collect::<String>(),
        path.chars().skip(end).collect::<String>()
    )
}

impl Canvas<'_, '_, '_> {
    fn plate(&mut self, r: Rect, fill: Color, radius: f32, stroke: Color, width: f32) -> Entity {
        self.commands
            .spawn((
                Chrome,
                Node {
                    border_radius: BorderRadius::all(px(radius)),
                    border: UiRect::all(px(width)),
                    ..bounds(r)
                },
                GlobalZIndex(self.z),
                BorderColor::all(stroke),
                BackgroundColor(fill),
                Pickable::IGNORE,
            ))
            .id()
    }
    fn ink(
        &mut self,
        r: Rect,
        text: impl Into<String>,
        color: Color,
        font: TextFont,
        center: bool,
    ) {
        let e = self
            .commands
            .spawn((
                Chrome,
                Node {
                    align_items: AlignItems::Center,
                    justify_content: if center {
                        JustifyContent::Center
                    } else {
                        JustifyContent::Start
                    },
                    overflow: Overflow::clip(),
                    ..bounds(r)
                },
                GlobalZIndex(self.z + 1),
                Pickable::IGNORE,
            ))
            .id();
        self.commands.spawn((
            ChildOf(e),
            Text::new(text),
            font,
            TextColor(color),
            TextLayout::no_wrap(),
            Pickable::IGNORE,
        ));
    }
    fn badge(&mut self, x: f32, y: f32, size: f32, outline: Color) -> Rect {
        let r = rect(x - size / 2., y - size / 2., size, size);
        let id = self.plate(r, self.color(Tok::Editor), size / 2., outline, 1.);
        self.commands
            .entity(id)
            .insert(design::ShadowTok(design::Elev::Xs));
        r
    }
}

pub(super) fn swatch(c: &mut Canvas, r: Rect, index: usize) {
    c.plate(r, accent(index), r.width() / 2., Color::NONE, 0.);
}

fn scope_switch(c: &mut Canvas, center: f32, top: f32, current: bool) {
    c.z = 10;
    c.segments(
        rect(center - 88., top, 176., 26.),
        &["icon:slide Current", "icon:grid All"],
        usize::from(!current),
        |i| {
            if current == (i == 0) {
                Ignore
            } else {
                Show(Map(
                    if i == 0 {
                        MapScope::Current
                    } else {
                        MapScope::All(None)
                    },
                    None,
                ))
            }
        },
    );
}

fn mono(size: f32) -> TextFont {
    TextFont {
        weight: FontWeight::BOLD,
        ..design::font_mono(size)
    }
}

fn metadata(
    c: &mut Canvas,
    p: &Project,
    row: Rect,
    index: usize,
    active: bool,
    selected: bool,
    alert: bool,
) {
    let tint = accent(p.color);
    let (fill, edge) = if alert {
        (c.color(Tok::Accent).with_alpha(0.115), c.color(Tok::Accent))
    } else if selected {
        (tint.with_alpha(0.12), tint)
    } else if active {
        (c.color(Tok::Field), c.color(Tok::BorderStrong))
    } else {
        (c.color(Tok::Editor), c.color(Tok::Hairline))
    };
    c.z = 10;
    c.plate(
        row,
        fill,
        10.,
        edge,
        if alert || selected { 2. } else { 1. },
    );
    c.hits.push((row, Action::Project(p.id)));
    let x = row.min.x + 12.;
    let y = row.min.y + 17.;
    let num = if alert {
        c.color(Tok::AccentFg)
    } else if selected {
        c.color(Tok::Text)
    } else if active {
        c.color(Tok::Warning)
    } else {
        c.color(Tok::Text2)
    };
    c.z = 11;
    let circle = rect(x, y - 9., 18., 18.);
    c.plate(
        circle,
        c.color(Tok::Canvas),
        9.,
        edge.with_alpha(if alert || selected { 0.72 } else { 0.18 }),
        1.,
    );
    c.ink(circle, pill_number(index), num, mono(11.), true);
    swatch(c, rect(x + 29., y - 5., 10., 10.), p.color);
    let name = short(&p.name, 28);
    let title_w = (name
        .chars()
        .map(|ch| match ch {
            'i' | 'l' | 't' | ' ' | '.' => 4.,
            'M' | 'W' | 'm' | 'w' => 11.,
            _ if !ch.is_ascii() => 13.,
            _ => 7.5,
        })
        .sum::<f32>()
        + 5.)
        .min(row.width() * 0.43);
    c.ink(
        rect(x + 47., y - 10., title_w, 20.),
        name,
        if selected || active {
            c.color(Tok::Text)
        } else {
            c.color(Tok::Text2)
        },
        ty::strong(),
        false,
    );
    let path_x = x + 55. + title_w;
    let width = (row.max.x - path_x - 12.).max(0.);
    c.ink(
        rect(path_x, y - 10., width, 20.),
        path_label(&p.root, (width / 8.) as usize),
        c.color(if selected { Tok::Text2 } else { Tok::Text3 }),
        ty::body(),
        false,
    );
}

struct Tile<'a> {
    view: &'a View,
    card: &'a Card,
    selected: Id,
    pending: bool,
    digits: bool,
}
impl Tile<'_> {
    fn draw(&self, c: &mut Canvas, r: Rect, n: usize) {
        let leaves = self.card.tree.leaves();
        let agent = leaves.iter().any(|l| l.agent.is_some());
        let doc = leaves.iter().find_map(|l| l.content.as_ref());
        let alert = leaves.len() == 1 && self.attention(leaves[0].id);
        let active = self.card.tree.contains(self.selected);
        let (border, ink, outline) = if alert {
            (
                c.color(Tok::Accent),
                c.color(Tok::AccentFg),
                c.color(Tok::Accent).with_alpha(0.65),
            )
        } else if self.pending {
            (
                c.color(Tok::AccentFg),
                c.color(Tok::AccentFg),
                c.color(Tok::AccentFg).with_alpha(0.50),
            )
        } else if active {
            (
                c.color(Tok::Success),
                c.color(Tok::Warning),
                c.color(Tok::Success).with_alpha(0.50),
            )
        } else {
            (
                c.color(Tok::BorderStrong),
                c.color(Tok::Text2),
                c.color(Tok::BorderStrong),
            )
        };
        c.hits.push((
            r,
            Select(if active {
                self.selected
            } else {
                self.card.tree.first()
            }),
        ));
        c.z = 13;
        let body = rect(r.min.x, r.min.y + 10., r.width(), r.height() - 17.);
        c.plate(
            body,
            c.color(Tok::Raised),
            8.,
            border,
            if active || self.pending || alert {
                2.
            } else {
                1.
            },
        );
        c.z = 14;
        c.plate(
            rect(body.min.x + 12., body.min.y + 8., body.width() - 24., 2.),
            c.color(doc.map(document_color).unwrap_or(if agent {
                Tok::SyntaxKeyword
            } else {
                Tok::Success
            })),
            1.,
            Color::NONE,
            0.,
        );
        let content = rect(
            body.min.x + 12.,
            body.min.y + 19.,
            body.width() - 24.,
            body.height() - 28.,
        );
        self.panes(c, &self.card.tree, content, 0);
        c.z = 18;
        if let Some(letter) = LETTERS.chars().nth(n) {
            let label = c.badge(r.center().x, r.min.y + 14., 28., outline);
            c.ink(label, letter.to_string(), ink, mono(13.), true);
        }
        let icon = c.badge(r.center().x, r.max.y - 12.5, 25., outline);
        c.z = 19;
        c.glyph(
            icon.center(),
            pane_icon(doc, agent),
            if active || alert {
                Tok::AccentFg
            } else {
                Tok::Text2
            },
        );
    }
    fn attention(&self, id: Id) -> bool {
        self.view
            .state
            .chats
            .get(&id)
            .is_some_and(|chat| chat.attention)
    }
    fn panes(&self, c: &mut Canvas, tree: &Tree, r: Rect, index: usize) {
        if r.width() < 4. || r.height() < 3. {
            return;
        }
        match tree {
            Tree::Split {
                axis,
                first,
                second,
                ..
            } => {
                let (a, b, div) = parts(r, *axis, 0.5, 1.);
                let line = if *axis == Axis::Rows {
                    rect(div.min.x + 6., div.min.y, div.width() - 12., 1.)
                } else {
                    rect(div.min.x, div.min.y + 2., 1., div.height() - 4.)
                };
                c.plate(line, c.color(Tok::BorderStrong), 0., Color::NONE, 0.);
                self.panes(c, first, a, index);
                self.panes(c, second, b, index + first.leaves().len());
            }
            Tree::Leaf(p) => {
                c.hits.push((r, Select(p.id)));
                if self.attention(p.id) {
                    c.plate(
                        r,
                        c.color(Tok::Accent).with_alpha(0.14),
                        4.,
                        c.color(Tok::Accent),
                        1.,
                    );
                }
                let active = p.id == self.selected;
                let color = if active {
                    c.color(Tok::Warning)
                } else if self.view.state.errors.contains_key(&p.id) {
                    c.color(Tok::TextDisabled)
                } else {
                    c.color(Tok::Text2)
                };
                let title = if p.agent.is_some() || p.content.is_some() {
                    self.view
                        .page_titles
                        .get(&p.id)
                        .unwrap_or(&self.card.title)
                        .clone()
                } else {
                    self.view
                        .titles
                        .get(&p.id)
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| compact(s))
                        .unwrap_or_else(|| "Terminal".into())
                };
                let digit = if self.digits {
                    pill_number(index)
                } else {
                    String::new()
                };
                let width = r.width() - if digit.is_empty() { 4. } else { 20. };
                let label = short(&title, ((width / 6.8) as usize).saturating_sub(1));
                c.ink(
                    rect(r.min.x + 2., r.min.y, width, r.height()),
                    label,
                    color,
                    if active {
                        mono(11.)
                    } else {
                        design::font_mono(11.)
                    },
                    false,
                );
                if !digit.is_empty() {
                    c.ink(
                        rect(r.max.x - 12., r.min.y, 10., r.height()),
                        digit,
                        c.color(Tok::AccentFg),
                        mono(11.),
                        true,
                    )
                }
            }
        }
    }
}

// Separate row scrolling in All from card scrolling in Current.
pub(crate) fn rows_visible(height: f32) -> usize {
    (((height - 100. - TOP - FOOT + GAP) / (ROW + GAP)) as usize).max(1)
}

pub(crate) fn current_capacity(width: f32) -> usize {
    (((width - 64. + 12.) / (86. + 12.)) as usize).max(1)
}

fn strip(c: &mut Canvas, v: &View, p: &Project, r: Rect, current: bool, pending: Option<Id>) {
    let gap = if current { 12. } else { 10. };
    let selected = if p.id == v.project {
        v.pane
    } else {
        p.selected
    };
    if p.cards.is_empty() {
        c.z = 12;
        c.ink(
            r,
            "No cards",
            c.color(Tok::Text2),
            design::font_mono(11.),
            true,
        );
        return;
    }
    let count = p
        .cards
        .len()
        .min((((r.width() + gap) / (86. + gap)) as usize).max(1));
    let width = (r.width() + gap) / count as f32 - gap;
    let first = if current {
        v.skip
    } else {
        p.cards
            .iter()
            .position(|item| {
                pending.map_or_else(|| item.tree.contains(selected), |id| item.id == id)
            })
            .unwrap_or(0)
            .saturating_sub(count / 2)
    }
    .min(p.cards.len() - count);
    for (i, card) in p.cards.iter().enumerate().skip(first).take(count) {
        let tile = rect(
            r.min.x + (i - first) as f32 * (width + gap),
            r.min.y,
            width,
            r.height(),
        );
        let owns_digits = pending.map_or_else(
            || current && card.tree.contains(selected),
            |id| id == card.id,
        );
        Tile {
            view: v,
            card,
            selected,
            pending: pending == Some(card.id),
            digits: owns_digits && card.tree.leaves().len() > 1,
        }
        .draw(c, tile, i);
    }
}

pub(super) fn draw(c: &mut Canvas, v: &View, scope: MapScope, pending: Option<Id>) {
    let projects = &v.state.workspace.projects;
    let current = scope == MapScope::Current;
    let rows = projects.len().max(1).min(rows_visible(v.size.y));
    let (width, height, bottom) = if current {
        let n = v.current().map_or(1, |p| p.cards.len().max(1)) as f32;
        (
            (32. + 210. * n + 12. * (n - 1.)).min(v.size.x - 32.),
            140.,
            6.,
        )
    } else {
        let n = projects
            .iter()
            .map(|p| p.cards.len())
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        (
            (294. + 154. * n + 10. * (n - 1.))
                .max(620.)
                .min(v.size.x - 40.),
            TOP + FOOT + rows as f32 * (ROW + GAP) - GAP,
            14.,
        )
    };
    let panel = rect(
        (v.size.x - width) / 2.,
        v.size.y - 32. - bottom - height,
        width,
        height,
    );
    c.z = 8;
    let attention = |p: &Project| {
        p.panes().any(|pane| {
            v.state
                .chats
                .get(&pane.id)
                .is_some_and(|chat| chat.attention)
        })
    };
    let alert = current && v.current().is_some_and(attention);
    c.panel(panel, radius::XL, alert);
    c.hits.push((panel, Ignore));
    scope_switch(
        c,
        panel.center().x,
        panel.min.y + if current { 8. } else { 10. },
        current,
    );
    if projects.is_empty() {
        c.ink(
            rect(panel.min.x, panel.min.y + TOP, width, height - TOP),
            "No projects",
            c.color(Tok::Text2),
            design::font_mono(12.),
            true,
        );
        return;
    }
    match scope {
        MapScope::Current => {
            if let Some(p) = v.current() {
                strip(
                    c,
                    v,
                    p,
                    rect(
                        panel.min.x + 16.,
                        panel.min.y + 42.,
                        width - 32.,
                        height - 52.,
                    ),
                    true,
                    pending,
                );
            }
        }
        MapScope::All(selected) => {
            let skip = v.skip.min(projects.len().saturating_sub(rows));
            for (i, p) in projects.iter().enumerate().skip(skip).take(rows) {
                let row = rect(
                    panel.min.x + 14.,
                    panel.min.y + TOP + (i - skip) as f32 * (ROW + GAP),
                    width - 28.,
                    ROW,
                );
                let chosen = selected == Some(p.id);
                metadata(c, p, row, i, p.id == v.project, chosen, attention(p));
                strip(
                    c,
                    v,
                    p,
                    rect(
                        row.min.x + 12.,
                        row.min.y + 34.,
                        row.width() - 24.,
                        row.height() - 44.,
                    ),
                    false,
                    if chosen { pending } else { None },
                );
            }
            if projects.len() > rows {
                let track = height - TOP - FOOT;
                let unit = track / projects.len() as f32;
                c.plate(
                    rect(
                        panel.max.x - 9.,
                        panel.min.y + TOP + skip as f32 * unit,
                        4.,
                        unit * rows as f32,
                    ),
                    c.color(Tok::BorderStrong),
                    2.,
                    Color::NONE,
                    0.,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_titles_and_keys() {
        assert_eq!(
            compact("/usr/local/bin/cargo test /path/to/target"),
            "cargo test …target"
        );
        assert_eq!(compact("~/Developer/Cormac/"), "Cormac");
        assert_eq!(pill_number(9), "0");
        assert_eq!(pill_number(10), "");
        assert_eq!(rows_visible(400.), 1);
    }
}
