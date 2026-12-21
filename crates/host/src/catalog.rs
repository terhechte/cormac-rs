//! Registry metadata crosses the wire. Launch details and package environment
//! stay in the host profile, keyed by stable registry ID.
use super::*;
use hui_acp::{
    Engine, Launch,
    registry::{self, Entry, InstalledAgent},
    schema::Implementation,
};

type Installed = BTreeMap<String, InstalledAgent>;
pub(super) struct Catalog {
    path: PathBuf,
    installed: Result<Installed, String>,
    entries: Vec<Entry>,
    pending: bool,
}
pub(super) enum Completion {
    List(Result<Vec<Entry>, String>),
    Installed(String, Result<InstalledAgent, String>),
    Probe(Result<(), String>),
    Choices(Result<AgentChoices, String>),
}
pub(super) struct Finished {
    op: Completion,
    id: Id,
    send: oneshot::Sender<Reply>,
}

impl Catalog {
    pub fn new(dir: &Path) -> Self {
        let path = dir.join("agents.json");
        let installed = match fs::read(&path) {
            Ok(data) => {
                serde_json::from_slice(&data).map_err(|e| format!("Cannot read agents.json: {e}"))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Installed::new()),
            Err(e) => Err(e.to_string()),
        };
        Self {
            path,
            installed,
            entries: vec![],
            pending: false,
        }
    }
    fn entry(&self, id: &str, version: &str) -> Result<Entry, String> {
        self.entries
            .iter()
            .find(|e| e.id == id && e.version == version)
            .cloned()
            .ok_or_else(|| "Refresh the registry and review this version again".into())
    }
    pub fn launch(&self, key: &str) -> Result<Launch, String> {
        if let Some(id) = key.strip_prefix("@registry/") {
            self.installed
                .as_ref()
                .map_err(Clone::clone)?
                .get(id)
                .ok_or("Install this profile from the ACP registry first")?
                .launch()
        } else {
            Launch::custom(key)
        }
    }
    fn summaries(&self) -> Vec<RegistryEntry> {
        self.entries
            .iter()
            .map(|e| {
                let dist = e.distribution();
                RegistryEntry {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    description: e.description.clone(),
                    version: e.version.clone(),
                    source: dist.map(|d| d.source()).unwrap_or_default(),
                    requirement: dist.map_or_else(
                        || Some("No compatible distribution".to_owned()),
                        |d| d.prerequisite().err(),
                    ),
                    installed: self
                        .installed
                        .as_ref()
                        .ok()
                        .and_then(|i| i.get(&e.id))
                        .map(|a| a.version.clone()),
                    license: e.license().map(|u| u.to_string()),
                    website: e.documentation().map(|u| u.to_string()),
                }
            })
            .collect()
    }
    fn register(
        &mut self,
        id: String,
        agent: InstalledAgent,
        workspace: &mut Workspace,
    ) -> Result<(), String> {
        let mut next = self.installed.clone()?;
        let key = format!("@registry/{id}");
        let mut settings = workspace.settings.clone();
        if !settings.profiles.contains(&key) {
            settings.profiles.push(key.clone())
        }
        settings.preferences.active_agent = Some(key.clone());
        let defaults = settings.preferences.agents.entry(key).or_default();
        defaults.website.clone_from(&agent.website);
        if defaults.name.is_empty() {
            defaults.name = agent.name.clone()
        }
        next.insert(id, agent);
        let mut candidate = workspace.clone();
        candidate.edit(Edit::Settings(settings))?;
        save(&self.path, &next).map_err(|e| format!("Could not save ACP installation: {e}"))?;
        self.installed = Ok(next);
        *workspace = candidate;
        Ok(())
    }
}

impl Actor {
    pub(super) fn registry_command(&mut self, req: Request, send: oneshot::Sender<Reply>) {
        let reject = |message: &str| Reply {
            id: req.id,
            error: Some(message.into()),
            ..Default::default()
        };
        if self.catalog.pending {
            let _ = send.send(reject("An ACP check or install is already running"));
            return;
        }
        let engine = Engine::new(Implementation::new("Cormac", env!("CARGO_PKG_VERSION")));
        let events = self.service.tx.clone();
        let dir = self.dir.join("Agents");
        let task: std::pin::Pin<Box<dyn std::future::Future<Output = Completion>>> = match req
            .command
        {
            Command::Registry => Box::pin(async { Completion::List(registry::catalog().await) }),
            Command::InstallAgent { id, version } => {
                let entry = match self.catalog.entry(&id, &version) {
                    Ok(e) => e,
                    Err(e) => {
                        let _ = send.send(reject(&e));
                        return;
                    }
                };
                if let Err(e) = &self.catalog.installed {
                    let _ = send.send(reject(e));
                    return;
                }
                Box::pin(async move {
                    Completion::Installed(id, registry::install(&engine, entry, || Ok(dir)).await)
                })
            }
            Command::DiscoverAgent(key) => {
                let settings = &self.state.workspace.settings;
                if !settings.profiles.contains(&key) {
                    let _ = send.send(reject("Unknown ACP profile"));
                    return;
                }
                let model = settings.agent(key.clone()).model;
                let launch = self
                    .catalog
                    .launch(&key)
                    .map(|launch| agents::environment(launch, &[]));
                Box::pin(async move {
                    let discover = async {
                        let options = hui_acp::Options {
                            model: model.clone(),
                            effort: String::new(),
                        };
                        let config = engine.discover(&launch?, options).await?;
                        let choices = |selector: Option<hui_acp::Selector>| {
                            selector
                                .into_iter()
                                .flat_map(|s| s.groups)
                                .flat_map(|g| g.choices)
                                .map(|c| (c.value, c.label))
                                .collect()
                        };
                        Ok(AgentChoices {
                            profile: key,
                            model,
                            models: choices(config.model),
                            efforts: choices(config.effort),
                        })
                    };
                    Completion::Choices(discover.await)
                })
            }
            Command::ProbeAgent(key) => {
                if !self.state.workspace.settings.profiles.contains(&key) {
                    let _ = send.send(reject("Unknown ACP profile"));
                    return;
                }
                let launch = self
                    .catalog
                    .launch(&key)
                    .map(|launch| agents::environment(launch, &[]));
                Box::pin(async move {
                    Completion::Probe(match launch {
                        Ok(l) => engine.probe(&l).await,
                        Err(e) => Err(e),
                    })
                })
            }
            _ => unreachable!(),
        };
        self.catalog.pending = true;
        tokio::task::spawn_local(async move {
            let op = task.await;
            let _ = events.send(Signal::Catalog(Finished {
                op,
                id: req.id,
                send,
            }));
        });
    }
    pub(super) fn finish_catalog(&mut self, done: Finished) {
        self.catalog.pending = false;
        let mut reply = Reply {
            id: done.id,
            ..Default::default()
        };
        let result = match done.op {
            Completion::List(result) => result.map(|entries| {
                self.catalog.entries = entries;
                reply.catalog = Some(self.catalog.summaries());
            }),
            Completion::Installed(id, result) => result.and_then(|agent| {
                self.catalog
                    .register(id, agent, &mut self.state.workspace)?;
                self.dirty();
                self.publish();
                reply.catalog = Some(self.catalog.summaries());
                Ok(())
            }),
            Completion::Probe(result) => result,
            Completion::Choices(result) => result.map(|choices| reply.choices = Some(choices)),
        };
        reply.error = result.err();
        let _ = done.send.send(reply);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn registry_metadata_is_separate_from_private_launch_settings() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::new(dir.path());
        let mut workspace = Workspace::default();
        let entry:Entry=serde_json::from_value(json!({"id":"fixture","name":"Fixture","version":"1.0.0","description":"Example","distribution":{}})).unwrap();
        catalog.entries.push(entry);
        assert!(catalog.entry("fixture", "2.0.0").is_err());
        let agent:InstalledAgent=serde_json::from_value(json!({"name":"Fixture","version":"1.0.0","website":null,"launch":{"Binary":{"executable":std::env::current_exe().unwrap(),"args":["--test"],"env":{"EXAMPLE_KEY":"private fixture"}}}})).unwrap();
        catalog
            .register("fixture".into(), agent.clone(), &mut workspace)
            .unwrap();
        catalog
            .register("fixture".into(), agent, &mut workspace)
            .unwrap();
        let key = "@registry/fixture";
        assert_eq!(
            workspace
                .settings
                .profiles
                .iter()
                .filter(|k| k.as_str() == key)
                .count(),
            1
        );
        assert_eq!(workspace.settings.active_profile(), Some(key));
        assert_eq!(workspace.settings.profile_name(key), "Fixture");
        assert_eq!(catalog.summaries()[0].installed.as_deref(), Some("1.0.0"));
        let wire = serde_json::to_string(&(workspace, catalog.summaries())).unwrap();
        assert!(!wire.contains("private fixture"));
        let restored = Catalog::new(dir.path());
        assert_eq!(
            restored.launch(key).unwrap().env["EXAMPLE_KEY"],
            "private fixture"
        );
        assert!(restored.launch("@registry/missing").is_err());
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn install_checks_the_pinned_package_before_registration() {
        // Keep the mock package manager isolated from the rest of the test suite.
        use std::os::unix::fs::PermissionsExt;
        const CHILD: &str = "CORMAC_FIXTURE_RUNNER";
        if std::env::var_os(CHILD).is_none() {
            let tmp = tempfile::tempdir().unwrap();
            let runner = tmp.path().join("npx");
            fs::write(
                &runner,
                r#"#!/bin/sh
[ "$1" = "--yes" ] && [ "$2" = "fixture@1.2.3" ] || exit 1
exec python3 -u "$FIXTURE_AGENT"
"#,
            )
            .unwrap();
            fs::set_permissions(&runner, fs::Permissions::from_mode(0o700)).unwrap();
            fs::hard_link(&runner, tmp.path().join("node")).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "catalog::tests::install_checks_the_pinned_package_before_registration",
                ])
                .env(CHILD, tmp.path())
                .env(
                    "FIXTURE_AGENT",
                    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/agent.py"),
                )
                .env("PATH", format!("{}:/usr/bin:/bin", tmp.path().display()))
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let root = PathBuf::from(std::env::var_os(CHILD).unwrap());
        let entry: Entry = serde_json::from_value(json!({
            "id":"fixture","name":"Fixture","version":"1.2.3","description":"Example",
            "distribution":{"npx":{"package":"fixture"}}
        }))
        .unwrap();
        let engine = Engine::new(Implementation::new("Cormac", env!("CARGO_PKG_VERSION")));
        let installed = registry::install(&engine, entry, || Ok(root.clone()))
            .await
            .unwrap();
        assert_eq!(installed.launch().unwrap().args, ["--yes", "fixture@1.2.3"]);
        let mut ws = Workspace::default();
        Catalog::new(&root)
            .register("fixture".into(), installed, &mut ws)
            .unwrap();
        assert_eq!(ws.settings.profile_name("@registry/fixture"), "Fixture");
    }

    #[tokio::test]
    #[ignore = "Initializes a user-selected, installed ACP executable without opening a session or submitting a prompt"]
    async fn live_probe() {
        let command = std::env::var("CORMAC_TEST_ACP").expect("Set CORMAC_TEST_ACP");
        let engine = Engine::new(Implementation::new("Cormac", env!("CARGO_PKG_VERSION")));
        let launch = agents::environment(Launch::custom(&command).unwrap(), &[]);
        tokio::time::timeout(std::time::Duration::from_secs(30), engine.probe(&launch))
            .await
            .unwrap()
            .unwrap();
    }
}
