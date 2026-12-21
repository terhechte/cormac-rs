//! Render the workspace, minimaps, command palette and settings with sample projects.
//! Run with an output directory argument. No host, provider, or shell is started.
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    },
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};
use cormac_core::{Agent, Axis, Chat, Client, Edit, Id, Permission, Reply, Request, Snapshot};
use hyperui::terminal::{NetworkShell, ShellBridge};
use std::{collections::HashMap, path::PathBuf, sync::Mutex};

#[derive(Default)]
struct Fixture {
    view: Option<Snapshot>,
    titles: HashMap<Id, String>,
    bridges: Mutex<Vec<ShellBridge>>,
}
impl Client for Fixture {
    type Shell = NetworkShell;
    fn snapshot(&mut self) -> Option<Snapshot> {
        self.view.take()
    }
    fn reply(&mut self) -> Option<Reply> {
        None
    }
    fn send(&mut self, _: Request) -> Result<(), String> {
        Ok(())
    }
    fn shell(&mut self, id: Id) -> Option<NetworkShell> {
        let (shell, bridge) = NetworkShell::channel();
        let title = self.titles.get(&id)?;
        bridge
            .output
            .try_send(Ok(format!("\x1b]2;{title}\x07$ {title}\r\n").into_bytes()))
            .ok()?;
        self.bridges.lock().unwrap().push(bridge);
        Some(shell)
    }
}
fn fixture() -> Fixture {
    let mut snapshot = Snapshot::default();
    let w = &mut snapshot.workspace;
    w.settings.profiles.clear();
    w.settings.light = std::env::args().any(|a| a == "--light");
    let mut titles = HashMap::new();
    for (root, command, agent, review) in [
        ("~/Developer/Rust/Cormac", "cargo run", "Codex", false),
        (
            "~/Developer/Rust/hyperUI",
            "cargo check --lib",
            "Claude Code",
            false,
        ),
        ("~/Developer/Swift/Cormac", "swift test", "Codex", true),
    ] {
        let first = w.edit(Edit::Project(root.into())).unwrap().unwrap();
        let project = w.selected;
        if review {
            w.edit(Edit::Rename(project, "Cormac Swift".into()))
                .unwrap();
        }
        titles.insert(first, command.into());
        if !review {
            let other = w
                .edit(Edit::Split(
                    first,
                    if project == 1 {
                        Axis::Rows
                    } else {
                        Axis::Columns
                    },
                ))
                .unwrap()
                .unwrap();
            titles.insert(
                other,
                if project == 1 {
                    "git status"
                } else {
                    "cargo test"
                }
                .into(),
            );
        }
        let agent = Agent {
            launch: agent.into(),
            session: None,
            model: String::new(),
            mode: String::new(),
            effort: String::new(),
        };
        let id = w
            .edit(Edit::Card {
                project,
                after: None,
                agent: Some(agent),
            })
            .unwrap()
            .unwrap();
        snapshot.chats.insert(
            id,
            Chat {
                ready: true,
                attention: review,
                permission: review.then(|| Permission {
                    id: 1,
                    title: "Run tests".into(),
                    choices: vec![],
                }),
                status: if review { "Approval required" } else { "Ready" }.into(),
                ..default()
            },
        );
        if project == 1 {
            let last = w
                .edit(Edit::Card {
                    project,
                    after: None,
                    agent: None,
                })
                .unwrap()
                .unwrap();
            titles.insert(last, "cargo clippy".into());
        }
        w.remember(project, if review { id } else { first });
    }
    w.remember(1, 3);
    Fixture {
        view: Some(snapshot),
        titles,
        ..Default::default()
    }
}

fn main() {
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .expect("Pass the output directory"),
    );
    std::fs::create_dir_all(&out).unwrap();
    let mut app = cormac_ui::workspace_app(fixture());
    #[cfg(target_os = "macos")]
    cormac_ui::use_embedded_settings(&mut app);
    // A fixed-size render target keeps captures independent of display DPI,
    // occlusion and window-server presentation.
    use bevy::{
        camera::RenderTarget,
        render::render_resource::{TextureFormat, TextureUsages},
    };
    let mut image = Image::new_target_texture(1320, 840, TextureFormat::Bgra8UnormSrgb, None);
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let capture = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    let target = capture.clone();
    app.add_systems(
        PostStartup,
        move |mut camera: Single<&mut RenderTarget, With<Camera2d>>,
              mut window: Single<&mut Window>| {
            window.resolution.set_scale_factor_override(Some(1.0));
            window.resolution.set(1320., 840.);
            **camera = RenderTarget::Image(target.clone().into());
        },
    );
    app.add_systems(
        Last,
        move |mut frame: Local<u32>,
              time: Res<Time<Real>>,
              mut commands: Commands,
              mut keys: MessageWriter<KeyboardInput>,
              w: Single<Entity, With<Window>>,
              mut exit: MessageWriter<AppExit>| {
            // Let the Metal pipeline and bundled fonts finish loading before recording.
            if time.elapsed_secs() < 3.0 {
                return;
            }
            *frame += 1;
            let mut key = |key_code, logical_key: Key, state, text: &str| {
                keys.write(KeyboardInput {
                    key_code,
                    logical_key,
                    state,
                    text: Some(text.into()),
                    repeat: false,
                    window: *w,
                });
            };
            use ButtonState::{Pressed, Released};
            match *frame {
                25 | 110 => {
                    key(KeyCode::SuperLeft, Key::Super, Pressed, "");
                    if *frame == 25 {
                        key(KeyCode::ShiftLeft, Key::Shift, Pressed, "");
                    }
                    key(KeyCode::Period, Key::Character(".".into()), Pressed, ".");
                    if *frame == 25 {
                        key(KeyCode::ShiftLeft, Key::Shift, Released, "");
                    }
                    key(KeyCode::SuperLeft, Key::Super, Released, "");
                }
                35 => key(KeyCode::Digit1, Key::Character("1".into()), Pressed, "1"),
                74 => key(KeyCode::KeyA, Key::Character("a".into()), Pressed, "a"),
                103 | 151 | 217 => key(KeyCode::Escape, Key::Escape, Pressed, ""),
                158 | 224 => {
                    key(KeyCode::SuperLeft, Key::Super, Pressed, "");
                    if *frame == 158 {
                        key(KeyCode::Comma, Key::Character(",".into()), Pressed, ",");
                    } else {
                        key(KeyCode::KeyK, Key::Character("k".into()), Pressed, "k");
                    }
                    key(KeyCode::SuperLeft, Key::Super, Released, "");
                }
                188 | 191 => key(KeyCode::ArrowRight, Key::ArrowRight, Pressed, ""),
                18 | 63 | 95 | 142 | 182 | 210 | 245 => {
                    let name = match *frame {
                        18 => "workspace",
                        63 => "all",
                        95 => "pending",
                        142 => "current",
                        182 => "settings",
                        210 => "terminal-settings",
                        _ => "commands",
                    };
                    commands
                        .spawn(Screenshot::image(capture.clone()))
                        .observe(save_to_disk(out.join(format!("{name}.png"))));
                }
                266 => {
                    exit.write(AppExit::Success);
                }
                _ => {}
            }
        },
    );
    app.run();
}
