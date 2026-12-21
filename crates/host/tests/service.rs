mod support;
use cormac_core::*;
use cormac_host::{Local, start};
use futures_util::{SinkExt, StreamExt};
use hyperui::terminal::{ShellEngine, ShellRequest};
use std::time::{Duration, Instant};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

fn wait<T>(mut f: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(t) = f() {
            return t;
        }
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "operation timed out"
        );
        std::thread::sleep(Duration::from_millis(10))
    }
}
fn call(client: &mut Local, id: Id, command: Command) -> Reply {
    client
        .send(Request {
            version: VERSION,
            id,
            command,
        })
        .unwrap();
    let r = wait(|| client.reply());
    assert_eq!(r.id, id);
    assert!(r.error.is_none(), "{:?}", r.error);
    r
}
fn chat(client: &mut Local, id: Id, ready: impl Fn(&Chat) -> bool) -> Snapshot {
    wait(|| {
        let s = client.snapshot()?;
        assert!(!s.errors.contains_key(&id), "{:?}", s.errors);
        s.chats.get(&id).is_some_and(&ready).then_some(s)
    })
}
#[test]
fn persistent_agent_and_approval() {
    let dir = tempfile::tempdir().unwrap();
    support::terminal_workspace(dir.path(), dir.path());
    let open = || start(dir.path().into(), dir.path().into(), false).unwrap();
    let (host, mut local) = open();
    assert!(start(dir.path().into(), dir.path().into(), false).is_err());
    let agent = Agent {
        launch: format!("python3 -u '{}/tests/agent.py'", env!("CARGO_MANIFEST_DIR")),
        session: None,
        model: String::new(),
        mode: String::new(),
        effort: String::new(),
    };
    let id = call(
        &mut local,
        100,
        Command::Change {
            revision: 1,
            edit: Edit::Card {
                project: 1,
                after: None,
                agent: Some(agent),
            },
        },
    )
    .focus
    .unwrap();
    let mut snap = chat(&mut local, id, |c| c.ready);
    let sid = snap
        .workspace
        .pane_mut(id)
        .unwrap()
        .agent
        .as_ref()
        .unwrap()
        .session
        .clone();
    for n in 1..=2 {
        call(&mut local, n, Command::Prompt(id, "hello".into(), vec![]));
        let s = chat(&mut local, id, |c| !c.busy);
        assert_eq!(
            s.chats[&id].lines.last().unwrap().text,
            format!("Response {n}")
        );
    }
    call(
        &mut local,
        3,
        Command::Prompt(id, "permission".into(), vec![]),
    );
    let s = chat(&mut local, id, |c| c.permission.is_some());
    let token = s.chats[&id].permission.as_ref().unwrap().id;
    call(&mut local, 4, Command::Approve(id, token, "once".into()));
    let s = chat(&mut local, id, |c| !c.busy);
    assert_eq!(s.chats[&id].lines.last().unwrap().text, "once");
    call(&mut local, 5, Command::Prompt(id, "wait".into(), vec![]));
    call(&mut local, 6, Command::Cancel(id));
    chat(&mut local, id, |c| c.status == "Cancelled");
    drop(local);
    drop(host);
    let (_host, mut local) = open();
    let mut s = chat(&mut local, id, |c| c.ready);
    assert_eq!(
        s.workspace
            .pane_mut(id)
            .unwrap()
            .agent
            .as_ref()
            .unwrap()
            .session,
        sid
    );
    assert_eq!(s.chats[&id].lines[0].text, "Restored");
    let r = call(
        &mut local,
        7,
        Command::Search(Filter {
            query: "Response".into(),
            ..Default::default()
        }),
    );
    assert_eq!(r.hits.unwrap().len(), 1);
}
#[test]
fn terminal_output_and_local_git() {
    let dir = tempfile::tempdir().unwrap();
    support::terminal_workspace(dir.path(), dir.path());
    let (_host, mut local) = start(dir.path().into(), dir.path().into(), false).unwrap();
    let mut shell = wait(|| local.shell(3));
    shell.send(ShellRequest::Resize((92, 35).into())).unwrap();
    // Only the disposable repository is used, including the remote.
    #[cfg(unix)]
    let script = "set -e; test -f workspace-marker; stty size; git init -q --bare remote.git; git init -q scratch; cd scratch; git -c user.email=fixture@example.invalid -c user.name=Tester -c commit.gpgsign=false commit -q --allow-empty -m fixture; git push -q ../remote.git HEAD:main; yes hello | head -n 120000; printf 'READY%s' OK";
    std::fs::write(dir.path().join("workspace-marker"), "").unwrap();
    #[cfg(unix)]
    let command = format!("sh -c \"{script}\"\r");
    #[cfg(windows)]
    let command = "if exist workspace-marker git init -q --bare remote.git && git init -q scratch && cd scratch && git -c user.email=fixture@example.invalid -c user.name=Tester -c commit.gpgsign=false commit -q --allow-empty -m fixture && git push -q ../remote.git HEAD:main && echo READY^OK\r".to_owned();
    shell
        .send(ShellRequest::Input(command.into_bytes()))
        .unwrap();
    let mut output = Vec::new();
    wait(|| {
        while let Some(b) = shell.try_read().unwrap() {
            output.extend(b)
        }
        output.ends_with(b"READYOK").then_some(()).or_else(|| {
            output[output.len().saturating_sub(1024)..]
                .windows(7)
                .any(|s| s == b"READYOK")
                .then_some(())
        })
    });
    assert!(dir.path().join("remote.git/refs/heads/main").exists());
    #[cfg(unix)]
    {
        assert!(String::from_utf8_lossy(&output).contains("35 92"));
        assert!(output.len() > 700000);
    }
}

#[tokio::test]
async fn websocket_shares_state_and_recovers() {
    tokio::time::timeout(Duration::from_secs(15), async {
        let dir = tempfile::tempdir().unwrap();
        support::terminal_workspace(dir.path(), dir.path());
        let (host, mut local) = start(dir.path().into(), dir.path().into(), false).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v1/ws", listener.local_addr().unwrap());
        let router = host.service.router("fixture".into());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        assert!(connect_async(&url).await.is_err());
        let connect = || async {
            let mut r = url.as_str().into_client_request().unwrap();
            r.headers_mut()
                .insert("authorization", "Bearer fixture".parse().unwrap());
            connect_async(r).await.unwrap().0
        };
        let mut ws = connect().await;
        let msg = ws.next().await.unwrap().unwrap();
        assert!(msg.to_text().unwrap().contains("Snapshot"));
        let req = Request {
            version: VERSION,
            id: 900,
            command: Command::Change {
                revision: 1,
                edit: Edit::Split(3, Axis::Rows),
            },
        };
        for version in [VERSION, VERSION, 99] {
            let mut r = req.clone();
            r.version = version;
            ws.send(Message::Text(serde_json::to_string(&r).unwrap().into()))
                .await
                .unwrap();
            loop {
                if let Message::Text(t) = ws.next().await.unwrap().unwrap() {
                    let v: serde_json::Value = serde_json::from_str(&t).unwrap();
                    if let Some(reply) = v.get("Reply") {
                        assert_eq!(reply["error"].is_null(), version == VERSION);
                        break;
                    }
                }
            }
        }
        let state = local.snapshot().unwrap();
        assert_eq!(state.workspace.revision, 2);
        // The socket and the in-process terminal must see the same PTY output.
        let mut input = vec![1];
        input.extend(3u64.to_be_bytes());
        input.extend(1u64.to_be_bytes());
        #[cfg(unix)]
        input.extend(b"printf 'CONNEC%s' TED\r");
        #[cfg(windows)]
        input.extend(b"echo CONNEC^TED\r");
        ws.send(Message::Binary(input.into())).await.unwrap();
        let mut data = Vec::new();
        loop {
            if let Message::Binary(b) = ws.next().await.unwrap().unwrap()
                && b[1..9] == 3u64.to_be_bytes()
            {
                data.extend_from_slice(&b[17..]);
                if data.windows(9).any(|s| s == b"CONNECTED") {
                    break;
                }
            }
        }
        let mut shell = local.shell(3).unwrap();
        let mut data = Vec::new();
        wait(|| {
            while let Some(bytes) = shell.try_read().unwrap() {
                data.extend(bytes)
            }
            data.windows(9).any(|s| s == b"CONNECTED").then_some(())
        });
        ws.close(None).await.unwrap();
        call(
            &mut local,
            900,
            Command::Change {
                revision: 2,
                edit: Edit::Rename(1, "Renamed".into()),
            },
        );
        let mut ws = connect().await;
        let msg = ws.next().await.unwrap().unwrap();
        let v: serde_json::Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
        assert_eq!(v["Snapshot"][0], WIRE_VERSION);
        let mut observed: Snapshot = serde_json::from_value(v["Snapshot"][1].clone()).unwrap();
        let mut sequence = 0;
        let state = &observed;
        assert_eq!(state.workspace.projects[0].name, "Renamed");
        assert_eq!(state.workspace.projects[0].panes().count(), 2);
        let agent = Agent {
            launch: format!("python3 -u '{}/tests/agent.py'", env!("CARGO_MANIFEST_DIR")),
            session: None,
            model: String::new(),
            mode: String::new(),
            effort: String::new(),
        };
        let id = call(
            &mut local,
            1001,
            Command::Change {
                revision: 3,
                edit: Edit::Card {
                    project: 1,
                    after: None,
                    agent: Some(agent),
                },
            },
        )
        .focus
        .unwrap();
        chat(&mut local, id, |c| c.ready);
        let prompt = Request {
            version: VERSION,
            id: 1001,
            command: Command::Prompt(id, "hello".into(), vec![]),
        };
        ws.send(Message::Text(
            serde_json::to_string(&prompt).unwrap().into(),
        ))
        .await
        .unwrap();
        loop {
            if let Message::Text(t) = ws.next().await.unwrap().unwrap() {
                let v: serde_json::Value = serde_json::from_str(&t).unwrap();
                assert!(v.get("Snapshot").is_none());
                if let Some(view) = v.get("Delta") {
                    let delta: Delta = serde_json::from_value(view.clone()).unwrap();
                    assert!(delta.apply(&mut sequence, &mut observed));
                    if observed
                        .chats
                        .get(&id)
                        .is_some_and(|c| c.status == "Completed")
                    {
                        assert_eq!(observed.chats[&id].lines.last().unwrap().text, "Response 1");
                        break;
                    }
                }
            }
        }
        let query = Request {
            version: VERSION,
            id: 1002,
            command: Command::Search(Filter {
                query: "Response".into(),
                ..Default::default()
            }),
        };
        loop {
            ws.send(Message::Text(serde_json::to_string(&query).unwrap().into()))
                .await
                .unwrap();
            let found = loop {
                if let Message::Text(t) = ws.next().await.unwrap().unwrap() {
                    let v: serde_json::Value = serde_json::from_str(&t).unwrap();
                    if let Some(hits) = v["Reply"]["hits"].as_array() {
                        break hits.len() == 1;
                    }
                }
            };
            if found {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        // Open panes locally, then read the same folder and preview over Axum.
        let svg = dir.path().join("socket.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="3"/>"#,
        )
        .unwrap();
        for (revision, content) in [
            (4, PaneContent::Files(dir.path().display().to_string())),
            (5, PaneContent::Image(svg.display().to_string())),
        ] {
            let request_id = 2000 + revision;
            let files = matches!(content, PaneContent::Files(_));
            let pane = call(
                &mut local,
                request_id,
                Command::Change {
                    revision,
                    edit: Edit::Open {
                        project: 1,
                        after: None,
                        content,
                    },
                },
            )
            .focus
            .unwrap();
            let command = if files {
                Command::List(pane)
            } else {
                Command::Image(pane)
            };
            let request = Request {
                version: VERSION,
                id: request_id,
                command,
            };
            ws.send(Message::Text(
                serde_json::to_string(&request).unwrap().into(),
            ))
            .await
            .unwrap();
            loop {
                if let Message::Text(t) = ws.next().await.unwrap().unwrap() {
                    let packet: serde_json::Value = serde_json::from_str(&t).unwrap();
                    if packet["Reply"]["id"] == request_id {
                        let reply: Reply = serde_json::from_value(packet["Reply"].clone()).unwrap();
                        assert!(reply.error.is_none());
                        if files {
                            assert!(
                                reply
                                    .listing
                                    .unwrap()
                                    .entries
                                    .iter()
                                    .any(|e| e.name == "socket.svg")
                            );
                        } else {
                            let image = reply.image.unwrap();
                            assert_eq!((image.original_width, image.original_height), (4, 3));
                            assert!(!image.rgba.is_empty());
                        }
                        break;
                    }
                }
            }
        }
        ws.send(Message::Text("bad".into())).await.unwrap();
        while let Some(Ok(msg)) = ws.next().await {
            if msg.is_close() {
                break;
            }
        }
        server.abort();
    })
    .await
    .unwrap()
}

#[test]
fn damaged_or_incompatible_profiles_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.json");
    for content in [
        b"broken".to_vec(),
        serde_json::to_vec(&Workspace {
            version: VERSION + 1,
            ..Default::default()
        })
        .unwrap(),
    ] {
        std::fs::write(&path, &content).unwrap();
        assert!(start(dir.path().into(), dir.path().into(), false).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), content);
    }
}

#[test]
fn failed_spawn_and_stale_edits_keep_original_pane() {
    let dir = tempfile::tempdir().unwrap();
    support::terminal_workspace(dir.path(), dir.path());
    let (host, mut local) = start(dir.path().into(), dir.path().into(), false).unwrap();
    let _shell = wait(|| local.shell(3));
    for (id, revision, edit) in [
        (
            1,
            1,
            Edit::Project(dir.path().join("absent").display().to_string()),
        ),
        (2, 0, Edit::Split(3, Axis::Columns)),
        (3, 1, Edit::Split(999, Axis::Rows)),
    ] {
        local
            .send(Request {
                version: VERSION,
                id,
                command: Command::Change { revision, edit },
            })
            .unwrap();
        assert!(wait(|| local.reply()).error.is_some());
        let s = local.snapshot().unwrap();
        assert_eq!(s.workspace.revision, 1);
        assert_eq!(s.workspace.projects.len(), 1);
    }
    drop(host);
    std::fs::write(dir.path().join("workspace.tmp"), "interrupted").unwrap();
    let (_host, mut local) = start(dir.path().into(), dir.path().into(), false).unwrap();
    assert_eq!(local.snapshot().unwrap().workspace.projects[0].selected, 3);
}

#[test]
fn unavailable_agent_id_falls_back_and_other_approval_stays_pending() {
    let dir = tempfile::tempdir().unwrap();
    support::terminal_workspace(dir.path(), dir.path());
    let (_host, mut local) = start(dir.path().into(), dir.path().into(), false).unwrap();
    let add = |client: &mut Local, revision, sid| {
        call(
            client,
            revision,
            Command::Change {
                revision,
                edit: Edit::Card {
                    project: 1,
                    after: None,
                    agent: Some(Agent {
                        launch: format!(
                            "python3 -u '{}/tests/agent.py'",
                            env!("CARGO_MANIFEST_DIR")
                        ),
                        session: sid,
                        model: String::new(),
                        mode: String::new(),
                        effort: String::new(),
                    }),
                },
            },
        )
        .focus
        .unwrap()
    };
    let first = add(&mut local, 1, Some("gone".into()));
    let state = chat(&mut local, first, |c| c.ready);
    assert!(state.chats[&first].lines[0].text.contains("unavailable"));
    call(
        &mut local,
        12,
        Command::Prompt(first, "permission".into(), vec![]),
    );
    let state = chat(&mut local, first, |c| c.permission.is_some());
    let token = state.chats[&first].permission.as_ref().unwrap().id;
    let second = add(&mut local, 2, None);
    chat(&mut local, second, |c| c.ready);
    call(
        &mut local,
        13,
        Command::Prompt(second, "wait".into(), vec![]),
    );
    call(&mut local, 14, Command::Cancel(second));
    let state = chat(&mut local, second, |c| !c.busy);
    assert_eq!(state.chats[&first].permission.as_ref().unwrap().id, token);
    call(&mut local, 15, Command::Approve(first, token, "no".into()));
    let state = chat(&mut local, first, |c| !c.busy);
    assert_eq!(state.chats[&first].lines.last().unwrap().text, "no");
    local
        .send(Request {
            version: VERSION,
            id: 16,
            command: Command::Approve(first, token, "once".into()),
        })
        .unwrap();
    assert!(wait(|| local.reply()).error.is_some());
}
#[cfg(unix)]
#[test]
fn document_cards_restore_without_shells() {
    use std::{fs, os::unix::fs::symlink};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("project");
    let sub = dir.join("art");
    fs::create_dir_all(&sub).unwrap();
    let svg = sub.join("A.svg");
    fs::write(&svg,r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="16"><rect width="32" height="16" fill="red" opacity=".5"/></svg>"#).unwrap();
    fs::write(sub.join("B.PNG"), b"invalid image").unwrap();
    fs::write(sub.join(".hidden.jpg"), []).unwrap();
    symlink(&sub, dir.join("link")).unwrap();
    support::terminal_workspace(&temp.path().join("profile"), &dir);
    let open = || start(temp.path().join("profile"), dir.clone(), false).unwrap();
    let (host, mut local) = open();
    let mut revision = 1;
    let mut edit = |client: &mut Local, e| {
        let id = call(client, revision, Command::Change { revision, edit: e })
            .focus
            .unwrap();
        revision += 1;
        id
    };
    let card = |content| Edit::Open {
        project: 1,
        after: None,
        content,
    };
    let files = edit(
        &mut local,
        card(PaneContent::Files(dir.display().to_string())),
    );
    let image = edit(
        &mut local,
        card(PaneContent::Image(svg.display().to_string())),
    );
    let web = edit(&mut local, card(PaneContent::Browser(String::new())));
    let listing = call(&mut local, 100, Command::List(files)).listing.unwrap();
    assert!(
        listing
            .entries
            .iter()
            .any(|e| e.name == "link" && e.is_symlink && e.is_dir)
    );
    let folder = PaneContent::Files(sub.display().to_string());
    let site = PaneContent::Browser("http://localhost:3000/home".into());
    call(&mut local, 101, Command::Navigate(files, folder.clone()));
    call(&mut local, 102, Command::Navigate(web, site.clone()));
    let listing = call(&mut local, 103, Command::List(files)).listing.unwrap();
    assert!(
        listing
            .entries
            .iter()
            .any(|e| e.name == "A.svg" && e.is_image)
    );
    let reply = call(&mut local, 104, Command::Image(image));
    let wire = serde_json::to_string(&reply).unwrap();
    let decoded: Reply = serde_json::from_str(&wire).unwrap();
    assert_eq!(decoded.image, reply.image);
    let im = reply.image.unwrap();
    assert_eq!((im.original_width, im.original_height), (32, 16));
    assert_eq!(im.rgba.len(), (im.width * im.height * 4) as usize);
    assert_eq!(im.rgba[..3], [255, 0, 0]);
    assert!(matches!(im.rgba[3], 127 | 128));
    assert_eq!((im.position, im.total), (1, 2));
    assert!(im.next.unwrap().ends_with("B.PNG"));
    let shell = edit(&mut local, Edit::Split(image, Axis::Rows));
    let here = edit(
        &mut local,
        Edit::TerminalAt {
            project: 1,
            after: None,
            cwd: sub.display().to_string(),
        },
    );
    wait(|| local.shell(shell));
    for id in [files, image, web] {
        assert!(local.shell(id).is_none());
    }
    drop(local);
    drop(host);
    let saved = fs::read_to_string(temp.path().join("profile/workspace.json")).unwrap();
    assert!(!saved.contains("rgba"));
    let (_host, mut local) = open();
    let state = wait(|| local.snapshot()).workspace;
    assert!(state.valid());
    assert_eq!(state.pane(web).unwrap().content.as_ref(), Some(&site));
    assert_eq!(state.pane(files).unwrap().content.as_ref(), Some(&folder));
    assert_eq!(state.pane(here).unwrap().cwd.as_deref(), sub.to_str());
    assert!(call(&mut local, 105, Command::Image(image)).image.is_some());
    for id in [files, image, web] {
        assert!(local.shell(id).is_none());
    }
    let mut term = wait(|| local.shell(here));
    term.send(ShellRequest::Input(
        b"test -f A.svg && printf 'ART%s' OPEN\r".to_vec(),
    ))
    .unwrap();
    let mut output = Vec::new();
    wait(|| {
        while let Some(bytes) = term.try_read().unwrap() {
            output.extend(bytes);
        }
        output.windows(7).any(|s| s == b"ARTOPEN").then_some(())
    });
}

#[tokio::test]
async fn only_the_current_typist_drives_the_shared_pty_geometry() {
    use hyperui::terminal::{NetworkShell, ShellEvent};
    async fn resize(shell: &mut NetworkShell, expected: (u16, u16)) {
        loop {
            if let Some(ShellEvent::Resize(size)) = shell.try_event().unwrap() {
                assert_eq!((size.width, size.height), expected);
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    tokio::time::timeout(Duration::from_secs(10), async {
        let dir = tempfile::tempdir().unwrap();
        support::terminal_workspace(dir.path(), dir.path());
        let (host, mut local) = start(dir.path().into(), dir.path().into(), false).unwrap();
        let mut shell = wait(|| local.shell(3));
        shell.send(ShellRequest::Resize((92, 35).into())).unwrap();
        resize(&mut shell, (92, 35)).await;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v1/ws", listener.local_addr().unwrap());
        let router = host.service.router("fixture".into());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let connect = || async {
            let mut r = url.as_str().into_client_request().unwrap();
            r.headers_mut()
                .insert("authorization", "Bearer fixture".parse().unwrap());
            let mut ws = connect_async(r).await.unwrap().0;
            assert!(ws.next().await.unwrap().unwrap().is_text());
            let restored =
                TerminalFrame::decode(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
            let TerminalOp::Restore(w, h, _) = restored.op else {
                panic!("missing checkpoint")
            };
            (ws, (w, h))
        };
        let packet = |sequence, op| {
            Message::Binary(
                TerminalFrame {
                    pane: 3,
                    sequence,
                    op,
                }
                .encode()
                .into(),
            )
        };
        let key = || TerminalOp::Input(b" ".to_vec());
        let (mut first, initial) = connect().await;
        assert_eq!(initial, (92, 35));
        first
            .send(packet(1, TerminalOp::Resize(63, 18)))
            .await
            .unwrap();
        first.send(packet(2, key())).await.unwrap();
        resize(&mut shell, (63, 18)).await;

        let (mut second, initial) = connect().await;
        assert_eq!(initial, (63, 18));
        second
            .send(packet(1, TerminalOp::Resize(70, 23)))
            .await
            .unwrap();
        // Wait until this socket has processed the resize preference.
        let req = Request {
            version: VERSION,
            id: 707,
            command: Command::Snapshot,
        };
        second
            .send(Message::Text(serde_json::to_string(&req).unwrap().into()))
            .await
            .unwrap();
        loop {
            if let Message::Text(t) = second.next().await.unwrap().unwrap()
                && t.contains("Reply")
            {
                break;
            }
        }
        first
            .send(packet(3, TerminalOp::Resize(61, 19)))
            .await
            .unwrap();
        resize(&mut shell, (61, 19)).await;
        second.send(packet(2, key())).await.unwrap();
        resize(&mut shell, (70, 23)).await;
        first.send(packet(4, key())).await.unwrap();
        resize(&mut shell, (61, 19)).await;
        shell.send(ShellRequest::Input(b" ".to_vec())).unwrap();
        resize(&mut shell, (92, 35)).await;
        server.abort();
    })
    .await
    .expect("PTY size handoff timed out");
}

#[test]
fn managed_session_settings_tool_updates_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    support::terminal_workspace(dir.path(), dir.path());
    let (_host, mut local) = start(dir.path().into(), dir.path().into(), false).unwrap();
    let launch = format!("python3 -u '{}/tests/agent.py'", env!("CARGO_MANIFEST_DIR"));
    let mut settings = Settings::default();
    settings.profiles.push(launch.clone());
    settings.preferences.agents.insert(
        launch.clone(),
        AgentDefaults {
            name: "Fixture".into(),
            mode: "edit".into(),
            effort: "high".into(),
            ..Default::default()
        },
    );
    settings.preferences.active_agent = Some(launch.clone());
    call(
        &mut local,
        100,
        Command::Change {
            revision: 1,
            edit: Edit::Settings(settings),
        },
    );
    let choices = call(&mut local, 99, Command::DiscoverAgent(launch.clone()))
        .choices
        .unwrap();
    assert_eq!(choices.profile, launch);
    assert_eq!(
        choices.efforts,
        [("low".into(), "Low".into()), ("high".into(), "High".into())]
    );
    call(&mut local, 101, Command::ProbeAgent(launch));
    let id = call(
        &mut local,
        102,
        Command::Change {
            revision: 2,
            edit: Edit::Project(dir.path().display().to_string()),
        },
    )
    .focus
    .unwrap();
    let snap = chat(&mut local, id, |c| c.ready && c.mode == "edit");
    let agent = snap.workspace.pane(id).unwrap().agent.as_ref().unwrap();
    assert_eq!(agent.effort, "high");
    assert_eq!(snap.workspace.projects[1].cards[0].title, "Fixture");
    let sid = agent.session.clone();
    call(&mut local, 103, Command::Prompt(id, "tools".into(), vec![]));
    let s = chat(&mut local, id, |c| !c.busy && c.status == "Completed");
    let tools = s.chats[&id]
        .lines
        .iter()
        .filter_map(|l| l.tool.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0].status, "Completed");
    assert!(tools[0].output.contains("Ready to review"));
    assert!(tools[0].input.contains("sample.txt"));
    assert!(tools[1].edit());
    call(
        &mut local,
        104,
        Command::RestartAgent {
            pane: id,
            fresh: false,
        },
    );
    let s = chat(&mut local, id, |c| c.status == "Resumed");
    assert_eq!(
        s.workspace
            .pane(id)
            .unwrap()
            .agent
            .as_ref()
            .unwrap()
            .session,
        sid
    );
    call(
        &mut local,
        105,
        Command::RestartAgent {
            pane: id,
            fresh: true,
        },
    );
    let s = chat(&mut local, id, |c| c.ready && c.status == "Ready");
    assert_ne!(
        s.workspace
            .pane(id)
            .unwrap()
            .agent
            .as_ref()
            .unwrap()
            .session,
        sid
    );
    assert!(s.chats[&id].lines.is_empty());
}

#[test]
fn control_socket_routes_commands_to_only_its_profile() {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let dir = tempfile::tempdir().unwrap();
    support::terminal_workspace(dir.path(), dir.path());
    let (host, mut local) = start(dir.path().into(), dir.path().into(), false).unwrap();
    let socket: std::path::PathBuf =
        serde_json::from_slice(&std::fs::read(dir.path().join("control.json")).unwrap()).unwrap();
    #[cfg(unix)]
    assert_eq!(socket.metadata().unwrap().mode() & 0o777, 0o600);
    let send = |args: &[&str]| {
        cormac_host::invoke(dir.path(), args.iter().map(|s| s.to_string()).collect())
    };
    let state = send(&["state"]);
    assert_eq!(state["result"]["workspaces"][0]["selected"], 3, "{state}");
    let opened = send(&["new_web_card", "--url", "https://example.com"]);
    assert_eq!(opened["result"]["pane"], 5, "{opened}");
    assert_eq!(local.desktop_focus(), Some(5));
    assert_eq!(send(&["browser", "navigate", "localhost:8080"])["ok"], true);
    assert_eq!(
        send(&["browser", "state"])["result"]["url"],
        "http://localhost:8080/"
    );
    assert_eq!(
        send(&["browser", "navigate", "javascript:bad()"])["ok"],
        false
    );
    assert_eq!(send(&["browser", "profile", "work"])["ok"], true);
    assert_eq!(send(&["browser", "list"])["result"][0]["profile"], "work");
    assert_eq!(
        send(&["browser", "open", "localhost:8080", "--profile", "work"])["ok"],
        false
    );
    assert_eq!(send(&["browser", "profile", "../unsafe"])["ok"], false);
    assert_eq!(send(&["browser", "state"])["result"]["profile"], "work");
    assert_eq!(send(&["browser", "close", "--pane", "5"])["ok"], false);
    assert_eq!(send(&["browser", "profile", "auto"])["ok"], true);
    assert_eq!(
        send(&["browser", "evaluate", "document.title"])["ok"],
        false
    );
    assert_eq!(send(&["close_card", "--card", "4"])["ok"], false);
    assert_eq!(send(&["close_card", "--card", "4", "--yes"])["ok"], true);
    assert_eq!(send(&["focus_pane", "--pane", "5"])["ok"], false);
    assert_eq!(
        send(&[
            "settings_set",
            "--key",
            "terminal_font_size",
            "--value",
            "18"
        ])["ok"],
        true
    );
    assert_eq!(send(&["settings_get"])["result"]["terminal_font_size"], 18);
    assert_eq!(
        send(&[
            "terminal_insert_text",
            "--text",
            if cfg!(windows) {
                "echo CORMAC_%CORMAC_PANE_ID%"
            } else {
                "echo CORMAC_$CORMAC_PANE_ID"
            },
            "--enter"
        ])["ok"],
        true
    );
    wait(|| {
        send(&["terminal_read_scrollback"])["result"]["text"]
            .as_str()
            .is_some_and(|s| s.contains("CORMAC_3"))
            .then_some(())
    });
    drop(host);
    assert!(!socket.exists());
    assert!(!dir.path().join("control.json").exists());
    assert_eq!(send(&["state"])["ok"], false);
}

#[test]
#[ignore = "Fetches the public ACP registry via hyperUI. Does not install any packages."]
fn live_acp_catalog() {
    let dir = tempfile::tempdir().unwrap();
    support::terminal_workspace(dir.path(), dir.path());
    let (_host, mut local) = start(dir.path().into(), dir.path().into(), false).unwrap();
    let result = call(&mut local, 100, Command::Registry).catalog.unwrap();
    assert!(result.iter().any(|entry| entry.requirement.is_none()));
    println!("{} agents available", result.len());
}
