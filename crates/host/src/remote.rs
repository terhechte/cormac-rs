//! A browser pane owns one isolated renderer for the lifetime of its socket.
//! The wire protocol contains user actions, page state and JPEG frames only.
//! Engine-specific commands and process handles stay on the host.
use super::*;
use axum::extract::ws::Message;
use tokio::{sync::Semaphore, time::timeout};

mod chromium;
#[cfg(unix)]
mod unix;

#[cfg(windows)]
mod windows;
use cormac_core::browser::{Action, Output, Pointer};

/// Engine boundary. Platform implementations consume the same typed input and
/// emit the same frames, regardless of how the platform starts the renderer.
pub(super) struct Session {
    input: mpsc::Receiver<Action>,
    output: mpsc::Sender<Output>,
}
impl Session {
    async fn run(self) -> std::io::Result<()> {
        #[cfg(unix)]
        let (_process, input, output) = unix::spawn()?;
        #[cfg(windows)]
        let (_process, input, output) = windows::spawn()?;
        chromium::run(self, input, output).await
    }
}

struct Desktop {
    input: mpsc::Sender<Action>,
    output: mpsc::Receiver<Output>,
}
impl cormac_core::browser::Channel for Desktop {
    fn send(&self, event: Action) {
        if let Action::Navigate { url } = &event
            && web_address(url).is_none()
        {
            return;
        }
        let _ = self.input.try_send(event);
    }
    fn poll(&mut self) -> Option<Output> {
        self.output.try_recv().ok()
    }
}
pub(super) fn desktop(service: &Service) -> Box<dyn cormac_core::browser::Channel> {
    let (tx, input) = mpsc::channel(128);
    let (output, rx) = mpsc::channel(3);
    let _ = service.tx.send(Signal::Browser(Session { input, output }));
    Box::new(Desktop {
        input: tx,
        output: rx,
    })
}
pub(super) fn start(session: Session, slots: Arc<Semaphore>) {
    tokio::spawn(async move {
        let sender = session.output.clone();
        let Ok(_permit) = slots.try_acquire_owned() else {
            let _ = sender
                .send(Output::Error(
                    "Four browser sessions are open. Close a browser card and retry.".into(),
                ))
                .await;
            return;
        };
        tokio::select! {
            _=sender.closed()=>{},
            res=session.run()=>if let Err(err)=res {
                let _=sender.send(Output::Error(err.to_string())).await;
            },
        }
    });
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
    mut socket: wire::Socket,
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
