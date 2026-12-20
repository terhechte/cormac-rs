//! A browser pane owns one isolated renderer for the lifetime of its socket.
//! The wire protocol contains user actions, page state and JPEG frames only.
//! Engine-specific commands and process handles stay on the host.
use super::*;
use axum::extract::ws::{Message, WebSocket};
use serde::Deserialize;
use tokio::{sync::Semaphore, time::timeout};

#[cfg(unix)]
mod chromium;
#[cfg(unix)]
mod unix;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Action {
    Navigate {
        url: String,
    },
    Resize {
        width: u16,
        height: u16,
    },
    Visible {
        visible: bool,
    },
    Back,
    Forward,
    Reload,
    Pointer {
        event: Pointer,
        x: u16,
        y: u16,
        button: Button,
        buttons: u8,
        clicks: u8,
        modifiers: u8,
        dx: i16,
        dy: i16,
    },
    Key {
        down: bool,
        code: String,
        key: String,
        vk: u16,
        modifiers: u8,
        repeat: bool,
    },
    Paste {
        text: String,
    },
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Pointer {
    Down,
    Up,
    Move,
    Wheel,
}
#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Button {
    Left,
    Middle,
    Right,
    None,
}

enum Output {
    Frame(Vec<u8>),
    Page {
        url: String,
        title: String,
        back: bool,
        forward: bool,
    },
    Error(String),
}

/// Engine boundary. Platform implementations consume the same typed input and
/// emit the same frames, regardless of how the platform starts the renderer.
struct Session {
    input: mpsc::Receiver<Action>,
    output: mpsc::Sender<Output>,
}
impl Session {
    async fn run(self) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            let (_process, input, output) = unix::spawn()?;
            chromium::run(self, input, output).await
        }
        #[cfg(not(unix))]
        {
            Err(std::io::Error::other(
                "Host browsing needs a browser backend for this platform.",
            ))
        }
    }
}

fn message(event: Output) -> Message {
    use serde_json::json;
    let body = match event {
        Output::Frame(bytes) => return Message::Binary(bytes.into()),
        Output::Page {
            url,
            title,
            back,
            forward,
        } => json!({
            "url":url, "title":title, "back":back, "forward":forward
        }),
        Output::Error(error) => json!({"error":error}),
    };
    Message::Text(body.to_string().into())
}

pub(super) async fn serve(
    mut socket: WebSocket,
    mut states: watch::Receiver<Arc<Snapshot>>,
    pane: Id,
    slots: Arc<Semaphore>,
) {
    let exists = |state: &Snapshot| {
        matches!(
            state.workspace.pane(pane).and_then(|p| p.content.as_ref()),
            Some(PaneContent::Browser(_))
        )
    };
    if !exists(&states.borrow_and_update()) {
        return;
    }
    let Ok(_slot) = slots.try_acquire_owned() else {
        let _ = socket
            .send(message(Output::Error(
                "Four Host panes are already running. Close one or switch it to Embed.".into(),
            )))
            .await;
        return;
    };
    let (tx, input) = mpsc::channel(128);
    let (output, mut rx) = mpsc::channel(3);
    let session = Session { input, output }.run();
    tokio::pin!(session);
    loop {
        tokio::select! {
            result = &mut session => {
                if let Err(e) = result {
                    let _ = socket.send(message(Output::Error(e.to_string()))).await;
                }
                break
            }
            changed = states.changed() => {
                if changed.is_err() || !exists(&states.borrow_and_update()) { break }
            }
            event = rx.recv() => {
                let Some(event) = event else { break };
                if !matches!(timeout(Duration::from_secs(5),socket.send(message(event))).await, Ok(Ok(()))) { break }
            }
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(data))) => {
                    let Ok(action) = serde_json::from_str::<Action>(&data) else { break };
                    if let Action::Navigate { url } = &action && web_address(url).is_none() { break }
                    if tx.try_send(action).is_err() { break }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_typed_browser_input_is_accepted() {
        for s in [
            r#"{"type":"command","method":"anything"}"#,
            r#"{"type":"navigate","extra":{},"url":"http://example.test/"}"#,
            r#"{"type":"resize","width":-1,"height":800}"#,
        ] {
            assert!(serde_json::from_str::<Action>(s).is_err());
        }
        assert!(serde_json::from_str::<Action>(r#"{"type":"back"}"#).is_ok());
    }
}
