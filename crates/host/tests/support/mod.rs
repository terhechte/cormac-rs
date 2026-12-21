use cormac_core::{Edit, Workspace};
use std::path::Path;

/// Seed a PTY at pane 3 without starting a developer's real ACP process.
pub fn terminal_workspace(dir: &Path, root: &Path) {
    let mut w = Workspace::default();
    let profiles = std::mem::take(&mut w.settings.profiles);
    w.edit(Edit::Project(root.display().to_string())).unwrap();
    w.settings.profiles = profiles;
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("workspace.json"), serde_json::to_vec(&w).unwrap()).unwrap();
}
