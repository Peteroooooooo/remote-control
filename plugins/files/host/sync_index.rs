//! Cache per peer, source directory and task. Only DONE confirms a manifest.
use super::{BLOCK, MAX_BYTES, config, digest};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{BufReader, BufWriter, ErrorKind, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct FileMeta {
    pub len: u64,
    pub mtime_ms: i64,
    pub block_hashes: Vec<[u8; 32]>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct SyncIndex {
    files: BTreeMap<String, FileMeta>,
    pending: HashSet<String>,
    // A v1 peer has no configurable inbox. Its old indexes have no ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    receive_root: Option<[u8; 32]>,
    #[serde(skip)]
    dirty: bool,
}

impl SyncIndex {
    pub fn path(profile: &Path, peer: &iroh::EndpointId, root: &Path, task: &str, subdir: &str) -> PathBuf {
        let mut key = format!("{peer}\0{}\0{task}", root.display());
        // Preserve existing caches for the default destination. Otherwise
        // nested targets can alias old relative keys with different content.
        if !subdir.is_empty() {
            key.push('\0');
            key.push_str(subdir);
        }
        let hash = u128::from_be_bytes(digest(key.as_bytes())[..16].try_into().unwrap());
        config::path(profile).with_file_name(format!("rcy-sync-index-{hash:032x}.json"))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            other => other?,
        };
        Ok(serde_json::from_reader(BufReader::new(file))?)
    }

    pub fn save(&mut self, path: &Path) -> Result<()> {
        if !self.dirty {
            return Ok(());
        }
        // Large hash lists expand considerably as JSON. Stream the snapshot to
        // disk so saving the cache never allocates a second copy of the index.
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temp = path.with_file_name(format!(".rcy-sync-{:032x}.tmp", super::super::nonce()?));
        let file = File::create_new(&temp)?;
        let result = (|| -> Result<()> {
            let mut out = BufWriter::new(file);
            serde_json::to_writer(&mut out, self)?;
            out.flush()?;
            out.get_ref().sync_all()?;
            drop(out);
            fs::rename(&temp, path)?;
            Ok(())
        })();
        if let Err(e) = result {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
        self.dirty = false;
        Ok(())
    }

    /// A new inbox invalidates delivery receipts, not local block hashes.
    /// Persist even a partially reconciled batch with the remaining paths pending.
    pub fn bind_root(&mut self, root: Option<[u8; 32]>) -> bool {
        if self.receive_root == root {
            return false;
        }
        self.receive_root = root;
        self.pending.extend(self.files.keys().cloned());
        self.dirty = true;
        true
    }

    pub fn lookup(&self, rel: &str, len: u64, mtime_ms: i64) -> Option<(&FileMeta, bool)> {
        let meta = self.files.get(rel)?;
        (meta.len == len
            && meta.mtime_ms == mtime_ms
            && len <= MAX_BYTES
            && meta.block_hashes.len() as u64 == len.div_ceil(BLOCK as u64))
        .then(|| (meta, !self.pending.contains(rel)))
    }

    pub fn record(&mut self, rel: String, meta: FileMeta, confirmed: bool) {
        if confirmed {
            self.pending.remove(&rel);
        } else {
            self.pending.insert(rel.clone());
        }
        self.files.insert(rel, meta);
        self.dirty = true;
    }

    // Forget local deletions (including directory renames), never delete on the peer.
    pub fn forget(&mut self, rel: &str) {
        let prefix = format!("{rel}/");
        let mut removed: Vec<_> = self
            .files
            .range(prefix.clone()..)
            .take_while(|(key, _)| key.starts_with(&prefix))
            .map(|(key, _)| key.clone())
            .collect();
        removed.push(rel.to_owned());
        for key in removed {
            self.dirty |= self.files.remove(&key).is_some();
            self.pending.remove(&key);
        }
    }

    pub fn retain(&mut self, seen: &HashSet<String>) {
        self.pending.retain(|key| seen.contains(key));
        let before = self.files.len();
        self.files.retain(|key, _| seen.contains(key));
        self.dirty |= self.files.len() != before;
    }
}

#[cfg(all(test, win_mac_desktop))]
mod tests {
    use super::*;

    #[test]
    fn root_change_preserves_hashes_but_not_confirmations_across_restarts() -> Result<()> {
        let dir = super::super::tests::TestDir::new()?;
        let path = dir.0.join("index.json");
        let meta = FileMeta {
            len: 1,
            mtime_ms: 2,
            block_hashes: vec![[3; 32]],
        };
        let mut index = SyncIndex::default();
        for rel in ["a", "b"] {
            index.record(rel.into(), meta.clone(), true);
        }
        index.save(&path)?;
        let mut index = SyncIndex::load(&path)?;
        assert!(!index.bind_root(None)); // legacy peer, legacy index
        assert!(index.bind_root(Some([1; 32])));
        assert_eq!(index.lookup("a", 1, 2), Some((&meta, false)));
        index.record("a".into(), meta.clone(), true);
        index.save(&path)?;
        let mut index = SyncIndex::load(&path)?;
        assert!(!index.bind_root(Some([1; 32])));
        assert_eq!(index.lookup("a", 1, 2), Some((&meta, true)));
        assert_eq!(index.lookup("b", 1, 2), Some((&meta, false)));
        assert!(index.bind_root(Some([2; 32])));
        assert_eq!(index.lookup("a", 1, 2), Some((&meta, false)));
        index.record("a".into(), meta.clone(), true);
        assert!(index.bind_root(None));
        assert_eq!(index.lookup("a", 1, 2), Some((&meta, false)));
        Ok(())
    }

    #[test]
    fn sync_index_skips_unchanged_mtime_and_size() -> Result<()> {
        let dir = super::super::tests::TestDir::new()?;
        let path = dir.0.join("index.json");
        let mut index = SyncIndex::load(&path)?;
        let meta = FileMeta {
            len: 7,
            mtime_ms: 123,
            block_hashes: vec![[1; 32]],
        };
        index.record("a/b".into(), meta.clone(), false);
        index.save(&path)?;
        let mut index = SyncIndex::load(&path)?;
        assert_eq!(index.lookup("a/b", 7, 123), Some((&meta, false)));
        assert!(index.lookup("a/b", 8, 123).is_none());
        assert!(index.lookup("a/b", 7, 124).is_none());
        index.record("a/b".into(), meta.clone(), true);
        index.save(&path)?;
        let mut index = SyncIndex::load(&path)?;
        assert_eq!(index.lookup("a/b", 7, 123), Some((&meta, true)));
        index.forget("a");
        assert!(index.lookup("a/b", 7, 123).is_none());
        Ok(())
    }
}
