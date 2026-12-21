//! Control a disposable Chromium instance through inherited pipes. No debugging
//! port, profile reuse, extensions, or changes to the platform sandbox.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::io::{Error, Result};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

struct Renderer<W, R> {
    input: W,
    output: BufReader<R>,
    packet: Vec<u8>,
    sequence: u64,
    session: Option<String>,
    history: Vec<i64>,
    current: usize,
    size: (u16, u16),
    visible: bool,
}

impl<W: AsyncWrite + Unpin, R: AsyncRead + Unpin> Renderer<W, R> {
    fn new(input: W, output: R) -> Self {
        Self {
            input,
            output: BufReader::new(output),
            packet: Vec::new(),
            sequence: 0,
            session: None,
            history: vec![],
            current: 0,
            size: (880, 640),
            visible: true,
        }
    }

    async fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        self.sequence += 1;
        let mut msg = json!({"id":self.sequence,"method":method,"params":params});
        if let Some(session) = &self.session {
            msg["sessionId"] = json!(session);
        }
        let mut bytes = serde_json::to_vec(&msg)?;
        bytes.push(0);
        timeout(Duration::from_secs(3), self.input.write_all(&bytes)).await??;
        Ok(self.sequence)
    }

    // read_until appends to the same buffer when select cancels a partial read.
    async fn read(&mut self) -> Result<Value> {
        const LIMIT: usize = 16 * 1024 * 1024;
        let remaining = LIMIT - self.packet.len();
        let n = (&mut self.output)
            .take(remaining as u64)
            .read_until(0, &mut self.packet)
            .await?;
        if n == 0 || self.packet.pop() != Some(0) {
            return Err(Error::other("The host browser stopped responding."));
        }
        let data = serde_json::from_slice(&self.packet)?;
        self.packet.clear();
        Ok(data)
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.send(method, params).await?;
        loop {
            let msg = self.read().await?;
            if msg["id"] == id {
                if msg.get("error").is_some() {
                    return Err(Error::other("Could not start Chromium."));
                }
                return Ok(msg["result"].clone());
            }
        }
    }

    async fn start(&mut self) -> Result<()> {
        let targets = self.call("Target.getTargets", json!({})).await?;
        let page = targets["targetInfos"].as_array().and_then(|list| {
            list.iter()
                .find(|t| t["type"] == "page" && t["url"] == "about:blank")
        });
        let id = if let Some(page) = page {
            page["targetId"].clone()
        } else {
            self.call("Target.createTarget", json!({"url":"about:blank"}))
                .await?["targetId"]
                .clone()
        };
        let attached = self
            .call(
                "Target.attachToTarget",
                json!({"targetId":id,"flatten":true}),
            )
            .await?;
        self.session = Some(
            attached["sessionId"]
                .as_str()
                .ok_or_else(|| Error::other("Cannot attach to browser pane."))?
                .into(),
        );
        self.call("Page.enable", json!({})).await?;
        self.send("Page.setDownloadBehavior", json!({"behavior":"deny"}))
            .await?;
        self.send(
            "Emulation.setFocusEmulationEnabled",
            json!({"enabled":true}),
        )
        .await?;
        self.stream().await
    }

    async fn stream(&mut self) -> Result<()> {
        if self.visible {
            self.send(
                "Page.startScreencast",
                json!({"format":"jpeg","quality":84,"everyNthFrame":1}),
            )
            .await?;
        } else {
            self.send("Page.stopScreencast", json!({})).await?;
        }
        Ok(())
    }

    async fn action(&mut self, action: Action) -> Result<()> {
        let (method, params) = match action {
            Action::Navigate { url } => ("Page.navigate", json!({"url":url})),
            Action::Reload => ("Page.reload", json!({})),
            Action::Back | Action::Forward => {
                let next = if matches!(action, Action::Back) {
                    self.current.wrapping_sub(1)
                } else {
                    self.current + 1
                };
                let Some(id) = self.history.get(next) else {
                    return Ok(());
                };
                ("Page.navigateToHistoryEntry", json!({"entryId":id}))
            }
            Action::Visible { visible } => {
                if visible == self.visible {
                    return Ok(());
                }
                self.visible = visible;
                return self.stream().await;
            }
            Action::Resize {
                width,
                height,
                scale,
            } => {
                self.size = (width.clamp(120, 1920), height.clamp(64, 1440));
                let factor = if scale >= 2 && self.size.0 <= 960 && self.size.1 <= 800 {
                    2
                } else {
                    1
                };
                (
                    "Emulation.setDeviceMetricsOverride",
                    json!({
                        "width":self.size.0,"height":self.size.1,"deviceScaleFactor":factor,"mobile":false
                    }),
                )
            }
            Action::Paste { text } => ("Input.insertText", json!({"text":text})),
            Action::Pointer {
                event,
                x,
                y,
                button,
                buttons,
                clicks,
                modifiers,
                dx,
                dy,
            } => {
                let kind = match event {
                    Pointer::Down => "mousePressed",
                    Pointer::Up => "mouseReleased",
                    Pointer::Move => "mouseMoved",
                    Pointer::Wheel => "mouseWheel",
                };
                let mut p = json!({
                    "type":kind,"x":x.min(self.size.0-1),"y":y.min(self.size.1-1),
                    "button":button,"buttons":buttons & 7,"modifiers":modifiers & 15,
                    "clickCount":clicks.min(3)
                });
                if matches!(event, Pointer::Wheel) {
                    p["deltaX"] = json!(dx);
                    p["deltaY"] = json!(dy);
                }
                ("Input.dispatchMouseEvent", p)
            }
            Action::Key {
                down,
                code,
                key,
                vk,
                modifiers,
                repeat,
            } => {
                let text = if !down || modifiers & 6 != 0 {
                    ""
                } else if key == "Enter" {
                    "\r"
                } else if key.chars().count() == 1 {
                    &key
                } else {
                    ""
                };
                let kind = if !down {
                    "keyUp"
                } else if text.is_empty() {
                    "rawKeyDown"
                } else {
                    "keyDown"
                };
                (
                    "Input.dispatchKeyEvent",
                    json!({
                        "type":kind,"key":key,"code":code,"text":text,"windowsVirtualKeyCode":vk,
                        "modifiers":modifiers & 15,"autoRepeat":repeat
                    }),
                )
            }
        };
        self.send(method, params).await?;
        Ok(())
    }

    async fn event(&mut self, msg: Value, output: &mpsc::Sender<Output>) -> Result<()> {
        let p = &msg["params"];
        match msg["method"].as_str() {
            Some("Page.screencastFrame") => {
                if self.visible
                    && let Some(data) = p["data"].as_str()
                {
                    let bytes = STANDARD.decode(data).map_err(Error::other)?;
                    let _ = output.send(Output::Frame(bytes)).await;
                }
                self.send(
                    "Page.screencastFrameAck",
                    json!({"sessionId":p["sessionId"]}),
                )
                .await?;
            }
            Some(
                "Page.frameNavigated"
                | "Page.navigatedWithinDocument"
                | "Page.loadEventFired"
                | "Page.frameStoppedLoading",
            ) => {
                self.send("Page.getNavigationHistory", json!({})).await?;
            }
            Some("Page.javascriptDialogOpening") => {
                self.send("Page.handleJavaScriptDialog", json!({"accept":false}))
                    .await?;
            }
            Some(
                "Inspector.detached" | "Inspector.targetCrashed" | "Target.detachedFromTarget",
            ) => {
                return Err(Error::other("The host page closed. Reload to restart it."));
            }
            _ => {}
        }
        let result = &msg["result"];
        if let Some(entries) = result["entries"].as_array() {
            self.history = entries.iter().filter_map(|e| e["id"].as_i64()).collect();
            self.current = result["currentIndex"].as_u64().unwrap_or_default() as usize;
            if let Some(entry) = entries.get(self.current)
                && let Some(url) = entry["url"].as_str().and_then(web_address)
            {
                let title = entry["title"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(160)
                    .collect();
                let _ = output
                    .send(Output::Page {
                        url: url.into(),
                        title,
                        back: self.current > 0 && entries[self.current - 1]["url"] != "about:blank",
                        forward: self.current + 1 < entries.len(),
                    })
                    .await;
            }
        }
        Ok(())
    }
}

pub(super) async fn run(
    mut session: Session,
    input: impl AsyncWrite + Unpin,
    output: impl AsyncRead + Unpin,
) -> Result<()> {
    let mut browser = Renderer::new(input, output);
    timeout(Duration::from_secs(12), browser.start()).await??;
    loop {
        tokio::select! {
            msg = browser.read() => browser.event(msg?, &session.output).await?,
            action = session.input.recv() => {
                let Some(action) = action else {return Ok(())};
                browser.action(action).await?;
            }
        }
    }
}
