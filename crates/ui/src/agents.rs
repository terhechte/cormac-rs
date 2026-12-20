//! Agent management for both viewers. The catalog belongs to this client,
//! while installations, profiles and sessions belong to the host.
use super::*;
use cormac_core::RegistryEntry;

#[derive(Default)]
pub(super) struct Manager {
    entries: Vec<RegistryEntry>,
    pending: Option<(Id, String)>,
    message: String,
    probe: Option<String>,
}
#[derive(Clone, Debug)]
pub(super) enum Screen {
    Catalog,
    Review(String),
    Profile(String),
    Field(String, Field),
    Remove(String),
    Fresh(Id),
    Tools(Id),
}
#[derive(Clone, Copy, Debug)]
pub(super) enum Field {
    Name,
    Command,
    Model,
    Mode,
    Effort,
}
impl Field {
    fn title(self) -> &'static str {
        match self {
            Self::Name => "Display name",
            Self::Command => "Executable and arguments",
            Self::Model => "Default model",
            Self::Mode => "Default mode",
            Self::Effort => "Default reasoning effort",
        }
    }
}
#[derive(Clone, Debug)]
pub(super) enum Task {
    Browse,
    Refresh,
    Install(String, String),
    Probe(String),
    Save,
    Remove(String),
    Tool(Id, usize),
    Defaults(Id),
}

pub fn heading(v: &View, s: &Screen) -> String {
    match s {
        Screen::Catalog => format!("ACP Registry    ·    {}", v.manager.entries.len()),
        Screen::Profile(key) => v.state.workspace.settings.profile_name(key).to_owned(),
        Screen::Field(_, f) => f.title().into(),
        Screen::Remove(_) => "Remove this profile from the picker?".into(),
        Screen::Fresh(_) => "Start a new session in this pane?".into(),
        Screen::Tools(_) => "Tool calls".into(),
        Screen::Review(id) => v.manager.entries.iter().find(|e| &e.id == id).map_or_else(
            || "ACP Registry".into(),
            |e| format!("{}   ·   {}", e.name, e.version),
        ),
    }
}
fn value(v: &View, key: &str, field: Field) -> String {
    let p = v
        .state
        .workspace
        .settings
        .preferences
        .agents
        .get(key)
        .cloned()
        .unwrap_or_default();
    match field {
        Field::Command => key.to_owned(),
        Field::Name => p.name,
        Field::Model => p.model,
        Field::Mode => p.mode,
        Field::Effort => p.effort,
    }
}
pub fn prefill(v: &View, s: &Screen) -> String {
    match s {
        Screen::Field(key, f) => value(v, key, *f),
        _ => String::new(),
    }
}
pub fn rows(v: &View, s: &Screen) -> menus::Menu {
    use Action::{Ignore, Manage, NewCard, Send, Show};
    use Overlay::Agents;
    let mut rows = Vec::new();
    let mut add = |name: &str, hint: &str, action| rows.push((name.into(), hint.into(), action));
    let m = &v.manager;
    let settings = &v.state.workspace.settings;
    let status = if matches!((s,&m.probe),(Screen::Profile(key),Some(probe)) if key==probe)
        || (matches!(s, Screen::Catalog) && m.probe.is_none())
    {
        m.pending
            .as_ref()
            .map_or(m.message.as_str(), |(_, text)| text)
    } else {
        ""
    };
    match s {
        Screen::Catalog => {
            let query = v.input.trim().to_lowercase();
            if !status.is_empty() && query.is_empty() {
                add(status, "", Ignore);
            }
            for e in &m.entries {
                if !query.is_empty()
                    && !format!("{} {} {}", e.name, e.id, e.description)
                        .to_lowercase()
                        .contains(&query)
                {
                    continue;
                }
                let state = match &e.installed {
                    Some(version) if version == &e.version => "Installed",
                    Some(_) => "Update",
                    None if e.requirement.is_some() => "Requirements",
                    None => e.source.split('·').next().unwrap_or("Review").trim(),
                };
                add(
                    &format!("{}   ·   {}", e.name, e.version),
                    state,
                    Show(Agents(Screen::Review(e.id.clone()))),
                );
            }
            if query.is_empty() && m.pending.is_none() {
                add("Refresh registry", "", Manage(Task::Refresh));
            }
        }
        Screen::Review(id) => {
            let Some(e) = m.entries.iter().find(|e| &e.id == id) else {
                return vec![(
                    "Refresh registry".into(),
                    String::new(),
                    Manage(Task::Refresh),
                )];
            };
            let key = format!("@registry/{id}");
            add("Back to registry", "", Show(Agents(Screen::Catalog)));
            if let Some(version) = &e.installed {
                add(&format!("Installed version {version}"), "", Ignore);
                if settings.profiles.contains(&key) {
                    add("Start agent", "New card", NewCard(false, Some(key.clone())));
                    add("Configure profile", "", Show(Agents(Screen::Profile(key))));
                }
            }
            for line in draw::lines(&e.description, v.size.x).into_iter().take(3) {
                add(&line, "", Ignore);
            }
            add(&e.source, "Source", Ignore);
            if let Some(site) = &e.website {
                add(site, "Website", Ignore);
            }
            if let Some(error) = &e.requirement {
                add(error, "Unavailable", Ignore);
            } else if let Some((_, wait)) = &m.pending {
                add(wait, "", Ignore)
            } else {
                add(
                    "Installation runs this agent on your Mac to verify ACP support.",
                    "",
                    Ignore,
                );
                let label = if e.installed.is_some() {
                    "Install again"
                } else {
                    "Install and verify"
                };
                add(
                    label,
                    &e.version,
                    Manage(Task::Install(id.clone(), e.version.clone())),
                );
            }
        }
        Screen::Profile(key) => {
            if !settings.profiles.contains(key) {
                add("This profile is no longer available.", "", Ignore);
                return rows;
            }
            add("Start agent", "New card", NewCard(false, Some(key.clone())));
            add(
                "Check ACP connection",
                "Initialize",
                Manage(Task::Probe(key.clone())),
            );
            if !status.is_empty() {
                add(status, "", Ignore);
            }
            for f in [
                Field::Name,
                Field::Command,
                Field::Model,
                Field::Mode,
                Field::Effort,
            ] {
                if matches!(f, Field::Command) && key.starts_with("@registry/") {
                    add(key, "Managed", Ignore);
                    continue;
                }
                let current = value(v, key, f);
                add(
                    f.title(),
                    if current.is_empty() {
                        "Automatic"
                    } else {
                        &current
                    },
                    Show(Agents(Screen::Field(key.clone(), f))),
                );
            }
            add(
                "Remove profile…",
                "",
                Show(Agents(Screen::Remove(key.clone()))),
            );
        }
        Screen::Remove(key) => {
            add(
                "Keep profile",
                "Esc",
                Show(Agents(Screen::Profile(key.clone()))),
            );
            add(
                "Remove from picker",
                "Keep existing cards",
                Manage(Task::Remove(key.clone())),
            );
        }
        Screen::Field(..) => add("Save", "Return", Manage(Task::Save)),
        Screen::Fresh(id) => {
            add("Keep this conversation", "Esc", Show(Overlay::Options(*id)));
            add(
                "Start fresh",
                "Clear visible transcript",
                Send(Command::RestartAgent {
                    pane: *id,
                    fresh: true,
                }),
            );
        }
        Screen::Tools(id) => {
            if let Some(chat) = v.state.chats.get(id) {
                for (i, line) in chat.lines.iter().enumerate().rev() {
                    if let Some(t) = &line.tool {
                        add(
                            &line.text,
                            &format!("{} · {}", t.kind, t.status),
                            Manage(Task::Tool(*id, i)),
                        );
                    }
                }
            }
        }
    }
    rows
}
fn request(v: &mut View, port: &mut Port, cmd: Command, label: String) {
    if v.manager.pending.is_some() {
        v.error("Wait for the current agent operation to finish".into());
        return;
    }
    v.manager.probe = if let Command::ProbeAgent(key) = &cmd {
        Some(key.clone())
    } else {
        None
    };
    let id = v.request(port, cmd);
    if id != 0 {
        v.manager.pending = Some((id, label));
        v.manager.message.clear();
    }
}
pub fn receive(v: &mut View, r: &mut Reply) -> bool {
    if !v
        .manager
        .pending
        .as_ref()
        .is_some_and(|(id, _)| *id == r.id)
    {
        return false;
    }
    v.manager.pending = None;
    v.dirty = true;
    if let Some(err) = r.error.take() {
        v.manager.message = "Operation failed. Please retry.".into();
        v.error(err);
    } else if let Some(entries) = r.catalog.take() {
        v.manager.entries = entries;
        v.manager.message.clear();
    } else {
        v.manager.message = "ACP handshake succeeded".into();
    }
    true
}
pub fn act(v: &mut View, port: &mut Port, task: Task) {
    use Overlay::Agents;
    use Task::*;
    v.toast.clear();
    v.dirty = true;
    match task {
        Browse | Refresh => {
            v.open(Agents(Screen::Catalog));
            if v.manager.pending.is_none()
                && (matches!(task, Refresh) || v.manager.entries.is_empty())
            {
                request(
                    v,
                    port,
                    Command::Registry,
                    "Loading the ACP registry…".into(),
                );
            }
        }
        Install(id, version) => request(
            v,
            port,
            Command::InstallAgent { id, version },
            "Installing and verifying on the Mac…".into(),
        ),
        Probe(key) => request(
            v,
            port,
            Command::ProbeAgent(key),
            "Checking ACP compatibility…".into(),
        ),
        Tool(id, i) => {
            if let Some(line) = v.state.chats.get(&id).and_then(|c| c.lines.get(i))
                && let Some(t) = &line.tool
            {
                v.detail = format!("{}\n\n{}", line.text, t.detail());
                v.last_search = 0;
                v.open(Overlay::ToolDetail);
            }
        }
        Save | Remove(_) | Defaults(_) => {
            let mut s = v.state.workspace.settings.clone();
            let next = match task {
                Remove(key) => {
                    s.profiles.retain(|p| p != &key);
                    s.preferences.agents.remove(&key);
                    Overlay::Settings
                }
                Defaults(id) => {
                    let Some(a) = v.state.workspace.pane(id).and_then(|p| p.agent.as_ref()) else {
                        return;
                    };
                    if !s.profiles.contains(&a.launch) {
                        v.error("This profile is no longer in the picker".into());
                        return;
                    }
                    let profile = s.preferences.agents.entry(a.launch.clone()).or_default();
                    profile.model.clone_from(&a.model);
                    profile.mode.clone_from(&a.mode);
                    profile.effort.clone_from(&a.effort);
                    Agents(Screen::Profile(a.launch.clone()))
                }
                Save => {
                    let Some(Agents(Screen::Field(key, f))) = v.overlay.clone() else {
                        return;
                    };
                    let Some(index) = s.profiles.iter().position(|p| p == &key) else {
                        v.error("Profile has changed".into());
                        return;
                    };
                    let text = v.input.trim().to_owned();
                    let mut data = s.preferences.agents.remove(&key).unwrap_or_default();
                    let mut new_key = key;
                    match f {
                        Field::Name => data.name = text,
                        Field::Command => {
                            if text.is_empty()
                                || text.starts_with("@registry/")
                                || (text != new_key && s.profiles.contains(&text))
                            {
                                v.error("Use a unique ACP command".into());
                                return;
                            }
                            s.profiles[index] = text.clone();
                            new_key = text;
                        }
                        Field::Model => data.model = text,
                        Field::Mode => data.mode = text,
                        Field::Effort => data.effort = text,
                    }
                    s.preferences.agents.insert(new_key.clone(), data);
                    Agents(Screen::Profile(new_key))
                }
                _ => unreachable!(),
            };
            v.edit(port, Edit::Settings(s));
            v.open(next);
        }
    }
}
