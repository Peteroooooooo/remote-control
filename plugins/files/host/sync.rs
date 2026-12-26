//! Opt-in, one-way replication into a dedicated subtree. Never mirror deletions.
#[path = "sync_config.rs"]
mod config;
#[path = "sync_index.rs"]
mod index;

use super::platform::{Dir, Identity, default_dir, identity, modified, resolve, validate};
use crate::i18n::tr;
use crate::term::{
    client,
    protocol::{self, DATA, DONE, END, ERROR, OPEN, Open, READY, WAITING, What},
};
use anyhow::{Context, Result, bail, ensure};
use futures_util::{StreamExt, stream};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use index::{FileMeta, SyncIndex};
use iroh::endpoint::{RecvStream, SendStream};
use notify::Watcher;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::{Instant, sleep, sleep_until, timeout};

const BLOCK: usize = 256 * 1024;
const MIB: u64 = 1 << 20;
// Even 6144 all-255 JSON hashes fit within term::protocol's 1 MiB frame.
const MAX_BYTES: u64 = 1536 * MIB;
const MAX_FRAME: usize = 1 << 20;
const IO_WAIT: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(300);
const DEBOUNCE: Duration = Duration::from_millis(400);
// v1 ignores END payloads and returns an empty DONE. Only this explicit
// capability probe may return a root digest. It consumes no idle stream slot.
const ROOT_PROBE: &[u8] = b"rcy/file-sync/root/1";
const ROOT_CHECK: Duration = Duration::from_secs(60);


#[derive(Clone, clap::Args)]
pub struct Args {
    device: String,
    #[arg(required = true)]
    folders: Vec<PathBuf>,
    #[arg(long)]
    watch: bool,
    #[arg(long, help = tr(
        "完整扫描时重新计算文件内容哈希，并与接收端逐个核对",
        "Rehash and compare every file with the receiver on full scans."))]
    verify: bool,
    #[arg(long, default_value = "", help = tr(
        "单个源目录的远端相对子目录，默认沿用目录名",
        "Remote relative directory for a single source. Defaults to its folder name."))]
    remote_subdir: String,
    #[arg(long, help = tr("包含未被忽略或排除的隐藏文件", "Include hidden files and dotfiles unless ignored or excluded."))]
    include_hidden: bool,
    #[arg(long, default_value_t = 10000, value_parser = clap::value_parser!(u32).range(1..=10000))]
    max_files: u32,
    #[arg(long, default_value_t = 8192, value_parser = clap::value_parser!(u32).range(64..=1048576))]
    kib_per_sec: u32,
    #[arg(long)]
    exclude: Vec<String>,
    #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u8).range(1..=8))]
    concurrency: u8,
    /// Reconcile local metadata periodically. Zero uses only filesystem events.
    #[arg(long, default_value_t = 0)]
    scan_interval_secs: u32,
    #[arg(long, default_value_t = 1024, value_parser = clap::value_parser!(u32).range(1..=1536))]
    max_file_mib: u32,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
enum Request {
    List(String),
    Put {
        path: String,
        len: u64,
        hashes: Vec<[u8; 32]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        receive_root: Option<[u8; 32]>,
    },
}

fn digest(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

fn validate_block_count(len: u64, count: usize) -> Result<()> {
    ensure!(
        len <= MAX_BYTES && count as u64 == len.div_ceil(BLOCK as u64),
        "invalid file length"
    );
    Ok(())
}

fn block_len(len: u64, i: usize) -> usize {
    (len - i as u64 * BLOCK as u64).min(BLOCK as u64) as usize
}

fn hash_blocks(reader: &mut impl Read, len: u64) -> Result<Vec<[u8; 32]>> {
    let mut buf = vec![0; BLOCK];
    (0..len.div_ceil(BLOCK as u64) as usize)
        .map(|i| {
            let chunk = &mut buf[..block_len(len, i)];
            reader.read_exact(chunk)?;
            Ok(digest(chunk))
        })
        .collect()
}

async fn read(stream: &mut RecvStream, kind: u8) -> Result<Vec<u8>> {
    let (tag, bytes) = timeout(IO_WAIT, protocol::read_frame(stream))
        .await??
        .context("sync stream ended")?;
    if tag == ERROR {
        let reason = String::from_utf8_lossy(&bytes);
        let error = anyhow::anyhow!("sync rejected: {reason}");
        return Err(if permanent_rejection(&reason) { error.context(FileFailure) } else { error });
    }
    ensure!(tag == kind, "unexpected sync frame");
    Ok(bytes)
}

async fn send(stream: &mut SendStream, kind: u8, data: &[u8]) -> Result<()> {
    ensure!(data.len() <= MAX_FRAME, "sync frame too large");
    timeout(IO_WAIT, protocol::write_frame(stream, kind, data)).await??;
    Ok(())
}

// platform::Part intentionally creates numbered copies. Sync must replace precisely
// the requested name. Keep the parent pinned, and clean up only our own staging file.
struct Replacement {
    file: File,
    #[cfg(unix)]
    parent: File,
    #[cfg(unix)]
    name: std::ffi::CString,
    committed: bool,
}

impl Replacement {
    #[cfg(unix)]
    fn open_parent(path: &Path) -> std::io::Result<File> {
        use std::os::unix::fs::OpenOptionsExt;
        #[cfg(not(target_os = "macos"))]
        let flags = libc::O_DIRECTORY | libc::O_NOFOLLOW;
        // macOS rejects combining O_NOFOLLOW with O_NOFOLLOW_ANY, which covers every component.
        #[cfg(target_os = "macos")]
        let flags = libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY;
        OpenOptions::new().read(true).custom_flags(flags).open(path)
    }

    fn create(dir: &Dir, len: u64) -> Result<Self> {
        ensure!(dir.free()? >= len, "not enough disk space");
        let name = format!(".{:032x}.rcpart", super::nonce()?);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_OPEN_REPARSE_POINT};
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .access_mode(0xc000_0000 | DELETE.0)
                .share_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
                .open(dir.path.join(name))?;
            Ok(Self { file, committed: false })
        }
        #[cfg(unix)]
        {
            use std::os::unix::io::{AsRawFd, FromRawFd};
            let parent = Self::open_parent(&dir.path)?;
            let name = std::ffi::CString::new(name)?;
            // SAFETY: live parent descriptor, NUL-terminated name, exclusive new file.
            let fd = unsafe {
                libc::openat(
                    parent.as_raw_fd(),
                    name.as_ptr(),
                    libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                    0o600i32,
                )
            };
            if fd < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            // SAFETY: openat returned a new descriptor owned by this File.
            Ok(Self {
                file: unsafe { File::from_raw_fd(fd) },
                parent,
                name,
                committed: false,
            })
        }
    }

    #[cfg(unix)]
    fn check_temp(&self) -> Result<()> {
        use std::os::unix::{fs::MetadataExt, io::AsRawFd};
        let meta = self.file.metadata()?;
        let mut stat = std::mem::MaybeUninit::uninit();
        // SAFETY: fstatat initializes stat on success. Never dereference a replaced link.
        let now = unsafe {
            if libc::fstatat(
                self.parent.as_raw_fd(),
                self.name.as_ptr(),
                stat.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            ) != 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
            stat.assume_init()
        };
        ensure!(
            meta.nlink() == 1 && meta.dev() == now.st_dev as u64 && meta.ino() == now.st_ino as u64,
            "sync temporary file replaced"
        );
        Ok(())
    }

    fn publish(mut self, dest: &Path, replace: bool) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::{ffi::OsStrExt, fs::MetadataExt, io::AsRawFd};
            let target = std::ffi::CString::new(dest.file_name().unwrap().as_bytes())?;
            let fd = self.parent.as_raw_fd();
            self.check_temp()?;
            // A pinned directory can itself be moved out of the inbox. For
            // a new file, a missing or replaced parent also looks like ENOENT.
            let pinned = self.parent.metadata()?;
            let current = Self::open_parent(dest.parent().context("missing destination parent")?)
                .and_then(|parent| parent.metadata());
            ensure!(current.is_ok_and(|m| m.dev() == pinned.dev() && m.ino() == pinned.ino()),
                "permanent: {}", tr(
                    "传输期间目标目录已更改，请确认后再同步",
                    "Destination directory changed during transfer. Check it before syncing again."
                ));
            // SAFETY: both names are single components in the same open directory.
            #[cfg(target_os = "macos")]
            let result = unsafe {
                libc::renameatx_np(fd, self.name.as_ptr(), fd, target.as_ptr(), if replace { 0 } else { libc::RENAME_EXCL })
            };
            #[cfg(not(target_os = "macos"))]
            let result = unsafe { libc::renameat(fd, self.name.as_ptr(), fd, target.as_ptr()) };
            if result != 0 {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
            use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};
            let wide: Vec<_> = dest.as_os_str().encode_wide().collect();
            let size = size_of::<FILE_RENAME_INFO>() + wide.len() * 2;
            let mut buf = vec![0u64; size.div_ceil(8)];
            // SAFETY: aligned zeroed storage includes the variable length UTF-16 tail.
            // Rename the open handle, with the destination ancestors pinned by Dir.
            unsafe {
                let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
                (*info).Anonymous.ReplaceIfExists = replace;
                (*info).FileNameLength = (wide.len() * 2) as u32;
                std::ptr::copy_nonoverlapping(wide.as_ptr(), (*info).FileName.as_mut_ptr(), wide.len());
                SetFileInformationByHandle(
                    HANDLE(self.file.as_raw_handle()),
                    FileRenameInfo,
                    info.cast(),
                    size as u32,
                )
                .map_err(|err| std::io::Error::from_raw_os_error(err.code().0 & 0xffff))?;
            }
        }
        self.committed = true;
        Ok(())
    }
}

impl Drop for Replacement {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        #[cfg(unix)]
        if self.check_temp().is_ok() {
            use std::os::unix::io::AsRawFd;
            // SAFETY: name and parent are still alive.
            unsafe {
                libc::unlinkat(self.parent.as_raw_fd(), self.name.as_ptr(), 0);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};
            let info = FILE_DISPOSITION_INFO { DeleteFile: true };
            // SAFETY: the disposition applies only to the owned temporary handle.
            unsafe {
                let _ = SetFileInformationByHandle(
                    HANDLE(self.file.as_raw_handle()),
                    FileDispositionInfo,
                    (&info as *const FILE_DISPOSITION_INFO).cast(),
                    size_of::<FILE_DISPOSITION_INFO>() as u32,
                );
            }
        }
    }
}

// The async stream owner may disappear while a blocking write is still
// running. Never let the detached worker publish a revoked transfer.
struct ReceivePolicy {
    key: PathBuf,
    root: String,
    revision: u64,
    owner: std::sync::Weak<()>,
    connection: Option<iroh::endpoint::Connection>,
    #[cfg(windows)]
    logon: Option<crate::term_proc::ConsoleLogon>,
}

impl ReceivePolicy {
    fn new(key: &Path, cfg: &crate::rcy::Config, owner: &Arc<()>, _service: bool) -> Result<Self> {
        Ok(Self {
            key: key.into(),
            root: cfg.sync_root_dir.clone(),
            revision: cfg.sync_receive_revision,
            owner: Arc::downgrade(owner),
            connection: None,
            #[cfg(windows)]
            logon: _service.then(crate::term_proc::console_logon).transpose()?,
        })
    }

    fn check_owner(&self) -> Result<()> {
        ensure!(self.owner.upgrade().is_some(), "sync stream ended");
        // The node closes the connection synchronously on peer revocation.
        // Do not wait for the async stream owner to be scheduled and dropped.
        ensure!(self.connection.as_ref().is_none_or(|c| c.close_reason().is_none()), "sync connection closed");
        #[cfg(windows)]
        if let Some(logon) = self.logon {
            ensure!(logon.active_session(), "console changed during sync");
        }
        Ok(())
    }

    fn as_user<T>(&self, _service: bool, f: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
        #[cfg(windows)]
        return crate::term_proc::as_sync_user(self.logon, f);
        #[cfg(not(windows))]
        crate::term_proc::as_file_user(_service, f)
    }

    fn check(&self) -> Result<()> {
        self.check_owner()?;
        let cfg = crate::rcy::Config::load(&self.key)?;
        ensure!(cfg.sync_receive, "permanent: {}", tr("目录同步接收已停用", "Folder sync is disabled"));
        ensure!(
            cfg.sync_root_dir == self.root && cfg.sync_receive_revision == self.revision,
            "{}",
            tr("同步接收设置已更改，请重新核对目录", "Receive settings changed, recheck the folder")
        );
        Ok(())
    }

    async fn read_block(&self, rx: &mut RecvStream) -> Result<Vec<u8>> {
        // Keep the same frame reader (including its timeout and any partially
        // consumed header) alive when rechecking a stalled transfer.
        let frame = read(rx, DATA);
        tokio::pin!(frame);
        loop {
            tokio::select! {
                data = &mut frame => return data,
                _ = sleep(Duration::from_secs(1)) => self.check()?,
            }
        }
    }

    fn commit(&self, temp: Replacement, dest: &Path, previous: Option<Identity>) -> Result<()> {
        // Config::update and save_changes take this same cross-process lock.
        // Never hold it during transfer, hashing, or the potentially slow fsync.
        crate::store::with_file_lock(&crate::rcy::Config::path(&self.key), || {
            self.check()?;
            // Check the path, not just the old handle. A rename can replace a
            // file without modifying that handle. Drop read handles before the
            // Windows rename, which needs exclusive delete access.
            let current = open_existing(dest)?.map(|(_, stamp)| stamp);
            ensure!(current == previous, "permanent: {}", tr(
                "传输期间目标文件已更改，请确认后再同步",
                "Destination changed during transfer. Check it before syncing again."
            ));
            #[cfg(windows)]
            if let Some(logon) = self.logon { logon.verify_before_publish()?; }
            self.check_owner()?;
            temp.publish(dest, previous.is_some())
        })
    }
}

// Refuse simultaneous writes from different connections instead of retrying
// a collision as a later, apparently legitimate overwrite.
static WRITING: Mutex<Vec<String>> = Mutex::new(Vec::new());
struct WriteReservation(String);

impl WriteReservation {
    fn acquire(dest: &Path) -> Result<Self> {
        let path = dest.to_string_lossy().to_lowercase();
        let mut active = WRITING.lock().unwrap();
        ensure!(!active.contains(&path), "permanent: {}", tr(
            "其他同步任务正在写入该文件，请使用独立子目录",
            "Another sync is writing this file. Select a separate subfolder."
        ));
        active.push(path.clone());
        Ok(Self(path))
    }
}

impl Drop for WriteReservation {
    fn drop(&mut self) {
        WRITING.lock().unwrap().retain(|path| path != &self.0);
    }
}

fn open_existing(dest: &Path) -> Result<Option<(File, Identity)>> {
    match Dir::source(dest) {
        Ok(pair) => Ok(Some(pair)),
        Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == ErrorKind::NotFound) => Ok(None),
        Err(e) => Err(e),
    }
}

fn receive_file(
    policy: &ReceivePolicy,
    dest: &Path,
    len: u64,
    hashes: &[[u8; 32]],
    announce: impl FnOnce(&[u8]) -> Result<()>,
    mut receive: impl FnMut() -> Result<Vec<u8>>,
) -> Result<()> {
    validate_block_count(len, hashes.len())?;
    let _write = WriteReservation::acquire(dest)?;
    let (dir, _) = Dir::parent(dest)?;
    let mut old = open_existing(dest)?;
    let mut checked = Instant::now();
    let mut checkpoint = || -> Result<()> {
        if checked.elapsed() >= Duration::from_secs(1) {
            policy.check()?;
            checked = Instant::now();
        }
        Ok(())
    };
    let mut needed = vec![1; hashes.len()];
    if let Some((file, stamp)) = &mut old {
        let mut buf = vec![0; BLOCK];
        for (i, hash) in hashes.iter().enumerate() {
            checkpoint()?;
            let chunk = &mut buf[..block_len(len, i)];
            if i as u64 * BLOCK as u64 + chunk.len() as u64 > stamp.len {
                break;
            }
            file.read_exact(chunk)?;
            needed[i] = u8::from(digest(chunk) != *hash);
        }
        ensure!(identity(file)? == *stamp, "destination changed");
        if stamp.len == len && !needed.contains(&1) {
            policy.check()?;
            return announce(&needed);
        }
    }
    let mut temp = Replacement::create(&dir, len)?;
    announce(&needed)?;
    let mut buf = vec![0; BLOCK];
    for (i, hash) in hashes.iter().enumerate() {
        checkpoint()?;
        let size = block_len(len, i);
        let incoming;
        let chunk = if needed[i] == 1 {
            incoming = receive()?;
            incoming.as_slice()
        } else {
            let (file, _) = old.as_mut().context("missing old block")?;
            file.seek(SeekFrom::Start(i as u64 * BLOCK as u64))?;
            file.read_exact(&mut buf[..size])?;
            &buf[..size]
        };
        ensure!(chunk.len() == size && digest(chunk) == *hash, "sync block mismatch");
        temp.file.write_all(chunk)?;
    }
    ensure!(identity(&temp.file)?.len == len, "incomplete sync file");
    policy.check()?;
    temp.file.sync_all()?;
    policy.commit(temp, dest, old.map(|(_, stamp)| stamp))
}

// Hash the effective user-specific path, including the default inbox. The
// sender needs a stable identity, never the user's absolute directory name.
fn root_id(path: &Path) -> [u8; 32] {
    digest(path.as_os_str().as_encoded_bytes())
}

fn checked_inbox(home: &Path, receiver: &str, expected: Option<[u8; 32]>) -> Result<PathBuf> {
    if let Some(id) = expected {
        let path = config::inbox(home, receiver, false)?;
        ensure!(
            id == root_id(&path),
            "{}",
            tr(
                "接收目录已更改，将重新核对同步清单",
                "Receive folder changed, rechecking sync manifests"
            )
        );
    }
    config::inbox(home, receiver, true)
}

async fn reply_root(tx: &mut SendStream, key: &Path, service: bool) -> Result<()> {
    // Do not reuse the per-stream cached settings for a root probe.
    let cfg = crate::rcy::Config::load(key)?;
    if !cfg.sync_receive {
        return denied(tx).await;
    }
    let identity = tokio::task::spawn_blocking(move || {
        crate::term_proc::as_file_user(service, |home| {
            Ok(root_id(&config::inbox(home, &cfg.sync_root_dir, false)?))
        })
    })
    .await?;
    match identity {
        Ok(id) => send(tx, DONE, &id).await,
        Err(e) => send(tx, ERROR, e.to_string().as_bytes()).await,
    }
}

async fn denied(tx: &mut SendStream) -> Result<()> {
    let reason = format!(
        "permanent: {}",
        tr("远端未启用目录同步接收", "Folder sync is disabled on the remote host")
    );
    send(tx, ERROR, reason.as_bytes()).await
}

pub async fn serve(
    conn: iroh::endpoint::Connection, mut tx: SendStream, mut rx: RecvStream, service: bool, key: &Path,
) -> Result<()> {
    // Bound concurrent live streams, not the number of files in their lifetime.
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);
    let Ok(_permit) = SLOTS.try_acquire() else {
        let reason = format!(
            "retry: {}",
            tr("目录同步连接已达上限", "Folder sync connection limit reached")
        );
        return send(&mut tx, ERROR, reason.as_bytes()).await;
    };
    let cfg = crate::rcy::Config::load(key)?;
    if !cfg.sync_receive {
        return denied(&mut tx).await;
    }
    let owner = Arc::new(());
    let policy = Arc::new(ReceivePolicy {
        connection: Some(conn),
        ..ReceivePolicy::new(key, &cfg, &owner, service)?
    });
    send(&mut tx, READY, rc_proto::extensions::SYNC_READY).await?;
    loop {
        let (kind, data) = match timeout(IDLE, protocol::read_frame(&mut rx)).await {
            Err(_) | Ok(Ok(None)) => return Ok(()),
            Ok(Ok(Some(frame))) => frame,
            Ok(Err(e)) => return Err(e),
        };
        if kind == END {
            if data == ROOT_PROBE {
                return reply_root(&mut tx, key, service).await;
            }
            return send(&mut tx, DONE, &[]).await;
        }
        ensure!(kind == OPEN && data.len() <= MAX_FRAME, "invalid sync manifest");
        let request: Request = serde_json::from_slice(&data)?;
        if let Request::Put { len, hashes, .. } = &request {
            validate_block_count(*len, hashes.len())?;
        }
        let rt = tokio::runtime::Handle::current();
        let policy = policy.clone();
        let (out, input, result) = tokio::task::spawn_blocking(move || {
            let result = policy.as_user(service, |home| {
                policy.check()?;
                let expected = match &request {
                    Request::Put { receive_root, .. } => *receive_root,
                    Request::List(_) => None,
                };
                let root = checked_inbox(home, &policy.root, expected)?;
                let _root = Dir::open(&root, true)?;
                match request {
                    Request::List(rel) => {
                        let dir = Dir::open(&resolve(&root, &rel)?, false)?;
                        let (mut entries, _) = dir.entries()?;
                        entries.sort();
                        entries.truncate(512);
                        Ok(serde_json::to_vec(&entries)?)
                    }
                    Request::Put { path, len, hashes, .. } => {
                        let (parents, _) = path.rsplit_once('/').context("folder required")?;
                        ensure!(parents.split('/').count() <= 64, "folder too deep");
                        let dest = resolve(&root, &path)?;
                        let mut folder = root;
                        for part in parents.split('/') {
                            folder.push(part);
                            Dir::open(&folder, true)?;
                        }
                        receive_file(
                            &policy,
                            &dest,
                            len,
                            &hashes,
                            |needed| rt.block_on(send(&mut tx, DATA, needed)),
                            || rt.block_on(policy.read_block(&mut rx)),
                        )?;
                        Ok(Vec::new())
                    }
                }
            });
            (tx, rx, result)
        })
        .await?;
        (tx, rx) = (out, input);
        match result {
            Ok(reply) => send(&mut tx, DONE, &reply).await?,
            Err(e) => {
                // Unread DATA may remain after a failed write. Retire just this stream.
                let reason = if retryable(&e) {
                    format!("retry: {e}")
                } else if e.to_string().starts_with("permanent: ") {
                    e.to_string()
                } else {
                    format!("permanent: {e}")
                };
                send(&mut tx, ERROR, reason.as_bytes()).await?;
                return Ok(());
            }
        }
    }
}

type Changes = BTreeMap<PathBuf, bool>;

fn merge_changes(retry: &mut Changes, events: Changes) {
    for (path, recursive) in events {
        *retry.entry(path).or_default() |= recursive;
    }
}

// A change to an ignore file affects existing siblings and descendants even
// when none of those files emit an event. Never enqueue the rules as content.
fn ignore_scope(path: &Path) -> Option<&Path> {
    match path.file_name()?.to_str()? {
        ".gitignore" | ".ignore" => path.parent(),
        "exclude" if path.ends_with(".git/info/exclude") => path.ancestors().nth(3),
        _ => None,
    }
}

#[derive(Default)]
struct Events {
    paths: Mutex<Changes>,
    ready: tokio::sync::Notify,
}

impl Events {
    fn notify(&self, event: notify::Event, control: &Control) {
        if event.need_rescan() {
            // A rescan is independent of ordinary path batches (including
            // empty overflow notifications and an in-progress retry delay).
            control.now.notify_one();
        } else {
            self.record(event);
        }
    }

    fn record(&self, event: notify::Event) {
        use notify::{EventKind, event::ModifyKind};
        if event.kind.is_access() || event.paths.is_empty() {
            return;
        }
        // A directory metadata update is not a request to enumerate its children.
        let subtree = matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_))
        );
        let mut paths = self.paths.lock().unwrap();
        let wake = paths.is_empty();
        for path in event.paths {
            if let Some(dir) = ignore_scope(&path) {
                paths.insert(dir.to_owned(), true);
            } else {
                *paths.entry(path).or_default() |= subtree;
            }
        }
        if wake {
            self.ready.notify_one();
        }
    }

    fn take(&self) -> Changes {
        std::mem::take(&mut *self.paths.lock().unwrap())
    }
}

struct Folder {
    root: PathBuf,
    name: String,
    filters: Gitignore,
    index: SyncIndex,
    cache: PathBuf,
}

struct Job {
    folder: usize,
    src: PathBuf,
    rel: String,
    cached: Option<FileMeta>,
}

#[derive(Default)]
struct Batch {
    jobs: Vec<Job>,
    scanned: usize,
    errors: usize,
    last_error: String,
    retry: Changes,
    pushed: usize,
}

impl Batch {
    fn error(&mut self, error: impl std::fmt::Display) {
        self.errors += 1;
        self.last_error = error.to_string().chars().take(512).collect();
        eprintln!("sync: {error}");
    }
}

// WalkBuilder applies directory rules during a walk. For an individual notification
// match just its ancestry, sharing parsed rules across the debounce window.
#[derive(Default)]
struct Rules {
    local: HashMap<PathBuf, Gitignore>,
    global: Option<Gitignore>,
    include_hidden: bool,
}

impl Rules {
    fn load(&mut self, dir: &Path) -> Result<()> {
        if self.local.contains_key(dir) {
            return Ok(());
        }
        let mut rules = GitignoreBuilder::new(dir);
        for name in [".git/info/exclude", ".gitignore", ".ignore"] {
            let file = dir.join(name);
            if file.is_file()
                && let Some(err) = rules.add(&file)
            {
                // GitignoreBuilder retains the other valid patterns.
                if err.io_error().is_some() { return Err(err.into()); }
                eprintln!("sync: ignoring invalid pattern in {}: {err}", file.display());
            }
        }
        self.local.insert(dir.into(), rules.build()?);
        Ok(())
    }

    fn ignored(&mut self, root: &Path, path: &Path, is_dir: bool) -> Result<bool> {
        let mut parent = root.to_owned();
        let mut layers: Vec<_> = root.ancestors().skip(1).map(Path::to_owned).collect();
        layers.reverse();
        for ancestor in &layers {
            self.load(ancestor)?;
        }
        for part in path.strip_prefix(root)? {
            if !self.include_hidden && part.to_string_lossy().starts_with('.') {
                return Ok(true);
            }
            self.load(&parent)?;
            layers.push(parent.clone());
            parent.push(part);
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN;
                if !self.include_hidden
                    && fs::symlink_metadata(&parent)?.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0 != 0
                {
                    return Ok(true);
                }
            }
            let directory = parent != path || is_dir;
            let global = self.global.get_or_insert_with(|| Gitignore::global().0);
            let mut decisions = layers
                .iter()
                .rev()
                .map(|dir| self.local[dir].matched(&parent, directory));
            let decision = decisions
                .find(|m| !m.is_none())
                .unwrap_or_else(|| global.matched(&parent, directory));
            if decision.is_ignore() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Folder {
    fn new(root: PathBuf, args: &Args, peer: &iroh::EndpointId, task: &str, key: &Path) -> Result<Self> {
        let name = config::destination(config::source(&root)?, &args.remote_subdir)?;
        let cfg = crate::rcy::Config::load(key)?;
        let inbox = config::inbox(&crate::term_proc::home(false)?, &cfg.sync_root_dir, false)?;
        config::check_overlap(&root, &inbox)?;
        let filters = config::filters(&root, &args.exclude)?;
        let cache = SyncIndex::path(key, peer, &root, task, &args.remote_subdir);
        let index = SyncIndex::load(&cache).unwrap_or_else(|e| {
            eprintln!("sync: rebuilding {}: {e}", cache.display());
            SyncIndex::default()
        });
        Ok(Self {
            root,
            name,
            filters,
            index,
            cache,
        })
    }

    fn excluded(&self, path: &Path, is_dir: bool) -> bool {
        // An ignore negation can only re-include an entry if the full walk
        // would reach it. Never re-open a pruned subtree via notifications.
        path.ancestors()
            .take_while(|p| *p != self.root)
            .any(|p| self.filters.matched(p, p != path || is_dir).is_ignore())
    }

    fn relative(&self, path: &Path) -> Result<String> {
        let rel = path.strip_prefix(&self.root)?.to_str().context("non UTF-8 path")?;
        let rel = rel.replace(std::path::MAIN_SEPARATOR, "/");
        let rel = format!("{}/{rel}", self.name);
        resolve(&self.root, &rel)?;
        Ok(rel)
    }

    fn collect(&mut self, folder: usize, args: &Args, changes: Option<&Changes>, force: bool, batch: &mut Batch) {
        let errors_before = batch.errors;
        let mut paths = BTreeSet::new();
        let mut rules = Rules {
            include_hidden: args.include_hidden,
            ..Default::default()
        };
        let mut walk: Vec<(PathBuf, usize)> = Vec::new();
        // A rule at the source root needs the normal full walk for this folder only.
        let notified = changes.is_some();
        let changes = changes.filter(|paths| paths.get(&self.root) != Some(&true));
        if let Some(changes) = changes {
            for (path, subtree) in changes {
                if path == &self.root
                    || !path.starts_with(&self.root)
                    || walk.last().is_some_and(|(dir, _)| path.starts_with(dir))
                {
                    continue;
                }
                let depth = path.strip_prefix(&self.root).unwrap().components().count();
                if depth + self.name.matches('/').count() > 64 {
                    continue;
                }
                let result = (|| -> Result<()> {
                    let metadata = match fs::symlink_metadata(path) {
                        Err(e) if e.kind() == ErrorKind::NotFound => {
                            if let Ok(rel) = self.relative(path) {
                                self.index.forget(&rel);
                            }
                            return Ok(());
                        }
                        other => other?,
                    };
                    if !(metadata.is_file() || metadata.is_dir() && *subtree) {
                        return Ok(());
                    }
                    Dir::open(path.parent().context("missing parent")?, false)?;
                    if self.excluded(path, metadata.is_dir()) || rules.ignored(&self.root, path, metadata.is_dir())? {
                        return Ok(());
                    }
                    if metadata.is_dir() {
                        Dir::open(path, false)?;
                        walk.push((path.clone(), depth));
                    } else {
                        paths.insert(path.clone());
                    }
                    Ok(())
                })();
                if let Err(e) = result {
                    if e.is::<std::io::Error>() && retryable(&e) {
                        batch.retry.insert(path.clone(), *subtree);
                    }
                    batch.error(format!("{}: {e:#}", path.display()));
                }
            }
        } else {
            walk.push((self.root.clone(), 0));
        }
        let limit = (args.max_files as usize).saturating_sub(batch.scanned);
        'roots: for (root, depth) in walk {
            // Prune excluded directories before the walker reads their children
            // (including nested .ignore files). Notifications use the same matcher.
            let filters = self.filters.clone();
            let include_hidden = args.include_hidden;
            for item in ignore::WalkBuilder::new(root)
                .require_git(false)
                .follow_links(false)
                .hidden(!args.include_hidden)
                .filter_entry(move |item| {
                    item.depth() == 0 || (include_hidden || !item.file_name().to_string_lossy().starts_with('.'))
                        && !filters
                            .matched(item.path(), item.file_type().is_some_and(|t| t.is_dir()))
                            .is_ignore()
                })
                .max_depth(Some(64usize.saturating_sub(depth + self.name.matches('/').count())))
                .build()
            {
                match item {
                    Err(e) => {
                        #[cfg(windows)]
                        if e.io_error().is_some_and(temporary_lock) {
                            batch.retry.insert(self.root.clone(), true);
                        }
                        batch.error(e);
                    }
                    Ok(item)
                        if item.file_type().is_some_and(|t| t.is_file()) && ignore_scope(item.path()).is_none() =>
                    {
                        paths.insert(item.into_path());
                        if paths.len() > limit {
                            break 'roots;
                        }
                    }
                    _ => {}
                }
            }
        }
        if paths.len() > limit {
            batch.error("scan limit exceeded");
        }
        batch.scanned += paths.len().min(limit);
        let mut seen = HashSet::new();
        for src in paths.into_iter().take(limit) {
            // Do not watch our own state writes if the configuration folder is under a source.
            if src
                .file_name()
                .is_some_and(|n| n.to_string_lossy().trim_start_matches('.').starts_with("rcy-sync"))
                && let (Some(parent), Some(cache)) = (src.parent(), self.cache.parent())
                && (parent == cache || parent.canonicalize().is_ok_and(|p| cache.canonicalize().is_ok_and(|c| c == p)))
            {
                continue;
            }
            let result = (|| -> Result<()> {
                let rel = self.relative(&src)?;
                let stamp = fs::symlink_metadata(&src)?;
                ensure!(stamp.is_file(), "not a regular file");
                ensure!(
                    stamp.len() <= u64::from(args.max_file_mib) * MIB,
                    "file exceeds size limit"
                );
                if changes.is_none() {
                    seen.insert(rel.clone());
                }
                // A notification is stronger evidence than a timestamp. Editors
                // can preserve mtime or issue two same-sized writes in one tick.
                // Manual verification always rehashes, even with a warm index.
                let cached = if force {
                    None
                } else {
                    match self.index.lookup(&rel, stamp.len(), modified(&stamp)?) {
                        Some((meta, confirmed)) if notified => {
                            let fresh = prepare(&src, u64::from(args.max_file_mib) * MIB)?;
                            if confirmed && meta == &fresh {
                                return Ok(());
                            }
                            Some(fresh)
                        }
                        Some((_, true)) => return Ok(()),
                        Some((meta, false)) => Some(meta.clone()),
                        None => None,
                    }
                };
                batch.jobs.push(Job {
                    folder,
                    src: src.clone(),
                    rel,
                    cached,
                });
                Ok(())
            })();
            if let Err(e) = result {
                if e.is::<SourceChanged>() || (e.is::<std::io::Error>() && retryable(&e)) {
                    batch.retry.insert(src.clone(), false);
                }
                batch.error(format!("{}: {e:#}", src.display()));
            }
        }
        if changes.is_none() && batch.errors == errors_before {
            self.index.retain(&seen);
        }
    }
}

fn prepare(src: &Path, max_bytes: u64) -> Result<FileMeta> {
    let (mut file, stamp) = Dir::source(src)?;
    ensure!(stamp.len <= max_bytes, "file exceeds size limit");
    let mtime_ms = modified(&file.metadata()?)?;
    let block_hashes = hash_blocks(&mut file, stamp.len)?;
    ensure!(identity(&file)? == stamp, SourceChanged);
    Ok(FileMeta {
        len: stamp.len,
        mtime_ms,
        block_hashes,
    })
}

// A single clock for all concurrent streams. Reserve small slices of a DATA
// frame so even the minimum rate does not burst a whole 256 KiB at a time.
struct Pacer {
    control: Arc<Control>,
    bytes_per_sec: u64,
    next: tokio::sync::Mutex<Instant>,
}

impl Pacer {
    fn new(kib_per_sec: u32, control: Arc<Control>) -> Self {
        Self {
            control,
            bytes_per_sec: u64::from(kib_per_sec) * 1024,
            next: tokio::sync::Mutex::new(Instant::now()),
        }
    }

    async fn data(&self, tx: &mut SendStream, path: &str, bytes: &[u8]) -> Result<()> {
        let mut header = [DATA; 5];
        header[1..].copy_from_slice(&(bytes.len() as u32).to_be_bytes());
        timeout(IO_WAIT, tx.write_all(&header)).await??;
        let quantum = (self.bytes_per_sec / 16).min(64 * 1024) as usize;
        for slice in bytes.chunks(quantum) {
            let at = {
                let mut next = self.next.lock().await;
                let at = (*next).max(Instant::now());
                *next = at + Duration::from_secs_f64(slice.len() as f64 / self.bytes_per_sec as f64);
                at
            };
            if at > Instant::now() {
                sleep_until(at).await;
            }
            timeout(IO_WAIT, tx.write_all(slice)).await??;
            self.control.progress(path, slice.len());
        }
        Ok(())
    }
}

struct Wire {
    tx: SendStream,
    rx: RecvStream,
    used: Instant,
}

struct Peer {
    ep: iroh::Endpoint,
    conn: iroh::endpoint::Connection,
    idle: Mutex<Vec<Wire>>,
    receive_root: Option<[u8; 32]>,
}

fn sync_open() -> Open {
    Open::basic(What::FileSync, String::new(), String::new())
}

impl Peer {
    async fn connect(source: client::NodeQuery, id: iroh::EndpointId) -> Result<Self> {
        let client::Session {
            ep, conn, send, recv, ..
        } = timeout(IO_WAIT, client::connect_sync(source, id)).await??;
        Ok(Self {
            ep,
            conn,
            receive_root: None,
            idle: Mutex::new(vec![Wire {
                tx: send,
                rx: recv,
                used: Instant::now(),
            }]),
        })
    }

    async fn stream(&self) -> Result<Wire> {
        while let Some(wire) = self.idle.lock().unwrap().pop() {
            if wire.used.elapsed() < IDLE - IO_WAIT {
                return Ok(wire);
            }
        }
        // serve_term authenticates the connection and rechecks host permissions
        // on each additional bi-stream. Require the exact v1 capability every time.
        timeout(IO_WAIT, async {
            let (mut tx, mut rx) = self.conn.open_bi().await?;
            send(&mut tx, OPEN, &sync_open().encode()).await?;
            loop {
                match protocol::read_frame(&mut rx).await? {
                    Some((WAITING, _)) => continue,
                    Some((READY, payload)) if payload == rc_proto::extensions::SYNC_READY => break,
                    Some((ERROR, reason)) => bail!("{}", String::from_utf8_lossy(&reason)),
                    _ => bail!("{}", tr("对方未允许同步通道", "Peer did not admit the sync stream")),
                }
            }
            Ok(Wire {
                tx,
                rx,
                used: Instant::now(),
            })
        })
        .await?
    }

    async fn probe_root(&mut self) -> Result<()> {
        let mut wire = self.stream().await?;
        send(&mut wire.tx, END, ROOT_PROBE).await?;
        let reply = read(&mut wire.rx, DONE).await?;
        let root = match reply.as_slice() {
            [] if self.receive_root.is_none() => None, // legacy v1
            bytes => Some(
                bytes
                    .try_into()
                    .context(tr("接收目录标识无效", "Invalid receive folder identity"))?,
            ),
        };
        if self.receive_root != root {
            // Other pooled streams can still have a cached copy of the old
            // receiver configuration. Re-open them against the selected root.
            self.idle.get_mut().unwrap().clear();
            self.receive_root = root;
        }
        Ok(())
    }

    async fn prepare(peer: &mut Option<Self>, source: client::NodeQuery, id: iroh::EndpointId) -> Result<&Self> {
        let fresh = peer.as_ref().is_none_or(|p| p.conn.close_reason().is_some());
        let session = if fresh {
            peer.insert(Self::connect(source, id).await?)
        } else {
            peer.as_mut().unwrap()
        };
        // The capability is fixed for the lifetime of a v1 connection.
        if fresh || session.receive_root.is_some() {
            session.probe_root().await?;
        }
        Ok(session)
    }

    async fn push(&self, job: &Job, meta: &FileMeta, pacer: &Pacer) -> Result<()> {
        let mut wire = self.stream().await?;
        let manifest = serde_json::to_vec(&Request::Put {
            path: job.rel.clone(),
            len: meta.len,
            hashes: meta.block_hashes.clone(),
            receive_root: self.receive_root,
        })?;
        send(&mut wire.tx, OPEN, &manifest).await?;
        let needed = read(&mut wire.rx, DATA).await?;
        ensure!(
            needed.len() == meta.block_hashes.len() && needed.iter().all(|b| *b <= 1),
            "invalid block request"
        );
        if needed.contains(&1) {
            let path = job.src.clone();
            let (mut src, stamp) = tokio::task::spawn_blocking(move || Dir::source(&path)).await??;
            let mut buf = vec![0; BLOCK];
            for (i, need) in needed.into_iter().enumerate() {
                if need == 0 { continue; }
                let len = block_len(meta.len, i);
                let expected = meta.block_hashes[i];
                (src, buf) = tokio::task::spawn_blocking(move || -> Result<_> {
                    let chunk = &mut buf[..len];
                    src.seek(SeekFrom::Start(i as u64 * BLOCK as u64))?;
                    src.read_exact(chunk)?;
                    ensure!(digest(chunk) == expected, SourceChanged);
                    Ok((src, buf))
                }).await??;
                pacer.data(&mut wire.tx, &job.rel, &buf[..len]).await?;
            }
            ensure!(tokio::task::spawn_blocking(move || identity(&src)).await?? == stamp, SourceChanged);
        }
        read(&mut wire.rx, DONE).await?;
        wire.used = Instant::now();
        self.idle.lock().unwrap().push(wire);
        Ok(())
    }

    async fn close(self) {
        let streams = self.idle.into_inner().unwrap();
        let _ = timeout(
            Duration::from_secs(2),
            stream::iter(streams).for_each_concurrent(None, |mut wire| async move {
                if send(&mut wire.tx, END, &[]).await.is_ok() {
                    let _ = read(&mut wire.rx, DONE).await;
                }
            }),
        )
        .await;
        client::bye(&self.conn, &self.ep).await;
    }
}

#[derive(Debug)]
struct SourceChanged;
impl std::fmt::Display for SourceChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("source changed during transfer")
    }
}
impl std::error::Error for SourceChanged {}

// Older peers send only a message. Treat unclassified I/O errors as transient
// so a locked or temporarily unavailable destination can recover automatically.
fn permanent_rejection(reason: &str) -> bool {
    let reason = reason.strip_prefix("sync rejected: ").unwrap_or(reason);
    if reason.starts_with("retry: ") {
        return false;
    }
    let lower = reason.to_ascii_lowercase();
    // A v1 host may have tagged a Win32 sharing or lock violation permanent.
    if lower.contains("(os error 32)") || lower.contains("(os error 33)") {
        return false;
    }
    ["permanent:", "permission denied", "access denied", "sync is disabled",
     "invalid file", "unsafe", "symlink", "hard link", "not a regular file",
     "folder required", "folder too deep", "exceeds size limit", "invalid path",
     "invalid block", "invalid sync", "unsupported", "invalid name"]
        .iter().any(|s| lower.contains(s))
}

#[cfg(windows)]
fn temporary_lock(io: &std::io::Error) -> bool {
    // A pending rename/delete can also return ERROR_ACCESS_DENIED.
    // Local OS errors are distinct from explicit remote policy denials.
    matches!(io.raw_os_error(), Some(5 | 32 | 33 | 1224))
}

fn retryable(error: &anyhow::Error) -> bool {
    if error.is::<FileFailure>() { return false; }
    if let Some(io) = error.downcast_ref::<std::io::Error>() {
        #[cfg(windows)]
        if temporary_lock(io) {
            return true;
        }
        return !matches!(io.kind(), ErrorKind::PermissionDenied | ErrorKind::InvalidInput
            | ErrorKind::InvalidData | ErrorKind::Unsupported | ErrorKind::IsADirectory);
    }
    let reason = error.to_string();
    !permanent_rejection(&reason)
        && ![crate::net::CLOSE_AUTO_ACCEPT_REQUIRED, crate::net::CLOSE_NOT_MET, crate::net::CLOSE_DENIED]
            .into_iter()
            .any(|code| reason == crate::net::close_text(code))
}

#[derive(Debug)]
struct FileFailure;
impl std::fmt::Display for FileFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr("文件不可用", "File unavailable"))
    }
}

async fn push_batch(folders: &mut [Folder], batch: &mut Batch, args: &Args, peer: &Peer, pacer: &Pacer) -> Changes {
    let mut retry = Changes::new();
    let limit = u64::from(args.max_file_mib) * MIB;
    let jobs = std::mem::take(&mut batch.jobs);
    let mut jobs = jobs.into_iter();
    let pending = std::iter::from_fn(|| {
        if peer.conn.close_reason().is_some() {
            None
        } else {
            jobs.next()
        }
    });
    let mut work = stream::iter(pending)
        .map(|mut job| async move {
            let meta = match job.cached.take() {
                Some(meta) => Ok(meta),
                None => {
                    let src = job.src.clone();
                    tokio::task::spawn_blocking(move || prepare(&src, limit))
                        .await
                        .map_err(anyhow::Error::from)
                        .and_then(|result| result)
                }
            };
            let result = match &meta {
                Ok(meta) => peer.push(&job, meta, pacer).await,
                Err(_) => return (job, None, meta.map(|_| ())),
            };
            (job, meta.ok(), result)
        })
        .buffer_unordered(usize::from(args.concurrency));
    while let Some((job, meta, result)) = work.next().await {
        {
            let mut status = pacer.control.status.lock().unwrap();
            status.completed += 1;
            if !status.running && (status.completed == status.total || status.completed % 32 == 1) {
                eprintln!(
                    "{}/{} · {} · {:.1} KiB/s",
                    status.completed, status.total, job.rel, status.speed
                );
            }
        }
        if let Err(e) = &result {
            batch.error(format!("{}: {e:#}", job.src.display()));
            if retryable(e) {
                retry.insert(job.src, false);
            }
            if e.is::<SourceChanged>() || e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == ErrorKind::UnexpectedEof) {
                // Size and mtime may be unchanged at filesystem timestamp precision.
                folders[job.folder].index.forget(&job.rel);
                continue;
            }
        } else {
            batch.pushed += 1;
        }
        if let Some(meta) = meta {
            folders[job.folder].index.record(job.rel, meta, result.is_ok());
        }
    }
    drop(work);
    // A disconnected stream must not trigger hashing the rest of a large tree.
    if !jobs.as_slice().is_empty() {
        batch.error("connection closed, remaining files queued for retry");
        retry.extend(jobs.map(|job| (job.src, false)));
    }
    retry
}

#[derive(Default)]
struct Control {
    stop: tokio::sync::Notify,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
    index_path: Mutex<Option<PathBuf>>,
    now: tokio::sync::Notify,
    status: Mutex<Status>,
}

#[derive(Default, Clone)]
struct Status {
    running: bool,
    watching: bool,
    retry_now: bool,
    last_sync: Option<String>,
    completed: usize,
    total: usize,
    pushed: usize,
    current: String,
    speed: f64,
    meter: Option<(Instant, usize)>,
    error: String,
}

fn local_time() -> String {
    #[cfg(windows)]
    let (year, month, day, hour, minute, second) = unsafe {
        let t = windows::Win32::System::SystemInformation::GetLocalTime();
        (t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    };
    #[cfg(unix)]
    let (year, month, day, hour, minute, second) = unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec,
        )
    };
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

impl Control {
    fn plan(&self, batch: &Batch) {
        let mut status = self.status.lock().unwrap();
        status.total = batch.jobs.len();
        status.completed = 0;
        if let Some(job) = batch.jobs.first() {
            status.current.clone_from(&job.rel);
        }
        drop(status);
        if let Some(ctx) = crate::rcy::LOBBY.get() {
            ctx.request_repaint();
        }
    }

    fn progress(&self, path: &str, size: usize) {
        let mut status = self.status.lock().unwrap();
        if status.current != path { status.current = path.to_owned(); }
        let (start, bytes) = status.meter.get_or_insert_with(|| (Instant::now(), 0));
        *bytes += size;
        if start.elapsed() >= Duration::from_millis(250) {
            status.speed = *bytes as f64 / start.elapsed().as_secs_f64() / 1024.;
            status.meter = Some((Instant::now(), 0));
        }
    }

    fn report(&self, batch: &Batch, ui: Option<&egui::Context>) {
        let mut status = self.status.lock().unwrap();
        if batch.pushed > 0 || (batch.scanned > 0 && batch.errors == 0) {
            status.last_sync = Some(local_time());
        }
        status.pushed += batch.pushed;
        status.current.clear();
        status.meter = None;
        status.speed = 0.;
        status.error = if batch.errors > 0 {
            format!("{} {} · {}", batch.errors, crate::i18n::tr("项失败", "failed"), batch.last_error)
        } else {
            String::new()
        };
        drop(status);
        if let Some(ui) = crate::rcy::LOBBY.get().or(ui) {
            ui.request_repaint();
        }
    }
}

fn start_watcher(
    args: &Args,
    events: Arc<Events>,
    control: Arc<Control>,
    ui: Option<egui::Context>,
) -> Result<notify::RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
        Ok(event) => events.notify(event, &control),
        Err(e) => {
            let mut batch = Batch::default();
            batch.error(e);
            control.report(&batch, ui.as_ref());
            control.now.notify_one();
        }
    })?;
    for root in &args.folders {
        watcher.watch(root, notify::RecursiveMode::Recursive)?;
    }
    Ok(watcher)
}

struct Source<'a> {
    key: &'a Path,
    node: client::NodeQuery,
}

fn resume_scan(changes: &mut Option<Changes>, force: &mut bool, extra: Changes, limit: usize) {
    // A failed connection has not scanned the dequeued paths yet. Preserve
    // them across retries so an unchanged timestamp cannot mask an edit.
    if let Some(pending) = changes {
        merge_changes(pending, extra);
        if pending.len() > limit {
            *changes = None;
            *force = true;
        }
    } else if !extra.is_empty() {
        // A full scan was already pending when a new edit woke the watch.
        *force = true;
    }
}

fn bind_receive_root(
    folders: &mut [Folder], root: Option<[u8; 32]>, changes: &mut Option<Changes>, force: &mut bool,
) {
    for folder in folders {
        // An edit in one file, or a probe with no local changes, must reconcile
        // the entire tree when previous confirmations refer to another inbox.
        if folder.index.bind_root(root) {
            // An inbox switch invalidates confirmations but retains cached
            // hashes. Never discard a stronger, explicit edit notification.
            *force |= changes.take().is_some_and(|paths| !paths.is_empty());
        }
    }
}

async fn drive(
    mut args: Args,
    source: Source<'_>,
    task: &str,
    control: &Arc<Control>,
    ui: Option<&egui::Context>,
    peer: &mut Option<Peer>,
    folders: &mut Vec<Folder>,
) -> Result<()> {
    ensure!(!args.device.trim().is_empty(), "device required");
    let args = tokio::task::spawn_blocking(move || -> Result<_> {
        ensure!(
            args.remote_subdir.is_empty() || args.folders.len() == 1,
            "{}",
            tr(
                "自定义远端子目录时只能指定一个源目录",
                "Specify one source for a custom remote subfolder"
            )
        );
        let mut names = HashSet::new();
        for path in &mut args.folders {
            *path = std::path::absolute(&*path)?;
            let name = config::destination(config::source(path)?, &args.remote_subdir)?;
            ensure!(
                names.insert(name.to_lowercase()),
                "{}",
                tr("目标目录重复", "Duplicate destination folder")
            );
        }
        Ok(Arc::new(args))
    }).await??;
    let mut backoff = Duration::from_secs(1);
    let id = loop {
        let device = args.device.clone();
        let node = source.node.clone();
        match tokio::task::spawn_blocking(move || client::sync_peer(&node, &device)).await? {
            Ok(id) => break id,
            Err(e) if args.watch => {
                let mut batch = Batch::default();
                batch.error(e);
                control.report(&batch, ui);
                sleep(backoff).await;
                backoff = (backoff * 2).min(IO_WAIT);
            }
            Err(e) => return Err(e),
        }
    };
    backoff = Duration::from_secs(1);
    let events = Arc::new(Events::default());
    let setup = (args.clone(), events.clone(), control.clone(), ui.cloned(), source.key.to_owned(), task.to_owned());
    let (initial, _watcher) = tokio::task::spawn_blocking(move || -> Result<_> {
        let (args, events, control, ui, key, task) = setup;
        let folders = args.folders.iter()
            .map(|dir| Folder::new(dir.clone(), &args, &id, &task, &key))
            .collect::<Result<Vec<_>>>()?;
        if !task.is_empty() {
            *control.index_path.lock().unwrap() = folders.first().map(|f| f.cache.clone());
        }
        // Arm before the initial walk so an edit during startup cannot be lost.
        let watcher = args.watch.then(|| start_watcher(&args, events, control, ui)).transpose()?;
        Ok((folders, watcher))
    }).await??;
    *folders = initial;
    // The saved peer may be an alias, so also check the resolved EndpointId.
    let _targets = config::reserve_targets(id, folders.iter().map(|folder| folder.name.as_str()))?;
    let pacer = Pacer::new(args.kib_per_sec, control.clone());
    let interval = Duration::from_secs(args.scan_interval_secs.into());
    let mut deadline = Instant::now() + interval;
    let mut changes = None;
    let mut force = args.verify;
    loop {
        // Check *before* collect: a warm index can otherwise suppress every
        // job, leaving no transport on which to discover a changed root.
        let session = match Peer::prepare(peer, source.node.clone(), id).await {
            Ok(session) => session,
            Err(e) => {
                *peer = None;
                let mut batch = Batch::default();
                batch.error(format!("{} · {e:#}", tr("连接失败", "Connection failed")));
                control.report(&batch, ui);
                if !args.watch {
                    return Err(e);
                }
                let transient = retryable(&e);
                let extra = tokio::select! {
                    _ = control.now.notified() => {
                        changes = None;
                        force = true;
                        continue;
                    }
                    _ = events.ready.notified(), if !transient => {
                        sleep(DEBOUNCE).await;
                        events.take()
                    }
                    _ = sleep(backoff), if transient => {
                        backoff = (backoff * 2).min(IO_WAIT);
                        Changes::new()
                    }
                };
                resume_scan(&mut changes, &mut force, extra, args.max_files as usize);
                continue;
            }
        };
        let root = session.receive_root;
        bind_receive_root(folders, root, &mut changes, &mut force);
        let full = changes.is_none();
        let mut scan = std::mem::take(folders);
        let scan_args = args.clone();
        let (scanned, mut batch) = tokio::task::spawn_blocking(move || {
            let mut batch = Batch::default();
            for (i, folder) in scan.iter_mut().enumerate() {
                folder.collect(i, &scan_args, changes.as_ref(), force, &mut batch);
            }
            (scan, batch)
        }).await?;
        *folders = scanned;
        if !batch.jobs.is_empty() {
            control.plan(&batch);
            if task.is_empty() {
                eprintln!(
                    "{} {} · {} {}",
                    tr("已扫描", "Scanned"),
                    batch.scanned,
                    tr("待同步", "Queued"),
                    batch.jobs.len()
                );
            }
        }
        let mut retry = std::mem::take(&mut batch.retry);
        if !batch.jobs.is_empty() {
            merge_changes(
                &mut retry,
                push_batch(folders, &mut batch, &args, session, &pacer).await,
            );
        }
        let mut save = std::mem::take(folders);
        (*folders, batch) = tokio::task::spawn_blocking(move || {
            for folder in &mut save {
                if let Err(e) = folder.index.save(&folder.cache) { batch.error(e); }
            }
            (save, batch)
        }).await?;
        control.report(&batch, ui);
        if task.is_empty() {
            eprintln!(
                "{} {} · {} {} · {} {}",
                tr("已扫描", "Scanned"),
                batch.scanned,
                tr("已推送", "Pushed"),
                batch.pushed,
                tr("失败", "Failed"),
                batch.errors
            );
        }
        if !args.watch {
            ensure!(batch.errors == 0, "{} sync errors: {}", batch.errors, batch.last_error);
            return Ok(());
        }
        if full {
            deadline = Instant::now() + interval;
        }
        if !retry.is_empty() {
            // Keep accepting notifications during backoff. Only failed and newly
            // touched paths are reconsidered, including files edited while offline.
            if batch.pushed == 0 {
                *peer = None;
            }
            tokio::select! {
                _ = control.now.notified() => {
                    changes = None;
                    force = true;
                }
                _ = sleep(backoff) => {
                    backoff = (backoff * 2).min(IO_WAIT);
                    // Keep new events queued if the retry already fills the batch.
                    if retry.len() + events.paths.lock().unwrap().len() <= args.max_files as usize {
                        merge_changes(&mut retry, events.take());
                    }
                    changes = Some(retry);
                }
            }
            continue;
        }
        backoff = Duration::from_secs(1);
        force = false;
        tokio::select! {
            _ = control.now.notified() => {
                changes = None;
                force = true;
            }
            _ = sleep_until(deadline), if !interval.is_zero() => {
                changes = None;
                force = args.verify;
            }
            // Enabled watches only. An empty delta checks the receiver without
            // walking local directories or rehashing unchanged files.
            _ = sleep(ROOT_CHECK), if root.is_some() => changes = Some(Changes::new()),
            _ = events.ready.notified() => {
                sleep(DEBOUNCE).await;
                changes = Some(events.take());
            }
        }
    }
}

fn execute(args: Args, source: Source<'_>, task: &str, control: &Arc<Control>, ui: Option<&egui::Context>) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    rt.block_on(async {
        let mut peer = None;
        let mut folders = Vec::new();
        let outcome = tokio::select! {
            biased;
            _ = control.stop.notified() => Ok(()),
            result = drive(args, source, task, control, ui, &mut peer, &mut folders) => result,
        };
        if let Some(session) = peer {
            session.close().await;
        }
        // Completed files in a cancelled batch are still valid checkpoints.
        tokio::task::spawn_blocking(move || -> Result<()> {
            for mut folder in folders { folder.index.save(&folder.cache)?; }
            Ok(())
        }).await??;
        outcome
    })
}

pub fn run(args: Args) -> Result<()> {
    let key = crate::net::default_key_path();
    let _link = crate::rcy::scenes::Link::start(&key);
    let _scene = crate::rcy::SceneGuard::enter(crate::rcy::Scene::FileSync);
    execute(args, Source { key: &key, node: client::default_query() }, "", &Arc::new(Control::default()), None)
}

struct LaunchRetry {
    task: config::Task,
    at: Instant,
    delay: Duration,
}

/// SceneManager owns the watch plan. A disabled task allocates no runtime,
/// filesystem watcher or network connection until explicitly synced.
#[derive(Default)]
pub(crate) struct Supervisor {
    planned: Vec<config::Task>,
    retries: HashMap<String, LaunchRetry>,
    receiver: Option<String>,
    task_stamp: Option<(std::time::SystemTime, u64)>,
}

// The existing scene watcher (including its polling fallback) sees external
// config changes. Never stat the profile on every egui frame.
static TASK_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Supervisor {
    pub(crate) fn retry_at(&self) -> Option<Instant> {
        self.retries.values().map(|retry| retry.at).min()
    }

    pub(crate) fn reload(&mut self, key: &Path, node: client::NodeQuery) {
        let receiver = crate::rcy::Config::load(key).ok().map(|cfg| cfg.sync_root_dir);
        let restart = receiver != self.receiver;
        self.receiver = receiver;
        let stamp = TaskPanel::stamp(key);
        if stamp != self.task_stamp {
            self.task_stamp = stamp;
            TASK_REVISION.fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        let tasks = config::load(&config::path(key)).unwrap_or_else(|e| {
            crate::log!("rcy-sync.json: {e:#}");
            Vec::new()
        });
        let next: Vec<_> = tasks.into_iter().filter(config::Task::autostart).collect();
        // Re-read the saved plan on every retry. Stop, removal and edits must
        // cancel stale deadlines, even if no worker ever started.
        self.retries.retain(|_, retry| !restart && next.contains(&retry.task));
        self.planned.retain(|old| {
            if restart || !next.contains(old) {
                task_control(&old.id).stop.notify_one();
                return false;
            }
            let control = task_control(&old.id);
            let status = control.status.lock().unwrap();
            if status.running {
                return status.watching;
            }
            // The thread started, but setup (e.g. installing the watcher)
            // failed. Drop wakes the manager; never spin on that notification.
            let delay = Duration::from_secs(30);
            self.retries.insert(
                old.id.clone(),
                LaunchRetry {
                    task: old.clone(),
                    at: Instant::now() + delay,
                    delay,
                },
            );
            false
        });
        for task in next {
            if self.planned.contains(&task) {
                continue;
            }
            let control = task_control(&task.id);
            let mut status = control.status.lock().unwrap();
            let immediate = std::mem::take(&mut status.retry_now);
            // A cancelled worker may still be flushing its index. Its Drop
            // schedules another reload. Never block KVM/SSH waiting on disk.
            if status.running {
                self.retries.remove(&task.id);
                continue;
            }
            drop(status);
            if !immediate
                && self
                    .retries
                    .get(&task.id)
                    .is_some_and(|retry| retry.at > Instant::now())
            {
                continue;
            }
            let ctx = crate::rcy::LOBBY.get().cloned().unwrap_or_default();
            let previous = self.retries.remove(&task.id);
            match start_task(key, node.clone(), &task, false, ctx) {
                Ok(()) => self.planned.push(task),
                Err(e) => {
                    let delay = previous.map_or(Duration::from_secs(1), |r| (r.delay * 2).min(IO_WAIT));
                    task_control(&task.id).status.lock().unwrap().error =
                        format!("{e:#} · {} {} s", tr("将在以下时间后重试", "Retry in"), delay.as_secs());
                    self.retries.insert(
                        task.id.clone(),
                        LaunchRetry {
                            task,
                            at: Instant::now() + delay,
                            delay,
                        },
                    );
                }
            }
        }
        if let Some(ctx) = crate::rcy::LOBBY.get() {
            ctx.request_repaint();
        }
    }
}

static TASKS: Mutex<Vec<(String, Arc<Control>)>> = Mutex::new(Vec::new());

pub(crate) fn active_sync_count() -> usize {
    TASKS
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, c)| c.status.lock().unwrap().running)
        .count()
}

fn report_scene() {
    // Publish concurrent worker starts and exits in snapshot order, outside TASKS/status locks.
    static REPORT: Mutex<()> = Mutex::new(());
    let _report = REPORT.lock().unwrap();
    crate::rcy::set_scene(crate::rcy::Scene::FileSync, active_sync_count() > 0);
}

fn task_control(id: &str) -> Arc<Control> {
    let mut tasks = TASKS.lock().unwrap();
    if let Some((_, control)) = tasks.iter().find(|(key, _)| key == id) {
        return control.clone();
    }
    let control = Arc::new(Control::default());
    tasks.push((id.into(), control.clone()));
    control
}

// The worker closure owns this guard even if the OS fails to spawn its thread.
struct RunningTask {
    control: Arc<Control>,
    ctx: egui::Context,
}

impl RunningTask {
    fn begin(id: &str, watch: bool, ctx: egui::Context) -> Result<Self> {
        let mut tasks = TASKS.lock().unwrap();
        let control = Arc::new(Control::default());
        if let Some((_, old)) = tasks.iter_mut().find(|(key, _)| key == id) {
            let previous = old.status.lock().unwrap().clone();
            ensure!(!previous.running, "already running");
            *control.status.lock().unwrap() = previous;
            *old = control.clone();
        } else {
            tasks.push((id.into(), control.clone()));
        }
        {
            let mut status = control.status.lock().unwrap();
            status.running = true;
            status.watching = watch;
            status.error.clear();
            status.current.clear();
            status.speed = 0.;
            status.meter = None;
        }
        drop(tasks);
        report_scene();
        Ok(Self { control, ctx })
    }
}

impl Drop for RunningTask {
    fn drop(&mut self) {
        {
            let mut status = self.control.status.lock().unwrap();
            status.running = false;
            status.current.clear();
            status.speed = 0.;
        }
        report_scene();
        self.ctx.request_repaint();
        crate::rcy::manager::reload();
    }
}

// A slow source check may complete after the lobby has begun shutdown.
// Serialize only registration and publication of the join handle with shutdown.
static STOPPING: Mutex<bool> = Mutex::new(false);

fn start_task(key: &Path, node: client::NodeQuery, task: &config::Task, once: bool, ctx: egui::Context) -> Result<()> {
    let args = task.args(once)?;
    let stopping = STOPPING.lock().unwrap();
    ensure!(!*stopping, "folder sync is shutting down");
    let id = task.id.clone();
    let worker = RunningTask::begin(&id, args.watch, ctx)?;
    let key = key.to_owned();
    let control = worker.control.clone();
    let thread = std::thread::Builder::new().name("folder-sync".into()).spawn(move || {
        let _link = crate::rcy::scenes::Link::start(&key);
        if let Err(e) = execute(args, Source { key: &key, node }, &id, &worker.control, Some(&worker.ctx)) {
            worker.control.status.lock().unwrap().error = format!("{e:#}");
        }
    })?;
    *control.worker.lock().unwrap() = Some(thread);
    Ok(())
}

pub(crate) fn shutdown() {
    *STOPPING.lock().unwrap() = true;
    let tasks = TASKS.lock().unwrap().clone();
    for (_, control) in &tasks { control.stop.notify_one(); }
    for (_, control) in tasks {
        if let Some(thread) = control.worker.lock().unwrap().take() {
            let _ = thread.join();
        }
    }
}

type Picker = std::sync::mpsc::Receiver<Result<Vec<PathBuf>>>;

fn remove_index(key: &Path, task: &config::Task) -> Result<()> {
    let control = task_control(&task.id);
    ensure!(!control.status.lock().unwrap().running, "stop the task before removing it");
    let mut paths = BTreeSet::new();
    if let Some(path) = control.index_path.lock().unwrap().take() { paths.insert(path); }
    if let Ok(peer) = task.device.parse() {
        paths.insert(SyncIndex::path(key, &peer, &task.local_dir, &task.id, &task.remote_subdir));
    } else {
        // Legacy tasks allowed aliases. Resolve locally even if the node is offline.
        let store = crate::store::Store::load(&crate::store::devices_path(key))?;
        for device in store.devices {
            paths.insert(SyncIndex::path(key, &device.id, &task.local_dir, &task.id, &task.remote_subdir));
        }
    }
    for path in paths {
        match fs::remove_file(path) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

#[derive(Default, Clone)]
struct TaskPanel {
    key: PathBuf,
    tasks: Vec<config::Task>,
    stamp: Option<(std::time::SystemTime, u64)>,
    draft: config::Task,
    directory: String,
    excludes: String,
    error: String,
    load_failed: bool,
    picker: Option<Arc<Mutex<Picker>>>,
    editing: Option<String>,
}

enum Action {
    Reload,
    Save,
    Edit(usize),
    Remove(usize),
    Watch(usize),
    Stop(usize),
    Once(usize),
}

impl TaskPanel {
    fn stamp(key: &Path) -> Option<(std::time::SystemTime, u64)> {
        let meta = config::path(key).metadata().ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    fn load(key: &Path) -> Self {
        let stamp = Self::stamp(key);
        match config::load(&config::path(key)) {
            Ok(tasks) => {
                // Validate source availability at save/start, so unplugging a
                // drive cannot prevent stopping or removing its saved task.
                Self {
                    key: key.into(),
                    stamp,
                    tasks,
                    ..Self::default()
                }
            }
            Err(e) => Self {
                key: key.into(),
                stamp,
                load_failed: true,
                error: format!("{e:#}"),
                ..Self::default()
            },
        }
    }

    fn apply(&mut self, action: Action, ctx: egui::Context, node: client::NodeQuery) -> Result<()> {
        if !matches!(action, Action::Reload) && self.stamp != Self::stamp(&self.key) {
            *self = Self::load(&self.key);
            bail!("{}", tr("配置已变化，已重新加载，请重试", "Task configuration changed and was reloaded. Try again."));
        }
        let mut tasks = self.tasks.clone();
        match action {
            Action::Reload => {
                *self = Self::load(&self.key);
                return Ok(());
            }
            Action::Edit(i) => {
                self.draft = tasks[i].clone();
                self.directory = self.draft.local_dir.to_string_lossy().into_owned();
                self.excludes = self.draft.excludes.join("\n");
                self.editing = Some(self.draft.id.clone());
            }
            Action::Save => {
                let mut task = self.draft.clone();
                if self.editing.is_none() { task.id = format!("{:032x}", super::nonce()?); }
                ensure!(!task.device.is_empty(), "{}", tr("请选择配对设备", "Choose a paired device"));
                task.local_dir = self.directory.trim().into();
                task.excludes = self
                    .excludes
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .map(String::from)
                    .collect();
                task.validate()?;
                if let Some(id) = &self.editing {
                    let previous = tasks.iter_mut().find(|t| &t.id == id).context("task removed")?;
                    ensure!(
                        !task_control(id).status.lock().unwrap().running,
                        "{}",
                        tr("请先停止任务", "Stop the task first")
                    );
                    if previous.local_dir != task.local_dir
                        || previous.device != task.device
                        || previous.remote_subdir != task.remote_subdir
                    {
                        remove_index(&self.key, previous)?;
                    }
                    *previous = task;
                } else {
                    tasks.push(task);
                }
                config::save(&config::path(&self.key), &tasks)?;
                self.reset();
            }
            Action::Remove(i) => {
                let removed = tasks.remove(i);
                remove_index(&self.key, &removed)?;
                if self.editing.as_ref() == Some(&removed.id) { self.reset(); }
                config::save(&config::path(&self.key), &tasks)?;
                TASKS.lock().unwrap().retain(|(id, _)| id != &removed.id);
            }
            Action::Watch(i) => {
                tasks[i].validate()?;
                tasks[i].enabled = true;
                tasks[i].resume_on_startup = true;
                config::save(&config::path(&self.key), &tasks)?;
                crate::rcy::manager::reload();
            }
            Action::Stop(i) => {
                tasks[i].enabled = false;
                tasks[i].resume_on_startup = false;
                config::save(&config::path(&self.key), &tasks)?;
                if !self.tasks[i].autostart() {
                    task_control(&tasks[i].id).stop.notify_one();
                }
                crate::rcy::manager::reload();
            }
            Action::Once(i) => {
                let control = task_control(&tasks[i].id);
                let mut status = control.status.lock().unwrap();
                if status.running {
                    control.now.notify_one();
                } else if tasks[i].autostart() {
                    // Retry the enabled watch, not a one-shot job that exits.
                    status.retry_now = true;
                    drop(status);
                    crate::rcy::manager::reload();
                } else {
                    drop(status);
                    start_task(&self.key, node, &tasks[i], true, ctx)?;
                }
            }
        }
        self.stamp = Self::stamp(&self.key);
        self.tasks = tasks;
        Ok(())
    }

    fn reset(&mut self) {
        self.directory.clear();
        self.excludes.clear();
        self.draft = config::Task::default();
        self.picker = None;
        self.editing = None;
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        select: impl FnOnce(&mut egui::Ui, &mut String),
        name: impl Fn(&str) -> Option<String>,
        pick: impl FnOnce(&egui::Ui) -> Picker,
    ) -> Option<Action> {
        if let Some(picker) = self.picker.clone() {
            match picker.lock().unwrap().try_recv() {
                Ok(paths) => {
                    self.picker = None;
                    match paths {
                        Ok(paths) => if let Some(path) = paths.first() {
                            self.directory = path.to_string_lossy().into_owned();
                        },
                        Err(e) => self.error = format!("{e:#}"),
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.picker = None,
                Err(_) => {}
            }
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        if self.load_failed {
            return ui.button(tr("重新加载 rcy-sync.json", "Reload rcy-sync.json")).clicked().then_some(Action::Reload);
        }
        ui.weak(tr(
            "单向推送会覆盖同路径文件，删除不会同步。不同设备请使用不同的远端子目录。启动监听后会随大厅自动恢复。",
            "One-way sync replaces matching files. Deletions stay local. Use distinct remote subfolders per device. Watches resume on startup.",
        ));
        let mut action = None;
        for (i, task) in self.tasks.iter().enumerate() {
            let status = task_control(&task.id).status.lock().unwrap().clone();
            ui.push_id(&task.id, |ui| {
                ui.group(|ui| {
                    let peer = name(&task.device).unwrap_or_else(|| {
                        task.device
                            .parse::<iroh::EndpointId>()
                            .map(|id| id.fmt_short().to_string())
                            .unwrap_or_else(|_| task.device.clone())
                    });
                    let subdir = if task.remote_subdir.is_empty() {
                        task.local_dir.file_name().and_then(|n| n.to_str()).unwrap_or_default()
                    } else {
                        &task.remote_subdir
                    };
                    ui.strong(format!("{} → {peer} / {subdir}", task.local_dir.display()))
                        .on_hover_text(&task.device);
                    ui.small(format!(
                        "{} KiB/s · {} {} · {} {} s · {} {}",
                        task.kib_per_sec, task.concurrency, tr("并发", "streams"),
                        tr("扫描间隔", "Scan interval"), task.scan_interval_secs,
                        tr("排除", "Exclude"), task.excludes.join(", ")
                    ));
                    if task.enabled && !task.resume_on_startup {
                        ui.colored_label(ui.visuals().warn_fg_color, tr(
                            "旧版监听已暂停。请核对目标目录，点击「启动监听」后才会自动恢复。",
                            "Legacy watch paused. Check the destination and choose Start watching to allow automatic resume.",
                        ));
                    }
                    ui.horizontal_wrapped(|ui| {
                        if status.running || task.autostart() {
                            if ui.button(tr("停止", "Stop")).clicked() { action = Some(Action::Stop(i)); }
                            if status.running {
                                ui.label(if status.watching {
                                    tr("监听中", "Watching")
                                } else {
                                    tr("同步中", "Syncing")
                                });
                                if !status.current.is_empty() {
                                    ui.ctx().request_repaint_after(Duration::from_millis(400));
                                }
                            } else if status.error.is_empty() {
                                ui.label(tr("正在启动", "Starting"));
                            }
                        } else if ui.button(tr("启动监听", "Start watching")).clicked() {
                            action = Some(Action::Watch(i));
                        }
                        if ui.add_enabled(!status.running || status.watching, egui::Button::new(tr("立即同步", "Sync now"))).clicked() {
                            action = Some(Action::Once(i));
                        }
                        ui.add_enabled_ui(!status.running && !task.autostart(), |ui| {
                            if ui.button(tr("编辑", "Edit")).clicked() { action = Some(Action::Edit(i)); }
                            if ui.button(tr("移除", "Remove")).clicked() { action = Some(Action::Remove(i)); }
                        });
                    });
                    if !status.current.is_empty() {
                        ui.label(format!("{} · {:.1} KiB/s", status.current, status.speed));
                    }
                    if status.total > 0 {
                        ui.add(
                            egui::ProgressBar::new(status.completed as f32 / status.total as f32).text(format!(
                                "{} / {} {}",
                                status.completed,
                                status.total,
                                tr("项已处理", "processed")
                            )),
                        );
                    }
                    let last = status.last_sync.as_deref().unwrap_or("—");
                    ui.small(format!("{} {last} · {} {}", tr("上次同步", "Last sync"), status.pushed,
                        tr("个文件已推送", "files pushed")));
                    if !status.error.is_empty() { ui.colored_label(ui.visuals().error_fg_color, status.error); }
                });
            });
        }
        let editing = self.editing.is_some();
        egui::CollapsingHeader::new(if editing { tr("编辑任务", "Edit task") } else { tr("添加目录", "Add folder") })
            .id_salt(("sync-editor", &self.editing))
            .default_open(editing || self.tasks.is_empty())
            .show(ui, |ui| {
                select(ui, &mut self.draft.device);
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.picker.is_none(), egui::Button::new(tr("选择目录…", "Choose folder…"))).clicked() {
                        self.picker = Some(Arc::new(Mutex::new(pick(ui))));
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.directory).desired_width(f32::INFINITY)
                        .hint_text(tr("本地绝对路径", "Absolute folder path")));
                });
                ui.add(egui::TextEdit::singleline(&mut self.draft.remote_subdir).desired_width(f32::INFINITY)
                    .hint_text(tr("远端子目录，如 work/notes，留空沿用本地目录名",
                        "Remote subfolder, e.g. work/notes. Leave blank for local folder name")));
                ui.checkbox(&mut self.draft.include_hidden,
                    tr("包含隐藏文件（可能包含 .env 等敏感文件）", "Include hidden files (may include secrets such as .env)"));
                ui.add(egui::TextEdit::multiline(&mut self.excludes).desired_rows(2)
                    .hint_text(tr("排除规则，每行一条", "Exclude patterns, one per line")));
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::DragValue::new(&mut self.draft.kib_per_sec).range(64..=1048576).suffix(" KiB/s"));
                    ui.add(egui::DragValue::new(&mut self.draft.concurrency).range(1..=8).suffix(tr(" 并发", " streams")));
                    ui.add(egui::DragValue::new(&mut self.draft.scan_interval_secs)
                        .suffix(tr(" 秒扫描一次（0 仅监听）", " s per scan (0 = events only)")));
                });
                ui.horizontal(|ui| {
                    if ui.button(if editing { tr("保存修改", "Save changes") } else { tr("添加任务", "Add task") }).clicked() {
                        action = Some(Action::Save);
                    }
                    if editing && ui.button(tr("取消", "Cancel")).clicked() { self.reset(); }
                });
            });
        action
    }
}

#[derive(Clone, Default)]
struct TaskDrawer {
    panel: TaskPanel,
    pending: Option<Arc<Mutex<std::sync::mpsc::Receiver<TaskPanel>>>>,
    revision: Option<u64>,
}

impl TaskDrawer {
    fn submit(&mut self, ctx: egui::Context, work: impl FnOnce(TaskPanel) -> TaskPanel + Send + 'static) {
        if self.pending.is_some() { return; }
        let (tx, rx) = std::sync::mpsc::channel();
        let state = self.panel.clone();
        match std::thread::Builder::new().name("sync-settings".into()).spawn(move || {
            let _ = tx.send(work(state));
            ctx.request_repaint();
        }) {
            Ok(_) => self.pending = Some(Arc::new(Mutex::new(rx))),
            Err(e) => {
                self.panel.error = e.to_string();
                self.panel.load_failed = true;
            }
        }
    }

    fn poll(&mut self) {
        let Some(pending) = &self.pending else { return };
        let result = pending.lock().unwrap().try_recv();
        match result {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Ok(panel) => self.panel = panel,
            Err(_) => {
                self.panel.error = tr("同步任务设置加载失败", "Sync settings worker stopped").into();
                self.panel.load_failed = true;
            }
        }
        self.pending = None;
    }
}

pub fn panel(
    ui: &mut egui::Ui,
    key: &Path,
    query: impl FnOnce() -> client::NodeQuery,
    select: impl FnOnce(&mut egui::Ui, &mut String),
    name: impl Fn(&str) -> Option<String>,
    pick: impl FnOnce(&egui::Ui) -> Picker,
) {
    ui.collapsing(tr("目录同步任务", "Folder sync tasks"), |ui| {
        let id = egui::Id::new(("folder_sync_tasks", key));
        let mut state = ui.data(|d| d.get_temp::<TaskDrawer>(id)).unwrap_or_default();
        state.poll();
        let revision = TASK_REVISION.load(std::sync::atomic::Ordering::Acquire);
        if state.pending.is_none() && state.revision != Some(revision) {
            let initial = state.revision.is_none();
            state.revision = Some(revision);
            state.panel.key = key.to_owned();
            state.submit(ui.ctx().clone(), move |panel| {
                if initial || panel.stamp != TaskPanel::stamp(&panel.key) {
                    TaskPanel::load(&panel.key)
                } else {
                    panel
                }
            });
        }
        if state.pending.is_some() {
            ui.spinner();
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        } else if let Some(action) = state.panel.show(ui, select, name, pick) {
            let node = query();
            let ctx = ui.ctx().clone();
            state.submit(ctx.clone(), move |mut panel| {
                panel.error.clear();
                if let Err(e) = panel.apply(action, ctx, node) {
                    panel.error = format!("{e:#}");
                }
                panel
            });
        }
        ui.data_mut(|d| d.insert_temp(id, state));
    });
}

#[cfg(all(test, win_mac_desktop))]
mod tests {
    use super::*;

    #[test]
    fn pending_settings_do_not_block_the_drawer_or_run_twice() -> Result<()> {
        let mut drawer = TaskDrawer::default();
        let ctx = egui::Context::default();
        let (release, wait) = std::sync::mpsc::channel();
        drawer.submit(ctx.clone(), move |mut panel| {
            wait.recv_timeout(Duration::from_secs(2)).unwrap();
            panel.directory = "first".into();
            panel
        });
        drawer.poll();
        assert!(drawer.pending.is_some());
        drawer.submit(ctx, |mut panel| {
            panel.directory = "duplicate".into();
            panel
        });
        release.send(())?;
        let deadline = Instant::now() + Duration::from_secs(2);
        while drawer.pending.is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            drawer.poll();
        }
        assert!(drawer.pending.is_none());
        assert_eq!(drawer.panel.directory, "first");
        Ok(())
    }

    #[test]
    fn stale_command_reloads_the_saved_plan_without_applying_an_old_index() -> Result<()> {
        let profile = TestDir::new()?;
        let key = profile.0.join("device.key");
        let mut panel = TaskPanel::load(&key);
        let task = config::Task {
            id: "different".into(),
            device: "peer".into(),
            local_dir: profile.0.join("unplugged"),
            ..Default::default()
        };
        config::save(&config::path(&key), std::slice::from_ref(&task))?;
        let query: client::NodeQuery = Arc::new(|_| panic!("stale action must not dial"));
        assert!(panel.apply(Action::Once(0), egui::Context::default(), query).is_err());
        assert!(panel.tasks == vec![task]);
        Ok(())
    }

    #[test]
    fn sync_dials_only_computers_in_the_owning_node_snapshot() -> Result<()> {
        let saved = iroh::SecretKey::generate().public();
        let phone = iroh::SecretKey::generate().public();
        let other = iroh::SecretKey::generate().public();
        let node: client::NodeQuery = Arc::new(move |command| {
            assert_eq!(command, "peek");
            Ok(format!("dev\t{saved}\t1\t1\t-\tonline\t1\tlan\t1\tlaptop\t-\t0\n\
                        dev\t{phone}\t1\t1\t-\tonline\t1\tlan\t1\tlaptop\t-\t1\n"))
        });
        assert_eq!(client::sync_peer(&node, "laptop")?, saved);
        assert_eq!(client::sync_peer(&node, &saved.to_string())?, saved);
        assert!(client::sync_peer(&node, &other.to_string()).is_err());
        assert!(client::sync_peer(&node, &phone.to_string()).is_err());
        Ok(())
    }

    static SCENE_TEST: Mutex<()> = Mutex::new(());

    #[test]
    fn sync_scene_tracks_workers_and_independent_host_sessions() -> Result<()> {
        let _test = SCENE_TEST.lock().unwrap();
        use crate::rcy::{Scene, SceneGuard, scene_active};
        let ctx = egui::Context::default();
        let first = RunningTask::begin("watch", true, ctx.clone())?;
        assert!(scene_active(Scene::FileSync));
        assert!(RunningTask::begin("watch", false, ctx.clone()).is_err());
        let second = RunningTask::begin("once", false, ctx)?;
        assert_eq!(active_sync_count(), 2);
        drop(first);
        assert_eq!(active_sync_count(), 1);
        assert!(scene_active(Scene::FileSync));
        let host = SceneGuard::enter(Scene::FileSync);
        drop(second);
        assert_eq!(active_sync_count(), 0);
        assert!(scene_active(Scene::FileSync));
        drop(host);
        assert!(!scene_active(Scene::FileSync));
        TASKS.lock().unwrap().retain(|(id, _)| id != "watch" && id != "once");
        Ok(())
    }

    pub(super) struct TestDir(pub PathBuf);

    impl TestDir {
        pub fn new() -> Result<Self> {
            let temp = std::env::temp_dir();
            #[cfg(unix)]
            let temp = temp.canonicalize()?;
            let path = temp.join(format!("rc-sync-{:032x}", super::super::nonce()?));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn receive_policy(profile: &TestDir, dest: &Path, owner: &Arc<()>) -> Result<ReceivePolicy> {
        let key = profile.0.join("device.key");
        let cfg = crate::rcy::Config::update(&key, |cfg| {
            cfg.sync_receive = true;
            cfg.sync_root_dir = dest.to_str().unwrap().into();
        })?;
        ReceivePolicy::new(&key, &cfg, owner, false)
    }

    #[test]
    fn legacy_enabled_task_requires_explicit_resume_before_startup() -> Result<()> {
        let _test = SCENE_TEST.lock().unwrap();
        let profile = TestDir::new()?;
        let source = TestDir::new()?;
        let key = profile.0.join("device.key");
        let path = config::path(&key);
        let legacy = serde_json::json!([{
            "id": "legacy", "device": "peer", "enabled": true, "local_dir": source.0,
        }]);
        fs::write(&path, serde_json::to_vec(&legacy)?)?;
        let mut supervisor = Supervisor::default();
        let node: client::NodeQuery = Arc::new(|_| Ok(String::new()));
        supervisor.reload(&key, node.clone());
        assert!(supervisor.planned.is_empty() && supervisor.retries.is_empty());
        let mut panel = TaskPanel::load(&key);
        assert!(panel.tasks[0].enabled && !panel.tasks[0].autostart());
        panel.apply(Action::Watch(0), egui::Context::default(), node.clone())?;
        assert!(config::load(&path)?[0].autostart());
        panel.apply(Action::Stop(0), egui::Context::default(), node)?;
        assert!(!config::load(&path)?[0].autostart());
        TASKS.lock().unwrap().retain(|(id, _)| id != "legacy");
        Ok(())
    }

    #[test]
    fn supervisor_restores_only_enabled_tasks_and_stop_persists() -> Result<()> {
        let _test = SCENE_TEST.lock().unwrap();
        let profile = TestDir::new()?;
        let source = TestDir::new()?;
        let key = profile.0.join("device.key");
        let node: client::NodeQuery = Arc::new(|_| Ok(String::new()));
        let mut task = config::Task {
            id: "restored".into(),
            device: "peer".into(),
            local_dir: source.0.clone(),
            ..Default::default()
        };
        let mut supervisor = Supervisor::default();
        config::save(&config::path(&key), &[task.clone()])?;
        supervisor.reload(&key, node.clone());
        assert!(supervisor.planned.is_empty());
        let stamp = TaskPanel::stamp(&key);
        task.enabled = true;
        task.resume_on_startup = true;
        config::save(&config::path(&key), &[task])?;
        assert_ne!(stamp, TaskPanel::stamp(&key));
        supervisor.reload(&key, node.clone());
        let control = task_control("restored");
        assert!(control.status.lock().unwrap().running);
        supervisor.reload(&key, node.clone());
        assert!(Arc::ptr_eq(&control, &task_control("restored")));
        let mut panel = TaskPanel::load(&key);
        panel.apply(Action::Stop(0), egui::Context::default(), node.clone())?;
        assert!(!config::load(&config::path(&key))?[0].enabled);
        supervisor.reload(&key, node);
        assert!(supervisor.planned.is_empty());
        control.worker.lock().unwrap().take().unwrap().join().unwrap();
        assert!(!control.status.lock().unwrap().running);
        TASKS.lock().unwrap().retain(|(id, _)| id != "restored");
        Ok(())
    }

    #[test]
    fn missing_source_retries_only_while_enabled_and_recovers_as_a_watch() -> Result<()> {
        let _test = SCENE_TEST.lock().unwrap();
        let profile = TestDir::new()?;
        let key = profile.0.join("device.key");
        let node: client::NodeQuery = Arc::new(|_| Ok(String::new()));
        let mut task = config::Task {
            id: "offline-drive".into(),
            enabled: true,
            resume_on_startup: true,
            device: "peer".into(),
            local_dir: profile.0.join("removable"),
            ..Default::default()
        };
        let save = |task: &config::Task| config::save(&config::path(&key), std::slice::from_ref(task));
        save(&task)?;
        let mut supervisor = Supervisor::default();
        supervisor.reload(&key, node.clone());
        assert!(supervisor.planned.is_empty());
        assert_eq!(supervisor.retries[&task.id].delay, Duration::from_secs(1));
        let first = Instant::now() + IO_WAIT;
        supervisor.retries.get_mut(&task.id).unwrap().at = first;
        assert!(!task_control(&task.id).status.lock().unwrap().running);
        supervisor.reload(&key, node.clone());
        assert_eq!(supervisor.retry_at(), Some(first));
        supervisor.retries.get_mut(&task.id).unwrap().at = Instant::now();
        supervisor.reload(&key, node.clone());
        assert_eq!(supervisor.retries[&task.id].delay, Duration::from_secs(2));
        task.enabled = false;
        save(&task)?;
        supervisor.reload(&key, node.clone());
        assert!(supervisor.retry_at().is_none());
        task.enabled = true;
        save(&task)?;
        supervisor.reload(&key, node.clone());
        let mut panel = TaskPanel::load(&key);
        panel.apply(Action::Once(0), egui::Context::default(), node.clone())?;
        assert!(task_control(&task.id).status.lock().unwrap().retry_now);
        supervisor.reload(&key, node.clone());
        assert_eq!(supervisor.retries[&task.id].delay, Duration::from_secs(2));
        fs::create_dir(&task.local_dir)?;
        supervisor.retries.get_mut(&task.id).unwrap().at = Instant::now();
        supervisor.reload(&key, node.clone());
        assert!(supervisor.retry_at().is_none());
        assert_eq!(supervisor.planned.len(), 1);
        let control = task_control(&task.id);
        let status = control.status.lock().unwrap().clone();
        assert!(status.running && status.watching);
        task.enabled = false;
        save(&task)?;
        supervisor.reload(&key, node);
        control.worker.lock().unwrap().take().unwrap().join().unwrap();
        TASKS.lock().unwrap().retain(|(id, _)| id != &task.id);
        Ok(())
    }

    #[test]
    fn transient_os_errors_do_not_override_explicit_policy() {
        assert!(!permanent_rejection("permanent: Access denied (os error 32)"));
        assert!(!permanent_rejection("retry: Permission denied (os error 5)"));
        assert!(retryable(&anyhow::anyhow!("sync rejected: retry: Access denied")));
        assert!(permanent_rejection("permanent: access denied"));
        assert!(permanent_rejection("sync is disabled"));
        assert!(!retryable(&anyhow::anyhow!(crate::net::close_text(
            crate::net::CLOSE_DENIED
        ))));
        assert!(retryable(&anyhow::anyhow!(crate::net::close_text(
            crate::net::CLOSE_LOCKED
        ))));
        #[cfg(windows)]
        for code in [5, 32, 33, 1224] {
            assert!(retryable(&std::io::Error::from_raw_os_error(code).into()));
        }
    }

    #[test]
    fn hidden_and_pruned_subtrees_match_between_scan_and_notification() -> Result<()> {
        let dir = TestDir::new()?;
        let (mut folder, mut args) = test_folder(&dir.0)?;
        let peer = iroh::SecretKey::generate().public();
        args.remote_subdir = "project/test".into();
        args.exclude = vec![
            "node_modules/".into(),
            "!node_modules/file".into(),
            "target/".into(),
            ".git/".into(),
        ];
        let mut events = Changes::new();
        for name in [
            ".env",
            ".vscode/file",
            ".github/actions",
            "target/big",
            ".git/objects/a",
            "node_modules/file",
        ] {
            let path = dir.0.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(&path, "test")?;
            events.insert(path, false);
        }
        folder.filters = config::filters(&dir.0, &args.exclude)?;
        let mut batch = Batch::default();
        folder.collect(0, &args, None, false, &mut batch);
        assert!(batch.jobs.is_empty());
        args.include_hidden = true;
        let mut folder = Folder::new(dir.0.clone(), &args, &peer, "test", &dir.0.join("device.key"))?;
        for changes in [None, Some(&events)] {
            let mut batch = Batch::default();
            folder.collect(0, &args, changes, false, &mut batch);
            assert_eq!(batch.errors, 0);
            let rel: Vec<_> = batch.jobs.iter().map(|job| job.rel.as_str()).collect();
            assert_eq!(
                rel,
                [
                    "project/test/.env",
                    "project/test/.github/actions",
                    "project/test/.vscode/file"
                ]
            );
            let control = Control::default();
            control.plan(&batch);
            assert_eq!(control.status.lock().unwrap().total, 3);
        }
        Ok(())
    }

    #[test]
    fn v1_manifest_omits_receive_root_and_stale_roots_cannot_publish() -> Result<()> {
        let legacy = br#"{"Put":{"path":"a/b","len":0,"hashes":[]}}"#;
        let request: Request = serde_json::from_slice(legacy)?;
        assert_eq!(serde_json::to_vec(&request)?, legacy);
        let dir = TestDir::new()?;
        let new = dir.0.join("new");
        let error = checked_inbox(&dir.0, new.to_str().unwrap(), Some(root_id(&dir.0))).unwrap_err();
        assert!(retryable(&error));
        assert!(!new.exists());
        Ok(())
    }

    async fn loopback() -> Result<(Peer, iroh::Endpoint, iroh::endpoint::Connection)> {
        use crate::term::protocol::ALPN;
        use iroh::{Endpoint, RelayMode, endpoint::presets::Minimal};
        let bind = || {
            Endpoint::builder(Minimal)
                .relay_mode(RelayMode::Disabled)
                .clear_ip_transports()
                .bind_addr("127.0.0.1:0")
                .unwrap()
                .alpns(vec![ALPN.to_vec()])
                .bind()
        };
        let (ep, host) = tokio::try_join!(bind(), bind())?;
        let addr = iroh::EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
        let (conn, incoming) = tokio::join!(ep.connect(addr, ALPN), async { host.accept().await.unwrap().await });
        let peer = Peer {
            ep,
            conn: conn?,
            idle: Mutex::new(Vec::new()),
            receive_root: None,
        };
        Ok((peer, host, incoming?))
    }

    #[tokio::test]
    async fn peer_revocation_prevents_publish_even_before_owner_is_dropped() -> Result<()> {
        let (_peer, _host, incoming) = loopback().await?;
        let dir = TestDir::new()?;
        let profile = TestDir::new()?;
        let owner = Arc::new(());
        let mut policy = receive_policy(&profile, &dir.0, &owner)?;
        policy.connection = Some(incoming.clone());
        let path = dir.0.join("file");
        fs::write(&path, b"old")?;
        let result = receive_file(&policy, &path, 3, &[digest(b"new")], |_| Ok(()), || {
            incoming.close(crate::net::CLOSE_DENIED.into(), b"revoked");
            Ok(b"new".to_vec())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&path)?, b"old");
        assert_eq!(fs::read_dir(&dir.0)?.count(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn disabled_receiver_aborts_a_stalled_block_before_timeout() -> Result<()> {
        let (peer, _host, incoming) = loopback().await?;
        let profile = TestDir::new()?;
        let key = profile.0.join("device.key");
        let root = TestDir::new()?;
        let dir = root.0.join("test");
        fs::create_dir(&dir)?;
        let path = dir.join("report.txt");
        fs::write(&path, b"old")?;
        crate::rcy::Config::update(&key, |cfg| {
            cfg.sync_receive = true;
            cfg.sync_root_dir = root.0.to_str().unwrap().into();
        })?;
        let server = async {
            let (tx, mut rx) = incoming.accept_bi().await?;
            assert_eq!(Open::decode(&read(&mut rx, OPEN).await?)?.what, What::FileSync);
            serve(incoming.clone(), tx, rx, false, &key).await
        };
        let sender = async {
            let mut wire = peer.stream().await?;
            let request = Request::Put {
                path: "test/report.txt".into(),
                len: 3,
                hashes: vec![digest(b"new")],
                receive_root: None, // Legacy sender without the root extension.
            };
            send(&mut wire.tx, OPEN, &serde_json::to_vec(&request)?).await?;
            assert_eq!(read(&mut wire.rx, DATA).await?, [1]);
            // Leave a partial frame on the wire. Revocation must not wait for
            // the remaining data or the much longer stream I/O timeout.
            wire.tx.write_all(&[DATA, 0, 0, 0, 3, b'n']).await?;
            crate::rcy::Config::update(&key, |cfg| cfg.sync_receive = false)?;
            let error = read(&mut wire.rx, DONE).await.unwrap_err();
            assert!(!retryable(&error));
            anyhow::Ok(())
        };
        timeout(Duration::from_secs(10), async { tokio::try_join!(server, sender) }).await??;
        assert_eq!(fs::read(&path)?, b"old");
        assert_eq!(fs::read_dir(&dir)?.count(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn changed_inbox_replays_an_unchanged_file_without_a_local_event() -> Result<()> {
        let (mut peer, _host, incoming) = loopback().await?;
        let profile = TestDir::new()?;
        let key = profile.0.join("device.key");
        let source = TestDir::new()?;
        fs::write(source.0.join("report.txt"), b"unchanged")?;
        let (folder, args) = test_folder(&source.0)?;
        let mut folders = [folder];
        let first = TestDir::new()?;
        let second = TestDir::new()?;
        let server = async {
            // Probe, first put (reused for the second probe), second put.
            for _ in 0..3 {
                let (tx, mut rx) = incoming.accept_bi().await?;
                assert_eq!(Open::decode(&read(&mut rx, OPEN).await?)?.what, What::FileSync);
                serve(incoming.clone(), tx, rx, false, &key).await?;
            }
            anyhow::Ok(())
        };
        let sender = async {
            let pacer = Pacer::new(args.kib_per_sec, Arc::new(Control::default()));
            for (n, target) in [&first.0, &second.0].into_iter().enumerate() {
                crate::rcy::Config {
                    sync_receive: true,
                    sync_root_dir: target.to_str().unwrap().into(),
                    ..Default::default()
                }
                .save(&key)?;
                peer.probe_root().await?;
                assert_eq!(peer.receive_root, Some(root_id(target)));
                let mut changes = Some(Changes::new());
                let mut force = false;
                bind_receive_root(&mut folders, peer.receive_root, &mut changes, &mut force);
                assert!(changes.is_none());
                assert!(!force);
                let mut batch = Batch::default();
                folders[0].collect(0, &args, changes.as_ref(), false, &mut batch);
                assert_eq!(batch.jobs.len(), 1);
                assert_eq!(batch.jobs[0].cached.is_some(), n == 1);
                assert!(
                    push_batch(&mut folders, &mut batch, &args, &peer, &pacer)
                        .await
                        .is_empty()
                );
                assert_eq!((batch.pushed, batch.errors), (1, 0));
                assert_eq!(fs::read(target.join("test/report.txt"))?, b"unchanged");
                let cache = folders[0].cache.clone();
                folders[0].index.save(&cache)?;
                folders[0].index = SyncIndex::load(&cache)?;
                assert!(!folders[0].index.bind_root(peer.receive_root));
                folders[0].collect(0, &args, None, false, &mut batch);
                assert!(batch.jobs.is_empty());
            }
            peer.close().await;
            anyhow::Ok(())
        };
        timeout(Duration::from_secs(15), async { tokio::try_join!(server, sender) }).await??;
        Ok(())
    }

    #[test]
    fn sync_requests_round_trip_list_and_put_manifests() {
        for request in [
            Request::List("项目".into()),
            Request::Put {
                path: "项目/data.bin".into(),
                len: BLOCK as u64 + 1,
                hashes: vec![digest(&vec![0; BLOCK]), digest(&[1])],
                receive_root: Some([7; 32]),
            },
        ] {
            let bytes = serde_json::to_vec(&request).unwrap();
            assert_eq!(serde_json::from_slice::<Request>(&bytes).unwrap(), request);
        }
    }

    #[test]
    fn digest_is_stable_and_distinguishes_changed_blocks() {
        assert_eq!(digest(b"abc"), digest(&[97, 98, 99]));
        assert_eq!(
            crate::term::encode_hex_32(&digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_ne!(digest(b"abc"), digest(b"abd"));
    }

    #[test]
    fn sync_requires_one_hash_per_block_including_a_partial_tail() {
        let block = BLOCK as u64;
        let max_blocks = (MAX_BYTES / block) as usize;
        for (len, count) in [
            (0, 0),
            (1, 1),
            (block, 1),
            (block + 1, 2),
            (32 * MIB, 128),
            (MAX_BYTES - 1, max_blocks),
            (MAX_BYTES, max_blocks),
        ] {
            assert!(validate_block_count(len, count).is_ok(), "{len}");
            assert!(validate_block_count(len, count + 1).is_err(), "{len}");
            if count > 0 {
                assert!(validate_block_count(len, count - 1).is_err(), "{len}");
            }
        }
        assert!(validate_block_count(MAX_BYTES + 1, max_blocks + 1).is_err());
        assert!(validate_block_count(u64::MAX, 0).is_err());
    }

    #[test]
    fn streaming_sync_handles_multi_block_file_without_full_read() -> Result<()> {
        struct Blocks {
            remaining: usize,
        }
        impl Read for Blocks {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                assert!(out.len() <= BLOCK);
                let n = out.len().min(self.remaining);
                out[..n].fill(7);
                self.remaining -= n;
                Ok(n)
            }
        }
        let dir = TestDir::new()?;
        let profile = TestDir::new()?;
        let owner = Arc::new(());
        let policy = receive_policy(&profile, &dir.0, &owner)?;
        let path = dir.0.join("big.bin");
        let len = 3 * BLOCK + 17;
        let mut hashes = hash_blocks(&mut Blocks { remaining: len }, len as u64)?;
        receive_file(
            &policy,
            &path,
            len as u64,
            &hashes,
            |needed| {
                assert_eq!(needed, [1, 1, 1, 1]);
                Ok(())
            },
            {
                let mut left = len;
                move || {
                    let size = left.min(BLOCK);
                    left -= size;
                    Ok(vec![7; size])
                }
            },
        )?;
        hashes[1] = digest(&vec![8; BLOCK]);
        let mut sent = 0;
        receive_file(
            &policy,
            &path,
            len as u64,
            &hashes,
            |needed| {
                assert_eq!(needed, [0, 1, 0, 0]);
                Ok(())
            },
            || {
                sent += 1;
                Ok(vec![8; BLOCK])
            },
        )?;
        assert_eq!(sent, 1);
        assert_eq!(hash_blocks(&mut File::open(&path)?, len as u64)?, hashes);
        receive_file(
            &policy,
            &path,
            len as u64,
            &hashes,
            |needed| {
                assert_eq!(needed, [0, 0, 0, 0]);
                Ok(())
            },
            || panic!("unchanged content must not be transmitted"),
        )?;
        assert_eq!(fs::read_dir(&dir.0)?.count(), 1);
        Ok(())
    }

    #[test]
    fn receiver_revocation_directory_switch_and_cancel_preserve_original() -> Result<()> {
        for change in ["off", "off-on", "move", "move-back", "cancel", "other"] {
            let dir = TestDir::new()?;
            let profile = TestDir::new()?;
            let mut owner = Some(Arc::new(()));
            let policy = receive_policy(&profile, &dir.0, owner.as_ref().unwrap())?;
            let path = dir.0.join("file");
            fs::write(&path, b"old")?;
            let result = receive_file(&policy, &path, 3, &[digest(b"new")], |_| Ok(()), || {
                match change {
                    "off" | "off-on" => {
                        crate::rcy::Config::update(&policy.key, |cfg| cfg.sync_receive = false)?;
                        if change == "off-on" {
                            crate::rcy::Config::update(&policy.key, |cfg| cfg.sync_receive = true)?;
                        }
                    }
                    "move" | "move-back" => {
                        crate::rcy::Config::update(&policy.key, |cfg| cfg.sync_root_dir.clear())?;
                        if change == "move-back" {
                            crate::rcy::Config::update(&policy.key, |cfg| cfg.sync_root_dir = policy.root.clone())?;
                        }
                    }
                    "cancel" => { owner.take(); }
                    _ => { crate::rcy::Config::update(&policy.key, |cfg| cfg.clipboard_mib = 10)?; }
                }
                Ok(b"new".to_vec())
            });
            assert_eq!(result.is_ok(), change == "other", "{change}: {result:?}");
            assert_eq!(fs::read(&path)?, if change == "other" { b"new" } else { b"old" });
            assert_eq!(fs::read_dir(&dir.0)?.count(), 1, "{change}");
        }
        Ok(())
    }

    #[test]
    fn commit_rechecks_policy_and_destination_after_flush() -> Result<()> {
        let dir = TestDir::new()?;
        let profile = TestDir::new()?;
        let owner = Arc::new(());
        let path = dir.0.join("file");
        let parent = Dir::open(&dir.0, false)?;
        let policy = receive_policy(&profile, &dir.0, &owner)?;
        let staged = Replacement::create(&parent, 0)?;
        staged.file.sync_all()?;
        crate::rcy::Config::update(&policy.key, |cfg| cfg.sync_receive = false)?;
        assert!(policy.commit(staged, &path, None).is_err());
        assert!(!path.exists());
        let policy = receive_policy(&profile, &dir.0, &owner)?;
        for exists in [false, true] {
            let previous = open_existing(&path)?.map(|(_, stamp)| stamp);
            assert_eq!(previous.is_some(), exists);
            let staged = Replacement::create(&parent, 0)?;
            staged.file.sync_all()?;
            let local: &[u8] = if exists { b"replaced" } else { b"new" };
            fs::write(&path, local)?;
            let error = policy.commit(staged, &path, previous).unwrap_err();
            assert!(!retryable(&error));
            assert_eq!(fs::read(&path)?, local);
            assert_eq!(fs::read_dir(&dir.0)?.count(), 1);
        }
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn moved_destination_parent_never_receives_staged_file() -> Result<()> {
        for recreate in [false, true] {
            let dir = TestDir::new()?;
            let profile = TestDir::new()?;
            let owner = Arc::new(());
            let inbox = dir.0.join("inbox");
            let parent = inbox.join("sub");
            let moved = dir.0.join("outside");
            fs::create_dir_all(&parent)?;
            let policy = receive_policy(&profile, &inbox, &owner)?;
            let path = parent.join("new.txt");
            let error = receive_file(&policy, &path, 3, &[digest(b"new")], |_| Ok(()), || {
                fs::rename(&parent, &moved)?;
                if recreate { fs::create_dir(&parent)?; }
                Ok(b"new".to_vec())
            }).unwrap_err();
            assert!(!retryable(&error), "{error}");
            assert!(!path.exists());
            // Even after a rename, cleanup must use the original directory.
            assert_eq!(fs::read_dir(&moved)?.count(), 0);
        }
        Ok(())
    }

    #[test]
    fn competing_receivers_cannot_publish_to_the_same_path() -> Result<()> {
        let dir = TestDir::new()?;
        let profile = TestDir::new()?;
        let owner = Arc::new(());
        let policy = receive_policy(&profile, &dir.0, &owner)?;
        let path = dir.0.join("file");
        receive_file(&policy, &path, 3, &[digest(b"one")], |_| Ok(()), || {
            let conflict = receive_file(&policy, &path, 0, &[], |_| Ok(()), || unreachable!()).unwrap_err();
            assert!(!retryable(&conflict));
            assert!(WriteReservation::acquire(&dir.0.join("FILE")).is_err());
            assert!(WriteReservation::acquire(&dir.0.join("other")).is_ok());
            Ok(b"one".to_vec())
        })?;
        assert_eq!(fs::read(&path)?, b"one");
        assert!(WriteReservation::acquire(&path).is_ok());
        Ok(())
    }

    #[test]
    fn verification_and_notifications_detect_preserved_size_and_mtime() -> Result<()> {
        let dir = TestDir::new()?;
        let (mut folder, args) = test_folder(&dir.0)?;
        let src = dir.0.join("file");
        fs::write(&src, b"old")?;
        let modified = src.metadata()?.modified()?;
        let before = prepare(&src, MAX_BYTES)?;
        folder.index.record(folder.relative(&src)?, before.clone(), true);
        fs::write(&src, b"new")?;
        File::options().write(true).open(&src)?.set_modified(modified)?;
        let after = prepare(&src, MAX_BYTES)?;
        assert_eq!((before.len, before.mtime_ms), (after.len, after.mtime_ms));
        assert_ne!(before.block_hashes, after.block_hashes);
        let mut manual = Batch::default();
        folder.collect(0, &args, None, true, &mut manual);
        assert!(args.verify);
        assert_eq!(manual.jobs.len(), 1);
        assert!(manual.jobs[0].cached.is_none());
        let mut events = Batch::default();
        folder.collect(0, &args, Some(&Changes::from([(src, false)])), false, &mut events);
        assert_eq!(events.jobs.len(), 1);
        assert_eq!(events.jobs[0].cached.as_ref(), Some(&after));
        Ok(())
    }

    #[test]
    fn reconnect_preserves_notifications_for_same_size_same_time_edits() -> Result<()> {
        let dir = TestDir::new()?;
        let (mut folder, mut args) = test_folder(&dir.0)?;
        args.watch = true;
        args.verify = false;
        let first = dir.0.join("first");
        let second = dir.0.join("second");
        for path in [&first, &second] {
            fs::write(path, b"old")?;
            let time = path.metadata()?.modified()?;
            folder.index.record(folder.relative(path)?, prepare(path, MAX_BYTES)?, true);
            fs::write(path, b"new")?;
            File::options().write(true).open(path)?.set_modified(time)?;
        }
        let mut force = args.verify;
        let mut pending = Some(Changes::from([(first, false)]));
        let limit = args.max_files as usize;
        // A transient failure, then a new edit waking a rejected session.
        resume_scan(&mut pending, &mut force, Changes::new(), limit);
        resume_scan(&mut pending, &mut force, Changes::from([(second, false)]), limit);
        let mut batch = Batch::default();
        folder.collect(0, &args, pending.as_ref(), force, &mut batch);
        assert_eq!((batch.errors, batch.jobs.len()), (0, 2));
        for job in batch.jobs {
            assert_eq!(job.cached.unwrap().block_hashes, [digest(b"new")]);
        }
        // A full scan must also rehash if it supersedes unprocessed edits.
        bind_receive_root(&mut [folder], Some([7; 32]), &mut pending, &mut force);
        assert!(pending.is_none() && force);
        force = false;
        resume_scan(&mut pending, &mut force, Changes::from([(dir.0.clone(), true)]), limit);
        assert!(pending.is_none() && force);
        Ok(())
    }

    #[test]
    fn corrupt_block_keeps_original_and_cleans_up_partial_file() -> Result<()> {
        let dir = TestDir::new()?;
        let profile = TestDir::new()?;
        let owner = Arc::new(());
        let policy = receive_policy(&profile, &dir.0, &owner)?;
        let path = dir.0.join("file");
        fs::write(&path, b"old")?;
        assert!(receive_file(&policy, &path, 3, &[digest(b"new")], |_| Ok(()), || Ok(b"bad".to_vec())).is_err());
        assert_eq!(fs::read(&path)?, b"old");
        assert_eq!(fs::read_dir(&dir.0)?.count(), 1);
        receive_file(&policy, &path, 0, &[], |_| Ok(()), || unreachable!())?;
        assert_eq!(path.metadata()?.len(), 0);
        Ok(())
    }

    #[test]
    fn legacy_cli_defaults_and_concurrency_limits() {
        use clap::Parser;
        #[derive(Parser)]
        struct Command {
            #[command(flatten)]
            args: Args,
        }
        let args = Command::try_parse_from(["sync", "peer", "notes", "--watch", "--exclude", "*.tmp"])
            .unwrap()
            .args;
        assert_eq!(
            (args.concurrency, args.scan_interval_secs, args.max_file_mib),
            (2, 0, 1024)
        );
        assert_eq!(args.exclude, ["*.tmp"]);
        assert!(!args.verify);
        assert!(Command::try_parse_from(["sync", "peer", "notes", "--verify"]).unwrap().args.verify);
        for value in ["0", "9"] {
            assert!(Command::try_parse_from(["sync", "peer", "notes", "--concurrency", value]).is_err());
        }
    }

    #[test]
    fn streaming_scan_accepts_files_over_thirty_two_mib() -> Result<()> {
        let dir = TestDir::new()?;
        let path = dir.0.join("large");
        File::create(&path)?.set_len(32 * MIB + 1)?;
        let meta = prepare(&path, MAX_BYTES)?;
        assert_eq!(meta.block_hashes.len(), 129);
        assert_eq!(meta.block_hashes[128], digest(&[0]));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn receive_refuses_symlinks_without_touching_the_target() -> Result<()> {
        let dir = TestDir::new()?;
        let profile = TestDir::new()?;
        let owner = Arc::new(());
        let policy = receive_policy(&profile, &dir.0, &owner)?;
        let real = dir.0.join("real");
        let link = dir.0.join("link");
        fs::write(&real, b"safe")?;
        std::os::unix::fs::symlink(&real, &link)?;
        assert!(receive_file(&policy, &link, 0, &[], |_| Ok(()), || unreachable!()).is_err());
        assert_eq!(fs::read(&real)?, b"safe");
        Ok(())
    }

    #[test]
    fn largest_manifest_fits_existing_frame_limit() -> Result<()> {
        let manifest = Request::Put {
            path: format!("folder/{}", "x".repeat(4000)),
            len: MAX_BYTES,
            hashes: vec![[255; 32]; (MAX_BYTES / BLOCK as u64) as usize],
            receive_root: Some([255; 32]),
        };
        assert!(serde_json::to_vec(&manifest)?.len() <= MAX_FRAME);
        Ok(())
    }

    fn test_folder(dir: &Path) -> Result<(Folder, Args)> {
        let task = config::Task {
            id: "test".into(),
            device: "peer".into(),
            local_dir: dir.to_owned(),
            excludes: vec!["*.tmp".into()],
            ..config::Task::default()
        };
        let args = task.args(true)?;
        let folder = Folder {
            root: dir.into(),
            name: "test".into(),
            filters: config::filters(dir, &args.exclude)?,
            index: SyncIndex::default(),
            cache: dir.join("rcy-sync-index-test.json"),
        };
        Ok((folder, args))
    }

    #[tokio::test]
    async fn watcher_overflow_requests_reconciliation_without_paths() {
        let events = Events::default();
        let control = Control::default();
        let event = notify::Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan);
        events.notify(event, &control);
        timeout(Duration::from_millis(100), control.now.notified()).await.unwrap();
        assert!(events.take().is_empty());
    }

    #[test]
    fn retries_keep_subtrees_and_success_clears_previous_error() {
        let mut retry = Changes::from([("tree".into(), true), ("new".into(), false)]);
        merge_changes(&mut retry, Changes::from([("tree".into(), false), ("new".into(), true)]));
        assert!(retry.values().all(|v| *v));
        assert!(retryable(&anyhow::Error::new(SourceChanged)));
        assert!(retryable(&anyhow::anyhow!("sync rejected: resource busy")));
        assert!(!retryable(&anyhow::anyhow!("sync rejected: invalid path")));
        assert!(!retryable(&anyhow::anyhow!("rejected").context(FileFailure)));
        let control = Control::default();
        let mut batch = Batch::default();
        batch.error("temporary");
        control.report(&batch, None);
        assert!(!control.status.lock().unwrap().error.is_empty());
        control.report(&Batch::default(), None);
        assert!(control.status.lock().unwrap().error.is_empty());
    }

    #[test]
    fn clean_folder_retains_independently_of_previous_errors() -> Result<()> {
        let dir = TestDir::new()?;
        let (mut folder, args) = test_folder(&dir.0)?;
        folder.index.record("test/removed".into(), FileMeta { len: 0, mtime_ms: 1, block_hashes: vec![] }, true);
        let mut batch = Batch::default();
        batch.error("other folder failed");
        folder.collect(1, &args, None, false, &mut batch);
        assert!(folder.index.lookup("test/removed", 0, 1).is_none());
        Ok(())
    }

    #[test]
    fn invalid_ignore_rule_does_not_discard_valid_patterns() -> Result<()> {
        let dir = TestDir::new()?;
        fs::write(dir.0.join(".gitignore"), "foo{a,b\n*.ignoreme\n")?;
        // The Windows walker checks each component's hidden attribute.
        fs::write(dir.0.join("foo.ignoreme"), b"excluded")?;
        fs::write(dir.0.join("foo.txt"), b"included")?;
        let mut rules = Rules::default();
        assert!(rules.ignored(&dir.0, &dir.0.join("foo.ignoreme"), false)?);
        assert!(!rules.ignored(&dir.0, &dir.0.join("foo.txt"), false)?);
        Ok(())
    }

    #[test]
    fn removed_task_cleans_only_the_active_profile_index() -> Result<()> {
        let a = TestDir::new()?;
        let b = TestDir::new()?;
        let peer = iroh::SecretKey::generate().public();
        let task = config::Task {
            id: "removed_task".into(), local_dir: a.0.clone(), device: peer.to_string(), ..Default::default()
        };
        let key = a.0.join("device.key");
        let other = b.0.join("device.key");
        let first = SyncIndex::path(&key, &peer, &task.local_dir, &task.id, "");
        let second = SyncIndex::path(&other, &peer, &task.local_dir, &task.id, "");
        assert_ne!(first, SyncIndex::path(&key, &peer, &task.local_dir, &task.id, "other"));
        fs::write(&first, b"test")?;
        fs::write(&second, b"test")?;
        remove_index(&key, &task)?;
        assert!(!first.exists() && second.exists());
        Ok(())
    }

    #[test]
    fn oversized_file_does_not_interrupt_batch() -> Result<()> {
        let dir = TestDir::new()?;
        let (mut folder, mut args) = test_folder(&dir.0)?;
        args.max_file_mib = 1;
        File::create(dir.0.join("a"))?.set_len(MIB + 1)?;
        fs::write(dir.0.join("b"), b"ok")?;
        let mut batch = Batch::default();
        folder.collect(0, &args, None, false, &mut batch);
        assert_eq!((batch.errors, batch.jobs.len()), (1, 1));
        assert_eq!(batch.jobs[0].rel, "test/b");
        Ok(())
    }

    #[test]
    fn watch_reconciles_only_the_directory_affected_by_an_ignore_change() -> Result<()> {
        use notify::{
            Event, EventKind,
            event::{ModifyKind, RemoveKind},
        };
        for (scope, rule) in [("", ".gitignore"), ("sub", ".ignore"), ("", ".git/info/exclude")] {
            let dir = TestDir::new()?;
            let (mut folder, args) = test_folder(&dir.0)?;
            let root = dir.0.join(scope);
            let file = root.join(rule);
            fs::create_dir_all(file.parent().unwrap())?;
            let included = root.join("included");
            fs::write(&file, b"included\n")?;
            fs::write(&included, b"existing")?;
            fs::write(root.join("excluded.tmp"), b"ignored by task")?;
            let mut before = Batch::default();
            folder.collect(0, &args, None, false, &mut before);
            assert_eq!((before.errors, before.jobs.len()), (0, 0), "{rule}");
            if !scope.is_empty() {
                // No notification for this sibling. A whole-tree scan would incorrectly queue it.
                fs::write(dir.0.join("outside"), b"unrelated")?;
            }
            let kind = if rule == ".ignore" {
                fs::remove_file(&file)?;
                EventKind::Remove(RemoveKind::File)
            } else {
                fs::write(&file, b"# rule removed\n")?;
                EventKind::Modify(ModifyKind::Any)
            };
            let events = Events::default();
            events.record(Event::new(kind).add_path(file));
            let mut after = Batch::default();
            folder.collect(0, &args, Some(&events.take()), false, &mut after);
            assert_eq!((after.errors, after.jobs.len()), (0, 1), "{rule}");
            assert_eq!(after.jobs[0].src, included);
        }
        Ok(())
    }

    #[test]
    fn watch_only_schedules_changed_non_ignored_paths() -> Result<()> {
        use notify::{
            Event, EventKind,
            event::{AccessKind, ModifyKind},
        };
        let dir = TestDir::new()?;
        let (mut folder, args) = test_folder(&dir.0)?;
        let sub = dir.0.join("sub");
        fs::create_dir(&sub)?;
        fs::write(dir.0.join(".gitignore"), b"*.log\n")?;
        fs::write(sub.join(".gitignore"), b"skip\n")?;
        let events = Events::default();
        for name in ["change", "skip", "x.log", "x.tmp", ".hidden", "other"] {
            let path = sub.join(name);
            fs::write(&path, b"test")?;
            let kind = if name == "other" {
                EventKind::Access(AccessKind::Any)
            } else {
                EventKind::Modify(ModifyKind::Any)
            };
            events.record(Event::new(kind).add_path(path.clone()).add_path(path));
        }
        events.record(Event::new(EventKind::Modify(ModifyKind::Any)).add_path(sub.clone()));
        let paths = events.take();
        let mut batch = Batch::default();
        folder.collect(0, &args, Some(&paths), false, &mut batch);
        assert_eq!((batch.errors, batch.jobs.len()), (0, 1));
        let job = batch.jobs.pop().unwrap();
        assert_eq!(job.src, sub.join("change"));
        let meta = prepare(&job.src, MAX_BYTES)?;
        folder.index.record(job.rel.clone(), meta.clone(), true);
        folder.collect(0, &args, Some(&paths), false, &mut batch);
        assert!(batch.jobs.is_empty());
        folder.index.record(job.rel, meta.clone(), false);
        folder.collect(0, &args, Some(&paths), false, &mut batch);
        assert_eq!(batch.jobs[0].cached.as_ref(), Some(&meta));
        Ok(())
    }
}
