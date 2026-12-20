use super::*;
use bevy::window::SystemCursorIcon;
use design::{HoverCursor, Icon, Tooltip};

fn center(r: Rect) -> Node {
    Node {
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        overflow: Overflow::clip(),
        ..draw::bounds(r)
    }
}

fn compact(name: &str, width: f32) -> String {
    let n = (width / 7.) as usize;
    if n < 5 {
        return String::new();
    }
    let count = name.chars().count();
    if count <= n {
        return name.into();
    }
    let start = (n - 1) / 2;
    format!(
        "{}…{}",
        name.chars().take(start).collect::<String>(),
        name.chars()
            .skip(count - (n - start - 1))
            .collect::<String>()
    )
}

struct Canvas<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    root: Entity,
    buttons: &'a mut Vec<(Rect, Control)>,
}
impl Canvas<'_, '_, '_> {
    fn label(
        &mut self,
        r: Rect,
        text: impl Into<String>,
        font: TextFont,
        tok: Tok,
        centered: bool,
    ) -> Entity {
        let mut node = center(r);
        if !centered {
            node.justify_content = JustifyContent::Start;
        }
        let entity = self
            .commands
            .spawn((ChildOf(self.root), node, Pickable::IGNORE))
            .id();
        self.commands.spawn((
            ChildOf(entity),
            design::text(text, font, tok),
            TextLayout::no_wrap(),
        ));
        entity
    }
    fn button(&mut self, r: Rect, control: Control, enabled: bool, selected: bool) {
        let (icon, label, help) = match control {
            Control::Open => (Some(Icon::Folder), "Open", "Open image|⌘O"),
            Control::Retry => (Some(Icon::Reset), "Retry", "Reload image|R"),
            Control::Fit => (None, "Fit", "Fit to pane|F"),
            Control::Actual => (None, "1:1", "Actual size|1"),
            Control::Zoom(f) if f > 1. => (Some(Icon::Plus), "", "Zoom in|+"),
            Control::Zoom(_) => (Some(Icon::Minus), "", "Zoom out|-"),
            Control::Background => (Some(Icon::Grid), "", "Cycle transparency background|G"),
            Control::Prev => (Some(Icon::ChevronLeft), "", "Previous image or page|←"),
            Control::Next => (Some(Icon::ChevronRight), "", "Next image or page|→"),
        };
        let fg = if !enabled {
            Tok::TextDisabled
        } else if selected {
            Tok::AccentFg
        } else {
            Tok::Text
        };
        let mut node = center(r);
        node.border_radius = BorderRadius::all(px(6));
        node.column_gap = px(5);
        let mut entity = self.commands.spawn((
            ChildOf(self.root),
            node,
            Bg(if selected {
                Tok::AccentSoft
            } else {
                Tok::Field
            }),
        ));
        if enabled {
            self.buttons.push((r, control));
            entity.insert((
                HoverBg(if selected {
                    Tok::AccentSoftHover
                } else {
                    Tok::FieldHover
                }),
                Tooltip::parse(help),
                HoverCursor(SystemCursorIcon::Pointer),
            ));
        } else {
            entity.insert(Pickable::IGNORE);
        }
        entity.with_children(|p| {
            if let Some(icon) = icon {
                design::spawn_icon(p, icon, 14., fg);
            }
            if !label.is_empty() && (icon.is_none() || r.width() >= 55.) {
                p.spawn((
                    design::text(label, design::font_bold(12.), fg),
                    TextLayout::no_wrap(),
                ));
            }
        });
    }

    fn chrome(
        &mut self,
        g: Geometry,
        cam: Camera,
        backdrop: Backdrop,
        path: &str,
        data: Option<&ImagePreview>,
    ) {
        let width = g.area.width();
        let bottom = g.area.max.y;
        for y in [TOOLBAR - 1., bottom] {
            self.commands.spawn((
                ChildOf(self.root),
                draw::bounds(rect(0., y, width, 1.)),
                Bg(Tok::Border),
                Pickable::IGNORE,
            ));
        }
        let mut x = width - 7.;
        if data.is_some() {
            if width >= 285. {
                x -= 28.;
                self.button(
                    rect(x, 6., 28., 27.),
                    Control::Background,
                    true,
                    backdrop == Backdrop::Grid,
                );
                x -= 8.;
            }
            if width >= 185. {
                x -= 34.;
                self.button(
                    rect(x, 6., 34., 27.),
                    Control::Actual,
                    true,
                    cam.zoom == Some(1.),
                );
                x -= 3.;
            }
            x -= 35.;
            self.button(
                rect(x, 6., 35., 27.),
                Control::Fit,
                true,
                cam.zoom.is_none(),
            );
            x -= 8.;
            if width >= 135. {
                x -= 26.;
                self.button(
                    rect(x, 6., 26., 27.),
                    Control::Zoom(1.25),
                    cam.factor(g) < 128.,
                    false,
                );
                if width >= 235. {
                    x -= 53.;
                    let val = cam.factor(g) * 100.;
                    let percent = if val < 10. {
                        format!("{val:.1}%")
                    } else {
                        format!("{val:.0}%")
                    };
                    self.label(
                        rect(x, 6., 53., 27.),
                        percent,
                        design::font_mono(11.),
                        Tok::Text,
                        true,
                    );
                } else {
                    x -= 3.;
                }
                x -= 26.;
                self.button(
                    rect(x, 6., 26., 27.),
                    Control::Zoom(0.8),
                    cam.factor(g) > 0.001,
                    false,
                );
            }
        }
        let mut left = 8.;
        if x > 38. && !cfg!(target_arch = "wasm32") {
            self.button(rect(7., 6., 28., 27.), Control::Open, true, false);
            left = 44.;
        }
        if x - left >= 185. && data.is_some() {
            self.button(rect(left - 4., 6., 28., 27.), Control::Retry, true, false);
            left += 32.;
        }
        if x - left >= 46. && !path.is_empty() {
            let name = path.rsplit('/').next().unwrap_or_default();
            let title = self.label(
                rect(left, 6., x - left - 8., 27.),
                compact(name, x - left - 8.),
                design::font_bold(12.),
                Tok::Text,
                false,
            );
            self.commands
                .entity(title)
                .insert((Pickable::default(), Tooltip::new(path)));
        }
        let Some(meta) = data else { return };
        let mut right = width - 7.;
        if meta.total > 1 && width >= 122. {
            right -= 24.;
            self.button(
                rect(right, bottom + 4., 24., 22.),
                Control::Next,
                meta.next.is_some() || (meta.format == "PDF" && meta.position < meta.total),
                false,
            );
            let count = format!("{} / {}", meta.position, meta.total);
            let length = count.len() as f32 * 6.8 + 10.;
            if width > length + 70. {
                right -= length;
                self.label(
                    rect(right, bottom, length, FOOTER),
                    count,
                    design::font_mono(11.),
                    Tok::Text2,
                    true,
                );
            }
            right -= 24.;
            self.button(
                rect(right, bottom + 4., 24., 22.),
                Control::Prev,
                meta.previous.is_some() || (meta.format == "PDF" && meta.position > 1),
                false,
            );
        }
        let format = meta.format.to_ascii_uppercase();
        let mut details = format!("{} × {} px", meta.original_width, meta.original_height);
        let mut full = format!("{format}  ·  {details}  ·  {} bytes", meta.bytes);
        if right >= 174. {
            details = format!("{format}  ·  {details}");
        }
        if right >= 258. {
            details.push_str(&format!("  ·  {}", files::size(meta.bytes)));
        }
        if meta.width < meta.original_width || meta.height < meta.original_height {
            full.push_str(&format!("  ·  Preview {} × {} px", meta.width, meta.height));
            if right >= 365. {
                details.push_str("  ·  Scaled preview");
            }
        }
        let summary = self.label(
            rect(12., bottom, right - 16., FOOTER),
            details,
            design::font_mono(11.),
            Tok::Text2,
            false,
        );
        self.commands
            .entity(summary)
            .insert((Pickable::default(), Tooltip::new(full)));
    }
}

impl PreviewPane {
    pub(super) fn frame(&self) -> Node {
        Node {
            overflow: Overflow::clip(),
            ..draw::bounds(self.bounds)
        }
    }

    pub(super) fn render(&mut self, commands: &mut Commands, checks: &Handle<Image>) {
        let g = self.geometry();
        let root = commands
            .spawn((
                self.frame(),
                Bg(Tok::Panel),
                GlobalZIndex(2),
                Pickable::IGNORE,
            ))
            .id();
        self.display = Some(root);
        self.buttons.clear();
        let mut c = Canvas {
            commands,
            root,
            buttons: &mut self.buttons,
        };
        c.chrome(
            g,
            self.camera,
            self.backdrop,
            &self.path,
            self.data.as_ref(),
        );
        if g.area.height() <= 0. {
            return;
        }
        let stage = c
            .commands
            .spawn((ChildOf(root), draw::bounds(g.area), Bg(Tok::Canvas)))
            .id();
        if let (Some(handle), Some(meta)) = (&self.texture, &self.data) {
            let texture_size = Vec2::new(meta.width as f32, meta.height as f32);
            let (visible, source) = self.camera.crop(g, texture_size);
            let cursor = if self.camera.size(g).cmpgt(g.area.size()).any() {
                SystemCursorIcon::Grab
            } else if self.camera.zoom.is_some() {
                SystemCursorIcon::ZoomOut
            } else {
                SystemCursorIcon::ZoomIn
            };
            c.commands.entity(stage).insert(HoverCursor(cursor));
            let mut background = c.commands.spawn((
                ChildOf(root),
                draw::bounds(visible),
                Pickable::IGNORE,
                design::ShadowTok(design::Elev::Slide),
            ));
            match self.backdrop {
                Backdrop::Grid => {
                    background.insert(ImageNode::new(checks.clone()).with_mode(
                        NodeImageMode::Tiled {
                            tile_x: true,
                            tile_y: true,
                            stretch_value: 0.5 * g.dpi,
                        },
                    ));
                }
                Backdrop::White => {
                    background.insert(BackgroundColor(Color::WHITE));
                }
                Backdrop::Dark => {
                    background.insert(BackgroundColor(Color::srgb_u8(18, 18, 21)));
                }
            }
            c.commands.spawn((
                ChildOf(root),
                draw::bounds(visible),
                Pickable::IGNORE,
                ImageNode {
                    image: handle.clone(),
                    rect: Some(source),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
            ));
        } else {
            let width = g.area.width();
            let y = g.area.center().y;
            let (message, detail, icon, button) = if let Some(error) = &self.failure {
                (
                    "Couldn’t open this image",
                    error.as_str(),
                    Icon::Alert,
                    Some(Control::Retry),
                )
            } else if self.path.is_empty() && cfg!(target_arch = "wasm32") {
                (
                    "Preview an image",
                    "Choose an image in Files",
                    Icon::Image,
                    None,
                )
            } else if self.path.is_empty() {
                (
                    "Preview an image",
                    "Drop a file here or choose an image",
                    Icon::Image,
                    Some(Control::Open),
                )
            } else {
                ("Loading image…", "", Icon::Image, None)
            };
            if g.area.height() > 135. {
                c.commands
                    .spawn((
                        ChildOf(root),
                        center(rect(0., y - 63., width, 28.)),
                        Pickable::IGNORE,
                    ))
                    .with_children(|p| {
                        design::spawn_icon(
                            p,
                            icon,
                            26.,
                            if self.failure.is_some() {
                                Tok::Warning
                            } else {
                                Tok::AccentFg
                            },
                        );
                    });
            }
            c.label(
                rect(8., y - 26., width - 16., 20.),
                message,
                design::font_bold(15.),
                Tok::Text,
                true,
            );
            if !detail.is_empty() {
                c.label(
                    rect(12., y - 3., width - 24., 18.),
                    compact(detail, width - 24.),
                    design::font(12.),
                    Tok::Text2,
                    true,
                );
            }
            if let Some(action) = button {
                c.button(
                    rect(width / 2. - 41., y + 27., 82., 29.),
                    action,
                    true,
                    true,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_keeps_unicode_extension() {
        let title = compact("Überprüfung einer Aufnahme.png", 112.);
        assert!(title.starts_with("Über"));
        assert!(title.ends_with(".png"));
    }
}
