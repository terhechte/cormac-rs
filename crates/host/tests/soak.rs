//! Exercise real PTYs and ACP subprocesses while the desktop mirror is stalled.
//! Run explicitly with 'cargo test -p cormac-host --test soak -- --ignored --nocapture'.
#![cfg(unix)]
use cormac_core::*;
use futures_util::{SinkExt, StreamExt};
use hyperui::terminal::{ShellEngine, ShellEvent};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

const SHELLS: usize = 24;
const AGENTS: usize = 8;

fn summary(label: &str, mut samples: Vec<Duration>) {
    samples.sort();
    let percentile =
        |p: usize| samples[(samples.len() * p).div_ceil(100) - 1].as_secs_f64() * 1000.;
    eprintln!(
        "{label} ({} samples): median {:.1} ms, p95 {:.1} ms, max {:.1} ms",
        samples.len(),
        percentile(50),
        percentile(95),
        percentile(100)
    );
}

#[tokio::test]
#[ignore = "runs 24 shells and 8 fixture agents with repeated loopback reconnects"]
async fn busy_workspace_reconnects() {
    let rounds = std::env::var("CORMAC_SOAK_ROUNDS")
        .map(|s| s.parse::<usize>().unwrap())
        .unwrap_or(12);
    assert!(rounds > 0);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut workspace = Workspace::default();
    workspace.settings.profiles.clear();
    let mut shells = vec![
        workspace
            .edit(Edit::Project(root.display().to_string()))
            .unwrap()
            .unwrap(),
    ];
    let mut agents = vec![];
    for i in 1..SHELLS + AGENTS {
        let agent = (i >= SHELLS).then(|| Agent {
            launch: format!("python3 -u '{}/tests/agent.py'", env!("CARGO_MANIFEST_DIR")),
            session: None,
            model: String::new(),
            mode: String::new(),
            effort: String::new(),
        });
        let id = workspace
            .edit(Edit::Card {
                project: 1,
                after: None,
                agent,
            })
            .unwrap()
            .unwrap();
        if i < SHELLS {
            shells.push(id)
        } else {
            agents.push(id)
        }
    }
    std::fs::write(
        root.join("workspace.json"),
        serde_json::to_vec(&workspace).unwrap(),
    )
    .unwrap();
    let (host, mut local) = cormac_host::start(root.into(), root.into(), false).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/v1/ws", listener.local_addr().unwrap());
    let router = host.service.router("fixture".into());
    let server = tokio::spawn(axum::serve(listener, router).into_future());
    timeout(Duration::from_secs(30), async {
        loop {
            if let Some(state) = local.snapshot() {
                assert!(state.errors.is_empty(), "{:?}", state.errors);
                if agents
                    .iter()
                    .all(|id| state.chats.get(id).is_some_and(|c| c.ready))
                {
                    break;
                }
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("agents did not start");
    let mut paused = local.shell(shells[0]).unwrap();
    let mut replay = vec![];
    let mut response = vec![];
    let mut bytes = 0;
    for round in 1..=rounds {
        let run = async {
            let now = Instant::now();
            let mut req = url.as_str().into_client_request().unwrap();
            req.headers_mut()
                .insert("authorization", "Bearer fixture".parse().unwrap());
            let mut socket = connect_async(req).await.unwrap().0;
            let first = socket.next().await.unwrap().unwrap();
            let packet: serde_json::Value = serde_json::from_str(first.to_text().unwrap()).unwrap();
            assert_eq!(packet["Snapshot"][0], WIRE_VERSION);
            let mut seq = HashMap::new();
            for _ in 0..SHELLS {
                let Message::Binary(b) = socket.next().await.unwrap().unwrap() else {
                    panic!("missing restore")
                };
                bytes += b.len();
                let frame = TerminalFrame::decode(&b).unwrap();
                let TerminalOp::Restore(_, _, data) = frame.op else {
                    panic!("missing restore")
                };
                if round > 1 {
                    assert!(
                        String::from_utf8_lossy(&data).contains(&format!(
                            "DONE-{}-{}!",
                            frame.pane,
                            round - 1
                        )),
                        "lost terminal state"
                    );
                }
                assert!(seq.insert(frame.pane, frame.sequence).is_none());
            }
            replay.push(now.elapsed());
            let now = Instant::now();
            for (index, id) in agents.iter().enumerate() {
                local
                    .send(Request {
                        version: VERSION,
                        id: (round * AGENTS + index) as u64,
                        command: Command::Prompt(*id, "hello".into(), vec![]),
                    })
                    .unwrap();
            }
            for &id in &shells {
                // First pane emits more than the entire 64-entry desktop FIFO.
                // Keep the marker split in the command so echo cannot satisfy the check.
                let count = if round == 1 && id == shells[0] {
                    100000
                } else {
                    150
                };
                let cmd = format!(
                    "yes 'background build output from a live terminal' | head -n {count}; printf 'DONE-{id}-%s!\\n' {round}\r"
                );
                let input = TerminalFrame {
                    pane: id,
                    sequence: 1,
                    op: TerminalOp::Input(cmd.into_bytes()),
                };
                socket
                    .send(Message::Binary(input.encode().into()))
                    .await
                    .unwrap();
            }
            let mut tails = HashMap::<Id, Vec<u8>>::new();
            let mut done = std::collections::HashSet::new();
            while done.len() < SHELLS {
                let msg = socket.next().await.unwrap().unwrap();
                if let Message::Binary(b) = msg {
                    let frame = TerminalFrame::decode(&b).unwrap();
                    let previous = seq.insert(frame.pane, frame.sequence).unwrap();
                    let data = match frame.op {
                        TerminalOp::Restore(_, _, data) => data,
                        TerminalOp::Output(data) => {
                            assert_eq!(frame.sequence, previous + 1);
                            data
                        }
                        _ => continue,
                    };
                    let buf = tails.entry(frame.pane).or_default();
                    buf.extend(data);
                    buf.drain(..buf.len().saturating_sub(512));
                    if String::from_utf8_lossy(buf)
                        .contains(&format!("DONE-{}-{round}!", frame.pane))
                    {
                        done.insert(frame.pane);
                    }
                }
            }
            drop(socket); // Interrupt without a close handshake.
            let mut replies = 0;
            let mut complete = false;
            while replies < AGENTS || !complete {
                while let Some(r) = local.reply() {
                    assert!(r.error.is_none(), "{:?}", r.error);
                    replies += 1
                }
                if let Some(s) = local.snapshot() {
                    assert!(s.errors.is_empty(), "{:?}", s.errors);
                    complete = agents.iter().all(|id| {
                        let c = &s.chats[id];
                        !c.busy
                            && c.lines
                                .last()
                                .is_some_and(|line| line.text == format!("Response {round}"))
                    });
                }
                sleep(Duration::from_millis(5)).await;
            }
            response.push(now.elapsed());
        };
        timeout(Duration::from_secs(30), run)
            .await
            .unwrap_or_else(|_| panic!("round {round} stalled"));
    }
    let marker = format!("DONE-{}-{rounds}!", shells[0]);
    timeout(Duration::from_secs(5), async {
        loop {
            match paused.try_event().unwrap() {
                Some(ShellEvent::Restore(_, b))
                    if String::from_utf8_lossy(&b).contains(&marker) =>
                {
                    break;
                }
                Some(_) => continue,
                None => sleep(Duration::from_millis(5)).await,
            }
        }
    })
    .await
    .expect("desktop never caught up");
    eprintln!("{SHELLS} PTYs, {AGENTS} agents, {rounds} reconnects, {bytes} checkpoint bytes");
    summary("Snapshot and terminal replay", replay);
    summary("All shell and agent responses", response);
    server.abort();
    drop(host);
}
