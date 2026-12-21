//! Workspace-only checkpoints. Never copy device credentials, shell output or the archive.
use super::{Workspace, lock_profile, save};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const KEEP: usize = 12;
const INTERVAL: Duration = Duration::from_secs(300);

fn names(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(dir.join("backups")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    let mut names = vec![];
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(number) = name.strip_suffix(".json")
            && number.len() == 20
            && number.bytes().all(|b| b.is_ascii_digit())
            && entry.file_type()?.is_file()
        {
            names.push(name);
        }
    }
    names.sort_unstable_by(|a, b| b.cmp(a));
    Ok(names)
}

fn read(dir: &Path, name: &str) -> io::Result<Workspace> {
    let bytes = fs::read(dir.join("backups").join(name))?;
    let workspace: Workspace = serde_json::from_slice(&bytes)?;
    if !workspace.valid() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid workspace backup",
        ));
    }
    Ok(workspace)
}

pub fn backups(dir: &Path) -> Result<Vec<String>, String> {
    names(dir).map_err(|e| e.to_string())
}

#[derive(Default)]
pub(super) struct Checkpoints {
    last: Option<Instant>,
    pending: bool,
}
impl Checkpoints {
    pub fn due(&self) -> bool {
        self.pending && self.last.is_none_or(|t| t.elapsed() >= INTERVAL)
    }
    pub fn record(&mut self, dir: &Path, w: &Workspace, force: bool) -> io::Result<()> {
        self.pending = true;
        if !force && !self.due() {
            return Ok(());
        }
        self.last = Some(Instant::now());
        let files = names(dir)?;
        if let Some(name) = files.first()
            && read(dir, name).is_ok_and(|last| last == *w)
        {
            self.pending = false;
            return Ok(());
        }
        let folder = dir.join("backups");
        fs::create_dir_all(&folder)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let next = match files.first() {
            Some(name) => name[..20]
                .parse::<u64>()
                .ok()
                .and_then(|n| n.checked_add(1))
                .ok_or_else(|| io::Error::other("Invalid backup timestamp"))?,
            None => 0,
        };
        save(&folder.join(format!("{:020}.json", now.max(next))), w)?;
        self.pending = false;
        for name in files.iter().skip(KEEP - 1) {
            fs::remove_file(folder.join(name))?;
        }
        Ok(())
    }
}

fn install(dir: &Path, workspace: &Workspace) -> io::Result<()> {
    let path = dir.join("workspace.json");
    match fs::read(&path) {
        Ok(original) => {
            let mut copy = tempfile::Builder::new()
                .prefix("pre-restore-")
                .suffix(".json")
                .tempfile_in(dir)?;
            copy.write_all(&original)?;
            copy.as_file().sync_all()?;
            let (_, preserved) = copy.keep().map_err(|e| e.error)?;
            eprintln!("Preserved original workspace at {}", preserved.display());
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    save(&path, workspace)
}

pub fn restore(dir: &Path, name: &str) -> Result<(), String> {
    let _lock = lock_profile(dir)?;
    if !backups(dir)?.iter().any(|file| file == name) {
        return Err("Choose an existing backup from --list-backups".into());
    }
    let workspace = read(dir, name).map_err(|e| e.to_string())?;
    install(dir, &workspace).map_err(|e| e.to_string())
}

// Called only with the host lock held. A different schema must never be downgraded.
pub(super) fn recover(dir: &Path) -> Result<Option<Workspace>, String> {
    let files = backups(dir)?;
    for name in &files {
        if let Ok(workspace) = read(dir, name) {
            install(dir, &workspace).map_err(|e| e.to_string())?;
            eprintln!("Recovered Cormac workspace from {name}");
            return Ok(Some(workspace));
        }
    }
    if !files.is_empty() {
        return Err("No valid workspace backup found. Original files left intact.".into());
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, load_workspace};

    #[cfg(unix)]
    #[test]
    fn restart_releases_the_lock_even_with_a_duplicated_descriptor() {
        let tmp = tempfile::tempdir().unwrap();
        let lock = lock_profile(tmp.path()).unwrap();
        let _duplicate = lock.0.try_clone().unwrap();
        assert!(lock_profile(tmp.path()).is_err());
        drop(lock);
        let _next = lock_profile(tmp.path()).unwrap();
    }

    #[test]
    fn idle_workspaces_get_deferred_checkpoints() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Workspace::default();
        let mut checkpoints = Checkpoints::default();
        checkpoints.record(tmp.path(), &w, false).unwrap();
        w.revision += 1;
        checkpoints.record(tmp.path(), &w, false).unwrap();
        assert!(!checkpoints.due());
        assert_eq!(backups(tmp.path()).unwrap().len(), 1);
        checkpoints.last = Some(Instant::now() - INTERVAL);
        assert!(checkpoints.due());
        checkpoints.record(tmp.path(), &w, false).unwrap();
        assert!(!checkpoints.pending);
        assert_eq!(backups(tmp.path()).unwrap().len(), 2);
    }

    #[test]
    fn bounded_recovery_skips_bad_snapshots_and_preserves_originals() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let path = dir.join("workspace.json");
        let mut w = Workspace::default();
        w.edit(Edit::Project(dir.display().to_string())).unwrap();
        let mut checkpoints = Checkpoints::default();
        for n in 1..=15 {
            w.revision = n;
            checkpoints.record(dir, &w, true).unwrap();
        }
        let list = backups(dir).unwrap();
        assert_eq!(list.len(), KEEP);
        checkpoints.record(dir, &w, true).unwrap();
        assert_eq!(backups(dir).unwrap(), list);
        fs::write(dir.join("backups").join(&list[0]), "{").unwrap();
        fs::write(&path, "broken").unwrap();
        assert_eq!(load_workspace(&path, dir).unwrap().revision, 14);
        assert!(fs::read_dir(dir).unwrap().flatten().any(|file| {
            file.file_name()
                .to_string_lossy()
                .starts_with("pre-restore-")
                && fs::read(file.path()).unwrap() == b"broken"
        }));
        fs::remove_file(&path).unwrap();
        assert_eq!(load_workspace(&path, dir).unwrap().revision, 14);
        w.version += 1;
        save(&path, &w).unwrap();
        assert!(load_workspace(&path, dir).is_err());
        assert!(restore(dir, "../workspace.json").is_err());
        assert!(restore(dir, &list[0]).is_err());
        let lock = lock_profile(dir).unwrap();
        assert!(restore(dir, &list[2]).is_err());
        drop(lock);
        restore(dir, &list[2]).unwrap();
        assert_eq!(load_workspace(&path, dir).unwrap().revision, 13);
    }
}
