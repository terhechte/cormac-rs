//! The browser owns one WebSocket. The same hyperUI Terminal and AgentPanel
//! used on the Mac consume its messages through the normal workspace client.
use cormac_core::*;
use hyperui::terminal::{NetworkShell, ShellBridge, ShellRequest};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Mutex,
};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = Cormac)]
    fn epoch() -> u32;
    #[wasm_bindgen(js_namespace = Cormac)]
    fn take() -> JsValue;
    #[wasm_bindgen(js_namespace = Cormac)]
    fn submit(text: &str) -> bool;
    #[wasm_bindgen(js_namespace = Cormac)]
    fn write(bytes: &[u8]) -> bool;
    #[wasm_bindgen(js_namespace = Cormac)]
    fn connected();
    #[wasm_bindgen(js_namespace = Cormac)]
    fn resync();
    #[wasm_bindgen(js_namespace = Cormac)]
    fn incompatible();
}

#[derive(Deserialize)]
enum Packet {
    Snapshot(u32, Snapshot),
    Reply(Reply),
}

#[derive(Default)]
pub struct Browser {
    epoch: u32,
    pending: HashSet<Id>,
    replies: VecDeque<Reply>,
    // ShellBridge contains a single-consumer receiver, polled only by the UI.
    terminals: Mutex<HashMap<Id, Channel>>,
}
struct Channel {
    shell: Option<NetworkShell>,
    bridge: ShellBridge,
    output: u64,
    input: u64,
    size: Option<(u16, u16)>,
}

impl Default for Channel {
    fn default() -> Self {
        let (shell, bridge) = NetworkShell::channel();
        Self {
            shell: Some(shell),
            bridge,
            output: 0,
            input: 0,
            size: None,
        }
    }
}
impl Channel {
    fn send(&mut self, pane: Id, op: TerminalOp) -> bool {
        self.input += 1;
        write(
            &TerminalFrame {
                pane,
                sequence: self.input,
                op,
            }
            .encode(),
        )
    }
    fn flush(&mut self, id: Id) -> bool {
        while let Ok(request) = self.bridge.requests.try_recv() {
            match request {
                // Attaching a spectator must not resize a running terminal.
                ShellRequest::Resize(size) => self.size = Some((size.width, size.height)),
                ShellRequest::Input(data) => {
                    if let Some((w, h)) = self.size
                        && !self.send(id, TerminalOp::Resize(w, h))
                    {
                        return false;
                    }
                    for chunk in data.chunks(65536) {
                        if !self.send(id, TerminalOp::Input(chunk.to_vec())) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }
}
impl Client for Browser {
    type Shell = NetworkShell;
    fn send(&mut self, r: Request) -> Result<(), String> {
        if self.epoch == 0 || self.epoch != epoch() {
            return Err("Reconnecting to Cormac…".into());
        }
        let text = serde_json::to_string(&r).map_err(|e| e.to_string())?;
        if text.len() > 1024 * 1024 {
            return Err("Request exceeds 1 MiB".into());
        }
        if self.pending.len() >= 128 || !submit(&text) {
            return Err("Host is busy or disconnected".into());
        }
        self.pending.insert(r.id);
        Ok(())
    }
    fn reply(&mut self) -> Option<Reply> {
        self.replies.pop_front()
    }
    fn shell(&mut self, id: Id) -> Option<NetworkShell> {
        self.terminals.get_mut().unwrap().get_mut(&id)?.shell.take()
    }
    fn snapshot(&mut self) -> Option<Snapshot> {
        let current = epoch();
        let terminals = self.terminals.get_mut().unwrap();
        if self.epoch != current {
            // A new connection has fresh terminal sequences. Never resend an
            // uncertain edit, approval, prompt or keystroke after a disconnect.
            self.epoch = current;
            terminals.clear();
            for id in self.pending.drain() {
                self.replies.push_back(Reply {
                    id,
                    error: Some(
                        "Connection interrupted. Check the workspace before retrying.".into(),
                    ),
                    ..Default::default()
                });
            }
        }
        if current == 0 {
            return None;
        }
        let mut latest = None;
        // Bound each pass below the hyperUI bridge capacity. More frames
        // stay in the browser queue until the next render tick.
        for _ in 0..32 {
            let msg = take();
            if msg.is_undefined() {
                break;
            }
            if let Some(text) = msg.as_string() {
                match serde_json::from_str::<Packet>(&text) {
                    Ok(Packet::Snapshot(VERSION, s)) => {
                        let mut keep = HashSet::new();
                        for p in &s.workspace.projects {
                            for id in p
                                .panes()
                                .filter(|l| l.content.is_none() && l.agent.is_none())
                                .map(|l| l.id)
                                .chain(p.quick)
                            {
                                keep.insert(id);
                                terminals.entry(id).or_default();
                            }
                        }
                        terminals.retain(|id, _| keep.contains(id));
                        latest = Some(s);
                        connected();
                    }
                    Ok(Packet::Reply(r)) => {
                        if self.pending.remove(&r.id) {
                            self.replies.push_back(r)
                        }
                    }
                    _ => {
                        incompatible();
                        return None;
                    }
                }
            } else {
                let bytes = js_sys::Uint8Array::new(&msg).to_vec();
                let Some(TerminalFrame {
                    pane,
                    sequence,
                    op: TerminalOp::Output(data),
                }) = TerminalFrame::decode(&bytes)
                else {
                    incompatible();
                    return None;
                };
                // Output can race the snapshot that announces a brand new pane.
                let channel = terminals.entry(pane).or_default();
                if (channel.output != 0 && sequence != channel.output + 1)
                    || channel.bridge.output.try_send(Ok(data)).is_err()
                {
                    resync();
                    return None;
                }
                channel.output = sequence;
            }
        }
        for (&id, channel) in terminals.iter_mut() {
            if !channel.flush(id) {
                resync();
                break;
            }
        }
        latest
    }
}
