use super::Signal;
use base64::Engine as _;
use cormac_core::*;
use hui_acp::{
    Engine, Launch,
    schema::*,
    session::{Command as Action, Event},
};
use std::path::Path;
use tokio::sync::{mpsc, oneshot};

// Finder supplies a minimal PATH. Extend it only for the agent and its tools.
pub fn environment(mut launch: Launch, env: &[(String, String)]) -> Launch {
    let path = launch
        .env
        .get("PATH")
        .cloned()
        .or_else(|| std::env::var("PATH").ok())
        .unwrap_or_default();
    let mut paths = std::env::split_paths(&path)
        .filter(|p| p.is_absolute())
        .collect::<Vec<_>>();
    if let Some(home) = std::env::home_dir() {
        paths.extend([
            home.join(".cargo/bin"),
            home.join(".local/bin"),
            home.join("bin"),
        ]);
    }
    #[cfg(unix)]
    paths.extend([
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        "/usr/bin".into(),
        "/bin".into(),
    ]);
    for (key, value) in env {
        if key == "PATH" {
            paths.splice(0..0, std::env::split_paths(value));
        } else {
            launch.env.insert(key.clone(), value.clone());
        }
    }
    if let Ok(path) = std::env::join_paths(paths)
        && let Ok(path) = path.into_string()
    {
        launch.env.insert("PATH".into(), path);
    }
    launch
}

pub struct Worker {
    send: mpsc::Sender<Action>,
    pub generation: u64,
    pub pending: Option<oneshot::Sender<Option<String>>>,
}
impl Worker {
    pub fn spawn(
        id: Id,
        generation: Id,
        root: String,
        agent: cormac_core::Agent,
        launch: Result<Launch, String>,
        events: mpsc::UnboundedSender<Signal>,
    ) -> Self {
        let (send, commands) = mpsc::channel(8);
        tokio::task::spawn_local(async move {
            let tx = events.clone();
            let engine = Engine::new(Implementation::new("Cormac", env!("CARGO_PKG_VERSION")));
            let result = match launch {
                Ok(l) => {
                    engine
                        .session(&l, Path::new(&root), agent.session, commands, move |e| {
                            let _ = tx.send(Signal::Agent(id, generation, Box::new(e)));
                        })
                        .await
                }
                Err(e) => Err(e),
            };
            let _ = events.send(Signal::Exit(
                id,
                generation,
                result.err().unwrap_or_else(|| "Session closed".to_string()),
            ));
        });
        Self {
            send,
            generation,
            pending: None,
        }
    }
    pub fn send(&self, c: Action) -> Result<(), String> {
        self.send.try_send(c).map_err(|e| e.to_string())
    }
    pub fn act(&mut self, chat: &mut Chat, cmd: Command) -> Result<(), String> {
        if !chat.ready {
            return Err("Agent is not connected".into());
        }
        match cmd {
            Command::Approve(_, id, option) => {
                let item = chat
                    .permission
                    .as_ref()
                    .filter(|p| p.id == id)
                    .ok_or("Approval expired")?;
                if !item.choices.iter().any(|(key, _)| key == &option) {
                    return Err("Unknown permission choice".into());
                }
                self.pending
                    .take()
                    .ok_or("Approval expired")?
                    .send(Some(option))
                    .map_err(|_| "Approval expired")?;
                chat.permission = None;
                chat.attention = false;
                chat.status = "Working".into();
            }
            Command::Cancel(_) if !chat.busy => return Err("Turn already ended".into()),
            Command::Cancel(_) => {
                self.send(Action::Cancel)?;
                chat.status = "Cancelling".into();
                chat.permission = None;
                self.pending = None;
            }
            _ if chat.busy => return Err("Wait for this turn to finish".into()),
            Command::Prompt(_, mut text, paths) => {
                if text.trim().is_empty() {
                    return Err("Enter a prompt".into());
                }
                if paths.len() > 8 {
                    return Err("Attach up to eight files per prompt".into());
                }
                let mut blocks = vec![ContentBlock::Text(TextContent::new(text.clone()))];
                for path in paths {
                    let file = Path::new(&path);
                    let meta = file.metadata().map_err(|e| e.to_string())?;
                    if !meta.is_file() || meta.len() > 5 * 1024 * 1024 {
                        return Err("Choose a file up to 5 MB".into());
                    }
                    let data = std::fs::read(file).map_err(|e| e.to_string())?;
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    let ext = file
                        .extension()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase();
                    let content = match ext.as_str() {
                        "png" | "jpg" | "jpeg" | "webp" | "gif" => {
                            if !chat.images {
                                return Err("Agent does not support image prompts".into());
                            }
                            let mime = if ext == "jpg" { "jpeg" } else { &ext };
                            ContentBlock::Image(ImageContent::new(
                                base64::engine::general_purpose::STANDARD.encode(data),
                                format!("image/{mime}"),
                            ))
                        }
                        _ => ContentBlock::Text(TextContent::new(format!(
                            "Attached file {name}\n{}",
                            String::from_utf8(data)
                                .map_err(|_| "Choose text or a supported image")?
                        ))),
                    };
                    blocks.push(content);
                    text.push_str(&format!("\n[{name}]"));
                }
                self.send(Action::Prompt(blocks))?;
                chat.lines.push(Line {
                    tool: None,
                    label: "You".into(),
                    text,
                });
                chat.busy = true;
                chat.attention = false;
                chat.status = "Working".into()
            }
            Command::Model(_, ref m) if !chat.models.iter().any(|(id, _)| id == m) => {
                return Err("Unsupported model".into());
            }
            Command::Mode(_, ref m) if !chat.modes.iter().any(|(id, _)| id == m) => {
                return Err("Unsupported mode".into());
            }
            Command::Model(_, m) => self.send(Action::Model(m))?,
            Command::Mode(_, m) => self.send(Action::Mode(m))?,
            Command::Effort(_, ref m) if !chat.efforts.iter().any(|(id, _)| id == m) => {
                return Err("Unsupported reasoning effort".into());
            }
            Command::Effort(_, m) => self.send(Action::Effort(m))?,
            _ => return Err("Invalid agent command".into()),
        }
        Ok(())
    }
    pub fn handle(&mut self, c: &mut Chat, a: &mut cormac_core::Agent, event: Event, token: u64) {
        match event {
            Event::Ready {
                id,
                resumed,
                images,
                model,
                effort,
                modes,
            } => {
                let lost = a.session.is_some() && !resumed;
                if lost {
                    c.lines.clear();
                    c.lines.push(Line {
                        tool: None,
                        label: "Cormac".into(),
                        text: "Previous session unavailable. Started a new conversation.".into(),
                    })
                }
                a.session = Some(id);
                c.images = images;
                c.ready = true;
                c.status = if resumed { "Resumed" } else { "Ready" }.into();
                if let Some(m) = model {
                    c.models = m
                        .groups
                        .into_iter()
                        .flat_map(|g| g.choices)
                        .map(|v| (v.value, v.label))
                        .collect();
                    if !a.model.is_empty()
                        && c.models.iter().any(|(k, _)| *k == a.model)
                        && m.current != a.model
                    {
                        let _ = self.send(Action::Model(a.model.clone()));
                    }
                    a.model = m.current;
                }
                if let Some(m) = effort {
                    c.efforts = m
                        .groups
                        .into_iter()
                        .flat_map(|g| g.choices)
                        .map(|v| (v.value, v.label))
                        .collect();
                    if m.current != a.effort && c.efforts.iter().any(|(id, _)| *id == a.effort) {
                        let _ = self.send(Action::Effort(a.effort.clone()));
                    }
                    a.effort = m.current;
                }
                if let Some(m) = modes {
                    c.mode = m.current_mode_id.to_string();
                    c.modes = m
                        .available_modes
                        .into_iter()
                        .map(|m| (m.id.to_string(), m.name))
                        .collect();
                    if a.mode != c.mode && c.modes.iter().any(|(id, _)| *id == a.mode) {
                        let _ = self.send(Action::Mode(a.mode.clone()));
                    }
                    a.mode.clone_from(&c.mode);
                }
            }
            Event::Model(m) => a.model = m,
            Event::Mode(m) => {
                a.mode.clone_from(&m);
                c.mode = m
            }
            Event::Effort(e) => a.effort = e,
            Event::Update(update) => match update {
                SessionUpdate::AgentMessageChunk(chunk) => append(c, "Agent", chunk.content),
                SessionUpdate::UserMessageChunk(chunk) => append(c, "You", chunk.content),
                SessionUpdate::ToolCall(t) => {
                    let mut line = Line {
                        label: "Tool".into(),
                        text: t.title,
                        tool: Some(Box::new(cormac_core::Tool {
                            id: t.tool_call_id.to_string(),
                            ..Default::default()
                        })),
                    };
                    update_tool(
                        &mut line,
                        Some(t.kind),
                        Some(t.status),
                        t.raw_input,
                        t.raw_output,
                        Some(t.content),
                    );
                    c.lines.push(line);
                }
                SessionUpdate::ToolCallUpdate(t) => {
                    let id = t.tool_call_id.to_string();
                    let f = t.fields;
                    if let Some(line) = c
                        .lines
                        .iter_mut()
                        .rev()
                        .find(|line| line.tool.as_ref().is_some_and(|tool| tool.id == id))
                    {
                        if let Some(title) = f.title {
                            line.text = title
                        }
                        update_tool(line, f.kind, f.status, f.raw_input, f.raw_output, f.content);
                    }
                    if let Some(status) = f.status {
                        c.status = format!("Tool {status:?}")
                    }
                }
                SessionUpdate::Plan(plan) => c.lines.push(Line {
                    tool: None,
                    label: "Plan".into(),
                    text: plan
                        .entries
                        .iter()
                        .map(|e| format!("{:?}  {}", e.status, e.content))
                        .collect::<Vec<_>>()
                        .join("\n"),
                }),
                SessionUpdate::CurrentModeUpdate(m) => {
                    c.mode = m.current_mode_id.to_string();
                    a.mode.clone_from(&c.mode)
                }
                _ => {}
            },
            Event::Permission(req, reply) => {
                if self.pending.is_some() {
                    let _ = reply.send(None);
                    return;
                }
                let title = req
                    .tool_call
                    .fields
                    .title
                    .unwrap_or_else(|| "Run agent tool".into());
                c.permission = Some(Permission {
                    id: token,
                    title,
                    choices: req
                        .options
                        .into_iter()
                        .map(|o| {
                            (
                                o.option_id.to_string(),
                                format!("{} ({:?})", o.name, o.kind),
                            )
                        })
                        .collect(),
                });
                self.pending = Some(reply);
                c.attention = true;
                c.status = "Approval required".into()
            }
            Event::Finished(_) | Event::Error(_) => {
                c.status = match event {
                    Event::Error(e) => e,
                    Event::Finished(StopReason::Cancelled) => "Cancelled".into(),
                    _ => "Completed".into(),
                };
                c.busy = false;
                c.attention = true;
                c.permission = None;
                self.pending = None;
            }
        }
    }
}
fn append(c: &mut Chat, label: &str, content: ContentBlock) {
    if let ContentBlock::Text(t) = content {
        if let Some(last) = c.lines.last_mut()
            && last.label == label
        {
            last.text.push_str(&t.text)
        } else {
            c.lines.push(Line {
                tool: None,
                label: label.into(),
                text: t.text,
            })
        }
    }
}

fn bounded(mut text: String) -> String {
    const LIMIT: usize = 16 * 1024;
    if text.len() > LIMIT {
        text.truncate(text.floor_char_boundary(LIMIT));
        text.push_str("\n… truncated");
    }
    text
}

fn update_tool(
    line: &mut Line,
    kind: Option<ToolKind>,
    status: Option<ToolCallStatus>,
    input: Option<serde_json::Value>,
    output: Option<serde_json::Value>,
    content: Option<Vec<ToolCallContent>>,
) {
    let Some(tool) = line.tool.as_mut() else {
        return;
    };
    if let Some(k) = kind {
        tool.kind = format!("{k:?}");
    }
    if let Some(s) = status {
        tool.status = match s {
            ToolCallStatus::InProgress => "Running".into(),
            other => format!("{other:?}"),
        };
    }
    if let Some(v) = input {
        tool.input = bounded(format!("{v:#}"));
    }
    let mut text = String::new();
    for block in content.unwrap_or_default() {
        match block {
            ToolCallContent::Content(c) => {
                if let ContentBlock::Text(t) = c.content {
                    text.push_str(&t.text)
                }
            }
            ToolCallContent::Diff(d) => text.push_str(&format!(
                "{}\nBefore\n{}\nAfter\n{}",
                d.path.display(),
                d.old_text.unwrap_or_default(),
                d.new_text
            )),
            _ => continue,
        }
        text.push('\n');
        if text.len() > 16384 {
            break;
        }
    }
    if !text.is_empty() {
        tool.output = bounded(text)
    } else if let Some(v) = output {
        tool.output = bounded(format!("{v:#}"));
    }
}
