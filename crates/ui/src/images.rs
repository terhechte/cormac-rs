//! Image cards. Only the host opens the file. The client owns the camera and GPU texture.
mod canvas;
use super::*;
use bevy::{
    asset::RenderAssetUsages,
    ecs::system::SystemParam,
    image::ImageSampler,
    input::gestures::PinchGesture,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use cormac_core::ImagePreview;

const TOOLBAR: f32 = 40.;
const FOOTER: f32 = 30.;

#[derive(Default)]
pub(super) struct Gallery {
    panes: HashMap<Id, PreviewPane>,
    checks: Option<Handle<Image>>,
    was_obscured: bool,
}

#[derive(Default)]
struct PreviewPane {
    page: usize,
    path: String,
    request: Option<Id>,
    data: Option<ImagePreview>,
    texture: Option<Handle<Image>>,
    failure: Option<String>,
    camera: Camera,
    backdrop: Backdrop,
    drag: Option<Vec2>,
    click: Option<(f64, Vec2)>,
    display: Option<Entity>,
    bounds: Rect,
    scale: f32,
    buttons: Vec<(Rect, Control)>,
    dirty: bool,
    last_seen: f64,
}

#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Backdrop {
    #[default]
    Grid,
    Dark,
    White,
}
#[derive(Default, Copy, Clone, Debug, PartialEq)]
struct Camera {
    // Relative to native device pixels, independent of the window's backing scale.
    zoom: Option<f32>,
    offset: Vec2,
}
#[derive(Clone, Copy)]
struct Geometry {
    area: Rect,
    pixels: Vec2,
    dpi: f32,
}

pub(super) fn navigate(gallery: &mut Gallery, id: Id, motion: vim::Motion, n: usize) {
    use vim::Motion::*;
    let Some(pane) = gallery.panes.get_mut(&id).filter(|p| p.data.is_some()) else {
        return;
    };
    let g = pane.geometry();
    let step = n as f32 * 42.;
    match motion {
        Up => pane.camera.offset.y += step,
        Down => pane.camera.offset.y -= step,
        Left => pane.camera.offset.x += step,
        Right => pane.camera.offset.x -= step,
        Top => pane.camera.offset.y = f32::MAX,
        Bottom => pane.camera.offset.y = f32::MIN,
        Start => pane.camera.offset.x = f32::MAX,
        End => pane.camera.offset.x = f32::MIN,
        PageUp => pane.camera.offset.y += g.area.height() * n as f32,
        PageDown => pane.camera.offset.y -= g.area.height() * n as f32,
        Open => pane.camera = default(),
        ZoomIn | ZoomOut => {
            let factor = if motion == ZoomIn { 1.25_f32 } else { 0.8_f32 };
            pane.apply(Control::Zoom(factor.powi(n.min(24) as i32)), g);
        }
        _ => return,
    }
    pane.camera.clamp(g);
    pane.dirty = true;
}
impl Camera {
    fn factor(&self, g: Geometry) -> f32 {
        self.zoom.unwrap_or_else(|| {
            let available = (g.area.size() - Vec2::splat(32.)).max(Vec2::ONE);
            (available * g.dpi / g.pixels).min_element()
        })
    }
    fn size(&self, g: Geometry) -> Vec2 {
        g.pixels * (self.factor(g) / g.dpi)
    }
    fn clamp(&mut self, g: Geometry) {
        let max = ((self.size(g) - g.area.size()) * 0.5).max(Vec2::ZERO);
        self.offset = self.offset.clamp(-max, max);
    }
    fn zoom_to(&mut self, g: Geometry, zoom: f32, anchor: Vec2) {
        let before = self.factor(g);
        let at = anchor - g.area.center();
        self.zoom = Some(zoom.clamp(0.001, 128.));
        self.offset = at - (at - self.offset) * (self.factor(g) / before);
        self.clamp(g);
    }

    /// Keep the GPU quad bounded to the stage even when inspecting a large image at 128×.
    fn crop(&self, g: Geometry, texture: Vec2) -> (Rect, Rect) {
        let size = self.size(g);
        let top_left = ((g.area.center() + self.offset - size * 0.5) * g.dpi).round() / g.dpi;
        let visible = Rect {
            min: g.area.min.max(top_left),
            max: g.area.max.min(top_left + size),
        };
        let uv = |point: Vec2| ((point - top_left) / size).clamp(Vec2::ZERO, Vec2::ONE) * texture;
        (
            visible,
            Rect {
                min: uv(visible.min),
                max: uv(visible.max),
            },
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Control {
    Open,
    Retry,
    Prev,
    Next,
    Fit,
    Actual,
    Zoom(f32),
    Background,
}

pub(super) fn reply(v: &mut View, r: &mut Reply) -> bool {
    let Some(pane) = v
        .images
        .panes
        .values_mut()
        .find(|p| p.request == Some(r.id))
    else {
        return r.image.is_some();
    };
    pane.request = None;
    pane.data = r.image.take();
    if pane.data.is_none() {
        pane.failure = Some(
            r.error
                .take()
                .unwrap_or_else(|| "Image preview unavailable".into()),
        );
    }
    pane.dirty = true;
    true
}

pub(super) fn texture(width: u32, height: u32, rgba: Vec<u8>) -> Image {
    Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        // The layout and crop come from metadata, so the CPU buffer can be released on upload.
        RenderAssetUsages::RENDER_WORLD,
    )
}

fn checkerboard() -> Image {
    let mut rgba = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32 {
        for x in 0..32 {
            let shade = if (x < 16) == (y < 16) { 60 } else { 74 };
            rgba.extend([shade, shade, shade, 255]);
        }
    }
    let mut image = texture(32, 32, rgba);
    image.sampler = ImageSampler::nearest();
    image
}

impl PreviewPane {
    fn unload(&mut self, commands: &mut Commands) {
        if let Some(root) = self.display.take() {
            commands.entity(root).despawn();
        }
    }
    fn upload(&mut self, assets: &mut Assets<Image>) {
        if self.texture.is_some() {
            return;
        }
        let Some(data) = self.data.as_mut() else {
            return;
        };
        let pixels = u64::from(data.width) * u64::from(data.height);
        if pixels == 0
            || pixels.checked_mul(4) != Some(data.rgba.len() as u64)
            || data.original_width == 0
            || data.original_height == 0
        {
            self.failure = Some("Invalid preview dimensions".into());
            self.data = None;
            return;
        }
        let buffer = std::mem::take(&mut data.rgba);
        self.texture = Some(assets.add(texture(data.width, data.height, buffer)));
    }

    fn geometry(&self) -> Geometry {
        let size = self.bounds.size();
        let pixels = self.data.as_ref().map_or(Vec2::ONE, |data| {
            Vec2::new(data.original_width as f32, data.original_height as f32)
        });
        Geometry {
            area: rect(0., TOOLBAR, size.x, (size.y - TOOLBAR - FOOTER).max(0.)),
            pixels,
            dpi: self.scale,
        }
    }
    fn apply(&mut self, control: Control, g: Geometry) -> Option<String> {
        self.dirty = true;
        match control {
            Control::Open => return pick_image(),
            Control::Retry => {
                self.failure = None;
                self.texture = None;
                self.data = None;
            }
            Control::Fit => self.camera = Camera::default(),
            Control::Actual => {
                self.camera = Camera {
                    zoom: Some(1.),
                    offset: Vec2::ZERO,
                }
            }
            Control::Zoom(factor) => {
                self.camera
                    .zoom_to(g, self.camera.factor(g) * factor, g.area.center())
            }
            Control::Background => {
                self.backdrop = match self.backdrop {
                    Backdrop::Grid => Backdrop::Dark,
                    Backdrop::Dark => Backdrop::White,
                    Backdrop::White => Backdrop::Grid,
                }
            }
            Control::Prev | Control::Next
                if self.data.as_ref().is_some_and(|d| d.format == "PDF") =>
            {
                let meta = self.data.as_ref()?;
                let page = if matches!(control, Control::Prev) {
                    meta.position.saturating_sub(1)
                } else {
                    meta.position + 1
                };
                if (1..=meta.total).contains(&page) {
                    self.page = page;
                    self.data = None;
                    self.texture = None;
                    self.camera.offset = Vec2::ZERO;
                }
            }
            Control::Prev => return self.data.as_ref()?.previous.clone(),
            Control::Next => return self.data.as_ref()?.next.clone(),
        }
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn pick_image() -> Option<String> {
    rfd::FileDialog::new()
        .add_filter("Images and PDFs", cormac_core::IMAGE_EXTENSIONS)
        .pick_file()
        .map(|p| p.to_string_lossy().into_owned())
}
#[cfg(target_arch = "wasm32")]
pub(super) fn pick_image() -> Option<String> {
    None
}

#[derive(SystemParam)]
pub(super) struct Input<'w, 's> {
    keys: Res<'w, ButtonInput<KeyCode>>,
    buttons: Res<'w, ButtonInput<MouseButton>>,
    wheel: MessageReader<'w, 's, MouseWheel>,
    pinch: MessageReader<'w, 's, PinchGesture>,
    time: Res<'w, Time>,
    window: Single<'w, 's, &'static Window>,
    _main: bevy::ecs::system::NonSendMarker,
}
impl Input<'_, '_> {
    fn shortcut(&self) -> Option<Control> {
        use KeyCode::*;
        if self.keys.any_pressed([
            AltLeft,
            AltRight,
            ControlLeft,
            ControlRight,
            SuperLeft,
            SuperRight,
        ]) {
            return None;
        }
        [
            (ArrowLeft, Control::Prev),
            (ArrowRight, Control::Next),
            (Digit0, Control::Fit),
            (KeyF, Control::Fit),
            (Digit1, Control::Actual),
            (KeyG, Control::Background),
            (KeyR, Control::Retry),
            (Equal, Control::Zoom(1.25)),
            (Minus, Control::Zoom(0.8)),
            (NumpadAdd, Control::Zoom(1.25)),
            (NumpadSubtract, Control::Zoom(0.8)),
        ]
        .into_iter()
        .find(|(k, _)| self.keys.just_pressed(*k))
        .map(|(_, a)| a)
    }
}

impl PreviewPane {
    fn interact(
        &mut self,
        input: &Input,
        touch: Option<Vec2>,
        active: bool,
        scroll: Vec2,
        pinch: f32,
    ) -> Option<String> {
        let g = self.geometry();
        let before = self.camera;
        let mut action = active
            .then(|| input.shortcut())
            .flatten()
            .filter(|a| self.data.is_some() || (*a == Control::Retry && self.failure.is_some()));
        let cursor = touch
            .or_else(|| input.window.cursor_position())
            .map(|pos| pos - self.bounds.min);
        let button = MouseButton::Left;
        if !input.buttons.pressed(button) {
            self.drag = None
        }
        if let Some(pos) = cursor {
            if let Some(prev) = self.drag {
                self.drag = Some(pos);
                self.camera.offset += pos - prev;
            } else if g.area.contains(pos) && self.data.is_some() {
                let zoom_mod = input.keys.any_pressed([
                    KeyCode::ControlLeft,
                    KeyCode::ControlRight,
                    KeyCode::SuperLeft,
                    KeyCode::SuperRight,
                ]);
                let shift = input
                    .keys
                    .any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
                if pinch != 0. || (zoom_mod && scroll.y != 0.) {
                    let delta = if pinch != 0. { pinch } else { scroll.y / 220. };
                    self.camera
                        .zoom_to(g, self.camera.factor(g) * delta.exp(), pos);
                } else if !shift && scroll.y.abs() >= scroll.x.abs() {
                    self.camera.offset.y += scroll.y;
                }
                if input.buttons.just_pressed(button) {
                    let now = input.time.elapsed_secs_f64();
                    if self
                        .click
                        .is_some_and(|(t, p)| now - t < 0.35 && p.distance(pos) < 5.)
                    {
                        if self.camera.zoom.is_some() {
                            self.camera = Camera::default()
                        } else {
                            self.camera.zoom_to(g, 1., pos)
                        }
                        self.click = None;
                    } else {
                        self.click = Some((now, pos));
                        self.drag = Some(pos);
                    }
                }
            }
            if input.buttons.just_pressed(button)
                && self.bounds.contains(pos + self.bounds.min)
                && let Some((_, clicked)) = self.buttons.iter().find(|(r, _)| r.contains(pos))
            {
                action = Some(*clicked);
            }
        }
        self.camera.clamp(g);
        self.dirty |= self.camera != before;
        action.and_then(|a| self.apply(a, g))
    }
}

pub(super) fn update(
    mut commands: Commands,
    mut assets: ResMut<Assets<Image>>,
    mut v: ResMut<View>,
    mut port: ResMut<Port>,
    mut input: Input,
) {
    let scroll = input.wheel.read().fold(Vec2::ZERO, |sum, w| {
        let units = if w.unit == MouseScrollUnit::Line {
            32.
        } else {
            1.
        };
        sum + Vec2::new(w.x, w.y) * units
    });
    let pinch = input.pinch.read().map(|p| p.0).sum::<f32>();
    let now = input.time.elapsed_secs_f64();
    let mut gallery = std::mem::take(&mut v.images);
    // Never let a click or key dismissing the palette reach an image behind it.
    let enabled = !gallery.was_obscured
        && v.overlay.is_none()
        && !v.restore
        && v.drag.is_none()
        && input.window.focused;
    gallery.was_obscured = v.overlay.is_some();
    let paths = v
        .state
        .workspace
        .projects
        .iter()
        .flat_map(|p| p.panes())
        .filter_map(|p| {
            if let Some(PaneContent::Image(path)) = &p.content {
                Some((p.id, path.as_str()))
            } else {
                None
            }
        })
        .collect::<HashMap<_, _>>();
    gallery.panes.retain(|id, pane| {
        let keep = paths.contains_key(id);
        if !keep || !v.positions.contains_key(id) {
            pane.unload(&mut commands);
            pane.drag = None;
            // Keep the camera, drop hidden GPU assets after the scrolling grace period.
            if now - pane.last_seen > 5. {
                pane.data = None;
                pane.texture = None;
                pane.failure = None;
            }
        }
        keep
    });
    for (id, path) in paths {
        if !v.positions.contains_key(&id) {
            continue;
        }
        let pane = gallery.panes.entry(id).or_default();
        if path != pane.path {
            pane.unload(&mut commands);
            *pane = PreviewPane {
                path: path.into(),
                backdrop: pane.backdrop,
                ..default()
            };
        }
    }
    for (&id, pane) in &mut gallery.panes {
        let Some(&bounds) = v.positions.get(&id) else {
            continue;
        };
        let dpi = input.window.scale_factor();
        let moved = pane.bounds.min != bounds.min;
        pane.dirty |=
            pane.display.is_none() || pane.bounds.size() != bounds.size() || pane.scale != dpi;
        pane.scale = dpi;
        pane.bounds = bounds;
        pane.last_seen = now;
        pane.upload(&mut assets);
        if enabled {
            if let Some(path) =
                pane.interact(&input, v.touch_position, v.active() == id, scroll, pinch)
            {
                v.request(&mut port, Command::Navigate(id, PaneContent::Image(path)));
            }
        } else {
            pane.drag = None;
        }
        if !pane.path.is_empty()
            && pane.data.is_none()
            && pane.failure.is_none()
            && pane.request.is_none()
        {
            let command = if pane.page > 1 {
                Command::PdfPage(id, pane.page)
            } else {
                Command::Image(id)
            };
            let request = v.request(&mut port, command);
            if request != 0 {
                pane.request = Some(request)
            } else {
                pane.failure = Some("The host is busy. Please retry.".into());
            }
            pane.dirty = true;
        }
        if pane.dirty {
            pane.dirty = false;
            pane.unload(&mut commands);
            pane.camera.clamp(pane.geometry());
            let checks = gallery
                .checks
                .get_or_insert_with(|| assets.add(checkerboard()));
            pane.render(&mut commands, checks);
        } else if moved && let Some(root) = pane.display {
            // Horizontal strip scrolling only needs to move the parent node.
            commands.entity(root).insert(pane.frame());
        }
    }
    v.images = gallery;
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_corners(
        Vec2::new(x, y),
        Vec2::new(x + width.max(0.), y + height.max(0.)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn geometry() -> Geometry {
        Geometry {
            area: rect(0., 40., 640., 480.),
            pixels: Vec2::new(2400., 1600.),
            dpi: 2.,
        }
    }
    #[test]
    fn fit_preserves_aspect_and_actual_size_uses_device_pixels() {
        let g = geometry();
        let mut cam = Camera::default();
        assert_eq!(cam.size(g).x, 608.);
        assert!((cam.size(g).x / cam.size(g).y - 1.5).abs() < 0.001);
        cam.zoom_to(g, 1., g.area.center());
        assert_eq!(cam.size(g), Vec2::new(1200., 800.));
    }
    #[test]
    fn zoom_preserves_pointer_and_pan_never_exposes_overflow() {
        let g = geometry();
        let mut cam = Camera {
            zoom: Some(1.),
            offset: Vec2::ZERO,
        };
        let at = g.area.center() + Vec2::new(88., 25.);
        let coord = |cam: Camera| (at - g.area.center() - cam.offset) / cam.size(g);
        let sample = coord(cam);
        cam.zoom_to(g, 4., at);
        assert!(coord(cam).distance(sample) < 0.0001);
        cam.offset = Vec2::new(-1e6, 1e6);
        cam.clamp(g);
        let (visible, source) = cam.crop(g, g.pixels);
        assert_eq!(visible, g.area);
        assert_eq!(source.max.x, g.pixels.x);
        assert_eq!(source.min.y, 0.);
    }
    #[test]
    fn a_late_image_cannot_replace_the_current_request() {
        let mut v = View::default();
        v.images.panes.entry(7).or_default().request = Some(42);
        let mut old = Reply {
            id: 41,
            image: Some(ImagePreview::default()),
            ..default()
        };
        assert!(reply(&mut v, &mut old));
        assert_eq!(v.images.panes[&7].request, Some(42));
        assert!(v.images.panes[&7].data.is_none());

        let mut current = Reply {
            id: 42,
            error: Some("Removed from disk".into()),
            ..default()
        };
        assert!(reply(&mut v, &mut current));
        assert!(v.images.panes[&7].request.is_none());
        assert_eq!(
            v.images.panes[&7].failure.as_deref(),
            Some("Removed from disk")
        );
    }

    #[test]
    fn malformed_payload_does_not_reach_the_renderer() {
        let mut pane = PreviewPane {
            data: Some(ImagePreview {
                width: 2,
                height: 2,
                original_width: 2,
                original_height: 2,
                rgba: vec![0; 15],
                ..default()
            }),
            ..default()
        };
        pane.upload(&mut Assets::default());
        assert!(pane.failure.is_some());
        assert!(pane.texture.is_none());
        assert!(pane.data.is_none());
    }
}
