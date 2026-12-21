//! Render the file and image panes using an isolated profile, without starting a shell.
//! cargo run --example panes -- /absolute/path/to/output
//! cargo run --features portable --example panes -- /absolute/path/to/output --browser
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    },
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};
use cormac_core::{Edit, PaneContent, Workspace};
use std::{fs, path::PathBuf};

const LANDSCAPE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="960" height="800">
<defs>
<linearGradient id="sky" x2="0" y2="1"><stop stop-color="#654ea3"/><stop offset=".35" stop-color="#ec7d83"/><stop offset=".59" stop-color="#ffce91"/><stop offset="1" stop-color="#9d71be"/></linearGradient>
<linearGradient id="lake" x2="0" y2="1"><stop stop-color="#f2958c"/><stop offset="1" stop-color="#483384"/></linearGradient>
</defs>
<rect width="960" height="800" fill="url(#sky)"/>
<circle cx="590" cy="330" r="115" fill="#ffebb4"/>
<path fill="#d26976" d="M0 333L111 269 220 310 395 214 600 390 800 283 960 391V490H0"/>
<path fill="#964c81" d="M0 280L154 352 227 324 343 391 475 422 704 380 780 328 870 350 960 285V490H0"/>
<path fill="#55377a" d="M0 364L196 416 261 398 488 481 761 405 823 419 960 342V493H0"/>
<rect y="485" width="960" height="315" fill="url(#lake)"/>
<path stroke="#ffd19e" stroke-width="4" stroke-linecap="round" d="M486 489h170m-135 7h65m16 0h57m-142 10h110m-89 13h68m-42 9h80m-96 15h65m-77 18h47m-10 30h53"/>
<path fill="#302658" d="M0 425Q110 461 145 510L329 540 380 566 0 606M960 452L775 518 706 541 535 554 960 603"/>
<path fill="#181b3e" d="M0 520L175 586 274 601 371 665 685 605 775 550 960 505V800H0"/>
<g fill="#121430"><path id="pine" d="M76 339l-29 88 11-2-29 66 16-6-38 86h138l-34-86 12 6-29-66 11 2z"/>
<use href="#pine" transform="translate(90 187) scale(.74)"/><use href="#pine" transform="translate(760 262) scale(.6)"/>
<use href="#pine" transform="translate(825 -92) scale(1.2)"/></g>
<path stroke="#392954" fill="none" stroke-width="4" d="M312 161q14 0 24 11 6-13 22-18m-67 34q11 0 17 7 6-10 16-12m47-68q10 0 16 6 6-9 17-11"/>
</svg>"##;

fn main() {
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .expect("Pass the output directory"),
    );
    fs::create_dir_all(&out).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("Cormac-")
        .tempdir()
        .unwrap();
    let project = dir.path().join("Projects/Design/Atelier");
    for folder in ["Exports", "Reference", "Textures", "Typography"] {
        fs::create_dir_all(project.join(folder)).unwrap();
    }
    for (name, data) in [
        ("index.html", "<h1>Atelier</h1>"),
        ("README.md", "# Atelier"),
        ("palette.json", "[\"#654ea3\",\"#ec7d83\"]"),
        ("style.css", "body { background: #654ea3; }"),
        ("Alpine dusk.svg", LANDSCAPE),
        ("Sunrise.svg", &LANDSCAPE.replace("#654ea3", "#8bbbee")),
    ] {
        fs::write(project.join(name), data).unwrap();
    }
    let mut w = Workspace::default();
    let root = project.to_str().unwrap().to_owned();
    let shell = w.edit(Edit::Project(root.clone())).unwrap().unwrap();
    let browser = std::env::args_os().nth(2).is_some_and(|s| s == "--browser");
    let cards = if browser {
        [
            PaneContent::Browser(sample_site()),
            PaneContent::Image(project.join("Alpine dusk.svg").display().to_string()),
        ]
    } else {
        [PaneContent::Files(root), PaneContent::Image(String::new())]
    };
    for content in cards {
        w.edit(Edit::Open {
            project: w.selected,
            after: None,
            content,
        })
        .unwrap();
    }
    w.edit(Edit::CloseCard(shell)).unwrap();
    if browser {
        w.projects[0].cards[0].width = 506.;
    }
    w.projects[0].cards[1].width = 794.;
    w.remember(w.selected, w.projects[0].cards[0].tree.first());
    fs::write(
        dir.path().join("workspace.json"),
        serde_json::to_vec(&w).unwrap(),
    )
    .unwrap();
    let (_host, client) = cormac_host::start(dir.path().into(), project, false).unwrap();
    let mut app = cormac_ui::workspace_app(client);
    app.add_systems(
        Last,
        move |mut frame: Local<u32>,
              mut commands: Commands,
              mut exit: MessageWriter<AppExit>,
              mut keys: MessageWriter<KeyboardInput>,
              w: Single<Entity, With<Window>>| {
            *frame += 1;
            let mut tap = |key_code, logical_key: Key| {
                for state in [ButtonState::Pressed, ButtonState::Released] {
                    keys.write(KeyboardInput {
                        key_code,
                        logical_key: logical_key.clone(),
                        state,
                        text: None,
                        repeat: false,
                        window: *w,
                    });
                }
            };
            match if browser {
                frame.saturating_sub(100)
            } else {
                *frame
            } {
                // Pick the first image using the same keyboard route as the Files list.
                25..=29 if !browser => tap(KeyCode::ArrowDown, Key::ArrowDown),
                32 if !browser => tap(KeyCode::Space, Key::Space),
                100 => {
                    commands
                        .spawn(Screenshot::primary_window())
                        .observe(save_to_disk(out.join(if browser {
                            "chromium.png"
                        } else {
                            "preview.png"
                        })));
                }
                128 => {
                    exit.write(AppExit::Success);
                }
                _ => {}
            }
        },
    );
    app.run();
}

// Keep the renderer fixture independent of external sites and personal files.
fn sample_site() -> String {
    use std::io::{Read, Write};
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap();
    std::thread::spawn(move || {
        let body = r#"<!doctype html><meta charset="utf-8"><title>Atelier</title>
        <style>
        body{margin:0;padding:40px 30px;background:#fff2db;color:#302658;font:17px/1.5 system-ui}
        header{font-weight:700;letter-spacing:3px;border-bottom:1px solid;padding-bottom:20px}
        h1{font:64px/1 Georgia,serif;letter-spacing:-3px;margin:50px 0 15px}
        figure{display:flex;height:98px;margin:48px 0 20px;border-radius:12px;overflow:hidden}
        i{flex:1}code{font:14px monospace}small{float:right;letter-spacing:0}
        </style>
        <header>ATELIER <small>Series 01</small></header>
        <h1>Alpine dusk</h1>
        A palette for the last light on the lake.
        <figure><i style="background:#654ea3"></i><i style="background:#ec7d83"></i><i style="background:#ffbb70"></i><i style="background:#964c81"></i><i style="background:#302658"></i></figure>
        <code>#654ea3 &nbsp; #ec7d83 &nbsp; #ffbb70 &nbsp; #964c81 &nbsp; #302658</code>"#;
        for mut client in socket.incoming().flatten() {
            let _ = client.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            if client.read(&mut [0; 4096]).is_ok_and(|n| n > 0) {
                let _ = write!(
                    client,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        }
    });
    format!("http://{addr}/")
}
