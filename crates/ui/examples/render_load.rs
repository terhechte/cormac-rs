//! Exercise the real Bevy renderer without shell startup, network, or provider noise.
//! cargo run --release -p cormac-ui --example render_load -- 30
use bevy::prelude::*;
use cormac_core::{Agent, Chat, Client, Edit, Id, Line, Reply, Request, Snapshot};
use hyperui::terminal::{NetworkShell, ShellBridge};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Load {
    state: Snapshot,
    terminals: std::sync::Mutex<Vec<(Id, ShellBridge)>>,
    focus: Option<Id>,
    next: Option<Instant>,
    tick: usize,
}
impl Load {
    fn new() -> Self {
        let mut load = Self::default();
        let w = &mut load.state.workspace;
        w.settings.profiles.clear();
        for i in 1..=4 {
            w.edit(Edit::Project(format!("~/Fixtures/Project {i}")))
                .unwrap();
            let first = w.project(w.selected).unwrap().selected;
            for k in 1..8 {
                let agent = (k == 1 || k == 5).then(|| Agent {
                    launch: "Fixture".into(),
                    session: None,
                    model: String::new(),
                    mode: String::new(),
                    effort: String::new(),
                });
                let chat = agent.is_some();
                let id = w
                    .edit(Edit::Card {
                        project: w.selected,
                        after: None,
                        agent,
                    })
                    .unwrap()
                    .unwrap();
                if chat {
                    let lines=(0..60).map(|row|Line{label:"Assistant".into(),text:format!("Project {i} · Step {row}\nChecking the workspace and running the test suite."),..default()}).collect();
                    load.state.chats.insert(
                        id,
                        Chat {
                            ready: true,
                            busy: true,
                            lines,
                            status: "Running".into(),
                            ..default()
                        },
                    );
                }
            }
            w.remember(w.selected, first);
        }
        load
    }
}
impl Client for Load {
    type Shell = NetworkShell;
    fn shell(&mut self, id: Id) -> Option<NetworkShell> {
        let (shell, bridge) = NetworkShell::channel();
        self.terminals.get_mut().unwrap().push((id, bridge));
        Some(shell)
    }
    fn send(&mut self, _: Request) -> Result<(), String> {
        Ok(())
    }
    fn reply(&mut self) -> Option<Reply> {
        None
    }
    fn desktop_focus(&mut self) -> Option<Id> {
        self.focus.take()
    }
    fn snapshot(&mut self) -> Option<Snapshot> {
        let now = Instant::now();
        if self.next.is_some_and(|next| now < next) {
            return None;
        }
        self.next = Some(now + Duration::from_millis(32));
        self.tick += 1;
        if self.tick % 60 == 1 {
            let projects = &self.state.workspace.projects;
            self.focus = Some(projects[(self.tick / 60) % projects.len()].selected);
        }
        for (pane, bridge) in self.terminals.get_mut().unwrap().iter() {
            while bridge.requests.try_recv().is_ok() {}
            let row = format!(
                "\x1b[32mPASS\x1b[0m  worker {pane}  ·  iteration {}\r\n",
                self.tick
            );
            bridge.output.try_send(Ok(row.into_bytes())).unwrap();
        }
        for chat in self.state.chats.values_mut() {
            chat.lines.last_mut().unwrap().text = format!("Processing batch {}…", self.tick);
        }
        Some(self.state.clone())
    }
}

#[derive(Resource, Default)]
struct Samples {
    start: Option<Instant>,
    work: Vec<u128>,
    interval: Vec<u128>,
}
fn report(label: &str, times: &mut [u128]) {
    times.sort_unstable();
    println!(
        "{label} ({} frames): median {} µs, p95 {} µs, max {} µs",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times.last().unwrap()
    );
}
fn main() {
    let seconds = std::env::args()
        .nth(1)
        .map(|s| s.parse::<u32>().unwrap())
        .unwrap_or(20);
    assert!(seconds > 0);
    let mut app = cormac_ui::workspace_app(Load::new());
    app.init_resource::<Samples>()
        .add_systems(First, |mut s: ResMut<Samples>| {
            s.start = Some(Instant::now())
        })
        .add_systems(
            Last,
            move |mut s: ResMut<Samples>,
                  time: Res<Time<Real>>,
                  window: Single<&Window>,
                  mut exit: MessageWriter<AppExit>| {
                if time.elapsed_secs() < 3. {
                    return;
                }
                let elapsed = s.start.take().unwrap().elapsed();
                s.work.push(elapsed.as_micros());
                s.interval.push(time.delta().as_micros());
                if time.elapsed_secs() >= 3. + seconds as f32 {
                    println!(
                        "24 terminal streams and 8 chats, {} × {} physical pixels, scale {}",
                        window.physical_width(),
                        window.physical_height(),
                        window.scale_factor()
                    );
                    report("First to Last", &mut s.work);
                    report("Frame interval", &mut s.interval);
                    exit.write(AppExit::Success);
                }
            },
        );
    app.run();
}
