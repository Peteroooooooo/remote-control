//! The remote terminal: an interactive shell, one-shot commands and file
//! copies on a computer this one may control, on a connection of its own
//! (ALPN `rc/term/1`). Who may is decided as for a desktop session
//! (`node::admit`); the processes are in `term_proc`.
//!
//! One stream each way of frames `[kind u8][length u32 BE][payload]`. The
//! client opens with `OPEN`; the host may answer `WAITING` (asking its user),
//! then `READY`, or closes the connection with a `net::CLOSE_*` code.

#[cfg(windows)]
use std::ffi::c_void;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Result, anyhow, bail};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::sync::mpsc::{Receiver, Sender};

use crate::{
    i18n::{is_en, tr},
    net, node,
    term_proc::{self, Pty},
};

pub const ALPN: &[u8] = b"rc/term/1";

pub const EXEC_HELP: &str = "\
Runs a command on a remote device (default: PowerShell 7 if installed, else Windows PowerShell 5.1)
with UTF-8 output. stdout and stderr are streamed separately, and the exit code matches the remote
command (124 on timeout, 255 on local/connection error). Permissions match screen control: My PC
runs immediately, trusted devices prompt once; commands run as the logged-in user by default (pass
--admin to elevate when the remote host runs the background service and allows AI elevation).

Examples:
  remote-control exec laptop \"git status\"
  remote-control exec laptop --shell cmd \"dir /b\"
  remote-control exec laptop --shell wsl \"uname -a\"
  remote-control exec laptop --cwd D:\\proj --timeout 60 \"cargo test\"
  remote-control exec laptop --detach \"cargo build --release\"
  remote-control exec laptop --stdin << 'EOF'
    $x = 'no quoting pain'
    Write-Output $x
  EOF";

pub const CP_HELP: &str = "\
One side is a local path, the other is device:path (a single letter followed by a colon like C:\\… is
treated as a local drive letter). Relative remote paths start from the remote user's home folder,
and ~ refers to that folder. Folders are copied recursively, and existing files are overwritten.
Use --exclude (repeatable) to skip directories/globs like .git, target, node_modules, or *.log.

Examples:
  remote-control cp .\\report.pdf laptop:Desktop
  remote-control cp --exclude .git --exclude target .\\proj laptop:D:\\proj
  remote-control cp --exclude node_modules --max-size 200 laptop:D:\\app .\\app";

pub const OPEN: u8 = 1;
pub const WAITING: u8 = 2;
pub const READY: u8 = 3;
/// Client -> host: keys for the shell, stdin for a command.
pub const INPUT: u8 = 10;
pub const INPUT_END: u8 = 11;
pub const RESIZE: u8 = 12;
/// Client -> host: streamed script body (bypasses 32KB command-line limit & quoting).
pub const SCRIPT: u8 = 13;
pub const SCRIPT_END: u8 = 14;
/// Host -> client: the shell's output, a command's stdout.
pub const OUTPUT: u8 = 20;
pub const STDERR: u8 = 21;
pub const EXIT: u8 = 22;
pub const TIMEOUT: u8 = 23;
/// File copies, either way: a file (path, size) and its data, a folder (path).
pub const FILE: u8 = 30;
pub const DATA: u8 = 31;
pub const DIR: u8 = 32;
pub const END: u8 = 33;
pub const ERROR: u8 = 34;
pub const DONE: u8 = 35;

/// `READY` payload sent by v2 hosts (v1 hosts send an empty payload).
pub const READY_V2: &[u8] = b"v2";
/// Standard exit code when an `exec` command times out.
pub const EXIT_TIMEOUT: i32 = 124;

/// `Open::flags` bitmask.
pub const FLAG_SCRIPT_STDIN: u16 = 1 << 0;
pub const FLAG_DETACH: u16 = 1 << 1;
pub const FLAG_ELEVATED: u16 = 1 << 2;

const MAX_FRAME: usize = 1 << 20;
const CHUNK: usize = 64 * 1024;
const MAX_SCRIPT_BYTES: usize = 4 * 1024 * 1024;

pub type Frame = (u8, Vec<u8>);

pub fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(5 + payload.len());
    v.push(kind);
    v.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    v.extend_from_slice(payload);
    v
}

/// The next frame, or None at the end of the stream.
pub async fn read_frame(recv: &mut RecvStream) -> Result<Option<Frame>> {
    let mut head = [0u8; 5];
    match recv.read_exact(&mut head).await {
        Ok(()) => {}
        Err(iroh::endpoint::ReadExactError::FinishedEarly(0)) => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_FRAME {
        bail!("frame of {len} bytes is too large");
    }
    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf).await?;
    Ok(Some((head[0], buf)))
}

pub async fn write_frame(send: &mut SendStream, kind: u8, payload: &[u8]) -> Result<()> {
    send.write_all(&frame(kind, payload)).await?;
    Ok(())
}

/// Reads a framed message from any async reader (used by the local loopback pool proxy).
pub async fn read_frame_io<R: tokio::io::AsyncRead + Unpin>(r: &mut R) -> Result<Option<Frame>> {
    use tokio::io::AsyncReadExt;
    let mut head = [0u8; 5];
    let mut read = 0usize;
    while read < 5 {
        let n = r.read(&mut head[read..]).await?;
        if n == 0 {
            if read == 0 {
                return Ok(None);
            }
            bail!("frame header truncated");
        }
        read += n;
    }
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_FRAME {
        bail!("frame of {len} bytes is too large");
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    Ok(Some((head[0], buf)))
}

/// Writes a framed message to any async writer (used by the local loopback pool proxy).
pub async fn write_frame_io<W: tokio::io::AsyncWrite + Unpin>(w: &mut W, kind: u8, payload: &[u8]) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    w.write_all(&frame(kind, payload)).await?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Shell,
    Exec,
    /// A file or folder to the host.
    Put,
    /// A file or folder from the host.
    Get,
    /// Agent GUI primitives (`windows`, `shot`, `ui tree/invoke/set-value/click/type/key/scroll/focus`).
    Gui,
}

/// The client's first frame. Trailing extension fields are backward-compatible with v1 hosts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    /// The device proof for the client's session key (see `ident`).
    pub proof: String,
    pub what: What,
    pub cols: u16,
    pub rows: u16,
    /// The command, or the path on the host.
    pub text: String,
    /// Where the command runs (empty: the user's profile folder).
    pub cwd: String,
    /// Bitmask of `FLAG_*` options (v2 extension).
    pub flags: u16,
    /// Target shell for `Exec` (v2 extension).
    pub shell: term_proc::ShellKind,
    /// Optional server-side timeout in milliseconds (0 = none; v2 extension).
    pub timeout_ms: u32,
    /// Exclude globs/names for `Get` file copies (v2 extension).
    pub excludes: Vec<String>,
    /// Optional byte limit for file copies (0 = unlimited; v2 extension).
    pub max_bytes: u64,
}

impl Open {
    pub fn basic(what: What, text: String, cwd: String) -> Self {
        Self {
            proof: String::new(),
            what,
            cols: 0,
            rows: 0,
            text,
            cwd,
            flags: 0,
            shell: term_proc::ShellKind::Pwsh,
            timeout_ms: 0,
            excludes: Vec::new(),
            max_bytes: 0,
        }
    }

    pub fn is_script_stdin(&self) -> bool {
        self.flags & FLAG_SCRIPT_STDIN != 0
    }

    pub fn is_detach(&self) -> bool {
        self.flags & FLAG_DETACH != 0
    }

    pub fn is_elevated(&self) -> bool {
        self.flags & FLAG_ELEVATED != 0
    }

    /// True if any v2 extension field is non-default.
    pub fn has_ext(&self) -> bool {
        self.flags != 0
            || self.shell != term_proc::ShellKind::Pwsh
            || self.timeout_ms != 0
            || !self.excludes.is_empty()
            || self.max_bytes != 0
    }

    /// True if the request cannot be faithfully executed by a v1 host.
    pub fn requires_v2(&self) -> bool {
        self.what == What::Gui
            || self.is_script_stdin()
            || self.is_detach()
            || self.shell != term_proc::ShellKind::Pwsh
            || (self.what == What::Get && (!self.excludes.is_empty() || self.max_bytes != 0))
    }
}

fn put_str(v: &mut Vec<u8>, s: &str) {
    v.extend_from_slice(&(s.len() as u32).to_be_bytes());
    v.extend_from_slice(s.as_bytes());
}

/// Reads the fields of a payload in order.
pub struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Fields(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.0.len() < n {
            bail!("frame too short");
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into()?))
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into()?))
    }

    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into()?))
    }

    pub fn str(&mut self) -> Result<String> {
        let n = self.u32()? as usize;
        Ok(String::from_utf8(self.take(n)?.to_vec())?)
    }
}

impl Open {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::new();
        put_str(&mut v, &self.proof);
        v.push(match self.what {
            What::Shell => 1,
            What::Exec => 2,
            What::Put => 3,
            What::Get => 4,
            What::Gui => 5,
        });
        v.extend_from_slice(&self.cols.to_be_bytes());
        v.extend_from_slice(&self.rows.to_be_bytes());
        put_str(&mut v, &self.text);
        put_str(&mut v, &self.cwd);
        if self.has_ext() {
            v.push(1u8); // ext_ver = 1
            v.extend_from_slice(&self.flags.to_be_bytes());
            v.push(self.shell.to_u8());
            v.extend_from_slice(&self.timeout_ms.to_be_bytes());
            v.extend_from_slice(&self.max_bytes.to_be_bytes());
            let count = self.excludes.len().min(u16::MAX as usize) as u16;
            v.extend_from_slice(&count.to_be_bytes());
            for ex in self.excludes.iter().take(count as usize) {
                put_str(&mut v, ex);
            }
        }
        v
    }

    pub fn decode(b: &[u8]) -> Result<Open> {
        let mut f = Fields::new(b);
        let proof = f.str()?;
        let what = match f.take(1)?[0] {
            1 => What::Shell,
            2 => What::Exec,
            3 => What::Put,
            4 => What::Get,
            5 => What::Gui,
            w => bail!("unknown request {w}"),
        };
        let cols = f.u16()?;
        let rows = f.u16()?;
        let text = f.str()?;
        let cwd = f.str()?;
        let mut open = Open {
            proof,
            what,
            cols,
            rows,
            text,
            cwd,
            flags: 0,
            shell: term_proc::ShellKind::Pwsh,
            timeout_ms: 0,
            excludes: Vec::new(),
            max_bytes: 0,
        };
        if !f.0.is_empty() {
            let ver = f.take(1)?[0];
            if ver == 1 {
                open.flags = f.u16()?;
                open.shell = term_proc::ShellKind::from_u8(f.take(1)?[0])?;
                open.timeout_ms = f.u32()?;
                open.max_bytes = f.u64()?;
                let n = f.u16()? as usize;
                open.excludes.reserve(n.min(256));
                for _ in 0..n {
                    open.excludes.push(f.str()?);
                }
            }
        }
        Ok(open)
    }
}

pub fn resize(cols: u16, rows: u16) -> Vec<u8> {
    [cols.to_be_bytes(), rows.to_be_bytes()].concat()
}

/// Case-insensitive wildcard matcher supporting `*` and `?`.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let t: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            pi += 1;
            star_t = ti;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Whether `rel` (slash-separated path) or its basename `name` matches any `--exclude` pattern.
pub fn matches_exclude(rel: &str, name: &str, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return false;
    }
    let rel_norm = rel.replace('\\', "/");
    let rel_no_root = rel_norm.split_once('/').map_or(rel_norm.as_str(), |(_, rest)| rest);
    for raw in patterns {
        let pat = raw.trim().replace('\\', "/");
        let pat = pat.trim_matches('/');
        if pat.is_empty() {
            continue;
        }
        if pat.contains('/') {
            if glob_match(pat, &rel_norm) || glob_match(pat, rel_no_root) {
                return true;
            }
        } else if glob_match(pat, name) || rel_norm.split('/').any(|seg| glob_match(pat, seg)) {
            return true;
        }
    }
    false
}

/// Sends `src` (a file, or a folder with everything in it) as frames, paths
/// relative to its parent with `/` between, then `END`. Blocking: runs on a
/// thread of its own (the host's impersonates its user there). The number of files.
#[allow(dead_code)]
pub fn send_tree(src: &Path, out: &Sender<Frame>) -> Result<u64> {
    send_tree_filtered(src, out, &[], 0)
}

/// Like `send_tree`, skipping entries matching `excludes` and aborting if total
/// file bytes exceed `max_bytes` (when non-zero).
pub fn send_tree_filtered(src: &Path, out: &Sender<Frame>, excludes: &[String], max_bytes: u64) -> Result<u64> {
    const MAX_DEPTH: usize = 64;
    let name = src
        .file_name()
        .ok_or_else(|| anyhow!("{} {}", src.display(), tr("不是文件或文件夹", "is not a file or folder")))?
        .to_string_lossy()
        .into_owned();
    let send = |kind: u8, payload: Vec<u8>| out.blocking_send((kind, payload)).map_err(|_| anyhow!("{}", tr("连接断开了", "connection closed")));
    let mut files = 0u64;
    let mut total_bytes = 0u64;
    #[allow(clippy::too_many_arguments)]
    fn walk(
        path: &Path,
        rel: &str,
        depth: usize,
        excludes: &[String],
        max_bytes: u64,
        send: &dyn Fn(u8, Vec<u8>) -> Result<()>,
        files: &mut u64,
        total_bytes: &mut u64,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            if is_en() {
                bail!("{} exceeds {MAX_DEPTH} directory levels", path.display());
            } else {
                bail!("{} 目录层级超过 {MAX_DEPTH} 层", path.display());
            }
        }
        if depth > 0 {
            let base = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
            if matches_exclude(rel, &base, excludes) {
                return Ok(());
            }
        }
        let meta = if depth == 0 {
            std::fs::metadata(path)
        } else {
            std::fs::symlink_metadata(path)
        }
        .map_err(|e| anyhow!("{}{}{e}", path.display(), tr("：", ": ")))?;
        if depth > 0 && meta.file_type().is_symlink() {
            return Ok(());
        }
        let mut head = Vec::new();
        put_str(&mut head, rel);
        if meta.is_dir() {
            send(DIR, head)?;
            let mut entries: Vec<_> = std::fs::read_dir(path)?.filter_map(|e| e.ok()).collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                walk(
                    &e.path(),
                    &format!("{rel}/{}", e.file_name().to_string_lossy()),
                    depth + 1,
                    excludes,
                    max_bytes,
                    send,
                    files,
                    total_bytes,
                )?;
            }
            return Ok(());
        }
        if max_bytes > 0 && total_bytes.saturating_add(meta.len()) > max_bytes {
            if is_en() {
                bail!(
                    "transfer exceeds --max-size limit ({}) at {}",
                    size_text(max_bytes),
                    path.display()
                );
            } else {
                bail!(
                    "传输体积超过 --max-size 上限（{}）：{}",
                    size_text(max_bytes),
                    path.display()
                );
            }
        }
        let mut f = std::fs::File::open(path).map_err(|e| anyhow!("{}{}{e}", path.display(), tr("：", ": ")))?;
        head.extend_from_slice(&meta.len().to_be_bytes());
        send(FILE, head)?;
        let mut left = meta.len();
        let mut buf = vec![0u8; CHUNK];
        while left > 0 {
            let n = f.read(&mut buf[..CHUNK.min(left as usize)])?;
            if n == 0 {
                bail!("{} {}", path.display(), tr("在复制时变短了", "was truncated during copy"));
            }
            send(DATA, buf[..n].to_vec())?;
            left -= n as u64;
        }
        *files += 1;
        *total_bytes = total_bytes.saturating_add(meta.len());
        Ok(())
    }
    walk(src, &name, 0, excludes, max_bytes, &send, &mut files, &mut total_bytes)?;
    send(END, Vec::new())?;
    Ok(files)
}

/// Where a sent path goes: into `target` when it is a folder, else to `target` itself.
fn dest(target: &Path, into_dir: bool, rel: &str) -> Result<PathBuf> {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains([':', '\\'])) {
        bail!("bad path {rel:?}");
    }
    let parts = if into_dir { &parts[..] } else { &parts[1..] };
    Ok(parts.iter().fold(target.to_path_buf(), |p, c| p.join(c)))
}

/// Writes what `send_tree` sent to `target`; (files, bytes).
#[allow(dead_code)]
pub fn recv_tree(target: &Path, inp: &mut Receiver<Frame>) -> Result<(u64, u64)> {
    recv_tree_limited(target, inp, 0)
}

/// Like `recv_tree`, aborting if incoming bytes exceed `max_bytes` (when non-zero).
pub fn recv_tree_limited(target: &Path, inp: &mut Receiver<Frame>, max_bytes: u64) -> Result<(u64, u64)> {
    let into_dir = target.is_dir();
    let (mut files, mut bytes) = (0u64, 0u64);
    let next = |inp: &mut Receiver<Frame>| inp.blocking_recv().ok_or_else(|| anyhow!("{}", tr("连接断开了", "connection closed")));
    loop {
        let (kind, payload) = next(inp)?;
        let mut f = Fields::new(&payload);
        match kind {
            DIR => {
                let d = dest(target, into_dir, &f.str()?)?;
                std::fs::create_dir_all(&d).map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
            }
            FILE => {
                let d = dest(target, into_dir, &f.str()?)?;
                let size = f.u64()?;
                if max_bytes > 0 && bytes.saturating_add(size) > max_bytes {
                    if is_en() {
                        bail!("transfer exceeds --max-size limit ({})", size_text(max_bytes));
                    } else {
                        bail!("传输体积超过 --max-size 上限（{}）", size_text(max_bytes));
                    }
                }
                let mut out = std::fs::File::create(&d).map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
                let mut left = size;
                while left > 0 {
                    let (k, data) = next(inp)?;
                    if k != DATA || data.len() as u64 > left {
                        bail!("file data out of order");
                    }
                    out.write_all(&data)?;
                    left -= data.len() as u64;
                }
                files += 1;
                bytes += size;
            }
            END => return Ok((files, bytes)),
            ERROR => bail!("{}", String::from_utf8_lossy(&payload)),
            k => bail!("unexpected frame {k}"),
        }
    }
}

/// Writes the frames from the returned sender to `send`, in order; finishes the stream when all senders are gone.
fn writer(mut send: SendStream) -> Sender<Frame> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Frame>(64);
    tokio::spawn(async move {
        while let Some((k, p)) = rx.recv().await {
            if write_frame(&mut send, k, &p).await.is_err() {
                return;
            }
        }
        let _ = send.finish();
        let _ = send.stopped().await;
    });
    tx
}

/// Copies a pipe to frames of `kind` on a thread; ends at the pipe's end.
/// When `cancel` is set (or the receiver closes), drops `out` so the writer
/// task exits and continues draining `from` to EOF so `ClosePseudoConsole` never deadlocks.
fn pump(mut from: std::fs::File, kind: u8, out: Sender<Frame>, cancel: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut out = Some(out);
        let mut buf = vec![0u8; CHUNK];
        while let Ok(n) = from.read(&mut buf) {
            if n == 0 {
                break;
            }
            if cancel.load(Ordering::Relaxed) {
                out = None;
                continue;
            }
            if let Some(tx) = out.as_ref() {
                let mut frame = Some((kind, buf[..n].to_vec()));
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        out = None;
                        break;
                    }
                    let f = frame.take().unwrap();
                    match tx.try_send(f) {
                        Ok(()) => break,
                        Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                            out = None;
                            break;
                        }
                        Err(tokio::sync::mpsc::error::TrySendError::Full(f)) => {
                            frame = Some(f);
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                    }
                }
            }
        }
    })
}

/// Outcome of `serve()` for audit logging.
#[derive(Clone, Debug, Default)]
pub struct ServeOutcome {
    pub exit_code: Option<u32>,
    pub timed_out: bool,
}

/// Serves an admitted request until it is done or the client goes.
pub async fn serve(
    open: Open,
    conn: Connection,
    send: SendStream,
    recv: RecvStream,
    service: bool,
    ai_admin: bool,
    vdisplay: Option<crate::vdisplay::VirtualDisplayManager>,
) -> Result<ServeOutcome> {
    let out = writer(send);
    out.send((READY, READY_V2.to_vec())).await?;
    match open.what {
        What::Shell => {
            serve_shell(open, conn, out, recv, service).await?;
            Ok(ServeOutcome::default())
        }
        What::Exec => serve_exec(open, conn, out, recv, service, ai_admin).await,
        What::Put => {
            serve_put(open, out, recv, service, ai_admin).await?;
            Ok(ServeOutcome::default())
        }
        What::Get => {
            serve_get(open, out, service, ai_admin).await?;
            Ok(ServeOutcome::default())
        }
        What::Gui => serve_gui(open, out, vdisplay).await,
    }
}

async fn serve_gui(
    open: Open,
    out: Sender<Frame>,
    vdisplay: Option<crate::vdisplay::VirtualDisplayManager>,
) -> Result<ServeOutcome> {
    let req: crate::agent_gui::GuiReq = match serde_json::from_str(&open.text) {
        Ok(r) => r,
        Err(e) => {
            let _ = out.send((STDERR, format!("bad gui request: {e}\n").into_bytes())).await;
            let _ = out.send(exit_frame(1)).await;
            return Ok(ServeOutcome { exit_code: Some(1), timed_out: false });
        }
    };
    let res = tokio::task::spawn_blocking(move || crate::agent_gui::execute(req, vdisplay)).await?;
    match res {
        Ok(resp) => {
            let meta = serde_json::to_vec(&resp.json)?;
            for chunk in meta.chunks(CHUNK) {
                out.send((OUTPUT, chunk.to_vec())).await?;
            }
            if let Some(bin) = resp.binary {
                for chunk in bin.chunks(CHUNK) {
                    out.send((DATA, chunk.to_vec())).await?;
                }
            }
            out.send(exit_frame(0)).await?;
            Ok(ServeOutcome { exit_code: Some(0), timed_out: false })
        }
        Err(e) => {
            let _ = out.send((STDERR, format!("{e:#}\n").into_bytes())).await;
            let _ = out.send(exit_frame(1)).await;
            Ok(ServeOutcome { exit_code: Some(1), timed_out: false })
        }
    }
}

fn exit_frame(code: u32) -> Frame {
    (EXIT, code.to_be_bytes().to_vec())
}

async fn serve_shell(open: Open, conn: Connection, out: Sender<Frame>, mut recv: RecvStream, service: bool) -> Result<()> {
    let (pty, io) = tokio::task::spawn_blocking(move || Pty::spawn(service, open.cols, open.rows)).await??;
    let pty = Arc::new(pty);
    let cancel = Arc::new(AtomicBool::new(false));
    let reader = pump(io.output, OUTPUT, out.clone(), cancel.clone());
    let (keys, keys_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let mut input = io.input;
    std::thread::spawn(move || {
        for k in keys_rx {
            if input.write_all(&k).is_err() {
                break;
            }
        }
    });
    let mut waiter = {
        let pty = pty.clone();
        tokio::task::spawn_blocking(move || pty.wait())
    };
    loop {
        tokio::select! {
            code = &mut waiter => {
                let _ = tokio::task::spawn_blocking(move || reader.join()).await;
                out.send(exit_frame(code.unwrap_or(1))).await?;
                return Ok(());
            }
            _ = conn.closed() => {
                cancel.store(true, Ordering::Relaxed);
                drop(out);
                pty.kill();
                let _ = waiter.await;
                let _ = tokio::task::spawn_blocking(move || reader.join()).await;
                return Ok(());
            }
            f = read_frame(&mut recv) => match f {
                Ok(Some((INPUT, b))) => {
                    let _ = keys.send(b);
                }
                Ok(Some((RESIZE, b))) => {
                    let mut f = Fields::new(&b);
                    if let (Ok(c), Ok(r)) = (f.u16(), f.u16()) {
                        let _ = pty.resize(c, r);
                    }
                }
                Ok(Some(_)) => {}
                _ => {
                    cancel.store(true, Ordering::Relaxed);
                    drop(out);
                    pty.kill();
                    let _ = waiter.await;
                    let _ = tokio::task::spawn_blocking(move || reader.join()).await;
                    return Ok(());
                }
            }
        }
    }
}

async fn serve_exec(
    open: Open,
    conn: Connection,
    out: Sender<Frame>,
    mut recv: RecvStream,
    service: bool,
    ai_admin: bool,
) -> Result<ServeOutcome> {
    let elevated = open.is_elevated();
    if elevated && service && !ai_admin {
        let msg = tr(
            "目标设备未允许 AI 管理员提权（可在被控端执行 remote-control set ai-admin on 开启）",
            "Remote host has AI admin elevation disabled (enable via `remote-control set ai-admin on`)",
        );
        let _ = out.send((STDERR, format!("{msg}\n").into_bytes())).await;
        let _ = out.send(exit_frame(1)).await;
        return Ok(ServeOutcome { exit_code: Some(1), timed_out: false });
    }

    let mut text = open.text.clone();
    if open.is_script_stdin() {
        let mut buf = Vec::new();
        loop {
            match read_frame(&mut recv).await? {
                Some((SCRIPT, chunk)) => {
                    if buf.len() + chunk.len() > MAX_SCRIPT_BYTES {
                        let msg = format!("script exceeds {} limit", size_text(MAX_SCRIPT_BYTES as u64));
                        let _ = out.send((STDERR, format!("{msg}\n").into_bytes())).await;
                        let _ = out.send(exit_frame(1)).await;
                        return Ok(ServeOutcome { exit_code: Some(1), timed_out: false });
                    }
                    buf.extend_from_slice(&chunk);
                }
                Some((SCRIPT_END, _)) => break,
                Some(_) => {}
                None => bail!("connection closed before script finished"),
            }
        }
        text = String::from_utf8(buf).map_err(|_| anyhow!("script is not valid UTF-8"))?;
    }

    let cwd = (!open.cwd.is_empty()).then(|| PathBuf::from(&open.cwd));
    let opts = term_proc::ExecOptions { cwd, shell: open.shell, elevated };

    if open.is_detach() {
        let d = tokio::task::spawn_blocking(move || term_proc::exec_detached(service, &text, &opts)).await??;
        let info = format!("pid={}\nlog={}\n", d.pid, d.log_path.display());
        let _ = out.send((OUTPUT, info.into_bytes())).await;
        let _ = out.send(exit_frame(0)).await;
        return Ok(ServeOutcome { exit_code: Some(0), timed_out: false });
    }

    let e = tokio::task::spawn_blocking(move || term_proc::exec_with(service, &text, &opts)).await??;
    let proc = Arc::new(e.proc);
    let cancel = Arc::new(AtomicBool::new(false));
    let pumps = [pump(e.stdout, OUTPUT, out.clone(), cancel.clone()), pump(e.stderr, STDERR, out.clone(), cancel.clone())];
    let (keys, keys_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let mut stdin = e.stdin;
    std::thread::spawn(move || {
        for k in keys_rx {
            if stdin.write_all(&k).is_err() {
                break;
            }
        }
    });
    let mut keys = Some(keys);
    let mut waiter = {
        let proc = proc.clone();
        tokio::task::spawn_blocking(move || proc.wait())
    };
    let mut client_done = false;
    let timeout_sleep = tokio::time::sleep(std::time::Duration::from_millis(
        if open.timeout_ms > 0 { u64::from(open.timeout_ms) } else { 86_400_000 },
    ));
    tokio::pin!(timeout_sleep);
    let has_timeout = open.timeout_ms > 0;

    loop {
        tokio::select! {
            code = &mut waiter => {
                let code = code.unwrap_or(1);
                let _ = tokio::task::spawn_blocking(move || pumps.map(|p| p.join())).await;
                out.send(exit_frame(code)).await?;
                return Ok(ServeOutcome { exit_code: Some(code), timed_out: false });
            }
            _ = &mut timeout_sleep, if has_timeout => {
                proc.kill();
                let _ = waiter.await;
                let _ = tokio::task::spawn_blocking(move || pumps.map(|p| p.join())).await;
                let _ = out.send((TIMEOUT, Vec::new())).await;
                let _ = out.send(exit_frame(EXIT_TIMEOUT as u32)).await;
                return Ok(ServeOutcome { exit_code: Some(EXIT_TIMEOUT as u32), timed_out: true });
            }
            _ = conn.closed() => {
                cancel.store(true, Ordering::Relaxed);
                drop(out);
                proc.kill();
                let _ = waiter.await;
                let _ = tokio::task::spawn_blocking(move || pumps.map(|p| p.join())).await;
                return Ok(ServeOutcome::default());
            }
            f = read_frame(&mut recv), if !client_done => match f {
                Ok(Some((INPUT, b))) => {
                    if let Some(k) = &keys {
                        let _ = k.send(b);
                    }
                }
                Ok(Some((INPUT_END, _))) => keys = None,
                Ok(Some(_)) => {}
                Ok(None) => client_done = true,
                Err(_) => {
                    cancel.store(true, Ordering::Relaxed);
                    drop(out);
                    proc.kill();
                    let _ = waiter.await;
                    let _ = tokio::task::spawn_blocking(move || pumps.map(|p| p.join())).await;
                    return Ok(ServeOutcome::default());
                }
            }
        }
    }
}

/// A path on the host: absolute as given, else from the user's profile folder (`~` is that folder).
fn resolve(text: &str, service: bool) -> Result<PathBuf> {
    let p = Path::new(text);
    if p.is_absolute() {
        return Ok(p.to_path_buf());
    }
    let rest = text.strip_prefix('~').unwrap_or(text).trim_start_matches(['/', '\\']);
    Ok(term_proc::home(service)?.join(rest))
}

async fn serve_put(open: Open, out: Sender<Frame>, mut recv: RecvStream, service: bool, ai_admin: bool) -> Result<()> {
    let elevated = open.is_elevated() && ai_admin;
    let max_bytes = open.max_bytes;
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Frame>(64);
    let job = tokio::task::spawn_blocking(move || {
        // Resolved before impersonating: as the user, the console user's token cannot be read.
        let path = resolve(&open.text, service)?;
        term_proc::as_user_with(service, elevated, || recv_tree_limited(&path, &mut rx, max_bytes)).and_then(|r| r)
    });
    while let Ok(Some(f)) = read_frame(&mut recv).await {
        let end = f.0 == END;
        if tx.send(f).await.is_err() || end {
            break;
        }
    }
    drop(tx);
    match job.await? {
        Ok((files, bytes)) => out.send((DONE, [files.to_be_bytes(), bytes.to_be_bytes()].concat())).await?,
        Err(e) => out.send((ERROR, format!("{e:#}").into_bytes())).await?,
    }
    Ok(())
}

async fn serve_get(open: Open, out: Sender<Frame>, service: bool, ai_admin: bool) -> Result<()> {
    let elevated = open.is_elevated() && ai_admin;
    let excludes = open.excludes.clone();
    let max_bytes = open.max_bytes;
    let tx = out.clone();
    let r = tokio::task::spawn_blocking(move || {
        let path = resolve(&open.text, service)?;
        term_proc::as_user_with(service, elevated, || send_tree_filtered(&path, &tx, &excludes, max_bytes)).and_then(|r| r)
    })
    .await?;
    if let Err(e) = r {
        out.send((ERROR, format!("{e:#}").into_bytes())).await?;
    }
    Ok(())
}

/// One request to the running node; its answer without the `ok`.
fn ask(req: &str) -> Result<String> {
    let a = node::call(req).map_err(|_| {
        anyhow!(
            "{}",
            tr(
                "remote-control 没在运行：先打开大厅窗口（或装后台服务）",
                "remote-control is not running: open the lobby window first (or install the background service)",
            )
        )
    })?;
    match a.split_once('\t') {
        Some(("ok", rest)) => Ok(rest.to_string()),
        Some((_, e)) => bail!("{e}"),
        None => bail!("unexpected answer {a:?}"),
    }
}

/// A device the lobby shows: (id, name, status).
pub fn devices() -> Result<Vec<(iroh::EndpointId, String, String)>> {
    let snap = ask("peek")?;
    Ok(snap
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.first() == Some(&"dev") && f.len() >= 10).then(|| (f[1].parse().ok(), f[9].to_string(), f[5].to_string()))
        })
        .filter_map(|(id, name, status)| Some((id?, name, status)))
        .collect())
}

/// The device `query` names: its id or the start of it, or its name (whole, else a unique part).
pub fn find(query: &str) -> Result<(iroh::EndpointId, String)> {
    let all = devices()?;
    let q = query.trim().to_lowercase();
    if let Ok(id) = q.parse::<iroh::EndpointId>()
        && !all.iter().any(|d| d.0 == id)
    {
        return Ok((id, id.fmt_short().to_string()));
    }
    let by = |f: &dyn Fn(&(iroh::EndpointId, String, String)) -> bool| -> Vec<(iroh::EndpointId, String)> {
        all.iter().filter(|d| f(d)).map(|d| (d.0, d.1.clone())).collect()
    };
    for hits in [
        by(&|d| d.0.to_string() == q),
        by(&|d| d.1.to_lowercase() == q),
        if q.len() >= 4 { by(&|d| d.0.to_string().starts_with(&q)) } else { Vec::new() },
        by(&|d| d.1.to_lowercase().contains(&q)),
    ] {
        match hits.len() {
            0 => continue,
            1 => return Ok(hits[0].clone()),
            _ => {
                if is_en() {
                    let list = hits.iter().map(|h| h.1.as_str()).collect::<Vec<_>>().join(", ");
                    bail!("\"{query}\" matched multiple devices: {list}; specify the full name or device ID");
                } else {
                    let list = hits.iter().map(|h| h.1.as_str()).collect::<Vec<_>>().join("、");
                    bail!("「{query}」对上了好几台：{list}；写全名或设备码");
                }
            }
        }
    }
    let names: Vec<&str> = all.iter().map(|d| d.1.as_str()).collect();
    if is_en() {
        let list = if names.is_empty() { "(none)".to_string() } else { names.join(", ") };
        bail!("Device \"{query}\" not found. Available in lobby: {list}");
    } else {
        let list = if names.is_empty() { "（没有设备）".to_string() } else { names.join("、") };
        bail!("找不到「{query}」。大厅里有：{list}");
    }
}

/// A request the host has admitted over a direct QUIC connection.
pub struct Session {
    pub ep: iroh::Endpoint,
    pub conn: Connection,
    pub send: SendStream,
    pub recv: RecvStream,
    pub is_v2: bool,
}

/// A request routed through the local running node's pooled QUIC connection.
pub struct PooledSession {
    pub send: tokio::net::tcp::OwnedWriteHalf,
    pub recv: tokio::net::tcp::OwnedReadHalf,
    pub is_v2: bool,
}

/// Unified client transport: pooled via local node (zero cold-start handshake) or direct fallback.
pub enum Transport {
    Direct(Session),
    Pooled(PooledSession),
}

impl Transport {
    pub fn is_v2(&self) -> bool {
        match self {
            Transport::Direct(s) => s.is_v2,
            Transport::Pooled(s) => s.is_v2,
        }
    }

    pub async fn read_frame(&mut self) -> Result<Option<Frame>> {
        match self {
            Transport::Direct(s) => read_frame(&mut s.recv).await,
            Transport::Pooled(s) => read_frame_io(&mut s.recv).await,
        }
    }

    pub async fn write_frame(&mut self, kind: u8, payload: &[u8]) -> Result<()> {
        match self {
            Transport::Direct(s) => write_frame(&mut s.send, kind, payload).await,
            Transport::Pooled(s) => write_frame_io(&mut s.send, kind, payload).await,
        }
    }

    pub async fn finish_send(&mut self) {
        match self {
            Transport::Direct(s) => {
                let _ = s.send.finish();
            }
            Transport::Pooled(s) => {
                use tokio::io::AsyncWriteExt;
                let _ = s.send.shutdown().await;
            }
        }
    }

    pub async fn close(self) {
        match self {
            Transport::Direct(s) => bye(&s.conn, &s.ep).await,
            // Dropping the local TCP stream closes only this bi-stream; the node keeps the QUIC connection pooled.
            Transport::Pooled(_) => {}
        }
    }
}

/// Decodes a 64-char hex string into 32 bytes.
pub fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    let b = hex.trim().as_bytes();
    if b.len() != 64 {
        return None;
    }
    let val = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = (val(b[i * 2])? << 4) | val(b[i * 2 + 1])?;
    }
    Some(out)
}

/// Encodes 32 bytes as lowercase 64-char hex.
pub fn encode_hex_32(bytes: &[u8; 32]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(64);
    for &b in bytes {
        s.push(H[(b >> 4) as usize] as char);
        s.push(H[(b & 0x0f) as usize] as char);
    }
    s
}

/// Attempts to open a pooled stream through the local running node's loopback proxy.
/// Returns `Ok(None)` when the local node is an older version without proxy support
/// or pooling is disabled via `RC_NO_POOL=1`.
async fn try_connect_pooled(id: iroh::EndpointId, open: &Open) -> Result<Option<Transport>> {
    use tokio::io::AsyncWriteExt;
    if std::env::var("RC_NO_POOL").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        || std::env::var_os("RC_TEST_ADDR").is_some()
    {
        return Ok(None);
    }
    let Ok(info) = ask("term-proxy") else {
        return Ok(None);
    };
    let Some((addr_str, token_hex)) = info.trim().split_once('\t') else {
        return Ok(None);
    };
    let Some(token) = decode_hex_32(token_hex) else {
        return Ok(None);
    };
    let stream = match tokio::net::TcpStream::connect(addr_str).await {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    let _ = stream.set_nodelay(true);
    let (mut recv, mut send) = stream.into_split();
    send.write_all(&token).await?;
    send.write_all(id.as_bytes()).await?;
    write_frame_io(&mut send, OPEN, &open.encode()).await?;
    loop {
        match read_frame_io(&mut recv).await {
            Ok(Some((READY, payload))) => {
                let is_v2 = payload.starts_with(READY_V2);
                return Ok(Some(Transport::Pooled(PooledSession { send, recv, is_v2 })));
            }
            // `\r`: the shell's console is raw (no carriage return at a line end).
            Ok(Some((WAITING, _))) => eprintln!(
                "{}\r",
                tr(
                    "等对方在弹窗里点【允许控制】……",
                    "Waiting for the remote user to click \"Allow Control\" in the popup...",
                )
            ),
            Ok(Some((ERROR, b))) => bail!("{}", String::from_utf8_lossy(&b)),
            Ok(Some(_)) => {}
            Ok(None) => bail!("{}", tr("对方结束了连接", "remote peer closed the connection")),
            Err(e) => return Err(e),
        }
    }
}

/// Connects via the local node's connection pool if available, else falls back to a direct connection.
pub async fn connect_session(id: iroh::EndpointId, open: Open) -> Result<Transport> {
    if let Some(t) = try_connect_pooled(id, &open).await? {
        return Ok(t);
    }
    Ok(Transport::Direct(connect(id, open).await?))
}

/// Ends the connection so the host learns at once, not at the idle timeout.
async fn bye(conn: &Connection, ep: &iroh::Endpoint) {
    conn.close(0u32.into(), b"bye");
    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), ep.close()).await;
}

/// The connection the console handler ends.
static ON_EXIT: OnceLock<(Connection, iroh::Endpoint, tokio::runtime::Handle)> = OnceLock::new();

/// Closing the terminal window (or Ctrl+C on a command, signing out) ends the
/// process without unwinding, so `bye` never runs and the host keeps the
/// session, and its bar, until the idle timeout. The handler says goodbye
/// first, then lets Windows end the process as before.
#[cfg(windows)]
fn bye_on_console_exit(conn: &Connection, ep: &iroh::Endpoint) {
    unsafe extern "system" fn on_console(_ctrl: u32) -> windows::core::BOOL {
        if let Some((conn, ep, rt)) = ON_EXIT.get() {
            rt.block_on(bye(conn, ep));
        }
        false.into()
    }
    if ON_EXIT.set((conn.clone(), ep.clone(), tokio::runtime::Handle::current())).is_ok() {
        unsafe {
            let _ = windows::Win32::System::Console::SetConsoleCtrlHandler(Some(on_console), true);
        }
    }
}

#[cfg(not(windows))]
static EXIT_PIPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Unix: closing the terminal window sends SIGHUP (and `kill` SIGTERM); the
/// raw terminal passes Ctrl+C to the remote shell as a key. Says goodbye, then
/// ends the process as the signal would have.
#[cfg(not(windows))]
fn bye_on_console_exit(conn: &Connection, ep: &iroh::Endpoint) {
    extern "C" fn on_signal(sig: libc::c_int) {
        let fd = EXIT_PIPE.load(Ordering::Relaxed);
        if fd >= 0 {
            let b = sig as u8;
            unsafe { libc::write(fd, &b as *const u8 as *const libc::c_void, 1) };
        }
    }
    if ON_EXIT.set((conn.clone(), ep.clone(), tokio::runtime::Handle::current())).is_err() {
        return;
    }
    let mut fds = [0i32; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return;
    }
    EXIT_PIPE.store(fds[1], Ordering::Relaxed);
    for sig in [libc::SIGHUP, libc::SIGTERM, libc::SIGINT] {
        unsafe { libc::signal(sig, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t) };
    }
    let read_fd = fds[0];
    std::thread::spawn(move || {
        let mut b = 0u8;
        loop {
            let n = unsafe { libc::read(read_fd, &mut b as *mut u8 as *mut libc::c_void, 1) };
            if n == 1 {
                break;
            }
            if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if let Some((conn, ep, rt)) = ON_EXIT.get() {
            rt.block_on(bye(conn, ep));
        }
        unsafe {
            libc::signal(b as i32, libc::SIG_DFL);
            libc::raise(b as i32);
        }
    });
}

/// Connects to `id` with a session key of its own (and the node's proof for it), as a session window does, and opens `open`.
pub async fn connect(id: iroh::EndpointId, mut open: Open) -> Result<Session> {
    use std::time::Duration;
    let dial = ask(&format!("dial\t{id}"))?;
    let f: Vec<&str> = dial.split('\t').collect();
    let list = |i: usize| -> Vec<&str> { f.get(i).map_or(Vec::new(), |s| s.split(',').filter(|x| !x.is_empty()).collect()) };
    let mut addrs: Vec<std::net::SocketAddr> = list(0).iter().filter_map(|a| a.parse().ok()).collect();
    // For tests: a direct address the node does not know.
    if let Ok(a) = std::env::var("RC_TEST_ADDR")
        && let Ok(a) = a.parse()
    {
        addrs.insert(0, a);
    }
    let via: Vec<iroh::RelayUrl> = list(1).iter().filter_map(|a| a.parse().ok()).collect();
    let own: Vec<iroh::RelayUrl> = list(2).iter().filter_map(|a| a.parse().ok()).collect();
    let public = f.get(3) != Some(&"0");
    let key = iroh::SecretKey::generate();
    let proof = ask(&format!("proof\t{}", key.public()))?;
    let relays = net::Relays { own: own.clone(), public, theirs: via.clone(), token: Some(proof.clone()), keep: false };
    let ep = net::endpoint(key, &relays, true).await?;
    let mut via = via;
    if via.is_empty() {
        via = own;
        if public && via.is_empty() {
            via.extend(net::public_relays());
        }
    }
    rc_relay::tls::learn_all(&via);
    let outcome = net::connect_with_fallback(&ep, id, &addrs, &via, &[], ALPN, Duration::from_secs(15), || None).await;
    if outcome.poisoned_addrs {
        let _ = ask(&format!("clear-addrs\t{id}"));
    }
    let conn = match outcome.result {
        net::DialResult::Connected(c) => c,
        net::DialResult::Failed(e) if format!("{e:#}").contains("no application protocol") || format!("{e:#}").contains("ALPN") => {
            bail!(
                "{}",
                tr(
                    "对方的 remote-control 版本太旧，没有终端功能，请对方更新",
                    "The remote peer's remote-control version is too old and lacks terminal support; ask them to update",
                )
            )
        }
        net::DialResult::Failed(e) if !format!("{e:#}").contains("timed out") => {
            bail!("{}{e:#}", tr("连不上对方：", "Could not connect to peer: "))
        }
        _ => bail!(
            "{}",
            tr(
                "连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）",
                "Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)",
            )
        ),
    };
    bye_on_console_exit(&conn, &ep);
    let refused = |conn: &Connection, e: &dyn std::fmt::Display| match conn.close_reason() {
        Some(iroh::endpoint::ConnectionError::ApplicationClosed(c)) => anyhow!("{}", crate::view::close_text(c.error_code.into_inner() as u32)),
        _ => anyhow!("{}{e}", tr("连接断开：", "Connection lost: ")),
    };
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| refused(&conn, &e))?;
    open.proof = proof;
    write_frame(&mut send, OPEN, &open.encode()).await.map_err(|e| refused(&conn, &e))?;
    loop {
        match read_frame(&mut recv).await {
            Ok(Some((READY, payload))) => {
                let is_v2 = payload.starts_with(READY_V2);
                return Ok(Session { ep, conn, send, recv, is_v2 });
            }
            // `\r`: the shell's console is raw (no carriage return at a line end).
            Ok(Some((WAITING, _))) => eprintln!(
                "{}\r",
                tr(
                    "等对方在弹窗里点【允许控制】……",
                    "Waiting for the remote user to click \"Allow Control\" in the popup...",
                )
            ),
            Ok(Some(_)) => {}
            Ok(None) => return Err(refused(&conn, &tr("对方结束了连接", "remote peer closed the connection"))),
            Err(e) => return Err(refused(&conn, &e)),
        }
    }
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    crate::stats::QUIET.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(tokio::runtime::Builder::new_multi_thread().enable_all().build()?)
}

/// Options for CLI `remote-control exec`.
#[derive(Clone, Debug)]
pub struct ExecCliOpts {
    pub cwd: Option<String>,
    pub shell: term_proc::ShellKind,
    pub stdin_script: bool,
    pub script_file: Option<PathBuf>,
    /// Timeout in seconds (0 = unlimited).
    pub timeout_secs: u64,
    pub detach: bool,
    pub admin: bool,
    /// Max bytes kept per stream (0 = unlimited).
    pub max_output: usize,
    pub json: bool,
}

impl Default for ExecCliOpts {
    fn default() -> Self {
        Self {
            cwd: None,
            shell: term_proc::ShellKind::Pwsh,
            stdin_script: false,
            script_file: None,
            timeout_secs: 120,
            detach: false,
            admin: false,
            max_output: 0,
            json: false,
        }
    }
}

/// Options for CLI `remote-control cp`.
#[derive(Clone, Debug, Default)]
pub struct CpCliOpts {
    pub excludes: Vec<String>,
    /// Max total size in bytes (0 = unlimited).
    pub max_bytes: u64,
    pub admin: bool,
}

/// Truncates UTF-8 (or arbitrary) output keeping head (40%) and tail (60%) cleanly
/// aligned on UTF-8 char boundaries when `bytes.len() > max_bytes`.
pub fn truncate_output(bytes: &[u8], max_bytes: usize) -> (Vec<u8>, bool) {
    if max_bytes == 0 || bytes.len() <= max_bytes {
        return (bytes.to_vec(), false);
    }
    let head_target = (max_bytes * 2) / 5;
    let tail_target = max_bytes - head_target;
    let mut head_end = head_target.min(bytes.len());
    while head_end > 0 && (bytes[head_end] & 0b1100_0000) == 0b1000_0000 {
        head_end -= 1;
    }
    let mut tail_start = bytes.len().saturating_sub(tail_target);
    while tail_start < bytes.len() && (bytes[tail_start] & 0b1100_0000) == 0b1000_0000 {
        tail_start += 1;
    }
    if tail_start <= head_end {
        return (bytes.to_vec(), false);
    }
    let omitted = tail_start - head_end;
    let marker = format!("\n[... truncated {omitted} bytes ...]\n");
    let mut out = Vec::with_capacity(head_end + marker.len() + (bytes.len() - tail_start));
    out.extend_from_slice(&bytes[..head_end]);
    out.extend_from_slice(marker.as_bytes());
    out.extend_from_slice(&bytes[tail_start..]);
    (out, true)
}

/// `remote-control exec` with default options (kept for backward compatibility).
#[allow(dead_code)]
pub fn exec(device: &str, command: &str, cwd: Option<&str>) -> Result<i32> {
    exec_with_opts(
        device,
        command,
        ExecCliOpts { cwd: cwd.map(str::to_string), ..ExecCliOpts::default() },
    )
}

/// `remote-control exec`: runs one command/script on `device` with full v2 agent options.
pub fn exec_with_opts(device: &str, command: &str, opts: ExecCliOpts) -> Result<i32> {
    use std::io::IsTerminal;
    crate::i18n::init_from_key(&net::default_key_path());

    // Resolve script body from --file, --stdin, or inline command argument.
    let mut script_body: Option<String> = None;
    let mut inline_cmd = command.to_string();
    if let Some(path) = &opts.script_file {
        let s = std::fs::read_to_string(path).map_err(|e| anyhow!("{}: {e}", path.display()))?;
        script_body = Some(s);
        inline_cmd.clear();
    } else if opts.stdin_script {
        let mut s = String::new();
        std::io::stdin().lock().read_to_string(&mut s)?;
        script_body = Some(s);
        inline_cmd.clear();
    } else if inline_cmd.len() > 8_000 {
        // Automatically stream large inline commands to avoid Windows 32KB command-line limits.
        script_body = Some(std::mem::take(&mut inline_cmd));
    }

    if script_body.is_none() && inline_cmd.trim().is_empty() {
        bail!("{}", tr("请提供要执行的命令，或使用 --stdin / --file 传入脚本", "provide a command, or pass a script via --stdin / --file"));
    }

    let mut flags = 0u16;
    if script_body.is_some() {
        flags |= FLAG_SCRIPT_STDIN;
    }
    if opts.detach {
        flags |= FLAG_DETACH;
    }
    if opts.admin {
        flags |= FLAG_ELEVATED;
    }
    let timeout_ms = opts.timeout_secs.saturating_mul(1000).min(u32::MAX as u64) as u32;

    let rt = runtime()?;
    let started = std::time::Instant::now();
    rt.block_on(async {
        let (id, _) = find(device)?;
        let mut open = Open::basic(What::Exec, inline_cmd, opts.cwd.clone().unwrap_or_default());
        open.flags = flags;
        open.shell = opts.shell;
        open.timeout_ms = timeout_ms;
        let requires_v2 = open.requires_v2();

        let mut tr_conn = connect_session(id, open).await?;
        if requires_v2 && !tr_conn.is_v2() {
            tr_conn.close().await;
            bail!(
                "{}",
                tr(
                    "对方的 remote-control 版本较旧，不支持 --stdin / --detach / --shell 等新参数，请更新对方客户端",
                    "Remote peer is running an older remote-control version that does not support --stdin / --detach / --shell; please update the remote peer",
                )
            );
        }

        // Stream script payload if FLAG_SCRIPT_STDIN is set.
        if let Some(script) = script_body {
            let bytes = script.as_bytes();
            if bytes.len() > MAX_SCRIPT_BYTES {
                tr_conn.close().await;
                bail!("script exceeds {} limit", size_text(MAX_SCRIPT_BYTES as u64));
            }
            for chunk in bytes.chunks(CHUNK) {
                tr_conn.write_frame(SCRIPT, chunk).await?;
            }
            tr_conn.write_frame(SCRIPT_END, &[]).await?;
        }

        // Forward piped stdin only when stdin wasn't already consumed as the script body.
        let forward_stdin = !opts.stdin_script && !opts.detach && !std::io::stdin().is_terminal();
        if !forward_stdin {
            tr_conn.write_frame(INPUT_END, &[]).await?;
            tr_conn.finish_send().await;
        } else {
            // Read piped stdin up front in bounded chunks on a helper thread and send before/during execution.
            let mut stdin_buf = Vec::new();
            let _ = std::io::stdin().lock().read_to_end(&mut stdin_buf);
            for chunk in stdin_buf.chunks(CHUNK) {
                tr_conn.write_frame(INPUT, chunk).await?;
            }
            tr_conn.write_frame(INPUT_END, &[]).await?;
            tr_conn.finish_send().await;
        }

        let buffered = opts.json || opts.max_output > 0;
        let mut out_buf: Vec<u8> = Vec::new();
        let mut err_buf: Vec<u8> = Vec::new();
        let mut timed_out = false;

        // Client-side safety-net timeout (host enforces exact timeout_ms; client adds 3s grace).
        let client_deadline = if opts.timeout_secs > 0 && !opts.detach {
            Some(tokio::time::Instant::now() + std::time::Duration::from_secs(opts.timeout_secs + 3))
        } else {
            None
        };

        let code = loop {
            let next_frame = if let Some(dl) = client_deadline {
                match tokio::time::timeout_at(dl, tr_conn.read_frame()).await {
                    Ok(r) => r,
                    Err(_) => {
                        timed_out = true;
                        break EXIT_TIMEOUT;
                    }
                }
            } else {
                tr_conn.read_frame().await
            };
            match next_frame {
                Ok(Some((OUTPUT, b))) => {
                    if buffered {
                        out_buf.extend_from_slice(&b);
                    } else {
                        let mut o = std::io::stdout().lock();
                        o.write_all(&b)?;
                        o.flush()?;
                    }
                }
                Ok(Some((STDERR, b))) => {
                    if buffered {
                        err_buf.extend_from_slice(&b);
                    } else {
                        std::io::stderr().lock().write_all(&b)?;
                    }
                }
                Ok(Some((TIMEOUT, _))) => {
                    timed_out = true;
                }
                Ok(Some((EXIT, b))) => break Fields::new(&b).u32()? as i32,
                Ok(Some(_)) => {}
                _ => bail!(
                    "{}",
                    tr(
                        "连接断开了，命令可能还没跑完",
                        "Connection lost; the command may not have finished",
                    )
                ),
            }
        };

        tr_conn.close().await;

        let (final_out, out_trunc) = if opts.max_output > 0 {
            truncate_output(&out_buf, opts.max_output)
        } else {
            (out_buf, false)
        };
        let (final_err, err_trunc) = if opts.max_output > 0 {
            truncate_output(&err_buf, opts.max_output)
        } else {
            (err_buf, false)
        };

        if opts.json {
            let mut obj = serde_json::json!({
                "exit_code": code,
                "timed_out": timed_out,
                "duration_ms": started.elapsed().as_millis() as u64,
                "stdout": String::from_utf8_lossy(&final_out),
                "stderr": String::from_utf8_lossy(&final_err),
                "truncated": out_trunc || err_trunc,
            });
            if opts.detach {
                let text = String::from_utf8_lossy(&final_out);
                let mut pid: Option<u32> = None;
                let mut log: Option<String> = None;
                for line in text.lines() {
                    if let Some(v) = line.strip_prefix("pid=") {
                        pid = v.trim().parse().ok();
                    } else if let Some(v) = line.strip_prefix("log=") {
                        log = Some(v.trim().to_string());
                    }
                }
                obj["pid"] = serde_json::json!(pid);
                obj["log"] = serde_json::json!(log);
            }
            println!("{}", serde_json::to_string(&obj)?);
        } else {
            if buffered {
                if !final_out.is_empty() {
                    let mut o = std::io::stdout().lock();
                    o.write_all(&final_out)?;
                    o.flush()?;
                }
                if !final_err.is_empty() {
                    std::io::stderr().lock().write_all(&final_err)?;
                }
            }
            if timed_out {
                eprintln!(
                    "{}",
                    if is_en() {
                        format!("remote-control: command timed out after {}s (exit 124)", opts.timeout_secs)
                    } else {
                        format!("remote-control: 命令执行超时（{} 秒），已中止（退出码 124）", opts.timeout_secs)
                    }
                );
            }
        }
        Ok(code)
    })
}

/// `设备:路径` → (device, path); None for a local path (`C:\…` is a drive letter, not a device).
fn remote_side(s: &str) -> Option<(&str, &str)> {
    let (d, p) = s.split_once(':')?;
    (d.chars().count() > 1).then_some((d, p))
}

/// `remote-control cp` with default options.
#[allow(dead_code)]
pub fn cp(from: &str, to: &str) -> Result<()> {
    cp_with_opts(from, to, CpCliOpts::default())
}

/// `remote-control cp`: one side is `device:path`. A folder goes with everything in it.
pub fn cp_with_opts(from: &str, to: &str, opts: CpCliOpts) -> Result<()> {
    crate::i18n::init_from_key(&net::default_key_path());
    let (what, device, remote, local) = match (remote_side(from), remote_side(to)) {
        (None, Some((d, p))) => (What::Put, d, p, from),
        (Some((d, p)), None) => (What::Get, d, p, to),
        (Some(_), Some(_)) => bail!(
            "{}",
            tr(
                "两边都是远程路径；一次只能在本机和一台设备之间复制",
                "Both sides are remote paths; copy only works between this computer and one remote device",
            )
        ),
        (None, None) => bail!(
            "{}",
            tr(
                "有一边要写成 设备:路径，例如 laptop:D:\\Desktop\\a.txt",
                "One side must be written as device:path, e.g. laptop:D:\\Desktop\\a.txt",
            )
        ),
    };
    let local = PathBuf::from(local);
    let rt = runtime()?;
    let (files, bytes) = rt.block_on(async {
        let (id, _) = find(device)?;
        let mut open = Open::basic(what, remote.to_string(), String::new());
        if opts.admin {
            open.flags |= FLAG_ELEVATED;
        }
        open.excludes = opts.excludes.clone();
        open.max_bytes = opts.max_bytes;
        let requires_v2 = open.requires_v2();

        let mut tr_conn = connect_session(id, open).await?;
        if requires_v2 && !tr_conn.is_v2() {
            tr_conn.close().await;
            bail!(
                "{}",
                tr(
                    "对方的 remote-control 版本较旧，不支持下载时使用 --exclude / --max-size，请更新对方客户端",
                    "Remote peer is running an older version that does not support --exclude / --max-size on download; please update the remote peer",
                )
            );
        }
        let r = match what {
            What::Put => {
                let (tx, mut rx) = tokio::sync::mpsc::channel::<Frame>(64);
                let excludes = opts.excludes.clone();
                let max_bytes = opts.max_bytes;
                let sender = tokio::task::spawn_blocking(move || send_tree_filtered(&local, &tx, &excludes, max_bytes));
                while let Some((k, p)) = rx.recv().await {
                    tr_conn.write_frame(k, &p).await?;
                }
                sender.await??;
                match tr_conn.read_frame().await {
                    Ok(Some((DONE, b))) => {
                        let mut f = Fields::new(&b);
                        Ok((f.u64()?, f.u64()?))
                    }
                    Ok(Some((ERROR, b))) => Err(anyhow!("{}", String::from_utf8_lossy(&b))),
                    _ => Err(anyhow!(
                        "{}",
                        tr("连接断开了，可能没复制完", "Connection lost; the copy may be incomplete")
                    )),
                }
            }
            _ => {
                let (tx, mut rx) = tokio::sync::mpsc::channel::<Frame>(64);
                let max_bytes = opts.max_bytes;
                let writer = tokio::task::spawn_blocking(move || recv_tree_limited(&local, &mut rx, max_bytes));
                while let Ok(Some(f)) = tr_conn.read_frame().await {
                    let end = matches!(f.0, END | ERROR);
                    if tx.send(f).await.is_err() || end {
                        break;
                    }
                }
                drop(tx);
                writer.await?
            }
        };
        tr_conn.close().await;
        r
    })?;
    if is_en() {
        eprintln!("Copied {files} file(s), {}", size_text(bytes));
    } else {
        eprintln!("已复制 {files} 个文件，共 {}", size_text(bytes));
    }
    Ok(())
}

/// Executes one `GuiReq` on `device` over the pooled `rc/term/1` connection.
fn gui_call(device: &str, req: &crate::agent_gui::GuiReq) -> Result<(serde_json::Value, Vec<u8>)> {
    crate::i18n::init_from_key(&net::default_key_path());
    let payload = serde_json::to_string(req)?;
    let rt = runtime()?;
    rt.block_on(async {
        let (id, _) = find(device)?;
        let open = Open::basic(What::Gui, payload, String::new());
        let mut tr_conn = connect_session(id, open).await?;
        if !tr_conn.is_v2() {
            tr_conn.close().await;
            bail!(
                "{}",
                tr(
                    "对方的 remote-control 版本较旧，不支持 GUI 远控命令（windows/shot/ui），请更新对方客户端",
                    "Remote peer is running an older version without GUI agent commands (windows/shot/ui); please update the remote peer",
                )
            );
        }
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut bin = Vec::new();
        let code = loop {
            match tr_conn.read_frame().await {
                Ok(Some((OUTPUT, b))) => out.extend_from_slice(&b),
                Ok(Some((STDERR, b))) => err.extend_from_slice(&b),
                Ok(Some((DATA, b))) => bin.extend_from_slice(&b),
                Ok(Some((EXIT, b))) => break Fields::new(&b).u32()? as i32,
                Ok(Some(_)) => {}
                _ => bail!("{}", tr("连接断开了", "Connection lost")),
            }
        };
        tr_conn.close().await;
        if code != 0 {
            let msg = String::from_utf8_lossy(&err).trim().to_string();
            bail!("{}", if msg.is_empty() { format!("gui command failed (exit {code})") } else { msg });
        }
        let val: serde_json::Value = serde_json::from_slice(&out).map_err(|e| anyhow!("invalid gui json: {e}"))?;
        Ok((val, bin))
    })
}

/// `remote-control windows <device>`
pub fn windows(device: &str, filter: Option<&str>, wait_secs: f64, json: bool) -> Result<()> {
    let wait_ms = (wait_secs.clamp(0.0, 30.0) * 1000.0) as u32;
    let req = crate::agent_gui::GuiReq::Windows { filter: filter.unwrap_or("").to_string(), wait_ms };
    let (val, _) = gui_call(device, &req)?;
    if json {
        println!("{}", serde_json::to_string(&val)?);
        return Ok(());
    }
    let env = val["env"].as_str().unwrap_or("unknown");
    println!("env: {env}");
    if let Some(mons) = val["monitors"].as_array()
        && !mons.is_empty()
    {
        for m in mons {
            let idx = m["index"].as_u64().unwrap_or(0);
            let w = m["width"].as_u64().unwrap_or(0);
            let h = m["height"].as_u64().unwrap_or(0);
            let x = m["x"].as_i64().unwrap_or(0);
            let y = m["y"].as_i64().unwrap_or(0);
            let tag = if m["is_virtual"].as_bool().unwrap_or(false) {
                format!("virtual#{}", m["slot"].as_u64().unwrap_or(0))
            } else if m["primary"].as_bool().unwrap_or(false) {
                "primary".to_string()
            } else {
                "display".to_string()
            };
            println!("monitor[{idx}] {w}x{h} @({x},{y}) [{tag}]");
        }
    }
    if let Some(wins) = val["windows"].as_array() {
        if wins.is_empty() {
            println!("(no visible windows)");
        } else {
            for w in wins {
                let hwnd = w["hwnd"].as_u64().unwrap_or(0);
                let mon = w["monitor"].as_u64().unwrap_or(0);
                let x = w["x"].as_i64().unwrap_or(0);
                let y = w["y"].as_i64().unwrap_or(0);
                let width = w["width"].as_i64().unwrap_or(0);
                let height = w["height"].as_i64().unwrap_or(0);
                let min = if w["minimized"].as_bool().unwrap_or(false) { " [min]" } else { "" };
                let app = w["app_name"].as_str().unwrap_or("");
                let title = w["title"].as_str().unwrap_or("");
                println!("hwnd={hwnd:<10} m={mon} ({x},{y} {width}x{height}){min} [{app}] {title}");
            }
        }
    }
    Ok(())
}

/// Parses `x,y,w,h` into `[i32; 4]`.
pub fn parse_region(s: &str) -> Result<[i32; 4]> {
    let parts: Vec<i32> = s
        .split(',')
        .map(|p| p.trim().parse::<i32>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| anyhow!("invalid --region `{s}` (expected x,y,w,h)"))?;
    if parts.len() != 4 || parts[2] <= 0 || parts[3] <= 0 {
        bail!("invalid --region `{s}` (expected x,y,w,h with w>0, h>0)");
    }
    Ok([parts[0], parts[1], parts[2], parts[3]])
}

/// `remote-control shot <device>`
#[allow(clippy::too_many_arguments)]
pub fn shot(
    device: &str,
    out_path: Option<PathBuf>,
    hwnd: u64,
    monitor: Option<u8>,
    region: Option<&str>,
    max_width: u32,
    vdisplay: bool,
    format: Option<&str>,
    quality: u8,
    json: bool,
) -> Result<()> {
    let region = match region {
        Some(r) => Some(parse_region(r)?),
        None => None,
    };
    let resolved_fmt = if let Some(f) = format {
        f.to_ascii_lowercase()
    } else if let Some(ext) = out_path.as_ref().and_then(|p| p.extension()).and_then(|e| e.to_str()) {
        if ext.eq_ignore_ascii_case("png") { "png".into() } else { "jpg".into() }
    } else {
        "jpg".into()
    };
    let req = crate::agent_gui::GuiReq::Shot {
        hwnd,
        monitor,
        region,
        max_width,
        vdisplay,
        format: resolved_fmt,
        quality,
    };
    let (mut val, img_bytes) = gui_call(device, &req)?;
    let actual_ext = val["format"].as_str().unwrap_or("jpg").to_string();
    let path = match out_path {
        Some(p) => p,
        None => {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let safe_dev: String = device.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(16).collect();
            std::env::temp_dir().join(format!("rc-shot-{safe_dev}-{ts}.{actual_ext}"))
        }
    };
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&path, &img_bytes).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    val["path"] = serde_json::json!(path.display().to_string());
    if json {
        println!("{}", serde_json::to_string(&val)?);
    } else {
        println!(
            "saved: {} ({} {}x{}, src={}x{}, origin={},{}, {})",
            path.display(),
            actual_ext.to_uppercase(),
            val["width"].as_u64().unwrap_or(0),
            val["height"].as_u64().unwrap_or(0),
            val["src_width"].as_u64().unwrap_or(0),
            val["src_height"].as_u64().unwrap_or(0),
            val["origin_x"].as_i64().unwrap_or(0),
            val["origin_y"].as_i64().unwrap_or(0),
            size_text(img_bytes.len() as u64),
        );
    }
    Ok(())
}

/// `remote-control ui <device> ...`
pub fn ui(device: &str, req: crate::agent_gui::GuiReq, json: bool) -> Result<()> {
    let is_tree = matches!(req, crate::agent_gui::GuiReq::UiTree { .. });
    let (val, _) = gui_call(device, &req)?;
    if json {
        println!("{}", serde_json::to_string(&val)?);
    } else if is_tree {
        print!("{}", crate::agent_gui::format_ui_tree(&val));
    } else {
        println!("{}", serde_json::to_string(&val)?);
    }
    Ok(())
}

fn size_text(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} {}", tr("字节", "bytes")),
    }
}

/// This console in raw VT mode while the shell runs; the old modes come back when dropped.
#[cfg(windows)]
struct RawConsole {
    input: windows::Win32::Foundation::HANDLE,
    output: windows::Win32::Foundation::HANDLE,
    modes: (u32, u32),
    cp: (u32, u32),
}

#[cfg(windows)]
impl RawConsole {
    fn new() -> Result<RawConsole> {
        use windows::Win32::System::Console::*;
        unsafe {
            let input = GetStdHandle(STD_INPUT_HANDLE)?;
            let output = GetStdHandle(STD_OUTPUT_HANDLE)?;
            let (mut mi, mut mo) = (CONSOLE_MODE(0), CONSOLE_MODE(0));
            GetConsoleMode(input, &mut mi).map_err(|_| {
                anyhow!(
                    "{}",
                    tr(
                        "shell 要在终端窗口里用；给程序调用请用 exec",
                        "shell must be run inside a terminal window; use exec for programmatic invocation",
                    )
                )
            })?;
            GetConsoleMode(output, &mut mo)?;
            let me = RawConsole { input, output, modes: (mi.0, mo.0), cp: (GetConsoleCP(), GetConsoleOutputCP()) };
            SetConsoleMode(input, ENABLE_VIRTUAL_TERMINAL_INPUT | ENABLE_WINDOW_INPUT)?;
            SetConsoleMode(output, mo | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN)?;
            let _ = SetConsoleCP(65001);
            let _ = SetConsoleOutputCP(65001);
            Ok(me)
        }
    }

    /// Columns and rows of the visible window.
    fn size(&self) -> (u16, u16) {
        use windows::Win32::System::Console::*;
        let mut i = CONSOLE_SCREEN_BUFFER_INFO::default();
        if unsafe { GetConsoleScreenBufferInfo(self.output, &mut i) }.is_err() {
            return (120, 30);
        }
        ((i.srWindow.Right - i.srWindow.Left + 1).max(1) as u16, (i.srWindow.Bottom - i.srWindow.Top + 1).max(1) as u16)
    }
}

#[cfg(windows)]
impl Drop for RawConsole {
    fn drop(&mut self) {
        use windows::Win32::System::Console::*;
        unsafe {
            let _ = SetConsoleMode(self.input, CONSOLE_MODE(self.modes.0));
            let _ = SetConsoleMode(self.output, CONSOLE_MODE(self.modes.1));
            let _ = SetConsoleCP(self.cp.0);
            let _ = SetConsoleOutputCP(self.cp.1);
        }
    }
}

/// Keys typed here, as UTF-8, on a thread of their own.
#[cfg(windows)]
fn read_keys(input: windows::Win32::Foundation::HANDLE, tx: Sender<Vec<u8>>) {
    let raw = input.0 as isize;
    std::thread::spawn(move || {
        use windows::Win32::System::Console::ReadConsoleW;
        let input = windows::Win32::Foundation::HANDLE(raw as *mut c_void);
        let mut buf = [0u16; 512];
        let mut carry: Option<u16> = None;
        loop {
            let mut n = 0u32;
            if unsafe { ReadConsoleW(input, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut n, None) }.is_err() || n == 0 {
                return;
            }
            let mut units: Vec<u16> = carry.take().into_iter().collect();
            units.extend_from_slice(&buf[..n as usize]);
            if units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
                carry = units.pop();
            }
            if tx.blocking_send(String::from_utf16_lossy(&units).into_bytes()).is_err() {
                return;
            }
        }
    });
}

/// Unix: the terminal in raw mode while the shell runs (keys go to the remote
/// shell as typed, Ctrl+C included); the old settings come back when dropped.
#[cfg(not(windows))]
struct RawConsole {
    input: i32,
    saved: libc::termios,
}

#[cfg(not(windows))]
impl RawConsole {
    fn new() -> Result<RawConsole> {
        let input = libc::STDIN_FILENO;
        let mut saved: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::isatty(input) } != 1 || unsafe { libc::tcgetattr(input, &mut saved) } != 0 {
            bail!(
                "{}",
                tr(
                    "shell 要在终端窗口里用；给程序调用请用 exec",
                    "shell must be run inside a terminal window; use exec for programmatic invocation",
                )
            );
        }
        let mut raw = saved;
        unsafe {
            libc::cfmakeraw(&mut raw);
            // Output keeps turning \n into \r\n, as the remote shell's own output expects a VT.
            raw.c_oflag |= libc::OPOST | libc::ONLCR;
            if libc::tcsetattr(input, libc::TCSANOW, &raw) != 0 {
                bail!("tcsetattr: {}", std::io::Error::last_os_error());
            }
        }
        Ok(RawConsole { input, saved })
    }

    /// Columns and rows of the terminal.
    fn size(&self) -> (u16, u16) {
        let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
        for fd in [libc::STDOUT_FILENO, self.input] {
            if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) } == 0 && ws.ws_col > 0 && ws.ws_row > 0 {
                return (ws.ws_col, ws.ws_row);
            }
        }
        (120, 30)
    }
}

#[cfg(not(windows))]
impl Drop for RawConsole {
    fn drop(&mut self) {
        unsafe { libc::tcsetattr(self.input, libc::TCSANOW, &self.saved) };
    }
}

/// Unix: bytes typed here, on a thread of their own.
#[cfg(not(windows))]
fn read_keys(input: i32, tx: Sender<Vec<u8>>) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        loop {
            let n = unsafe { libc::read(input, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
            if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            if n <= 0 || tx.blocking_send(buf[..n as usize].to_vec()).is_err() {
                return;
            }
        }
    });
}

/// Writes the shell's output; what is not UTF-8 shows as replacement characters.
fn show(carry: &mut Vec<u8>, b: &[u8]) {
    carry.extend_from_slice(b);
    let keep = match std::str::from_utf8(carry) {
        Err(e) if e.error_len().is_none() => carry.len() - e.valid_up_to(),
        _ => 0,
    };
    let done: Vec<u8> = carry.drain(..carry.len() - keep).collect();
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(String::from_utf8_lossy(&done).as_bytes());
    let _ = o.flush();
}

/// The skill that teaches Claude Code and Codex the commands; `{exe}` is this program.
const SKILL: &str = r#"---
name: remote-control
description: Run commands on, inspect, fix, and copy files to or from the user's other Windows computers (the devices in the remote-control lobby, e.g. a laptop or a family member's PC). Use when the user asks to do anything on another computer.
---

# Control Another Computer (remote-control)

Executable: `{exe}` (written below as `remote-control`). It reuses the running lobby's persistent connection pool and permissions.

## 1. Discover Devices

```
remote-control devices [--json]
```

Pass the device name (case-insensitive, unique partial match) or device ID as `<device>`.

## 2. Run Commands (`exec`)

```
remote-control exec <device> 'git status'
remote-control exec <device> --cwd 'D:\proj' --shell cmd 'dir /b'
remote-control exec <device> --shell wsl 'uname -a'
remote-control exec <device> --timeout 60 --max-output 32768 'cargo test'
remote-control exec <device> --detach 'cargo build --release'
remote-control exec <device> --stdin << 'EOF'
$files = Get-ChildItem -Name
$files | Select-Object -First 20
EOF
```

- **Zero-escaping scripts**: Whenever a command is multiline, contains `$`, quotes, or exceeds a few lines, ALWAYS use `--stdin` with a single-quoted heredoc (`<< 'EOF'`) or `--file <script>` to avoid shell quoting bugs and Windows command-line limits.
- **Shells**: Default is PowerShell (`pwsh` / 5.1, UTF-8). Use `--shell cmd` for fast simple commands (skips PowerShell startup), or `--shell wsl` to run directly inside remote WSL2.
- **Timeouts & Exit Codes**: Default timeout is 120s (`--timeout 0` for unlimited). Exit `124` = timed out (partial output preserved); `255` = local/connection error; otherwise matches the remote command's exit code.
- **Background Jobs**: Use `--detach` for builds, servers, or long-running tasks. It returns `pid=<PID>` and `log=<path>` immediately without killing the process on disconnect; inspect logs later with a normal `exec`.
- **Token Saving**: Pass `--max-output <bytes>` (e.g. `32768`) on noisy commands to keep head + tail cleanly truncated. Pass `--json` for structured `{exit_code, timed_out, duration_ms, stdout, stderr, truncated}`.
- **Permissions**: Commands run as the logged-in user by default (safe); pass `--admin` only when elevation is genuinely required (service mode + host allows `ai-admin`). My PC devices run immediately even when locked; trusted devices prompt once (60s grace).

## 3. Copy Files (`cp`)

```
remote-control cp .\report.pdf <device>:Desktop
remote-control cp --exclude .git --exclude target --exclude node_modules .\proj <device>:D:\proj
remote-control cp --exclude '*.log' --max-size 200 '<device>:D:\logs' .\logs
```

Specify the remote side as `device:path` (relative paths start from remote user's home). Always pass `--exclude` when copying repositories or project folders to avoid transferring build artifacts.

## 4. GUI & Screen Control (`windows`, `ui`, `shot`)

When interacting with GUI apps (no CLI available) or inspecting visual errors:

```
remote-control windows <device> [--filter Chrome] [--wait 5] [--json]
remote-control ui tree <device> --hwnd <HWND> [--max-depth 6] [--json]
remote-control ui invoke <device> --hwnd <HWND> --name 'Save'
remote-control ui set-value <device> --hwnd <HWND> --auto-id 'txtPath' 'D:\out.txt'
remote-control shot <device> [out.jpg] [--hwnd <HWND> | --monitor 0 | --region x,y,w,h] [--format jpg|png --quality 82] [--vdisplay]
remote-control ui click <device> <x> <y> [--hwnd <HWND>] [--bg] [--double] [--vdisplay]
remote-control ui type <device> 'hello 你好' [--hwnd <HWND>] [--enter] [--raw-keys]
remote-control ui key <device> 'ctrl+s' [--hwnd <HWND>]
remote-control ui scroll <device> <x> <y> -360
remote-control ui focus <device> --hwnd <HWND> [--vdisplay]
```

- **UIA first, screenshot as fallback**: Always run `windows` (with `--wait` after launching an app instead of sleeping) -> `ui tree` first (fast, low-token, exact coordinates & zero-focus `ui invoke` / `ui set-value`). Use `shot` (JPEG by default, ~4× smaller than PNG) only when UIA lacks labels (Electron/Canvas/popups) or to visually verify results, then inspect the saved image with your local image reader. `ui type` automatically uses clipboard paste + restore for long or multiline text (`--raw-keys` forces per-key input).
- **Virtual display isolation (`--vdisplay`)**: Pass `--vdisplay` on `shot` / `ui` when a SudoVDA virtual display exists to move and operate the target window without disturbing the remote user's physical screen.
- **Headless / locked hosts**: `exec` and `cp` work even when locked or headless; `windows` reports `env: locked|headless` cleanly without hanging.

## 5. Efficiency & Safety Rules

- **Batch read-only checks**: Combine related read-only inspections (e.g., git status + branch + last log, or service status + port check) into a single `exec` call to minimize turns.
- **Confirm destructive actions**: Ask the user before deleting data, rebooting, modifying network/proxy settings, or passing `--admin` for system changes.
- **Interactive terminal**: For human interactive use, users can click **Terminal** in the lobby or viewer title bar.
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillState {
    NotInstalled,
    Installed,
    Outdated,
}

fn skill_home() -> Result<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("{}", tr("找不到用户文件夹", "User home folder not found")))
}

fn skill_dirs(home: &Path) -> [(&'static str, PathBuf); 2] {
    [".claude", ".agents"].map(|dir| (dir, home.join(dir).join("skills").join("remote-control")))
}

fn rendered_skill(exe: &Path) -> String {
    SKILL.replace("{exe}", &exe.display().to_string())
}

fn install_skill_in(home: &Path, exe: &Path) -> Result<String> {
    let text = rendered_skill(exe);
    let mut done = Vec::new();
    for (dir, d) in skill_dirs(home) {
        std::fs::create_dir_all(&d).map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
        std::fs::write(d.join("SKILL.md"), &text).map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
        done.push(format!("~\\{dir}\\skills"));
    }
    Ok(done.join(tr(" 和 ", " and ")))
}

/// Writes the skill for Claude Code (`~/.claude/skills`) and Codex (`~/.agents/skills`); where it went.
pub fn install_skill() -> Result<String> {
    let home = skill_home()?;
    let exe = crate::install::live_exe()?;
    install_skill_in(&home, &exe)
}

fn skill_state_in(home: &Path, exe: &Path) -> SkillState {
    let expected = rendered_skill(exe);
    let mut any_exists = false;
    let mut all_match = true;
    for (_, d) in skill_dirs(home) {
        let file = d.join("SKILL.md");
        match std::fs::read_to_string(&file) {
            Ok(content) => {
                any_exists = true;
                if content != expected {
                    all_match = false;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                all_match = false;
            }
            Err(_) => {
                if file.exists() {
                    any_exists = true;
                }
                all_match = false;
            }
        }
    }
    if !any_exists {
        SkillState::NotInstalled
    } else if all_match {
        SkillState::Installed
    } else {
        SkillState::Outdated
    }
}

/// Checks whether the remote-control skill is installed for both Claude Code
/// and Codex and matches this executable's path and current template.
pub fn skill_state() -> SkillState {
    let Ok(home) = skill_home() else { return SkillState::NotInstalled };
    let Ok(exe) = crate::install::live_exe() else { return SkillState::NotInstalled };
    skill_state_in(&home, &exe)
}

fn uninstall_skill_in(home: &Path) -> Result<()> {
    for (_, d) in skill_dirs(home) {
        match std::fs::remove_file(d.join("SKILL.md")) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(anyhow!("{}{}{e}", d.display(), tr("：", ": "))),
        }
        let _ = std::fs::remove_dir(&d);
    }
    Ok(())
}

/// Removes the installed remote-control skill from Claude Code and Codex.
pub fn uninstall_skill() -> Result<()> {
    let home = skill_home()?;
    uninstall_skill_in(&home)
}

/// The device of this session window, for its 【终端】 button.
static SESSION: std::sync::Mutex<Option<(iroh::EndpointId, String)>> = std::sync::Mutex::new(None);

pub fn set_session(id: iroh::EndpointId, name: &str) {
    *SESSION.lock().unwrap() = Some((id, name.to_string()));
}

pub fn open_for_session() {
    if let Some((id, name)) = SESSION.lock().unwrap().clone()
        && let Err(e) = open_window(id, &name)
    {
        crate::log!("terminal window: {e:#}");
    }
}

/// A terminal window with `remote-control shell` to `id`: Windows Terminal, else a console window.
#[cfg(windows)]
pub fn open_window(id: iroh::EndpointId, _name: &str) -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let exe = crate::install::live_exe()?;
    let id = id.to_string();
    // Pass a fixed title to wt.exe because wt parses `;` in `--title` as a subcommand separator;
    // `shell_inner` sets the sanitized `{name} · 终端` title via OSC 0 once connected.
    // A GUI-subsystem child does not receive ConPTY automatically; `cmd /c start /wait /b`
    // hosts the ConPTY and waits while `remote-control shell` attaches to it.
    // Never inherit the caller's stdio (a viewer window's stdout is piped to the lobby for `@status`).
    let wt = std::process::Command::new("wt.exe")
        .args(["-w", "new", "new-tab", "--title", tr("终端", "Terminal"), "cmd.exe", "/d", "/c", "start", "remote control", "/wait", "/b"])
        .arg(&exe)
        .args(["shell", &id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if wt.is_ok() {
        return Ok(());
    }
    let conhost = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "start", "remote control", "/wait", "/b"])
        .arg(&exe)
        .args(["shell", &id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn();
    if conhost.is_ok() {
        return Ok(());
    }
    std::process::Command::new(&exe)
        .args(["shell", &id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()?;
    Ok(())
}

/// macOS: a Terminal window with `remote-control shell` to `id`.
#[cfg(not(windows))]
pub fn open_window(id: iroh::EndpointId, _name: &str) -> Result<()> {
    use std::process::Stdio;
    let exe = crate::install::live_exe()?;
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let cmd = format!("exec {} shell {}", quote(&exe.to_string_lossy()), quote(&id.to_string()));
    let script = format!(
        "tell application \"Terminal\"\nactivate\ndo script \"{}\"\nend tell",
        cmd.replace('\\', "\\\\").replace('"', "\\\"")
    );
    std::process::Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

fn clean_title(s: &str) -> String {
    s.chars().filter(|&c| !c.is_control() && !('\u{007f}'..='\u{009f}').contains(&c)).collect()
}

/// Ensures an interactive `shell` invocation has a console when launched from a
/// GUI-subsystem parent (e.g. `CREATE_NEW_CONSOLE` without a parent console).
/// Preserves redirected/piped stdio (pipes or files) so non-interactive callers
/// still get the `exec` guidance error instead of a stray console window.
#[cfg(windows)]
fn ensure_console() {
    use windows::Win32::{
        Foundation::GENERIC_READ,
        Foundation::GENERIC_WRITE,
        Storage::FileSystem::{
            CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_DISK, FILE_TYPE_PIPE, GetFileType,
            OPEN_EXISTING,
        },
        System::Console::{
            ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole, CONSOLE_MODE, GetConsoleMode, GetConsoleWindow,
            GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
        },
    };
    use windows::core::w;
    unsafe {
        if !GetConsoleWindow().0.is_null() {
            return;
        }
        // Already attached to a real console (e.g. ConPTY without a visible console HWND).
        if let Ok(hin) = GetStdHandle(STD_INPUT_HANDLE) {
            let mut mode = CONSOLE_MODE(0);
            if GetConsoleMode(hin, &mut mode).is_ok() {
                return;
            }
        }
        // Only treat actual pipes or files as non-interactive redirection; `Stdio::null()`
        // opens `NUL` (`FILE_TYPE_CHAR` without console mode) and must still allocate a console.
        let redirected = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE].into_iter().any(|kind| {
            GetStdHandle(kind).ok().is_some_and(|h| {
                !h.is_invalid()
                    && !h.0.is_null()
                    && matches!(GetFileType(h), FILE_TYPE_PIPE | FILE_TYPE_DISK)
            })
        });
        if redirected {
            return;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            let _ = AllocConsole();
        }
        // If inherited handles pointed to NUL, rebind stdin/stdout/stderr to the new console.
        let need_in = GetStdHandle(STD_INPUT_HANDLE).ok().is_none_or(|h| {
            let mut m = CONSOLE_MODE(0);
            GetConsoleMode(h, &mut m).is_err()
        });
        if need_in
            && let Ok(cin) = CreateFileW(
                w!("CONIN$"),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                Default::default(),
                None,
            )
        {
            let _ = SetStdHandle(STD_INPUT_HANDLE, cin);
        }
        let need_out = GetStdHandle(STD_OUTPUT_HANDLE).ok().is_none_or(|h| {
            let mut m = CONSOLE_MODE(0);
            GetConsoleMode(h, &mut m).is_err()
        });
        if need_out
            && let Ok(cout) = CreateFileW(
                w!("CONOUT$"),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                Default::default(),
                None,
            )
        {
            let _ = SetStdHandle(STD_OUTPUT_HANDLE, cout);
            let _ = SetStdHandle(STD_ERROR_HANDLE, cout);
        }
    }
}

/// Unix: a terminal is there or it is not; `RawConsole::new` says which.
#[cfg(not(windows))]
fn ensure_console() {}

/// `remote-control shell`: PowerShell there, in this console window. A
/// failure stays on screen until a key, since the window closes after.
pub fn shell(device: &str) -> Result<i32> {
    crate::i18n::init_from_key(&net::default_key_path());
    ensure_console();
    let r = shell_inner(device);
    if let Err(e) = &r {
        eprintln!("\r\n{e:#}\r\n{}", tr("按回车关闭", "Press Enter to close"));
        let _ = std::io::stdin().read_line(&mut String::new());
        std::process::exit(255);
    }
    r
}

fn shell_inner(device: &str) -> Result<i32> {
    let rt = runtime()?;
    rt.block_on(async {
        let (id, name) = find(device)?;
        let safe_name = clean_title(&name);
        let raw = RawConsole::new()?;
        let (cols, rows) = raw.size();
        print!("\x1b]0;{safe_name} · {}\x07", tr("终端", "Terminal"));
        if is_en() {
            eprintln!("Connecting to \"{safe_name}\"...\r");
        } else {
            eprintln!("正在连接「{safe_name}」……\r");
        }
        let mut open = Open::basic(What::Shell, String::new(), String::new());
        open.cols = cols;
        open.rows = rows;
        let Session { ep, conn, mut send, mut recv, .. } = connect(id, open).await?;
        let (tx, mut keys) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
        read_keys(raw.input, tx);
        let mut size = (cols, rows);
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(200));
        let mut carry = Vec::new();
        let code = loop {
            tokio::select! {
                k = keys.recv() => match k {
                    Some(k) => write_frame(&mut send, INPUT, &k).await?,
                    None => break 0,
                },
                _ = tick.tick() => {
                    let now = raw.size();
                    if now != size {
                        size = now;
                        write_frame(&mut send, RESIZE, &resize(now.0, now.1)).await?;
                    }
                }
                f = read_frame(&mut recv) => match f {
                    Ok(Some((OUTPUT, b))) => show(&mut carry, &b),
                    Ok(Some((EXIT, b))) => break Fields::new(&b).u32().unwrap_or(0) as i32,
                    Ok(Some(_)) => {}
                    _ => {
                        drop(raw);
                        if is_en() {
                            bail!("Connection to \"{name}\" was lost");
                        } else {
                            bail!("和「{name}」的连接断开了");
                        }
                    }
                }
            }
        };
        drop(raw);
        bye(&conn, &ep).await;
        Ok(code)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_round_trips() {
        let mut o = Open::basic(What::Exec, "dir 你好".into(), r"D:\a".into());
        o.proof = "rcd1x".into();
        o.cols = 80;
        o.rows = 25;
        assert!(!o.has_ext());
        assert_eq!(Open::decode(&o.encode()).unwrap(), o);

        // Extended v2 Open round-trip.
        let mut o2 = o.clone();
        o2.flags = FLAG_SCRIPT_STDIN | FLAG_DETACH | FLAG_ELEVATED;
        o2.shell = term_proc::ShellKind::Wsl;
        o2.timeout_ms = 45_000;
        o2.max_bytes = 123_456_789;
        o2.excludes = vec![".git".into(), "target".into(), "*.log".into()];
        assert!(o2.has_ext());
        assert!(o2.requires_v2());
        assert_eq!(Open::decode(&o2.encode()).unwrap(), o2);

        assert_eq!(remote_side(r"laptop:D:\x"), Some(("laptop", r"D:\x")));
        assert_eq!(remote_side(r"C:\x"), None);
        assert_eq!(dest(Path::new("T"), true, "a/b").unwrap(), Path::new("T").join("a").join("b"));
        assert_eq!(dest(Path::new("T"), false, "a/b").unwrap(), Path::new("T").join("b"));
        assert!(dest(Path::new("T"), true, "a/../x").is_err());
    }

    #[test]
    fn glob_and_exclude_matching() {
        assert!(glob_match("*.log", "app.LOG"));
        assert!(glob_match("foo?bar", "fooXbar"));
        assert!(!glob_match("*.log", "app.txt"));
        let pats = vec![".git".into(), "target".into(), "*.tmp".into(), "dist/cache".into()];
        assert!(matches_exclude("proj/.git", ".git", &pats));
        assert!(matches_exclude("proj/target/debug/a.exe", "a.exe", &pats));
        assert!(matches_exclude("proj/foo.TMP", "foo.TMP", &pats));
        assert!(matches_exclude("proj/dist/cache", "cache", &pats));
        assert!(!matches_exclude("proj/src/main.rs", "main.rs", &pats));
    }

    #[test]
    fn truncate_output_preserves_utf8_boundaries() {
        let s = "你好世界-".repeat(200);
        let (out, truncated) = truncate_output(s.as_bytes(), 120);
        assert!(truncated);
        let text = std::str::from_utf8(&out).expect("valid UTF-8 after truncation");
        assert!(text.contains("[... truncated "));
        assert!(text.starts_with("你好"));
        assert!(text.ends_with("世界-"));

        let (same, trunc2) = truncate_output(b"short", 100);
        assert!(!trunc2);
        assert_eq!(same, b"short");
    }

    #[test]
    fn send_recv_tree_with_exclude_and_max_size() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("rc-cp-test-{}-{nanos}", std::process::id()));
        let src = root.join("src");
        let dst = root.join("dst");
        std::fs::create_dir_all(src.join("keep")).unwrap();
        std::fs::create_dir_all(src.join("target")).unwrap();
        std::fs::write(src.join("keep/a.txt"), b"hello").unwrap();
        std::fs::write(src.join("keep/b.log"), b"ignored").unwrap();
        std::fs::write(src.join("target/big.bin"), vec![0u8; 4096]).unwrap();
        std::fs::create_dir_all(&dst).unwrap();

        let (tx, mut rx) = tokio::sync::mpsc::channel::<Frame>(64);
        let src_c = src.clone();
        let excludes = vec!["target".into(), "*.log".into()];
        let h = std::thread::spawn(move || send_tree_filtered(&src_c, &tx, &excludes, 1024));
        let (files, bytes) = recv_tree_limited(&dst, &mut rx, 1024).unwrap();
        h.join().unwrap().unwrap();
        assert_eq!(files, 1);
        assert_eq!(bytes, 5);
        assert!(dst.join("src/keep/a.txt").is_file());
        assert!(!dst.join("src/keep/b.log").exists());
        assert!(!dst.join("src/target").exists());

        // Exceeding max_bytes fails cleanly.
        let (tx2, _rx2) = tokio::sync::mpsc::channel::<Frame>(64);
        assert!(send_tree_filtered(&src, &tx2, &[], 100).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hex_32_round_trip() {
        let mut raw = [0u8; 32];
        for (i, b) in raw.iter_mut().enumerate() {
            *b = (i * 7 + 3) as u8;
        }
        let h = encode_hex_32(&raw);
        assert_eq!(h.len(), 64);
        assert_eq!(decode_hex_32(&h), Some(raw));
        assert_eq!(decode_hex_32("bad"), None);
    }

    #[test]
    fn skill_state_transitions() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let home = std::env::temp_dir().join(format!("rc-skill-test-{}-{nanos}", std::process::id()));
        let exe_a = Path::new(r"C:\a\remote-control.exe");
        let exe_b = Path::new(r"C:\b\remote-control.exe");

        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(skill_state_in(&home, exe_a), SkillState::NotInstalled);

        let where_msg = install_skill_in(&home, exe_a).unwrap();
        assert_eq!(where_msg, format!(r"~\.claude\skills{}~\.agents\skills", tr(" 和 ", " and ")));
        assert_eq!(skill_state_in(&home, exe_a), SkillState::Installed);
        assert_eq!(skill_state_in(&home, exe_b), SkillState::Outdated);

        // Removing one target leaves it Outdated; uninstalling cleans up the rest.
        std::fs::remove_file(home.join(".claude").join("skills").join("remote-control").join("SKILL.md")).unwrap();
        assert_eq!(skill_state_in(&home, exe_a), SkillState::Outdated);

        uninstall_skill_in(&home).unwrap();
        assert_eq!(skill_state_in(&home, exe_a), SkillState::NotInstalled);
        uninstall_skill_in(&home).unwrap();

        let _ = std::fs::remove_dir_all(&home);
    }

    /// A real shell over the network: `RC_EXE` (this program), `RC_SHELL_ID` (a host that lets this computer in).
    #[test]
    #[ignore]
    fn shell_through_a_pty() {
        use std::io::Read;
        let (exe, id) = (std::env::var("RC_EXE").unwrap(), std::env::var("RC_SHELL_ID").unwrap());
        let (pty, io) = Pty::spawn_with(false, Some(&format!("\"{exe}\" shell {id}")), 100, 30).unwrap();
        let mut output = io.output;
        let reader = std::thread::spawn(move || {
            let mut all = Vec::new();
            let _ = output.read_to_end(&mut all);
            String::from_utf8_lossy(&all).into_owned()
        });
        let mut input = io.input;
        std::thread::sleep(std::time::Duration::from_secs(4));
        input.write_all("Write-Output ('x'+'yz'+'你好'); $Host.UI.RawUI.WindowSize.Width\r".as_bytes()).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        input.write_all(b"exit 4\r").unwrap();
        let code = pty.wait();
        let text = reader.join().unwrap();
        println!("{text}");
        assert!(text.contains("xyz你好"));
        assert!(text.contains("100"));
        assert_eq!(code, 4);
    }
}
