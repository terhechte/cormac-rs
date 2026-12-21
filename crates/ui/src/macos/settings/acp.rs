//! Agent selection, registry review and model discovery stay in Settings.
//! The host owns installations, subprocesses and saved defaults.
use super::*;
use agents::{Field, Task};
use cormac_core::Command;

#[derive(Default)]
pub(super) enum Page {
    #[default]
    Active,
    Custom,
    Registry(Option<String>),
    Installing(String),
}

#[derive(Clone)]
pub(super) enum Change {
    Active,
    Custom,
    Command(Option<String>, String),
    Browse,
    Review(String),
    RegistryPlaceholder,
    Install(String, String),
    Setup(String),
    Task(Task),
}

#[derive(Clone)]
pub(super) enum Control {
    Button(Change),
    Picker(Vec<Change>),
    Command(Option<String>, Retained<NSTextField>),
}

impl Control {
    pub fn read(self, sender: &NSControl) -> Option<Change> {
        match self {
            Self::Button(change) => Some(change),
            Self::Picker(choices) => {
                let popup = sender.downcast_ref::<NSPopUpButton>()?;
                choices.get(popup.indexOfSelectedItem() as usize).cloned()
            }
            Self::Command(key, field) => {
                Some(Change::Command(key, field.stringValue().to_string()))
            }
        }
    }
}

impl Page {
    pub fn apply(&mut self, change: Change, v: &mut View, port: &mut Port) {
        v.toast.clear();
        match change {
            Change::Active => *self = Self::Active,
            Change::Custom => *self = Self::Custom,
            Change::Browse => {
                *self = Self::Registry(None);
                agents::request(v, port, Command::Registry, "Loading ACP Registry…".into());
            }
            Change::Review(key) => *self = Self::Registry(Some(key)),
            Change::RegistryPlaceholder => *self = Self::Registry(None),
            Change::Install(id, version) => {
                agents::act(v, port, Task::Install(id.clone(), version));
                if v.manager.busy() {
                    *self = Self::Installing(id);
                }
            }
            Change::Task(task) => {
                if matches!(task, Task::Select(_)) {
                    *self = Self::Active;
                }
                agents::act(v, port, task);
            }
            Change::Command(old, text) => {
                let key = text.trim().to_owned();
                if let Some(old) = old {
                    if old != key
                        && let Err(error) =
                            agents::update_profile(v, port, &old, Field::Command, key)
                    {
                        v.error(error.into());
                    }
                } else if agents::add_custom(v, port, key) {
                    *self = Self::Active;
                }
            }
            Change::Setup(site) => {
                let valid = url::Url::parse(&site).is_ok_and(|url| {
                    url.scheme() == "https"
                        && url.host_str().is_some()
                        && url.username().is_empty()
                        && url.password().is_none()
                });
                if !valid {
                    v.error("Invalid agent setup link".into());
                } else if let Err(e) = open::that(site) {
                    v.error(e.to_string());
                }
            }
        }
    }

    pub fn draw(&self, f: &Form, v: &View) {
        let s = &v.state.workspace.settings;
        let active = s.active_profile();
        f.label("Agent Client Protocol", 32., 18., 640.)
            .setFont(Some(&NSFont::boldSystemFontOfSize(14.)));
        f.note("New projects open with the active agent. Each agent runs on the host and uses its own sign-in.", 46.);
        if let Some(key) = active {
            let entries = s.profiles.iter().map(|k| {
                (
                    s.profile_name(k).to_owned(),
                    Change::Task(Task::Select(k.clone())),
                )
            });
            f.agent_picker(
                "Active agent",
                86.,
                entries,
                s.profiles.iter().position(|k| k == key).unwrap_or_default(),
            );
        } else {
            f.note(
                "Add an agent to start new projects with a coding session.",
                86.,
            );
        }
        if !v.manager.busy() {
            f.button(
                "Add Agent from Registry…",
                28.,
                128.,
                208.,
                Control::Button(Change::Browse),
            );
            f.button(
                "Add Custom Agent…",
                244.,
                128.,
                174.,
                Control::Button(Change::Custom),
            );
            if let Some(url) = active
                .and_then(|k| s.preferences.agents.get(k))
                .and_then(|d| d.website.as_ref())
            {
                f.button(
                    "Agent Setup",
                    426.,
                    128.,
                    124.,
                    Control::Button(Change::Setup(url.clone())),
                );
            }
        }
        match self {
            Self::Custom => {
                f.agent_command(None);
                f.button("Cancel", 574., 247., 92., Control::Button(Change::Active));
            }
            Self::Registry(selected) if !v.manager.busy() => {
                f.registry(v, selected.as_deref());
            }
            Self::Active => {
                if let Some(key) = active {
                    if !key.starts_with("@registry/") {
                        f.agent_command(Some(key));
                    } else {
                        f.label("Managed agent", 32., 184., 160.);
                        f.label(key, 208., 184., 456.);
                    }
                    f.label("Model choices", 32., 264., 164.);
                    if !v.manager.busy() {
                        f.button(
                            "Refresh Model Choices",
                            202.,
                            264.,
                            194.,
                            Control::Button(Change::Task(Task::Discover(key.to_owned()))),
                        );
                    }
                    f.button(
                        "Configure Profile…",
                        474.,
                        264.,
                        192.,
                        Action::Show(Overlay::Agents(agents::Screen::Profile(key.to_owned()))),
                    );
                    f.note("Refresh asks the agent for models and reasoning options in a temporary session.", 296.);
                    let model = agents::value(v, key, Field::Model);
                    for (field, title, y) in [
                        (Field::Model, "Default model", 340.),
                        (Field::Effort, "Reasoning effort", 382.),
                    ] {
                        let current = agents::value(v, key, field);
                        let mut options = vec![(String::new(), "Agent default".to_owned())];
                        options.extend_from_slice(v.manager.choices(key, &model, field));
                        if !options.iter().any(|(id, _)| *id == current) {
                            options.push((current.clone(), current.clone()));
                        }
                        let index = options
                            .iter()
                            .position(|(id, _)| *id == current)
                            .unwrap_or_default();
                        let choices = options.into_iter().map(|(id, name)| {
                            (name, Change::Task(Task::Choose(key.to_owned(), field, id)))
                        });
                        f.agent_picker(title, y, choices, index);
                    }
                    f.note("Configure Profile opens the workspace editor for names, modes and manual defaults.", 426.);
                }
            }
            _ => {}
        }
        let error = !v.toast.is_empty();
        let status = if error {
            &v.toast
        } else {
            match self {
                Self::Active => v.manager.status(active),
                Self::Custom => "",
                _ => v.manager.status(None),
            }
        };
        if !status.is_empty() {
            let label = f.paragraph(status, 476., 70.);
            if error {
                label.setTextColor(Some(&NSColor::systemRedColor()));
            }
        }
    }
}

impl Form<'_> {
    fn paragraph(&self, text: &str, y: f64, height: f64) -> Retained<NSTextField> {
        let label = NSTextField::wrappingLabelWithString(&NSString::from_str(text), self.m);
        label.setFrame(rect(32., y, 634., height));
        label.setFont(Some(&NSFont::systemFontOfSize(12.)));
        label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        label.setToolTip(Some(&NSString::from_str(text)));
        self.page.addSubview(&label);
        label
    }

    fn agent_command(&self, key: Option<&str>) {
        self.label("ACP command", 32., 184., 164.);
        let field =
            NSTextField::textFieldWithString(&NSString::from_str(key.unwrap_or_default()), self.m);
        field.setAccessibilityLabel(Some(&NSString::from_str("ACP command")));
        field.setUsesSingleLineMode(true);
        field.setPlaceholderString(Some(&NSString::from_str("Executable and arguments")));
        let control = Control::Command(key.map(str::to_owned), field.clone());
        self.add(&field, rect(206., 186., 352., 25.), control.clone());
        self.button(
            if key.is_some() { "Save" } else { "Add" },
            569.,
            184.,
            97.,
            control,
        );
        self.note(
            "Use an installed executable and quote paths containing spaces.",
            217.,
        );
    }

    fn agent_picker(
        &self,
        label: &str,
        y: f64,
        choices: impl IntoIterator<Item = (String, Change)>,
        index: usize,
    ) {
        self.label(label, 32., y, 166.);
        let popup = NSPopUpButton::new(self.m);
        popup.setAccessibilityLabel(Some(&NSString::from_str(label)));
        // NSPopUpButton drops duplicate titles. Add unique placeholders first
        // so two profiles with the same display name still have distinct IDs.
        let (names, actions): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
        for i in 0..actions.len() {
            popup.addItemWithTitle(&NSString::from_str(&i.to_string()));
        }
        for (item, title) in popup.itemArray().iter().zip(names) {
            item.setTitle(&NSString::from_str(&title));
        }
        popup.selectItemAtIndex(index as isize);
        self.add(&popup, rect(202., y, 464., 28.), Control::Picker(actions));
    }

    fn registry(&self, v: &View, selected: Option<&str>) {
        let entries = &v.manager.entries;
        let placeholder = std::iter::once(("Choose an agent…".into(), Change::RegistryPlaceholder));
        let options = entries.iter().map(|e| {
            (
                format!("{} · {}", e.name, e.version),
                Change::Review(e.id.clone()),
            )
        });
        let chosen = entries.iter().position(|e| Some(e.id.as_str()) == selected);
        self.agent_picker(
            "ACP Registry",
            184.,
            placeholder.chain(options),
            chosen.map_or(0, |i| i + 1),
        );
        self.button("Cancel", 571., 427., 95., Control::Button(Change::Active));
        let Some(e) = chosen.map(|i| &entries[i]) else {
            return;
        };
        self.paragraph(&e.description, 230., 64.);
        self.paragraph(&e.source, 303., 42.);
        let key = format!("@registry/{}", e.id);
        let installed = e.installed.as_ref() == Some(&e.version)
            && v.state.workspace.settings.profiles.contains(&key);
        if installed {
            self.button(
                "Use Agent",
                28.,
                427.,
                148.,
                Control::Button(Change::Task(Task::Select(key))),
            );
        } else if let Some(error) = &e.requirement {
            self.paragraph(error, 365., 50.)
                .setTextColor(Some(&NSColor::systemRedColor()));
        } else {
            self.note(
                "Installation runs third-party software on this host to verify ACP support.",
                362.,
            );
            self.button(
                "Install Agent",
                28.,
                427.,
                148.,
                Control::Button(Change::Install(e.id.clone(), e.version.clone())),
            );
        }
        if let Some(site) = &e.license {
            self.button(
                "License",
                332.,
                427.,
                110.,
                Control::Button(Change::Setup(site.clone())),
            );
        }
        if let Some(site) = &e.website {
            self.button(
                "Agent Setup",
                184.,
                427.,
                140.,
                Control::Button(Change::Setup(site.clone())),
            );
        }
    }
}
