//! Local opt-in tasks. Loading the file never starts a worker.
use super::{Args, Dir, Gitignore, GitignoreBuilder, default_dir, validate};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub(super) fn path() -> PathBuf {
    crate::store::settings_path(&crate::net::default_key_path()).with_file_name("rcy-sync.json")
}

fn default_rate() -> u32 {
    8192
}
fn default_concurrency() -> u8 {
    2
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Task {
    pub id: String,
    #[serde(default)]
    pub enabled: bool,
    pub device: String,
    pub local_dir: PathBuf,
    #[serde(default)]
    pub excludes: Vec<String>,
    #[serde(default = "default_rate")]
    pub kib_per_sec: u32,
    #[serde(default = "default_concurrency")]
    pub concurrency: u8,
    #[serde(default)]
    pub scan_interval_secs: u32,
}

impl Default for Task {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: false,
            device: String::new(),
            local_dir: PathBuf::new(),
            excludes: Vec::new(),
            kib_per_sec: default_rate(),
            concurrency: default_concurrency(),
            scan_interval_secs: 0,
        }
    }
}

pub(super) fn filters(root: &Path, excludes: &[String]) -> Result<Gitignore> {
    let mut filters = GitignoreBuilder::new(root);
    for pattern in excludes {
        ensure!(
            !pattern.trim().is_empty() && !pattern.contains(['\0', '\n', '\r']),
            "invalid exclusion"
        );
        filters.add_line(None, pattern)?;
    }
    Ok(filters.build()?)
}

pub(super) fn source(root: &Path) -> Result<String> {
    let name = source_name(root)?;
    Dir::open(root, false).with_context(|| format!("open source {}", root.display()))?;
    Ok(name)
}

fn source_name(root: &Path) -> Result<String> {
    ensure!(root.is_absolute(), "absolute source directory required");
    let text = root.to_str().context("source path must be UTF-8")?;
    let name = root
        .file_name()
        .and_then(|n| n.to_str())
        .context("folder name required")?;
    validate(name)?;
    // Both supported platforms commonly use case-insensitive volumes. Also reject
    // descendants and a source containing our own inbox before it has been created.
    let normal = |s: &str| format!("{}/", s.replace('\\', "/").trim_end_matches('/').to_lowercase());
    let inbox = default_dir(&crate::term_proc::home(false)?, None, false)?.join("Sync");
    let inbox = normal(inbox.to_str().context("invalid inbox path")?);
    let source = normal(text);
    ensure!(
        !source.contains("/downloads/remotecontrol/sync/")
            && !inbox.starts_with(&source)
            && !source.starts_with(&inbox),
        "source overlaps the sync receive directory"
    );
    Ok(name.to_owned())
}

impl Task {
    fn validate_fields(&self) -> Result<()> {
        ensure!(
            !self.id.is_empty()
                && self.id.len() <= 128
                && self
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
            "invalid task id"
        );
        ensure!(
            !self.device.trim().is_empty() && !self.device.chars().any(char::is_control),
            "invalid device"
        );
        ensure!((1..=8).contains(&self.concurrency), "concurrency must be 1–8");
        ensure!(
            (64..=1048576).contains(&self.kib_per_sec),
            "rate must be 64–1048576 KiB/s"
        );
        source_name(&self.local_dir)?;
        filters(&self.local_dir, &self.excludes)?;
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_fields()?;
        Dir::open(&self.local_dir, false).with_context(|| format!("open source {}", self.local_dir.display()))?;
        Ok(())
    }

    pub fn args(&self, once: bool) -> Result<Args> {
        self.validate()?;
        ensure!(once || self.enabled, "enable the task before watching");
        Ok(Args {
            device: self.device.clone(),
            folders: vec![self.local_dir.clone()],
            watch: !once,
            max_files: 10000,
            kib_per_sec: self.kib_per_sec,
            exclude: self.excludes.clone(),
            concurrency: self.concurrency,
            scan_interval_secs: self.scan_interval_secs,
            max_file_mib: 1024,
        })
    }
}

fn validate_tasks(tasks: &[Task]) -> Result<()> {
    let mut ids = HashSet::new();
    let mut targets = HashSet::new();
    for task in tasks {
        // A temporarily offline drive must not prevent removing its task or
        // stopping a different folder. Check existence per row and at launch.
        task.validate_fields()?;
        ensure!(ids.insert(&task.id), "duplicate task id");
        let name = task.local_dir.file_name().unwrap().to_string_lossy().to_lowercase();
        ensure!(
            targets.insert((task.device.trim().to_lowercase(), name)),
            "duplicate destination folder"
        );
    }
    Ok(())
}

pub(super) fn load(path: &Path) -> Result<Vec<Task>> {
    let bytes = match fs::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    };
    let tasks: Vec<Task> = serde_json::from_slice(&bytes)?;
    validate_tasks(&tasks)?;
    Ok(tasks)
}

pub(super) fn save(path: &Path, tasks: &[Task]) -> Result<()> {
    validate_tasks(tasks)?;
    crate::store::write_atomic(path, &serde_json::to_vec_pretty(tasks)?)
}

#[cfg(all(test, win_mac_desktop))]
mod tests {
    use super::super::tests::TestDir;
    use super::*;

    #[test]
    fn folder_tasks_default_to_disabled_and_round_trip() -> Result<()> {
        let dir = TestDir::new()?;
        let path = dir.0.join("rcy-sync.json");
        let mut task: Task = serde_json::from_value(serde_json::json!({
            "id":"test", "device":"peer", "local_dir":dir.0
        }))?;
        assert!(!task.enabled);
        assert!(task.args(false).is_err());
        assert!(!task.args(true)?.watch);
        assert_eq!(
            (task.concurrency, task.kib_per_sec, task.scan_interval_secs),
            (2, 8192, 0)
        );
        save(&path, &[task.clone()])?;
        assert!(!load(&path)?[0].enabled);
        task.enabled = true;
        assert!(task.args(false)?.watch);
        assert!(save(&path, &[task.clone(), task.clone()]).is_err());
        task.concurrency = 9;
        assert!(task.validate().is_err());
        task.concurrency = 1;
        task.kib_per_sec = 63;
        assert!(task.validate().is_err());
        task.kib_per_sec = 64;
        task.local_dir = dir.0.join("missing");
        assert!(task.validate().is_err());
        Ok(())
    }

    #[test]
    fn source_rejects_receive_directory_and_descendants() -> Result<()> {
        let dir = TestDir::new()?;
        let inbox = dir.0.join("Downloads/RemoteControl/Sync");
        fs::create_dir_all(inbox.join("subfolder"))?;
        assert!(source(&inbox).is_err());
        assert!(source(&inbox.join("subfolder")).is_err());
        Ok(())
    }
}
