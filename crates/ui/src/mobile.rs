//! Route browser gestures and software keyboard commits through the same input
//! systems as hardware input. Touch never directly writes to a host shell.
use super::*;
use bevy::input::{
    ButtonState,
    keyboard::{Key, NativeKeyCode},
    mouse::MouseButtonInput,
    touch::TouchPhase,
};
use wasm_bindgen::prelude::*;

pub(super) struct Plugin;
impl bevy::app::Plugin for Plugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, translate.before(bevy::input::InputSystems))
            .add_systems(PreUpdate, swipe.after(receive).before(input::keys))
            .add_systems(PreUpdate, targets.after(draw::layout));
    }
}
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = Cormac)]
    fn touchEvent() -> Option<String>;
    #[wasm_bindgen(js_namespace = Cormac)]
    fn touchMode() -> u8;
    #[wasm_bindgen(js_namespace = Cormac)]
    fn touchTarget(kind: &str, x: f32, y: f32, width: f32, height: f32);
}

fn targets(v: Res<View>) {
    if !v.touch {
        return;
    }
    let mut r = Rect::default();
    let mut kind = "none";
    match &v.overlay {
        Some(
            Overlay::Palette
            | Overlay::Recent
            | Overlay::Search
            | Overlay::TerminalFind(_)
            | Overlay::FileSearch
            | Overlay::Profile
            | Overlay::RenameProject(_)
            | Overlay::MacPath(_)
            | Overlay::Agents(agents::Screen::Catalog | agents::Screen::Field(..)),
        ) => {
            kind = "field";
            r = v.input_rect.unwrap_or_default();
        }
        Some(Overlay::Settings) if v.preferences.color.is_some() => {
            kind = "field";
            r = Rect::from_center_size(v.size / 2., Vec2::new(v.size.x.min(400.) - 48., 52.));
        }
        Some(_) => kind = "overlay",
        None => {
            if let Some(area) = v.positions.get(&v.active()) {
                r = *area;
                if v.state.chats.contains_key(&v.active()) {
                    kind = "agent";
                    r.min.y = (r.max.y - 68.).max(r.min.y);
                    r.max.x -= 60.;
                } else if terminal::eligible(&v) {
                    kind = "terminal";
                    // Tapping the floating return button must not open the keyboard.
                    if v.terminal.scrolled {
                        r.max.y = (r.max.y - 48.).max(r.min.y);
                    }
                }
            }
        }
    }
    touchTarget(kind, r.min.x, r.min.y, r.width(), r.height());
}

fn swipe(mut v: ResMut<View>, mut port: ResMut<Port>, mut exit: MessageWriter<AppExit>) {
    let n = std::mem::take(&mut v.swipe);
    if n == 0 {
        return;
    }
    match v.overlay {
        None if !v.quick => v.act(Action::Step(n), &mut port, &mut exit),
        Some(Overlay::Map(MapScope::Current, _)) => {
            let last = v.current().map_or(0, |p| {
                p.cards
                    .len()
                    .saturating_sub(draw::minimap::current_capacity(v.size.x))
            });
            v.skip = v.skip.saturating_add_signed(n as isize).min(last);
            v.dirty = true;
        }
        _ => {}
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Event {
    Tap([f32; 2]),
    Scroll([f32; 3]),
    Swipe(i32),
    Key(String),
    Text(String),
    Paste(String),
}

#[derive(bevy::ecs::system::SystemParam)]
struct Output<'w> {
    events: MessageWriter<'w, bevy::window::WindowEvent>,
    buttons: MessageWriter<'w, MouseButtonInput>,
    wheel: MessageWriter<'w, MouseWheel>,
    cursor: MessageWriter<'w, bevy::window::CursorMoved>,
    keys: MessageWriter<'w, KeyboardInput>,
}
fn translate(
    window: Single<Entity, With<Window>>,
    mut v: ResMut<View>,
    mut out: Output,
    terms: Query<(Entity, &Panel, &Terminal)>,
    mut release: Local<bool>,
) {
    let window = *window;
    let mode = touchMode();
    if v.touch != (mode != 0) {
        v.touch = mode != 0;
        v.dirty = true;
    }
    v.typing = mode == 2;
    if std::mem::take(&mut *release) {
        let event = MouseButtonInput {
            window,
            button: MouseButton::Left,
            state: ButtonState::Released,
        };
        out.events.write(event.into());
        out.buttons.write(event);
        return;
    }
    if !v.touch {
        return;
    }
    if v.touch_position.take().is_some() {
        // Lift the simulated pointer as well so hover tooltips do not get stuck.
        out.events.write(
            bevy::window::CursorMoved {
                window,
                position: Vec2::splat(-1.),
                delta: None,
            }
            .into(),
        );
    }
    let position = |out: &mut Output, v: &mut View, x, y| {
        let position = Vec2::new(x, y);
        v.touch_position = Some(position);
        let event = bevy::window::CursorMoved {
            window,
            position,
            delta: None,
        };
        out.events.write(event.clone().into());
        out.cursor.write(event);
    };
    for _ in 0..64 {
        let Some(data) = touchEvent() else { break };
        let Ok(event) = serde_json::from_str::<Event>(&data) else {
            continue;
        };
        match event {
            Event::Tap([x, y]) => {
                position(&mut out, &mut v, x, y);
                let event = MouseButtonInput {
                    window,
                    button: MouseButton::Left,
                    state: ButtonState::Pressed,
                };
                out.events.write(event.into());
                out.buttons.write(event);
                *release = true;
                break;
            }
            Event::Scroll([x, y, dy]) => {
                position(&mut out, &mut v, x, y);
                let event = MouseWheel {
                    window,
                    x: 0.,
                    y: dy,
                    unit: MouseScrollUnit::Pixel,
                    phase: TouchPhase::Moved,
                };
                out.events.write(event.into());
                out.wheel.write(event);
                break;
            }
            Event::Swipe(n) => {
                v.swipe = n.signum();
                break;
            }
            Event::Paste(text) => {
                if v.overlay.is_none()
                    && let Some((entity, _, term)) =
                        terms.iter().find(|(_, p, _)| p.0 == v.active())
                {
                    terminal::paste(&mut v, entity, term, text);
                }
                break;
            }
            Event::Text(text) => {
                for ch in text.chars().take(16384) {
                    if ch.is_control() {
                        continue;
                    }
                    let s = ch.to_string();
                    pair(
                        &mut out.keys,
                        window,
                        KeyCode::Unidentified(NativeKeyCode::Unidentified),
                        Key::Character(s.clone().into()),
                        Some(s),
                    );
                }
                // Let the composer apply edits before a following submit.
                break;
            }
            Event::Key(name) => {
                let (code, key) = match name.as_str() {
                    "Backspace" => (KeyCode::Backspace, Key::Backspace),
                    "Enter" => (KeyCode::Enter, Key::Enter),
                    "Tab" => (KeyCode::Tab, Key::Tab),
                    "Escape" => (KeyCode::Escape, Key::Escape),
                    "ArrowLeft" => (KeyCode::ArrowLeft, Key::ArrowLeft),
                    "ArrowRight" => (KeyCode::ArrowRight, Key::ArrowRight),
                    "ArrowUp" => (KeyCode::ArrowUp, Key::ArrowUp),
                    "ArrowDown" => (KeyCode::ArrowDown, Key::ArrowDown),
                    "Interrupt"
                        if v.overlay.is_none() && !v.state.chats.contains_key(&v.active()) =>
                    {
                        let mut send = |state, key_code, logical_key| {
                            out.keys.write(KeyboardInput {
                                window,
                                state,
                                key_code,
                                logical_key,
                                text: None,
                                repeat: false,
                            });
                        };
                        send(ButtonState::Pressed, KeyCode::ControlLeft, Key::Control);
                        send(
                            ButtonState::Pressed,
                            KeyCode::KeyC,
                            Key::Character("c".into()),
                        );
                        send(
                            ButtonState::Released,
                            KeyCode::KeyC,
                            Key::Character("c".into()),
                        );
                        send(ButtonState::Released, KeyCode::ControlLeft, Key::Control);
                        continue;
                    }
                    _ => continue,
                };
                pair(&mut out.keys, window, code, key, None);
                break;
            }
        }
    }
}

fn pair(
    keys: &mut MessageWriter<KeyboardInput>,
    window: Entity,
    key_code: KeyCode,
    logical_key: Key,
    text: Option<String>,
) {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        keys.write(KeyboardInput {
            window,
            state,
            key_code,
            logical_key: logical_key.clone(),
            text: text.clone().map(Into::into),
            repeat: false,
        });
    }
}
