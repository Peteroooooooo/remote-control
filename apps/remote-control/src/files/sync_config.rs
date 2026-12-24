//! Shared source and exclusion validation for folder sync.
use super::{Dir, Gitignore, GitignoreBuilder, default_dir, validate};
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

pub(super) fn path() -> PathBuf {
    crate::store::settings_path(&crate::net::default_key_path()).with_file_name("rcy-sync.json")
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
