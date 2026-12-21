//! Control a pane-owned Chromium instance through inherited pipes. No debugging
//! port, extensions, or changes to the platform sandbox.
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
    scale: u8,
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
            visible: false,
            scale: 0,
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
        // Apply the policy to the entire browser context before any navigation.
        self.call("Browser.setDownloadBehavior", json!({"behavior":"deny"}))
            .await
            .map_err(|_| Error::other("Chromium could not disable downloads."))?;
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
                json!({"format":"jpeg","quality":90,"everyNthFrame":1,"maxWidth": self.size.0*self.scale as u16,"maxHeight": self.size.1*self.scale as u16}),
            )
            .await?;
        } else {
            self.send("Page.stopScreencast", json!({})).await?;
        }
        Ok(())
    }

    async fn view(&mut self, view: Option<(u16, u16, u8)>) -> Result<()> {
        let Some((width, height, scale)) = view else {
            if self.visible {
                self.visible = false;
                self.stream().await?;
            }
            return Ok(());
        };
        if self.visible && (self.size, self.scale) == ((width, height), scale) {
            return Ok(());
        }
        // CDP fixes the capture bounds when a screencast starts. Restart it
        // after changing the emulated viewport, including scale-only changes.
        if self.visible {
            self.visible = false;
            self.stream().await?;
        }
        self.size = (width, height);
        self.scale = scale;
        self.send(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width":width,"height":height,"deviceScaleFactor":scale,"mobile":false
            }),
        )
        .await?;
        self.visible = true;
        self.stream().await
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
            Action::Visible { .. } | Action::Resize { .. } => {
                unreachable!("viewer geometry is combined by the hub")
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

    async fn event(&mut self, msg: Value, output: &mut Hub) -> Result<()> {
        let p = &msg["params"];
        match msg["method"].as_str() {
            Some("Page.screencastFrame") => {
                if self.visible
                    && let Some(data) = p["data"].as_str()
                {
                    let bytes = STANDARD.decode(data).map_err(Error::other)?;
                    output.emit(Output::Frame(bytes));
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
                output.emit(Output::Page {
                    url: url.into(),
                    title,
                    back: self.current > 0 && entries[self.current - 1]["url"] != "about:blank",
                    forward: self.current + 1 < entries.len(),
                });
            }
        }
        Ok(())
    }
    async fn automate(&mut self, hub: &mut Hub, op: Automation) -> Result<Value> {
        let id = match &op {
            Automation::Script(expression) => {
                self.send(
                    "Runtime.evaluate",
                    json!({
                        "expression":expression, "returnByValue":true, "awaitPromise":true,
                        "userGesture":true,"timeout":4000
                    }),
                )
                .await?
            }
            Automation::Screenshot => {
                self.send("Page.captureScreenshot", json!({"format":"png"}))
                    .await?
            }
        };
        loop {
            let msg = self.read().await?;
            if msg["id"] != id {
                self.event(msg, hub).await?;
                continue;
            }
            if let Some(error) = msg["error"]["message"].as_str() {
                return Err(Error::other(error.to_owned()));
            }
            let result = &msg["result"];
            if let Some(exception) = result.get("exceptionDetails") {
                let error = exception["exception"]["description"]
                    .as_str()
                    .unwrap_or("JavaScript failed");
                return Err(Error::other(error.to_owned()));
            }
            return Ok(match op {
                Automation::Script(_) => result["result"]["value"].clone(),
                Automation::Screenshot => json!({"png":result["data"]}),
            });
        }
    }

    async fn close(&mut self) {
        self.session = None;
        if self.send("Browser.close", json!({})).await.is_ok() {
            while self.read().await.is_ok() {}
        }
    }
}

pub(super) async fn run(
    hub: &mut Hub,
    input: impl AsyncWrite + Unpin,
    output: impl AsyncRead + Unpin,
    initial: Option<String>,
) -> Result<()> {
    let mut browser = Renderer::new(input, output);
    timeout(Duration::from_secs(8), browser.start()).await??;
    if let Some(url) = initial {
        browser.action(Action::Navigate { url }).await?;
    }
    loop {
        tokio::select! {
            msg = browser.read() => browser.event(msg?, hub).await?,
            work = hub.next() => match work {
                None=>{
                    let _=timeout(Duration::from_secs(3),browser.close()).await;
                    return Ok(())
                }
                Some(Work::Navigate(url))=>browser.action(Action::Navigate{url}).await?,
                Some(Work::View(view))=>browser.view(view).await?,
                Some(Work::Input(action))=>browser.action(action).await?,
                Some(Work::Local(op,reply))=>{
                    if reply.is_closed(){continue}
                    let result=timeout(Duration::from_secs(6),browser.automate(hub,op)).await
                        .map_err(|_|"Browser action timed out".to_string())
                        .and_then(|res|res.map_err(|e|e.to_string()));
                    let _=reply.send(result);
                }
                Some(Work::Attach(_))=>unreachable!(),
            }
        }
    }
}
