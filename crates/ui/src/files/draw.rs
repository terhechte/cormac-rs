use super::*;
use bevy::window::SystemCursorIcon;
use design::{HoverCursor, Icon, Tooltip, spawn_icon};

pub(crate) fn size(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB", "PB", "EB"] {
        if value < 1000. {
            break;
        }
        unit = next;
        value /= 1000.;
    }
    if value >= 10. {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}")
    }
}

fn modified(seconds: u64) -> String {
    if seconds == 0 {
        return "—".into();
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(now) = std::time::UNIX_EPOCH.elapsed()
        && seconds <= now.as_secs()
    {
        let elapsed = now.as_secs() - seconds;
        match elapsed {
            0..60 => return "Just now".into(),
            60..3600 => return format!("{} min ago", elapsed / 60),
            3600..86400 => return format!("{} hr ago", elapsed / 3600),
            86400..172800 => return "Yesterday".into(),
            172800..604800 => return format!("{} days ago", elapsed / 86400),
            _ => {}
        }
    }
    // Count complete Gregorian cycles before using month lengths. Older dates
    // are in UTC, including on the web where SystemTime is unavailable.
    let mut days = seconds / 86400;
    let mut year = 1970 + days / 146097 * 400;
    days %= 146097;
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    loop {
        let n = 365 + u64::from(leap(year));
        if days < n {
            break;
        }
        days -= n;
        year += 1;
    }
    for (m, length) in [
        31,
        28 + u64::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ]
    .into_iter()
    .enumerate()
    {
        if days < length {
            return format!("{year}-{:02}-{:02}", m + 1, days + 1);
        }
        days -= length;
    }
    unreachable!()
}

fn kind(file: &FileEntry) -> (Icon, Tok) {
    if file.is_dir {
        return (Icon::Folder, Tok::AccentFg);
    }
    if file.is_image {
        return (Icon::Image, Tok::SyntaxKeyword);
    }
    let ext = file
        .name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "rs" | "swift" | "ts" | "tsx" | "js" | "jsx" | "py" | "cpp" | "h" | "c" | "css"
        | "html" | "go" | "sh" | "kt" | "java" | "rb" | "vue" => (Icon::Code, Tok::Warning),
        "json" | "yaml" | "yml" | "toml" | "xml" | "ini" | "csv" => (Icon::Table, Tok::Success),
        "mp4" | "webm" | "m4v" | "mov" => (Icon::Video, Tok::SyntaxKeyword),
        "md" | "mdx" | "txt" | "rtf" => (Icon::Text, Tok::Text2),
        "pdf" => (Icon::Doc, Tok::Danger),
        "zip" | "tar" | "gz" | "dmg" => (Icon::Layers, Tok::Warning),
        _ => (Icon::Doc, Tok::Text2),
    }
}
fn trimmed(s: &str, limit: usize) -> String {
    let count = s.chars().count();
    if count <= limit {
        return s.into();
    }
    if limit < 4 {
        return "…".into();
    }
    let end = (limit / 3).clamp(2, 10);
    format!(
        "{}…{}",
        s.chars().take(limit - end - 1).collect::<String>(),
        s.chars().skip(count - end).collect::<String>()
    )
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, x + w.max(0.), y + h.max(0.))
}

struct Paint<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    parent: Entity,
    hits: Vec<(Rect, Target)>,
    width: f32,
}

impl Paint<'_, '_, '_> {
    fn layer(&mut self, area: Rect, bg: Tok, radius: f32) -> Entity {
        self.commands
            .spawn((
                ChildOf(self.parent),
                Node {
                    overflow: Overflow::clip(),
                    border_radius: BorderRadius::all(px(radius)),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..super::super::draw::bounds(area)
                },
                Bg(bg),
                Pickable::IGNORE,
            ))
            .id()
    }
    fn text(&mut self, area: Rect, s: impl Into<String>, font: TextFont, color: Tok, right: bool) {
        self.commands
            .spawn((
                ChildOf(self.parent),
                Node {
                    overflow: Overflow::clip(),
                    align_items: AlignItems::Center,
                    justify_content: if right {
                        JustifyContent::End
                    } else {
                        JustifyContent::Start
                    },
                    ..super::super::draw::bounds(area)
                },
                Pickable::IGNORE,
            ))
            .with_child((design::text(s, font, color), TextLayout::no_wrap()));
    }
    fn icon(&mut self, area: Rect, icon: Icon, size: f32, color: Tok) {
        let e = self.layer(area, Tok::Transparent, 0.);
        self.commands.entity(e).with_children(|c| {
            spawn_icon(c, icon, size, color);
        });
    }
    fn hot(&mut self, e: Entity, area: Rect, target: Target, tooltip: &str, hover: Tok) {
        let mut item = self.commands.entity(e);
        item.remove::<Pickable>().insert(HoverBg(hover));
        match target {
            Target::Row(_) | Target::Scroll(_) => {}
            Target::Search => {
                item.insert(HoverCursor(SystemCursorIcon::Text));
            }
            _ => {
                item.insert(HoverCursor(SystemCursorIcon::Pointer));
            }
        }
        if !tooltip.is_empty() {
            item.insert(match target {
                Target::Row(_) | Target::Folder(_) => Tooltip::new(tooltip),
                _ => Tooltip::parse(tooltip),
            });
        }
        self.hits.push((area, target));
    }
    fn tool(
        &mut self,
        x: f32,
        icon: Icon,
        action: Target,
        hint: &str,
        enabled: bool,
        selected: bool,
    ) {
        let area = rect(x, 7., 26., 26.);
        let button = self.layer(
            area,
            if selected {
                Tok::AccentSoft
            } else {
                Tok::Transparent
            },
            6.,
        );
        if enabled {
            self.hot(
                button,
                area,
                action,
                hint,
                if selected {
                    Tok::AccentSoftHover
                } else {
                    Tok::FieldHover
                },
            );
        }
        let color = if !enabled {
            Tok::TextDisabled
        } else if selected {
            Tok::AccentFg
        } else {
            Tok::Text2
        };
        self.commands.entity(button).with_children(|c| {
            spawn_icon(c, icon, 14., color);
        });
    }
    fn toolbar(&mut self, b: &Browser) {
        let w = self.width;
        self.layer(rect(0., 0., w, TOOLBAR), Tok::Panel, 0.);
        let mut x = 7.;
        if w >= 300. {
            self.tool(
                x,
                Icon::ChevronLeft,
                Target::Back,
                "Back",
                !b.back.is_empty(),
                false,
            );
            self.tool(
                x + 27.,
                Icon::ChevronRight,
                Target::Forward,
                "Forward",
                !b.forward.is_empty(),
                false,
            );
            x += 54.;
        }
        self.tool(
            x,
            Icon::ArrowUp,
            Target::Up,
            "Parent folder|⌘↑",
            b.parent().is_some(),
            false,
        );
        self.tool(
            x + 27.,
            Icon::Reset,
            Target::Reload,
            "Refresh|⌘R",
            b.pending.is_none(),
            false,
        );
        x += 61.;
        let mut end = w - 8.;
        if w >= 415. {
            let area = rect(end - 99., 7., 99., 26.);
            let button = self.layer(area, Tok::Field, 6.);
            self.hot(
                button,
                area,
                Target::Terminal,
                "New terminal in this folder",
                Tok::FieldHover,
            );
            self.commands.entity(button).with_children(|c| {
                spawn_icon(c, Icon::Code, 14., Tok::AccentFg);
                c.spawn(design::text(
                    "  Terminal here",
                    design::font_bold(11.),
                    Tok::Text2,
                ));
            });
            end -= 105.;
        } else if w >= 260. {
            self.tool(
                end - 26.,
                Icon::Code,
                Target::Terminal,
                "New terminal in this folder",
                true,
                false,
            );
            end -= 28.;
        }
        self.tool(
            end - 26.,
            if b.hidden { Icon::Eye } else { Icon::EyeOff },
            Target::ShowHidden,
            if b.hidden {
                "Hide dotfiles"
            } else {
                "Show dotfiles"
            },
            true,
            b.hidden,
        );
        end -= 32.;
        let field = rect(x, 7., end - x, 26.);
        if field.width() > 41. {
            let bg = self.layer(
                field,
                if b.editing {
                    Tok::AccentSoft
                } else {
                    Tok::Field
                },
                7.,
            );
            self.hot(
                bg,
                field,
                Target::Search,
                "Filter by name|/",
                Tok::FieldHover,
            );
            self.icon(rect(x + 5., 8., 18., 24.), Icon::Search, 13., Tok::Text2);
            let filled = !b.query.is_empty();
            let limit = ((field.width() - if filled { 50. } else { 30. }) / 7.).max(1.) as usize;
            let value = if filled {
                let query = b
                    .query
                    .chars()
                    .skip(b.query.chars().count().saturating_sub(limit))
                    .collect::<String>();
                if b.editing {
                    format!("{query}│")
                } else {
                    query
                }
            } else if b.editing {
                "│".to_string()
            } else if limit >= 12 {
                "Filter files".to_string()
            } else if limit >= 6 {
                "Filter".to_string()
            } else {
                String::new()
            };
            self.text(
                rect(
                    x + 25.,
                    7.,
                    field.width() - if filled { 47. } else { 28. },
                    26.,
                ),
                value,
                design::font(12.),
                if filled || b.editing {
                    Tok::Text
                } else {
                    Tok::Text2
                },
                false,
            );
            if filled {
                self.tool(
                    end - 25.,
                    Icon::Close,
                    Target::Clear,
                    "Clear filter|Esc",
                    true,
                    false,
                );
            }
        }
    }
    fn breadcrumbs(&mut self, b: &Browser) {
        let y = TOOLBAR;
        self.layer(rect(0., y, self.width, BREADCRUMBS), Tok::Panel, 0.);
        self.icon(
            rect(9., y, 21., BREADCRUMBS),
            Icon::Folder,
            16.,
            Tok::AccentFg,
        );
        let mut choices = vec![];
        let mut space = self.width - 44.;
        for path in std::path::Path::new(&b.path).ancestors() {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            let width = (name.chars().count() as f32 * 7. + 14.).min(205.);
            if width > space && !choices.is_empty() {
                break;
            }
            choices.push((path, name, width.min(space)));
            space -= width + 13.;
        }
        let mut x = 33.;
        for (i, (path, name, width)) in choices.iter().enumerate().rev() {
            let area = rect(x, y + 2., *width, 24.);
            if i > 0 {
                let hit = self.layer(area, Tok::Transparent, 5.);
                self.hot(
                    hit,
                    area,
                    Target::Folder(path.to_string_lossy().into_owned()),
                    &path.to_string_lossy(),
                    Tok::FieldHover,
                );
            }
            self.text(
                rect(x + 5., y, *width - 8., BREADCRUMBS),
                trimmed(name, ((*width - 8.) / 7.) as usize),
                if i == 0 {
                    design::font_bold(12.)
                } else {
                    design::font(12.)
                },
                if i == 0 { Tok::Text } else { Tok::Text2 },
                false,
            );
            x += *width;
            if i > 0 {
                self.icon(
                    rect(x, y, 13., BREADCRUMBS),
                    Icon::ChevronRight,
                    10.,
                    Tok::Text3,
                );
                x += 13.;
            }
        }
    }
    fn header(&mut self, b: &Browser, columns: &Columns) {
        let y = TOP - HEADER;
        self.layer(rect(0., y, self.width, HEADER), Tok::Panel, 0.);
        for edge in [y, TOP - 1.] {
            self.layer(rect(0., edge, self.width, 1.), Tok::Border, 0.);
        }
        for (column, label, area) in columns.headers(y) {
            if area.width() < 1. {
                continue;
            }
            let e = self.layer(area, Tok::Transparent, 4.);
            self.hot(e, area, Target::Sort(column), "", Tok::FieldHover);
            let active = b.sort == column;
            let right = column == Sort::Size;
            self.text(
                rect(area.min.x, y, area.width(), HEADER),
                label,
                design::font_bold(11.),
                if active { Tok::Text } else { Tok::Text2 },
                right,
            );
            if active {
                let x = if right {
                    area.max.x - 40.
                } else {
                    area.min.x + if column == Sort::Name { 35. } else { 50. }
                };
                self.icon(
                    rect(x, y, 13., HEADER),
                    if b.reverse {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronUp
                    },
                    10.,
                    Tok::AccentFg,
                );
            }
        }
    }
    fn footer(&mut self, b: &Browser) {
        let w = self.width;
        let y = b.size.y - FOOTER;
        self.layer(rect(0., y, w, FOOTER), Tok::Panel, 0.);
        self.layer(rect(0., y, w, 1.), Tok::Border, 0.);
        let mut end = w - 8.;
        if let Some(entry) = b.selected_entry() {
            let title = if entry.is_image { "Preview" } else { "Open" };
            let area = rect(end - 62., y + 4., 62., 22.);
            let button = self.layer(area, Tok::AccentSoft, 5.);
            self.hot(
                button,
                area,
                Target::Open,
                "Open selection|Return",
                Tok::AccentSoftHover,
            );
            self.commands.entity(button).with_child(design::text(
                title,
                design::font_bold(11.),
                Tok::AccentFg,
            ));
            end -= 68.;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let area = rect(end - 23., y + 4., 23., 22.);
            let button = self.layer(area, Tok::Transparent, 4.);
            self.hot(
                button,
                area,
                Target::Reveal,
                if cfg!(target_os = "macos") {
                    "Reveal in Finder|⇧⌘R"
                } else {
                    "Open folder in file manager|Ctrl+Shift+R"
                },
                Tok::FieldHover,
            );
            self.commands.entity(button).with_children(|c| {
                spawn_icon(c, Icon::Folder, 13., Tok::Text2);
            });
            end -= 27.;
        }
        {
            let area = rect(end - 23., y + 4., 23., 22.);
            let button = self.layer(area, Tok::Transparent, 4.);
            let hint = if b.selected.is_empty() {
                "Copy folder path|⌘C"
            } else {
                "Copy selected paths|⌘C"
            };
            self.hot(button, area, Target::Copy, hint, Tok::FieldHover);
            self.commands.entity(button).with_children(|c| {
                spawn_icon(c, Icon::Copy, 13., Tok::Text2);
            });
            end -= 30.;
        }
        let count = b.visible.len();
        let caption = if let Some(error) = &b.error {
            error.clone()
        } else if b.pending.is_some() {
            "Loading…".into()
        } else if b.selected.len() > 1 {
            format!("{} selected", b.selected.len())
        } else if let Some(file) = b.selected_entry() {
            let tag = if file.is_symlink {
                "Link".into()
            } else if file.is_dir {
                "Folder".into()
            } else {
                size(file.bytes)
            };
            let limit = ((end - 100.) / 7.).max(4.) as usize;
            format!("{}   ·   {tag}", trimmed(&file.name, limit))
        } else {
            let unit = if count == 1 { "item" } else { "items" };
            let suffix = if b.listing.as_ref().is_some_and(|l| l.truncated) {
                "   ·   Partial listing"
            } else if b.hidden {
                "   ·   Hidden files shown"
            } else {
                ""
            };
            format!("{count} {unit}{suffix}")
        };
        self.text(
            rect(13., y, end - 16., FOOTER),
            caption,
            design::font(11.),
            if b.error.is_some() {
                Tok::Danger
            } else {
                Tok::Text2
            },
            false,
        );
    }

    fn body(&mut self, b: &Browser, columns: &Columns) {
        let h = b.body_height();
        let w = self.width;
        let root = self.parent;
        self.parent = self.layer(rect(0., TOP, w, h), Tok::Editor, 0.);
        if b.visible.is_empty() {
            let (icon, text) = if b.pending.is_some() {
                (Icon::Clock, "Loading…")
            } else if b.error.is_some() {
                (Icon::Alert, "Could not load folder")
            } else if !b.query.is_empty() {
                (Icon::Search, "No matching files")
            } else {
                (Icon::Folder, "This folder is empty")
            };
            let y = h / 2. - 28.;
            self.icon(rect(0., y, w, 28.), icon, 23., Tok::Text3);
            let label = self.layer(rect(0., y + 30., w, 24.), Tok::Transparent, 0.);
            self.commands.entity(label).with_child(design::text(
                text,
                design::font(13.),
                Tok::Text2,
            ));
        }
        // Only mount rows that intersect the viewport, including the two partial edges.
        let first = (b.scroll / ROW).floor() as usize;
        let end = ((h + b.scroll) / ROW).ceil() as usize;
        for (row, &index) in b.visible.iter().enumerate().take(end).skip(first) {
            let Some(file) = b.entry(index) else { continue };
            let y = row as f32 * ROW - b.scroll;
            let selected = b.selected.contains(&index);
            let bg = if selected {
                Tok::AccentSoft
            } else {
                Tok::Transparent
            };
            let e = self.layer(rect(5., y + 1., w - 10., ROW - 2.), bg, 5.);
            let area = Rect::new(5., TOP + y.max(0.), w - 5., TOP + (y + ROW).min(h));
            let mut end = columns.name_end;
            if file.is_dir {
                end -= 14.;
                self.icon(rect(end, y, 13., ROW), Icon::ChevronRight, 10., Tok::Text3);
            }
            if file.is_symlink {
                end -= 16.;
                self.icon(rect(end, y, 15., ROW), Icon::Link, 11., Tok::Text2);
            }
            let label = trimmed(&file.name, ((end - 40.) / 7.) as usize);
            self.hot(
                e,
                area,
                Target::Row(index),
                if label == file.name { "" } else { &file.name },
                if selected {
                    Tok::AccentSoftHover
                } else {
                    Tok::FieldHover
                },
            );
            let (icon, color) = kind(file);
            self.icon(rect(11., y, 21., ROW), icon, 17., color);
            self.text(
                rect(38., y, end - 40., ROW),
                label,
                design::font(13.),
                Tok::Text,
                false,
            );
            if columns.size_end > 0. {
                let value = if file.is_dir {
                    "—".into()
                } else {
                    size(file.bytes)
                };
                self.text(
                    rect(columns.size_end - 76., y, 76., ROW),
                    value,
                    design::font_mono(11.),
                    Tok::Text2,
                    true,
                );
            }
            if columns.date_x > 0. {
                self.text(
                    rect(columns.date_x, y, 104., ROW),
                    modified(file.modified),
                    design::font_mono(11.),
                    Tok::Text2,
                    false,
                );
            }
        }
        if b.max_scroll() > 0. {
            let y = b.scroll / b.max_scroll() * (h - b.thumb_height());
            let thumb = self.layer(rect(w - 6., y, 4., b.thumb_height()), Tok::ScrollThumb, 2.);
            self.hot(
                thumb,
                rect(w - 9., TOP + y, 9., b.thumb_height()),
                Target::Scroll(TOP + y),
                "",
                Tok::Text3,
            );
        }
        self.parent = root;
    }
}

struct Columns {
    name_end: f32,
    size_end: f32,
    date_x: f32,
}
impl Columns {
    fn new(w: f32) -> Self {
        let date_x = if w >= 445. { w - 118. } else { 0. };
        let size_end = if date_x > 0. {
            date_x - 18.
        } else if w >= 255. {
            w - 20.
        } else {
            0.
        };
        let name_end = if size_end > 0. {
            size_end - 86.
        } else {
            w - 15.
        };
        Self {
            name_end,
            size_end,
            date_x,
        }
    }
    fn headers(&self, y: f32) -> [(Sort, &'static str, Rect); 3] {
        [
            (
                Sort::Name,
                "Name",
                rect(15., y, self.name_end - 15., HEADER),
            ),
            (
                Sort::Size,
                "Size",
                rect(
                    (self.size_end - 75.).max(0.),
                    y,
                    self.size_end.min(75.),
                    HEADER,
                ),
            ),
            (
                Sort::Modified,
                "Modified",
                rect(
                    self.date_x,
                    y,
                    if self.date_x > 0. { 102. } else { 0. },
                    HEADER,
                ),
            ),
        ]
    }
}

impl Browser {
    pub(super) fn thumb_height(&self) -> f32 {
        let h = self.body_height();
        (h * h / (self.visible.len().max(1) as f32 * ROW))
            .max(18.)
            .min(h)
    }
    pub(super) fn draw(&mut self, id: Id, area: Rect, commands: &mut Commands) {
        let parent = commands
            .spawn((
                Surface(id),
                GlobalZIndex(2),
                Node {
                    overflow: Overflow::clip(),
                    ..super::super::draw::bounds(area)
                },
                Bg(Tok::Panel),
            ))
            .id();
        let mut p = Paint {
            commands,
            parent,
            hits: vec![],
            width: area.width(),
        };
        if area.height() < TOP + FOOTER + ROW || area.width() < 178. {
            let e = p.layer(rect(0., 0., area.width(), area.height()), Tok::Panel, 0.);
            p.commands.entity(e).with_child(design::text(
                "Expand to browse",
                design::font(11.),
                Tok::Text2,
            ));
        } else {
            let columns = Columns::new(area.width());
            p.toolbar(self);
            p.breadcrumbs(self);
            p.header(self, &columns);
            p.body(self, &columns);
            p.footer(self);
        }
        self.hits = p.hits;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_metadata_uses_decimal_units_and_gregorian_dates() {
        assert_eq!(size(935), "935 B");
        assert_eq!(size(1_500), "1.5 KB");
        assert_eq!(size(18_000_000), "18 MB");
        assert_eq!(modified(0), "—");
        assert_eq!(modified(951782400), "2000-02-29");
        assert_eq!(modified(951868800), "2000-03-01");
        assert_eq!(trimmed("Photos.été.png", 9), "Photo…png");
    }
}
