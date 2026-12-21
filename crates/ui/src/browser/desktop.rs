//! Draw the host's private Chromium session directly in a native Bevy panel.
//! Hidden cards keep their history but pause frame production.
use super::*;
use bevy::input::keyboard::Key;
use cormac_core::{
    DesktopPage,
    browser::{Action as Input, Button, Channel, Output, Pointer},
};

pub(super) struct BrowserPlugin;
impl Plugin for BrowserPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Pages>().add_systems(
            PreUpdate,
            (update, interact).chain().after(draw::layout).before(focus),
        );
    }
}
#[derive(Default, Resource)]
pub(super) struct Pages(HashMap<Id, Page>);
#[cfg(all(target_os = "macos", not(feature = "portable")))]
impl Pages {
    pub(super) fn metadata(&self) -> impl Iterator<Item = (Id, DesktopPage)> + '_ {
        self.0.iter().map(|(id, p)| (*id, p.state.clone()))
    }
}
// Retina frames can contain over ten million pixels. Decoding must not
// block Bevy's input/render loop or build a backlog while the window sleeps.
struct Decoder {
    frames: async_channel::Sender<Vec<u8>>,
    images: async_channel::Receiver<Image>,
}
impl Decoder {
    fn new() -> std::io::Result<Self> {
        let (frames, incoming) = async_channel::bounded::<Vec<u8>>(1);
        let (ready, images) = async_channel::bounded(1);
        std::thread::Builder::new()
            .name("browser-jpeg".into())
            .spawn(move || {
                while let Ok(bytes) = incoming.recv_blocking() {
                    let Ok(decoded) =
                        image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
                    else {
                        continue;
                    };
                    let texture = images::texture(
                        decoded.width(),
                        decoded.height(),
                        decoded.into_rgba8().into_raw(),
                    );
                    if ready.force_send(texture).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { frames, images })
    }
}
struct Page {
    link: Box<dyn Channel>,
    decoder: Option<Decoder>,
    state: DesktopPage,
    url: String,
    size: Option<(u16, u16, u8)>,
    profile: Option<String>,
    texture: Handle<Image>,
    entity: Entity,
    failed: bool,
    last_cursor: Option<Vec2>,
    bounds: Option<Rect>,
}
impl Page {
    fn show(&mut self, area: Option<Rect>, scale: u8) {
        let size = area.map(|r| {
            (
                r.width().clamp(120., 1920.) as u16,
                r.height().clamp(64., 1440.) as u16,
                scale,
            )
        });
        if self.size == size {
            return;
        }
        if size.is_some() != self.size.is_some() {
            self.link.send(Input::Visible {
                visible: size.is_some(),
            });
        }
        if let Some((width, height, scale)) = size {
            self.link.send(Input::Resize {
                width,
                height,
                scale,
            });
        }
        self.size = size;
    }
    fn motion(&self, motion: vim::Motion) {
        use vim::Motion::*;
        self.link.send(match motion {
            Back => Input::Back,
            Forward => Input::Forward,
            Reload => Input::Reload,
            Up | Down | PageUp | PageDown | Top | Bottom => Input::Pointer {
                event: Pointer::Wheel,
                x: 30,
                y: 30,
                button: Button::None,
                buttons: 0,
                clicks: 0,
                modifiers: 0,
                dx: 0,
                dy: match motion {
                    Up => -72,
                    Down => 72,
                    PageUp => -520,
                    PageDown => 520,
                    Top => -32000,
                    _ => 32000,
                },
            },
            _ => return,
        })
    }
}
fn update(
    mut commands: Commands,
    mut v: ResMut<View>,
    mut port: ResMut<Port>,
    mut pages: ResMut<Pages>,
    mut assets: ResMut<Assets<Image>>,
    window: Single<&Window>,
) {
    let motion = v.browser_motion.take();
    let mut list = HashMap::new();
    for p in &v.state.workspace.projects {
        for pane in p.panes() {
            if let Some(PaneContent::Browser(url)) = &pane.content
                && use_host_browser(pane)
            {
                list.insert(pane.id, (url.clone(), pane.browser_profile.clone()));
            }
        }
    }
    pages.0.retain(|id, page| {
        if list.get(id).is_none_or(|(url, profile)| {
            profile != &page.profile
                || cormac_core::web_address(url).is_none()
                || page.failed && (&page.url != url || motion == Some((*id, vim::Motion::Reload)))
        }) {
            commands.entity(page.entity).despawn();
            false
        } else {
            true
        }
    });
    #[cfg(not(all(target_os = "macos", not(feature = "portable"))))]
    let mut metadata = HashMap::new();
    for (id, (url, profile)) in list {
        let area = v
            .positions
            .get(&id)
            .copied()
            .filter(|_| window.visible && v.overlay.is_none());
        if let std::collections::hash_map::Entry::Vacant(slot) = pages.0.entry(id) {
            if area.is_none() || url.is_empty() {
                continue;
            }
            if cormac_core::web_address(&url).is_none() {
                continue;
            }
            let Some(link) = port.0.desktop_browser(id) else {
                continue;
            };
            let texture = assets.add(images::texture(1, 1, vec![23, 24, 28, 255]));
            let entity = commands
                .spawn((
                    ImageNode::new(texture.clone()),
                    GlobalZIndex(3),
                    Pickable::IGNORE,
                ))
                .id();
            slot.insert(Page {
                entity,
                texture,
                link,
                decoder: None,
                state: default(),
                size: None,
                profile,
                url: String::new(),
                failed: false,
                last_cursor: None,
                bounds: None,
            });
        }
        let page = pages.0.get_mut(&id).unwrap();
        page.show(area, window.scale_factor().round() as u8);
        if url != page.url && cormac_core::web_address(&url).is_some() {
            page.url = url.clone();
            page.state.loading = page.state.title.is_empty();
        }
        if let Some((target, motion)) = motion
            && target == id
        {
            page.motion(motion);
        }
        let mut frame = None;
        while let Some(event) = page.link.poll() {
            match event {
                Output::Frame(bytes) => frame = Some(bytes),
                Output::Error(e) => {
                    page.failed = true;
                    page.state.loading = false;
                    v.error(e);
                }
                Output::Page {
                    url: _,
                    title,
                    back,
                    forward,
                } => {
                    if title != page.state.title {
                        v.page_titles.insert(id, title.clone());
                        v.dirty = true;
                    }
                    page.state = DesktopPage {
                        title,
                        back,
                        forward,
                        loading: false,
                    };
                }
            }
        }
        if area.is_none() || page.failed {
            page.decoder = None;
        } else {
            if let Some(bytes) = frame {
                if page.decoder.is_none() {
                    match Decoder::new() {
                        Ok(decoder) => page.decoder = Some(decoder),
                        Err(error) => {
                            page.failed = true;
                            v.error(error.to_string());
                        }
                    }
                }
                if let Some(decoder) = &page.decoder {
                    let _ = decoder.frames.force_send(bytes);
                }
            }
            if let Some(decoder) = &page.decoder
                && let Ok(next) = decoder.images.try_recv()
            {
                if let Some(mut texture) = assets.get_mut(&page.texture) {
                    *texture = next
                }
                page.state.loading = false;
            }
        }
        let bounds = area.filter(|_| !page.failed);
        if bounds != page.bounds {
            page.bounds = bounds;
            let node = bounds.map(draw::bounds).unwrap_or_else(|| Node {
                display: Display::None,
                ..default()
            });
            commands.entity(page.entity).insert(node);
        }
        #[cfg(not(all(target_os = "macos", not(feature = "portable"))))]
        metadata.insert(id, page.state.clone());
    }
    #[cfg(not(all(target_os = "macos", not(feature = "portable"))))]
    port.0.desktop_pages(metadata);
}
fn interact(
    mut v: ResMut<View>,
    mut pages: ResMut<Pages>,
    window: Single<&Window>,
    buttons: Res<ButtonInput<MouseButton>>,
    held: Res<ButtonInput<KeyCode>>,
    mut wheel: MessageReader<MouseWheel>,
    mut keys: MessageReader<KeyboardInput>,
) {
    let enabled = window.focused && v.overlay.is_none() && !v.restore && !vim::active(&v);
    let modifiers = held.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) as u8
        + 2 * held.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) as u8
        + 8 * held.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) as u8;
    let active = v.active();
    if enabled && let Some(page) = pages.0.get(&active) {
        for (event, mods) in design::keyboard::key_events(keys.read(), &held) {
            let command = if cfg!(target_os = "macos") {
                mods.command()
            } else {
                modifiers == 2
            };
            let down = event.state.is_pressed();
            if down && command && event.key_code == KeyCode::KeyL {
                v.open(Overlay::MacPath(PathUse::Address(active)));
                break;
            }
            if down && command && event.key_code == KeyCode::KeyR {
                page.motion(vim::Motion::Reload);
                continue;
            }
            if down && command && event.key_code == KeyCode::KeyV {
                page.link.send(Input::Paste {
                    text: input::paste(),
                });
                continue;
            }
            let key = match &event.logical_key {
                Key::Character(s) => s.to_string(),
                Key::Space => " ".into(),
                other => format!("{other:?}"),
            };
            let vk = match key.as_str() {
                "Backspace" => 8,
                "Tab" => 9,
                "Enter" => 13,
                "Escape" => 27,
                "ArrowLeft" => 37,
                "ArrowUp" => 38,
                "ArrowRight" => 39,
                "ArrowDown" => 40,
                "Delete" => 46,
                _ if key.len() == 1 => key.as_bytes()[0].to_ascii_uppercase() as u16,
                _ => 0,
            };
            page.link.send(Input::Key {
                key,
                code: format!("{:?}", event.key_code),
                vk,
                down,
                repeat: event.repeat,
                modifiers,
            });
        }
    }
    keys.clear();
    let pos = window.cursor_position();
    for (id, page) in &mut pages.0 {
        let Some((width, height, _)) = page.size else {
            continue;
        };
        let Some(r) = v.positions.get(id) else {
            continue;
        };
        let Some(cursor) = pos.filter(|p| enabled && r.contains(*p)) else {
            if page.last_cursor.take().is_some() && buttons.pressed(MouseButton::Left) {
                page.link.send(Input::Pointer {
                    event: Pointer::Up,
                    x: 0,
                    y: 0,
                    button: Button::Left,
                    buttons: 0,
                    clicks: 1,
                    modifiers,
                    dx: 0,
                    dy: 0,
                });
            }
            continue;
        };
        let local = (cursor - r.min) / r.size();
        let pressed = buttons.pressed(MouseButton::Left);
        let send = |event, button, clicks, dx, dy| {
            page.link.send(Input::Pointer {
                event,
                x: (local.x * width as f32) as u16,
                y: (local.y * height as f32) as u16,
                button,
                buttons: pressed as u8,
                clicks,
                modifiers,
                dx,
                dy,
            })
        };
        if page.last_cursor.replace(cursor) != Some(cursor) {
            send(Pointer::Move, Button::None, 0, 0, 0);
        }
        if buttons.just_pressed(MouseButton::Left) {
            send(Pointer::Down, Button::Left, 1, 0, 0);
        }
        if buttons.just_released(MouseButton::Left) {
            send(Pointer::Up, Button::Left, 1, 0, 0);
        }
        for e in wheel.read() {
            let scale = if e.unit == MouseScrollUnit::Line {
                -32.
            } else {
                -1.
            };
            send(
                Pointer::Wheel,
                Button::None,
                0,
                (scale * e.x) as i16,
                (scale * e.y) as i16,
            );
        }
    }
    wheel.clear();
}
