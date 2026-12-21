use super::*;

pub(super) fn help() -> Value {
    json!({
        "usage":"cormac ACTION [--workspace ID] [--card ID | --pane ID] [options]",
        "workspace":["state","new_workspace --path DIR","activate_workspace --workspace ID","close_workspace --workspace ID --yes","edit_workspace --name NAME"],
        "cards":["new_card --kind terminal|files|image|pdf|web|agent [--position end]","new_terminal_card","new_file_list_card --path DIR","new_image_card --path FILE","new_pdf_card --path FILE","new_web_card --url URL","focus_card --card ID","focus_pane --pane ID","split_pane --axis rows|columns","resize_card --width PX","close_card --card ID --yes","close_pane --pane ID --yes"],
        "terminal":["terminal_insert_text --text TEXT [--enter]","terminal_read_scrollback"],
        "browser":["browser open URL [--profile NAME]","browser list","browser state","browser profile NAME|temporary|auto","browser navigate URL","browser search QUERY","browser inspect","browser click INDEX","browser input INDEX TEXT","browser scroll up|down","browser find_text TEXT","browser evaluate JS","browser screenshot FILE","browser close --pane ID --yes"],
        "agents":["profiles","new_agent_card --profile NAME","agent_state","send_agent_prompt --text TEXT [--attach PATH]","cancel_agent","agent_model --value ID","agent_mode --value ID","agent_effort --value ID","restart_agent [--fresh --yes]"],
        "settings":["settings_get","settings_set --key terminal_font_size|card_width|quick_height|vim --value VALUE"]
    })
}

struct Args {
    action: String,
    opts: BTreeMap<String, String>,
}
impl Args {
    fn parse(args: Vec<String>) -> Result<Self, String> {
        let mut words = args.into_iter();
        let mut action = words.next().ok_or("Expected an action")?.replace('-', "_");
        let mut opts = BTreeMap::new();
        if action == "browser" {
            let verb = words.next().ok_or("Use browser help")?.replace('-', "_");
            action = format!("browser_{verb}");
            let positional: &[&str] = match verb.as_str() {
                "open" | "navigate" => &["url"],
                "profile" => &["profile"],
                "click" => &["index"],
                "input" => &["index", "text"],
                "search" | "evaluate" | "find_text" | "scroll" => &["text"],
                "screenshot" => &["path"],
                _ => &[],
            };
            for key in positional {
                if words.as_slice().first().is_none_or(|s| s.starts_with("--")) {
                    break;
                }
                opts.insert((*key).to_owned(), words.next().unwrap());
            }
        }
        while let Some(flag) = words.next() {
            let name = flag
                .strip_prefix("--")
                .ok_or_else(|| format!("Unexpected argument {flag}"))?
                .replace('-', "_");
            let name = match name.as_str() {
                "workspace_id" | "project" => "workspace",
                "pane_id" => "pane",
                "card_id" => "card",
                "cwd" | "folder" | "root" | "file" => "path",
                other => other,
            };
            let value = match name {
                "yes" | "fresh" | "enter" => "true".into(),
                "path" | "index" | "text" | "attach" | "url" | "kind" | "profile" | "position"
                | "axis" | "width" | "name" | "workspace" | "card" | "pane" | "key" | "value" => {
                    words
                        .next()
                        .ok_or_else(|| format!("Expected a value for {flag}"))?
                }
                _ => return Err(format!("Unknown option {flag}")),
            };
            if opts.insert(name.to_owned(), value).is_some() {
                return Err(format!("Duplicate option {flag}"));
            }
        }
        Ok(Self { action, opts })
    }
    fn get(&self, key: &str) -> Option<&str> {
        self.opts.get(key).map(String::as_str)
    }
    fn require(&self, key: &str) -> Result<&str, String> {
        self.get(key).ok_or_else(|| format!("Expected --{key}"))
    }
    fn id(&self, key: &str) -> Result<Option<Id>, String> {
        self.get(key)
            .map(|s| s.parse().map_err(|_| format!("Invalid --{key} ID")))
            .transpose()
    }
    fn confirm(&self) -> Result<(), String> {
        self.get("yes")
            .map(|_| ())
            .ok_or_else(|| "Pass --yes to confirm".to_owned())
    }
    fn url(&self) -> Result<String, String> {
        let url = browser_address(self.require("url")?).map_err(str::to_string)?;
        web_address(url.as_str()).ok_or("Expected an HTTP or HTTPS address")?;
        Ok(url.into())
    }
    fn path(&self, dir: bool) -> Result<String, String> {
        let path = Path::new(self.require("path")?)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if (dir && !path.is_dir()) || (!dir && !path.is_file()) {
            return Err("Wrong file type".into());
        }
        path.into_os_string()
            .into_string()
            .map_err(|_| "Expected a UTF-8 path".into())
    }
}
impl Actor {
    fn describe(&self) -> Value {
        let w = &self.state.workspace;
        let mut projects = Vec::new();
        for p in &w.projects {
            let mut cards = Vec::new();
            for c in &p.cards {
                let mut panes = Vec::new();
                for pane in c.tree.leaves() {
                    let id = pane.id;
                    let kind = match &pane.content {
                        Some(PaneContent::Browser(_)) => "web",
                        Some(PaneContent::Image(_)) => "image",
                        Some(PaneContent::Files(_)) => "files",
                        None if pane.agent.is_some() => "agent",
                        None => "terminal",
                    };
                    panes.push(json!({"id":id,"kind":kind,
                        "status":self.state.chats.get(&id).map(|c|&c.status),
                        "error":self.state.errors.get(&id)}));
                }
                cards.push(json!({"id":c.id,"title":c.title,"width":c.width,"panes":panes}));
            }
            projects.push(json!({"id":p.id,"name":p.name,"root":p.root,"selected":p.selected,"quick":p.quick,"cards":cards}));
        }
        json!({"workspaces":projects,"selected":w.selected,"revision":w.revision})
    }
    fn control_edit(&mut self, edit: Edit) -> Result<Value, String> {
        let focus = self.change(self.state.workspace.revision, edit)?;
        if let Some(id) = focus {
            self.control.focus.send_replace(id);
        }
        let w = &self.state.workspace;
        let card = focus.and_then(|id| w.parent(id)?.card(id)).map(|c| c.id);
        Ok(json!({"workspace":w.selected,"card":card,"pane":focus,"revision":w.revision}))
    }
    pub(crate) fn dispatch_inner(
        &mut self,
        args: Vec<String>,
        reply: &mut Option<remote::ReplyTx>,
    ) -> Result<Value, String> {
        let a = Args::parse(args)?;
        let w = &self.state.workspace;
        let action = a.action.as_str();
        match action {
            "browser_help" => return Ok(help()["browser"].clone()),
            "browser_list" => {
                let mut panes = vec![];
                for project in &w.projects {
                    for p in project.panes() {
                        if let Some(PaneContent::Browser(url)) = &p.content {
                            panes.push(json!({"pane":p.id,"workspace":project.id,"url":url,"profile":p.browser_profile,"running":self.browsers.live(p.id)}));
                        }
                    }
                }
                return Ok(json!(panes));
            }
            "state" | "list" | "list_workspaces" | "list_cards" => return Ok(self.describe()),
            "profiles" => {
                return Ok(json!(
                    w.settings
                        .profiles
                        .iter()
                        .map(|key| json!({"name":w.settings.profile_name(key),"profile":key}))
                        .collect::<Vec<_>>()
                ));
            }
            "new_workspace" => return self.control_edit(Edit::Project(a.path(true)?)),
            "settings_get" => {
                return Ok(
                    json!({"terminal_font_size":w.settings.font,"card_width":w.settings.preferences.card_width,"quick_height":w.settings.preferences.quick_height,"vim":w.settings.preferences.vim}),
                );
            }
            "settings_set" => {
                let mut s = w.settings.clone();
                let value = a.require("value")?;
                let number = || value.parse::<u16>().map_err(|_| "Expected an integer");
                match a.require("key")? {
                    "terminal_font_size" => s.font = number()?,
                    "card_width" => s.preferences.card_width = number()?,
                    "quick_height" => s.preferences.quick_height = number()?,
                    "vim" => s.preferences.vim = value.parse().map_err(|_| "Use true or false")?,
                    _ => return Err("Unknown setting".into()),
                }
                return self.control_edit(Edit::Settings(s));
            }
            _ => {}
        }
        let pane = a.id("pane")?;
        let card = a.id("card")?;
        if pane.is_some() && card.is_some() {
            return Err("Choose --pane or --card".into());
        }
        let pid = a
            .id("workspace")?
            .or_else(|| pane.and_then(|id| w.parent(id).map(|p| p.id)))
            .or_else(|| {
                card.and_then(|id| {
                    w.projects
                        .iter()
                        .find(|p| p.cards.iter().any(|c| c.id == id))
                        .map(|p| p.id)
                })
            })
            .unwrap_or(w.selected);
        let p = w.project(pid).ok_or("Unknown workspace")?;
        let id = if let Some(card) = card {
            p.cards
                .iter()
                .find(|c| c.id == card)
                .ok_or("Unknown card")?
                .tree
                .first()
        } else {
            pane.unwrap_or(p.selected)
        };
        if id != 0 && p.quick != Some(id) && p.card(id).is_none() || pane == Some(0) {
            return Err("Unknown pane".into());
        }
        let after = match a.get("position") {
            Some("end") => None,
            None | Some("after") => p.card(id).map(|c| c.id),
            _ => return Err("Use after or end".into()),
        };
        if action.starts_with("browser_")
            && action != "browser_open"
            && !matches!(
                w.pane(id).and_then(|p| p.content.as_ref()),
                Some(PaneContent::Browser(_))
            )
        {
            return Err("Select a web pane using --pane ID".into());
        }
        let edit = match action {
            "browser_open" => {
                let name = a.get("profile").unwrap_or("temporary");
                let id = self.open_browser(pid, after, a.url()?, name)?;
                let w = &self.state.workspace;
                return Ok(
                    json!({"pane":id,"workspace":pid,"card":w.parent(id).and_then(|p|p.card(id)).map(|c|c.id),"profile":name,"revision":w.revision}),
                );
            }
            "browser_profile" => {
                let name = a.require("profile")?;
                let profile = (name != "auto").then(|| name.to_owned());
                self.change(w.revision, Edit::BrowserProfile(id, profile.clone()))?;
                return Ok(
                    json!({"pane":id,"profile":profile,"revision":self.state.workspace.revision}),
                );
            }
            "browser_close" => {
                a.require("pane")?;
                a.confirm()?;
                if p.card(id).is_some_and(|c| c.tree.leaves().len() == 1) {
                    Edit::CloseCard(id)
                } else {
                    Edit::ClosePane(id)
                }
            }
            "browser_search" => {
                let url = url::Url::parse_with_params(
                    "https://duckduckgo.com/",
                    [("q", a.require("text")?)],
                )
                .map_err(|e| e.to_string())?;
                self.handle(Command::Navigate(id, PaneContent::Browser(url.into())))?;
                return Ok(json!({"pane":id}));
            }
            "browser_inspect" | "browser_snapshot" | "browser_click" | "browser_input"
            | "browser_scroll" | "browser_find_text" | "browser_evaluate"
            | "browser_screenshot" => {
                self.automate(id, a.automation()?, reply)?;
                return Ok(Value::Null);
            }
            "activate_workspace" | "focus_card" | "focus_pane" => {
                if id == 0 {
                    return Err("Workspace has no pane".into());
                }
                self.handle(Command::Remember(pid, id))?;
                self.control.focus.send_replace(id);
                return Ok(json!({"workspace":pid,"pane":id}));
            }
            "close_workspace" => {
                a.require("workspace")?;
                a.confirm()?;
                Edit::CloseProject(pid)
            }
            "edit_workspace" => Edit::Rename(pid, a.require("name")?.into()),
            "close_card" => {
                a.require("card")?;
                a.confirm()?;
                Edit::CloseCard(id)
            }
            "close_pane" => {
                a.require("pane")?;
                a.confirm()?;
                Edit::ClosePane(id)
            }
            "resize_card" => Edit::Width(
                id,
                a.require("width")?
                    .parse::<u16>()
                    .map_err(|_| "Expected pixel width")?
                    .into(),
            ),
            "split_pane" => Edit::Split(
                id,
                match a.get("axis") {
                    None | Some("rows") => Axis::Rows,
                    Some("columns") => Axis::Columns,
                    _ => return Err("Use rows or columns".into()),
                },
            ),
            "new_card"
            | "new_terminal_card"
            | "new_web_card"
            | "new_file_list_card"
            | "new_pdf_card"
            | "new_image_card"
            | "new_agent_card"
            | "new_coding_agent_card" => {
                let kind = match action {
                    "new_card" => a.require("kind")?,
                    "new_terminal_card" => "terminal",
                    "new_web_card" => "web",
                    "new_file_list_card" => "files",
                    "new_pdf_card" | "new_image_card" => "image",
                    _ => "agent",
                };
                match kind {
                    "terminal" if a.get("path").is_some() => Edit::TerminalAt {
                        project: pid,
                        after,
                        cwd: a.path(true)?,
                    },
                    "terminal" => Edit::Card {
                        project: pid,
                        after,
                        agent: None,
                    },
                    "agent" | "coding-agent" => {
                        let key = a.require("profile")?;
                        let mut matches = w
                            .settings
                            .profiles
                            .iter()
                            .filter(|k| k.as_str() == key || w.settings.profile_name(k) == key);
                        let launch = matches.next().ok_or("Unknown ACP profile")?;
                        if matches.next().is_some() {
                            return Err("Ambiguous agent name. Use the exact profile command or registry key".into());
                        }
                        Edit::Card {
                            project: pid,
                            after,
                            agent: Some(w.settings.agent(launch.clone())),
                        }
                    }
                    _ => Edit::Open {
                        project: pid,
                        after,
                        content: match kind {
                            "files" | "file-list" => {
                                PaneContent::Files(if a.get("path").is_some() {
                                    a.path(true)?
                                } else {
                                    p.root.clone()
                                })
                            }
                            "web" => PaneContent::Browser(a.url()?),
                            "image" | "pdf" => PaneContent::Image(a.path(false)?),
                            _ => return Err("Unknown card kind".into()),
                        },
                    },
                }
            }
            "browser_state" => {
                let Some(PaneContent::Browser(url)) = w.pane(id).and_then(|p| p.content.as_ref())
                else {
                    return Err("Select a web pane".into());
                };
                let pages = self.control.pages.lock().unwrap();
                return Ok(
                    json!({"pane":id,"url":url,"desktop":pages.get(&id),"profile":w.pane(id).unwrap().browser_profile,"running":self.browsers.live(id)}),
                );
            }
            "terminal_read_scrollback" => {
                return Ok(
                    json!({"pane":id,"text":self.service.frames.text(id).ok_or("No live terminal")?}),
                );
            }
            "terminal_insert_text" | "terminal_type" => {
                let mut bytes = a.require("text")?.as_bytes().to_vec();
                if a.get("enter").is_some() {
                    bytes.push(b'\r')
                }
                let count = bytes.len();
                let target = self.terminals.get(&id).ok_or("No live terminal")?;
                target
                    .1
                    .commands
                    .try_send(terminal::Input {
                        source: 0,
                        size: None,
                        bytes,
                    })
                    .map_err(|e| e.to_string())?;
                return Ok(json!({"pane":id,"queued_bytes":count}));
            }
            "agent_state" => {
                let c = self.state.chats.get(&id).ok_or("Select an agent pane")?;
                let agent = w
                    .pane(id)
                    .and_then(|p| p.agent.as_ref())
                    .ok_or("Agent unavailable")?;
                return Ok(
                    json!({"pane":id,"session":agent.session,"model":agent.model,"effort":agent.effort,"chat":c}),
                );
            }
            _ => {
                let command = match action {
                    "browser_navigate" => Command::Navigate(id, PaneContent::Browser(a.url()?)),
                    "send_agent_prompt" => Command::Prompt(
                        id,
                        a.require("text")?.into(),
                        a.get("attach").map(String::from).into_iter().collect(),
                    ),
                    "cancel_agent" => Command::Cancel(id),
                    "agent_model" => Command::Model(id, a.require("value")?.into()),
                    "agent_mode" => Command::Mode(id, a.require("value")?.into()),
                    "agent_effort" => Command::Effort(id, a.require("value")?.into()),
                    "restart_agent" => {
                        let fresh = a.get("fresh").is_some();
                        if fresh {
                            a.confirm()?
                        }
                        Command::RestartAgent { pane: id, fresh }
                    }
                    _ => return Err("Unknown action. Run cormac help".into()),
                };
                self.handle(command)?;
                return Ok(json!({"pane":id}));
            }
        };
        self.control_edit(edit)
    }
}
impl Args {
    fn automation(&self) -> Result<remote::Automation, String> {
        use remote::Automation;
        let action = self.action.trim_start_matches("browser_");
        let mut args = json!({"action":action});
        match action {
            "evaluate" => return Ok(Automation::Script(self.require("text")?.into())),
            "screenshot" => {
                self.require("path")?;
                return Ok(Automation::Screenshot);
            }
            "click" | "input" => {
                let index = self
                    .id("index")?
                    .filter(|n| (1..=500).contains(n))
                    .ok_or("Expected an element number from browser inspect")?;
                args["index"] = json!(index);
                if action == "input" {
                    args["text"] = json!(self.require("text")?)
                }
            }
            "find_text" => args["text"] = json!(self.require("text")?),
            "scroll" => {
                let direction = self.require("text")?;
                if !matches!(direction, "up" | "down") {
                    return Err("Use scroll up or down".into());
                }
                args["text"] = json!(direction);
            }
            "snapshot" | "inspect" => {}
            _ => return Err("Unknown browser command".into()),
        }
        Ok(Automation::Script(format!(
            "({})({args})",
            include_str!("inspect.js")
        )))
    }
}

// The caller owns the destination. The renderer never receives a filesystem path.
pub(super) fn save_screenshot(words: Vec<String>, result: &Value) -> Result<Value, String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let args = Args::parse(words)?;
    let path = Path::new(args.require("path")?);
    let png = STANDARD
        .decode(result["png"].as_str().ok_or("Missing screenshot")?)
        .map_err(|e| e.to_string())?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Expected PNG screenshot".into());
    }
    let mut file = tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )
    .map_err(|e| e.to_string())?;
    file.write_all(&png).map_err(|e| e.to_string())?;
    file.persist_noclobber(path).map_err(|e| e.to_string())?;
    Ok(json!({"path":path,"bytes":png.len()}))
}
