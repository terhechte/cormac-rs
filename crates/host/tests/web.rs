mod support;
use cormac_core::*;
use futures_util::{SinkExt, StreamExt};
use hyperui::terminal::{ShellEngine, ShellRequest};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

async fn get(address: &str, host: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut bytes = vec![];
    stream.read_to_end(&mut bytes).await.unwrap();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[tokio::test]
async fn private_web_client_shares_a_live_session_and_can_be_revoked() {
    timeout(Duration::from_secs(18), async {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        support::terminal_workspace(dir, dir);
        let (_host, mut local) = cormac_host::start(dir.into(), dir.into(), false).unwrap();
        local.set_web_assets(dir.into());
        assert!(!local.running());
        assert!(local.link().is_err());
        std::fs::write(dir.join("cormac.js"), "// stub").unwrap();
        std::fs::write(dir.join("cormac_bg.wasm"), "stub").unwrap();
        let link = local.link().unwrap();
        assert_eq!(local.link().unwrap(), link);
        assert!(local.running());
        let (origin, key) = link.split_once("/#").unwrap();
        let address = origin.strip_prefix("http://").unwrap();
        assert!(address.starts_with("127.0.0.1:"));
        let page = get(address, address, "/").await;
        assert!(page.contains("200 OK") && page.contains("id=\"cormac\""));
        assert!(!page.contains(key));
        assert!(page.contains("frame-ancestors 'none'"));
        assert!(
            get(address, address, "/cormac_bg.wasm")
                .await
                .contains("application/wasm")
        );
        assert!(
            get(address, address, "/workspace.json")
                .await
                .contains("404 Not Found")
        );
        assert!(
            get(address, "example.invalid", "/")
                .await
                .contains("403 Forbidden")
        );
        let ws = format!("ws://{address}/v1/ws");
        let request = |site: &str| {
            let mut r = ws.as_str().into_client_request().unwrap();
            r.headers_mut().insert("origin", site.parse().unwrap());
            r
        };
        assert!(connect_async(&ws).await.is_err());
        assert!(
            connect_async(request("https://example.invalid"))
                .await
                .is_err()
        );
        let mut bad = connect_async(request(origin)).await.unwrap().0;
        bad.send(Message::Text("invalid".into())).await.unwrap();
        assert!(bad.next().await.unwrap().unwrap().is_close());

        for (path, mime) in [
            ("/browser.js", "text/javascript"),
            ("/mobile.js", "text/javascript"),
            ("/icon.png", "image/png"),
            ("/pair.js", "text/javascript"),
            ("/browser.css", "text/css"),
        ] {
            let resource = get(address, address, path).await;
            assert!(resource.contains(mime) && !resource.contains(key));
            assert!(resource.contains("style-src 'self'"));
            assert!(resource.contains("frame-ancestors 'none'"));
            assert!(resource.contains(&format!("connect-src 'self' ws://{address}")));
            assert!(resource.contains("camera=(self), microphone=(), geolocation=()"));
        }
        let browser_ws = format!("ws://{address}/v1/browser/3");
        assert!(connect_async(&browser_ws).await.is_err());
        let mut req = browser_ws.into_client_request().unwrap();
        req.headers_mut().insert("origin", origin.parse().unwrap());
        let mut bad = connect_async(req.clone()).await.unwrap().0;
        bad.send(Message::Text("invalid".into())).await.unwrap();
        assert!(bad.next().await.unwrap().unwrap().is_close());
        // A terminal ID cannot start a browser, even with a valid token.
        let mut wrong_pane = connect_async(req).await.unwrap().0;
        wrong_pane.send(Message::Text(key.into())).await.unwrap();
        assert!(!matches!(
            wrong_pane.next().await,
            Some(Ok(Message::Text(_) | Message::Binary(_)))
        ));

        // Produce output before the first authenticated browser connects.
        let mut shell = loop {
            if let Some(shell) = local.shell(3) {
                break shell;
            }
            sleep(Duration::from_millis(10)).await;
        };
        shell
            .send(ShellRequest::Input(if cfg!(windows){b"echo REPLAY^OK\r".to_vec()}else{b"printf 'REPLAY%s' OK\r".to_vec()}))
            .unwrap();
        let mut out = Vec::new();
        while !out.windows(8).any(|s| s == b"REPLAYOK") {
            if let Some(bytes) = shell.try_read().unwrap() {
                out.extend(bytes)
            }
            sleep(Duration::from_millis(10)).await;
        }
        let mut client = connect_async(request(origin)).await.unwrap().0;
        client.send(Message::Text(key.into())).await.unwrap();
        let initial: serde_json::Value = serde_json::from_str(client.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(initial["Snapshot"][0], WIRE_VERSION);
        let mut state: Snapshot = serde_json::from_value(initial["Snapshot"][1].clone()).unwrap();
        assert!(state.heartbeat);
        let mut sequence = 0;
        let replay = client.next().await.unwrap().unwrap();
        let frame = TerminalFrame::decode(&replay.into_data()).unwrap();
        assert_eq!(frame.pane, 3);
        assert!(
            matches!(frame.op,TerminalOp::Restore(80,24,data) if data.windows(8).any(|s|s==b"REPLAYOK"))
        );

        client.send(Message::Text("ping".into())).await.unwrap();
        loop {
            if let Message::Text(text)=client.next().await.unwrap().unwrap(){
                if text=="pong"{break}
                let packet:serde_json::Value=serde_json::from_str(&text).unwrap();
                let delta: Delta = serde_json::from_value(packet["Delta"].clone()).unwrap();
                assert!(delta.apply(&mut sequence,&mut state));
            }
        }
        let req = Request {
            version: VERSION,
            id: 1,
            command: Command::Change {
                revision: 1,
                edit: Edit::Open {
                    project: 1,
                    after: None,
                    content: PaneContent::Files(dir.display().to_string()),
                },
            },
        };
        client
            .send(Message::Text(serde_json::to_string(&req).unwrap().into()))
            .await
            .unwrap();
        let mut announced = false;
        loop {
            if let Message::Text(t) = client.next().await.unwrap().unwrap() {
                let packet: serde_json::Value = serde_json::from_str(&t).unwrap();
                if let Some(s) = packet.get("Delta") {
                    let delta: Delta = serde_json::from_value(s.clone()).unwrap();
                    assert!(delta.apply(&mut sequence, &mut state));
                    announced = state.workspace.revision == 2;
                }
                if packet.get("Reply").is_some() {
                    assert!(announced && packet["Reply"]["focus"].is_number());
                    break;
                }
            }
        }
        assert_eq!(
            local.snapshot().unwrap().workspace.projects[0].cards.len(),
            2
        );
        local.stop();
        assert!(!local.running());
        while let Some(Ok(message)) = client.next().await {
            if message.is_close() {
                break;
            }
        }
        assert!(TcpStream::connect(address).await.is_err());
        assert_ne!(local.link().unwrap().split_once("/#").unwrap().1, key);
        local.stop();
    })
    .await
    .expect("web integration timed out");
}

#[tokio::test]
#[ignore = "requires a local Chrome or Chromium installation"]
async fn host_browser_streams_a_frame_and_accepts_input() {
    timeout(Duration::from_secs(30), exercise_host_browser())
        .await
        .expect("host browser timed out");
}

async fn exercise_host_browser() {
    use axum::{Router, response::Html, routing::get};
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    std::fs::write(dir.join("cormac.js"), "").unwrap();
    std::fs::write(dir.join("cormac_bg.wasm"), "").unwrap();
    support::terminal_workspace(dir, dir);
    let (_host, mut local) = cormac_host::start(dir.into(), dir.into(), false).unwrap();
    local.set_web_assets(dir.into());
    let link = local.link().unwrap();
    let (origin, key) = link.split_once("/#").unwrap();
    let address = origin.strip_prefix("http://").unwrap();
    let mut req = format!("ws://{address}/v1/browser/5")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert("origin", origin.parse().unwrap());
    local
        .send(Request {
            version: VERSION,
            id: 1,
            command: Command::Change {
                revision: 1,
                edit: Edit::Open {
                    project: 1,
                    after: None,
                    content: PaneContent::Browser(String::new()),
                },
            },
        })
        .unwrap();
    let pane = loop {
        if let Some(reply) = local.reply() {
            break reply.focus.unwrap();
        }
        sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(pane, 5);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let page = Router::new().route("/",get(||async {
            ([("x-frame-options","DENY")], Html(r#"<title>Host</title>
            <input style="position:fixed;inset:0;width:300px;height:80px"
              oninput="location.hash=this.value"><script>onload=()=>location.hash="ready"</script>"#))
        }));
    let server = tokio::spawn(axum::serve(listener, page).into_future());
    // Native Linux and Windows use the same host directly, without loopback
    // authentication or a renderer in the UI process.
    {
        use cormac_core::browser::{Action, Output};
        let mut channel = local.desktop_browser(pane).unwrap();
        let dimensions = |bytes: Vec<u8>| {
            image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg)
                .into_dimensions()
                .unwrap()
        };
        channel.send(Action::Resize {
            width: 1100,
            height: 840,
            scale: 2,
        });
        channel.send(Action::Navigate { url: url.clone() });
        let (mut ready, mut frame) = (false, false);
        while !(ready && frame) {
            match channel.poll() {
                Some(Output::Frame(bytes)) => frame = dimensions(bytes) == (2200, 1680),
                Some(Output::Page { url: current, .. }) => {
                    ready = current == format!("{url}#ready")
                }
                Some(Output::Error(e)) => panic!("desktop browser failed: {e}"),
                None => sleep(Duration::from_millis(10)).await,
            }
        }
        let wait_frame = async |channel: &mut dyn browser::Channel, expected: (u32, u32)| {
            let mut last = None;
            let result = timeout(Duration::from_secs(4), async {
                loop {
                    match channel.poll() {
                        Some(Output::Frame(bytes)) => {
                            last = Some(dimensions(bytes));
                            if last == Some(expected) {
                                break;
                            }
                        }
                        Some(Output::Error(e)) => panic!("Browser failed: {e}"),
                        _ => sleep(Duration::from_millis(10)).await,
                    }
                }
            })
            .await;
            assert!(result.is_ok(), "expected {expected:?}, saw {last:?}");
            eprintln!("Verified {} × {} stream", expected.0, expected.1);
        };
        // Changing monitors must work even when CSS dimensions do not change.
        for scale in [1u8, 2] {
            channel.send(Action::Resize {
                width: 1100,
                height: 840,
                scale,
            });
            wait_frame(
                &mut *channel,
                (1100 * u32::from(scale), 840 * u32::from(scale)),
            )
            .await;
        }
        let spectator = local.desktop_browser(pane).unwrap();
        spectator.send(Action::Resize {
            width: 640,
            height: 480,
            scale: 1,
        });
        wait_frame(&mut *channel, (1280, 960)).await;
        drop(spectator);
        wait_frame(&mut *channel, (2200, 1680)).await;
    }
    eprintln!("Desktop Chromium returned a frame and navigation state");
    let mut ws = connect_async(req.clone()).await.unwrap().0;
    ws.send(Message::Text(key.into())).await.unwrap();
    {
        let action = json!({"type":"resize","width":640,"height":480});
        ws.send(Message::Text(action.to_string().into()))
            .await
            .unwrap();
    }
    let mut frame = false;
    let mut loaded = false;
    while !(frame && loaded) {
        match ws.next().await.unwrap().unwrap() {
            Message::Binary(b) => {
                frame = b.starts_with(&[0xff, 0xd8]);
            }
            Message::Text(s) => {
                let page: serde_json::Value = serde_json::from_str(&s).unwrap();
                assert!(page["error"].is_null(), "{page}");
                loaded = page["url"] == format!("{url}#ready");
            }
            _ => panic!("browser disconnected"),
        }
    }
    eprintln!("WebSocket Chromium returned a frame and navigation state");
    let mut observer = local.desktop_browser(pane).unwrap();
    observer.send(browser::Action::Resize {
        width: 1280,
        height: 960,
        scale: 1,
    });
    observer.send(browser::Action::Visible { visible: false });
    for event in ["down", "up"] {
        let action = json!({
            "type":"pointer", "event":event, "x":55, "y":32, "button":"left",
            "buttons":if event=="down"{1}else{0}, "clicks":1,"modifiers":0,"dx":0,"dy":0
        });
        ws.send(Message::Text(action.to_string().into()))
            .await
            .unwrap();
    }
    let action = json!({
        "type":"key","down":true,"key":"a","code":"KeyA","vk":65,"modifiers":0,"repeat":false
    });
    ws.send(Message::Text(action.to_string().into()))
        .await
        .unwrap();
    loop {
        if let Message::Text(s) = ws.next().await.unwrap().unwrap() {
            let page: serde_json::Value = serde_json::from_str(&s).unwrap();
            if page["url"] == format!("{url}#a") {
                break;
            }
        }
    }
    loop {
        if let Some(browser::Output::Page { url: current, .. }) = observer.poll()
            && current == format!("{url}#a")
        {
            break;
        }
        sleep(Duration::from_millis(10)).await;
    }
    drop(observer);
    eprintln!("Chromium accepted pointer and keyboard input");
    drop(ws);
    let mut ws = connect_async(req).await.unwrap().0;
    ws.send(Message::Text(key.into())).await.unwrap();
    loop {
        if let Message::Text(s) = ws.next().await.unwrap().unwrap() {
            let page: serde_json::Value = serde_json::from_str(&s).unwrap();
            assert_eq!(page["url"], format!("{url}#a"));
            break;
        }
    }
    let ctl = async |args: &[&str]| {
        let dir = dir.to_owned();
        let words = std::iter::once("browser")
            .chain(args.iter().copied())
            .map(str::to_string)
            .collect();
        let answer = tokio::task::spawn_blocking(move || cormac_host::invoke(&dir, words))
            .await
            .unwrap();
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"].clone()
    };
    assert_eq!(ctl(&["inspect"]).await["elements"][0]["index"], 1);
    assert_eq!(
        ctl(&["evaluate", "document.querySelector('input').value"]).await,
        "a"
    );
    ctl(&["click", "1"]).await;
    ctl(&["input", "1", "hello 'quoted'"]).await;
    assert_eq!(
        ctl(&["evaluate", "document.querySelector('input').value"]).await,
        "hello 'quoted'"
    );
    let path = dir.join("capture.png");
    ctl(&["screenshot", path.to_str().unwrap()]).await;
    assert!(std::fs::read(path).unwrap().starts_with(b"\x89PNG"));
    local.stop();
    while let Some(Ok(msg)) = ws.next().await {
        if msg.is_close() {
            break;
        }
    }
    assert_eq!(ctl(&["evaluate", "document.title"]).await, "Host");
    ctl(&["close", "--pane", "5", "--yes"]).await;
    for (i, name) in ["work", "other", "work"].into_iter().enumerate() {
        let info = ctl(&["open", &url, "--profile", name]).await;
        let id = info["pane"].to_string();
        loop {
            let current = ctl(&["evaluate", "document.title"]).await;
            if current == "Host" {
                break;
            }
            sleep(Duration::from_millis(50)).await;
        }
        let stored = ctl(&["evaluate", "localStorage.getItem('test')"]).await;
        let cookie = ctl(&["evaluate", "document.cookie"]).await;
        if i == 0 {
            ctl(&["evaluate", "localStorage.setItem('test','persisted'); document.cookie='fixture=verified; Max-Age=1200; SameSite=Lax'"]).await;
            assert_eq!(
                ctl(&["evaluate", "document.cookie"]).await,
                "fixture=verified"
            );
        } else if name == "work" {
            assert_eq!(stored, "persisted");
            assert_eq!(cookie, "fixture=verified");
        } else {
            assert!(stored.is_null());
            assert_eq!(cookie, "");
        }
        ctl(&["close", "--pane", &id, "--yes"]).await;
    }
    server.abort();
}
