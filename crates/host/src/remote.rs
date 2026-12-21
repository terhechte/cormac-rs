//! A browser pane owns one isolated renderer across viewer disconnects.
//! The wire protocol contains user actions, page state and JPEG frames only.
//! Engine-specific commands and process handles stay on the host.
use super::*;
use axum::extract::ws::Message;
use tokio::time::timeout;

fn browser_command(program: PathBuf) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("CORMAC_")
        {
            command.env_remove(key);
        }
    }
    command
}

mod chromium;
#[cfg(unix)]
mod unix;

#[cfg(windows)]
mod windows;
use cormac_core::browser::{Action, Output, Pointer};

mod hub;
mod pool;
pub(crate) use hub::Session;
use hub::{Desktop, Hub, Work, connect};
pub(crate) use pool::Pool;
use pool::Profile;
pub(crate) type ReplyTx = oneshot::Sender<Result<serde_json::Value, String>>;
pub(crate) enum Automation {
    Script(String),
    Screenshot,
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
        let changed = self.page.borrow().has_changed();
        if changed && let Some(event) = self.page.borrow_and_update().clone() {
            return Some(event);
        }
        if self.frame.borrow().has_changed() {
            return self
                .frame
                .borrow_and_update()
                .as_deref()
                .cloned()
                .map(Output::Frame);
        }
        None
    }
}
pub(super) fn desktop(service: &Service, pane: Id) -> Box<dyn cormac_core::browser::Channel> {
    Box::new(connect(service, pane))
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

pub(super) async fn serve(mut socket: wire::Socket, service: Service, pane: Id) {
    if !matches!(
        service
            .states
            .borrow()
            .workspace
            .pane(pane)
            .and_then(|p| p.content.as_ref()),
        Some(PaneContent::Browser(_))
    ) {
        return;
    }
    let Desktop {
        input: tx,
        mut page,
        mut frame,
    } = connect(&service, pane);
    loop {
        let event = tokio::select! {
            biased;
            changed=page.changed()=>{
                if changed.is_err(){break}
                page.borrow_and_update().clone()
            }
            changed=frame.changed()=>{
                if changed.is_err(){break}
                frame.borrow_and_update().as_deref().cloned().map(Output::Frame)
            }
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(data))) => {
                    let Ok(action) = serde_json::from_str::<Action>(&data) else { break };
                    if let Action::Navigate { url } = &action && web_address(url).is_none() { break }
                    if tx.try_send(action).is_err() { break }
                    None
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => None,
                _ => break,
            }
        };
        if let Some(event) = event
            && !matches!(
                timeout(Duration::from_secs(5), socket.send(message(event))).await,
                Ok(Ok(()))
            )
        {
            break;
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
            r#"{"type":"evaluate","text":"document.title"}"#,
            r#"{"type":"screenshot","path":"/tmp/x"}"#,
            r#"{"type":"navigate","extra":{},"url":"http://example.test/"}"#,
            r#"{"type":"resize","width":-1,"height":800}"#,
        ] {
            assert!(serde_json::from_str::<Action>(s).is_err());
        }
        assert!(serde_json::from_str::<Action>(r#"{"type":"back"}"#).is_ok());
    }
}
