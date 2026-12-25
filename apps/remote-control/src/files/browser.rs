//! A listing is one admitted rc/term/1 OPEN, not a persistent file session.
//! Copies use Get/Put with the existing FILE/DATA/END framing and a separate
//! READY for exclusive publication. Plain CLI copies keep their old semantics.
use super::platform::{self, Dir, Part};
use crate::term::protocol::{self, CHUNK, DATA, DIR, DONE, END, ERROR, FILE, Fields, Open, READY, What};
use anyhow::{Context, Result, bail, ensure};
use iroh::endpoint::{RecvStream, SendStream};
use rc_proto::extensions::BROWSE_READY;
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    time::timeout,
};

const LIMIT: usize = 512;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    name: String,
    directory: bool,
    size: u64,
}

#[derive(Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Listing {
    entries: Vec<Entry>,
    truncated: bool,
}

// No absolute paths, drive names or shell expansion. "~" is the sole
// authority. Desktop, Downloads and Documents are shortcuts under it.
fn resolve(home: &Path, path: &str) -> Result<PathBuf> {
    if path == "~" {
        return Ok(home.to_owned());
    }
    let rel = path.strip_prefix("~/").context("expected a path under ~")?;
    ensure!(!rel.is_empty(), "empty path component");
    platform::resolve(home, rel)
}

fn child(parent: &str, name: &str) -> Result<String> {
    platform::validate(name)?;
    let path = format!("{parent}/{name}");
    resolve(Path::new(""), &path)?;
    Ok(path)
}

impl Listing {
    fn add(&mut self, name: String, directory: bool, size: u64) -> bool {
        if platform::validate(&name).is_err() {
            return true;
        }
        if self.entries.len() == LIMIT {
            self.truncated = true;
            return false;
        }
        self.entries.push(Entry { name, directory, size: if directory { 0 } else { size } });
        true
    }

    #[cfg(any(win_mac_desktop, test))]
    fn decode(bytes: &[u8], parent: &str) -> Result<Self> {
        let list: Self = serde_json::from_slice(bytes)?;
        ensure!(list.entries.len() <= LIMIT, "too many directory entries");
        for entry in &list.entries {
            child(parent, &entry.name)?;
        }
        Ok(list)
    }
}

fn list(home: &Path, path: &str) -> Result<Listing> {
    let dir = Dir::open(&resolve(home, path)?, false)?;
    let mut listing = Listing::default();
    scan(&dir, &mut listing)?;
    listing.entries.retain(|e| child(path, &e.name).is_ok());
    listing.entries.sort_by(|a, b| b.directory.cmp(&a.directory).then(a.name.cmp(&b.name)));
    Ok(listing)
}

// Dir::entries collects an entire directory and isn't built on headless
// hosts. Stop after one extra valid entry, keeping the ancestor guards live.
#[cfg(windows)]
fn scan(dir: &Dir, list: &mut Listing) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    for item in std::fs::read_dir(&dir.path)? {
        let item = item?;
        let (Ok(name), Ok(m)) = (item.file_name().into_string(), item.metadata()) else { continue };
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
            && (m.is_file() || m.is_dir())
            && !list.add(name, m.is_dir(), m.len())
        {
            break;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn cursor_fd(dir: &Dir) -> Result<std::fs::File> {
    use std::{
        ffi::CString,
        fs::File,
        io,
        os::unix::{
            ffi::OsStrExt,
            io::{AsRawFd, FromRawFd},
        },
    };
    // Dir's fd is private. Pin a cursor with the same no-follow walk instead
    // of reopening the validated path with read_dir (rename/symlink race).
    let mut fd = File::open("/")?;
    for component in dir.path.iter().skip(1) {
        let name = CString::new(component.as_bytes())?;
        let next = unsafe {
            libc::openat(
                fd.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_DIRECTORY,
            )
        };
        if next < 0 {
            return Err(io::Error::last_os_error().into());
        }
        fd = unsafe { File::from_raw_fd(next) };
    }
    Ok(fd)
}

#[cfg(unix)]
fn scan(dir: &Dir, list: &mut Listing) -> Result<()> {
    use std::{
        ffi::CStr,
        io,
        os::unix::io::{AsRawFd, IntoRawFd},
    };
    let fd = cursor_fd(dir)?;
    let cursor = unsafe { libc::fdopendir(fd.as_raw_fd()) };
    if cursor.is_null() {
        return Err(io::Error::last_os_error().into());
    }
    let raw = fd.into_raw_fd(); // closed by closedir
    while let Some(item) = unsafe { libc::readdir(cursor).as_ref() } {
        let name = unsafe { CStr::from_ptr(item.d_name.as_ptr()) };
        let Ok(text) = name.to_str() else { continue };
        if matches!(text, "." | "..") {
            continue;
        }
        let mut stat = std::mem::MaybeUninit::uninit();
        if unsafe { libc::fstatat(raw, name.as_ptr(), stat.as_mut_ptr(), libc::AT_SYMLINK_NOFOLLOW) } != 0 {
            continue;
        }
        let stat = unsafe { stat.assume_init() };
        let kind = stat.st_mode & libc::S_IFMT;
        if (kind == libc::S_IFDIR || kind == libc::S_IFREG && stat.st_nlink == 1)
            && !list.add(text.to_owned(), kind == libc::S_IFDIR, stat.st_size as u64)
        {
            break;
        }
    }
    unsafe {
        libc::closedir(cursor);
    }
    Ok(())
}

async fn write(out: &mut (impl AsyncWrite + Unpin), kind: u8, data: &[u8]) -> Result<()> {
    ensure!(data.len() <= 1 << 20, "file frame too large");
    timeout(super::IO_WAIT, protocol::write_frame_io(out, kind, data)).await?
}

async fn next_frame(input: &mut (impl AsyncRead + Unpin)) -> Result<protocol::Frame> {
    let (kind, bytes) =
        timeout(super::IO_WAIT, protocol::read_frame_io(input)).await??.context("file stream closed")?;
    if kind == ERROR {
        bail!("{}", String::from_utf8_lossy(&bytes));
    }
    Ok((kind, bytes))
}

async fn read(input: &mut (impl AsyncRead + Unpin), expected: u8) -> Result<Vec<u8>> {
    let (kind, bytes) = next_frame(input).await?;
    ensure!(kind == expected, "unexpected file frame {kind}");
    Ok(bytes)
}

async fn finish(mut out: SendStream, reply: Result<Vec<u8>>) -> Result<()> {
    match reply {
        Ok(data) => write(&mut out, DONE, &data).await?,
        Err(e) => write(&mut out, ERROR, e.to_string().as_bytes()).await?,
    }
    out.finish()?;
    Ok(())
}

pub(crate) async fn serve(mut out: SendStream, service: bool, path: String) -> Result<()> {
    write(&mut out, READY, BROWSE_READY).await?;
    let result = tokio::task::spawn_blocking(move || {
        crate::term_proc::as_file_user(service, |home| Ok(serde_json::to_vec(&list(home, &path)?)?))
    })
    .await?;
    finish(out, result).await
}

fn file_name(path: &Path) -> Result<&str> {
    let name = path.file_name().and_then(|s| s.to_str()).context("invalid file name")?;
    platform::validate(name)?;
    Ok(name)
}

async fn send_one(out: &mut (impl AsyncWrite + Unpin), path: &Path) -> Result<()> {
    let (mut file, stamp) = Dir::source(path)?;
    let mut header = Vec::new();
    protocol::put_str(&mut header, file_name(path)?);
    header.extend_from_slice(&stamp.len.to_be_bytes());
    write(out, FILE, &header).await?;
    let mut remaining = stamp.len;
    let mut buf = vec![0u8; CHUNK];
    while remaining != 0 {
        let n = remaining.min(CHUNK as u64) as usize;
        file.read_exact(&mut buf[..n])?;
        write(out, DATA, &buf[..n]).await?;
        remaining -= n as u64;
    }
    ensure!(platform::identity(&file)? == stamp, "file changed during transfer");
    write(out, END, &[]).await
}

async fn receive_part(input: &mut (impl AsyncRead + Unpin), path: &Path, size: u64) -> Result<Part> {
    let mut part = Part::create(path, size)?;
    let mut left = size;
    while left != 0 {
        let data = read(input, DATA).await?;
        ensure!(!data.is_empty() && data.len() <= CHUNK && data.len() as u64 <= left, "invalid file data");
        part.file.write_all(&data)?;
        left -= data.len() as u64;
    }
    part.sync(size)?;
    Ok(part)
}

// Reserve a new top-level folder atomically. Never merge a dropped tree into
// an existing directory. Unix paths are relative to a pinned parent.
fn reserve_folder(path: &Path) -> Result<PathBuf> {
    let (parent, name) = Dir::parent(path)?;
    #[cfg(unix)]
    let fd = cursor_fd(&parent)?;
    for i in 0..10000 {
        let candidate = if i == 0 { name.to_owned() } else { format!("{name} ({i})") };
        let dest = parent.path.join(&candidate);
        #[cfg(windows)]
        let result = std::fs::create_dir(&dest);
        #[cfg(unix)]
        let result = {
            use std::os::unix::io::AsRawFd;
            let name = std::ffi::CString::new(candidate)?;
            if unsafe { libc::mkdirat(fd.as_raw_fd(), name.as_ptr(), 0o700) } == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        };
        match result {
            Ok(()) => return Ok(dest),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    bail!("too many folder name collisions")
}

async fn receive_copy(input: &mut (impl AsyncRead + Unpin), path: &Path, allow_folder: bool) -> Result<PathBuf> {
    let (kind, header) = next_frame(input).await?;
    let mut fields = Fields::new(&header);
    let name = file_name(path)?;
    ensure!(fields.str()? == name, "unexpected file name");
    if kind == FILE {
        ensure!(header.len() == 12 + name.len(), "invalid file header");
        let mut part = receive_part(input, path, fields.u64()?).await?;
        ensure!(read(input, END).await?.is_empty(), "invalid file end");
        return part.publish();
    }
    ensure!(allow_folder && kind == DIR && header.len() == 4 + name.len(), "expected a regular file");
    let root = reserve_folder(path)?;
    let prefix = format!("{name}/");
    loop {
        let (kind, header) = next_frame(input).await?;
        if kind == END && header.is_empty() {
            return Ok(root);
        }
        let mut fields = Fields::new(&header);
        let rel = fields.str()?;
        let leaf = rel.strip_prefix(&prefix).context("entry outside dropped folder")?;
        ensure!(!leaf.is_empty() && leaf.split('/').count() <= 64, "invalid folder depth");
        let dest = platform::resolve(&root, leaf)?;
        match kind {
            DIR if header.len() == 4 + rel.len() => {
                Dir::open(&dest, true)?;
            }
            FILE if header.len() == 12 + rel.len() => {
                receive_part(input, &dest, fields.u64()?).await?.publish()?;
            }
            _ => bail!("unexpected folder entry"),
        }
    }
}

#[cfg(any(win_mac_desktop, test))]
async fn send_folder(out: &mut (impl AsyncWrite + Unpin), path: PathBuf) -> Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    let task = tokio::task::spawn_blocking(move || {
        let _guard = Dir::open(&path, false)?;
        protocol::send_tree_filtered(&path, &tx, &[], 0)
    });
    while let Some((kind, bytes)) = rx.recv().await {
        write(out, kind, &bytes).await?;
    }
    task.await??;
    Ok(())
}

pub(crate) async fn serve_copy(mut out: SendStream, mut input: RecvStream, service: bool, open: Open) -> Result<()> {
    write(&mut out, READY, protocol::COPY_READY).await?;
    let rt = tokio::runtime::Handle::current();
    // Impersonation is thread-local. Keep every filesystem call, including
    // partial cleanup, on the same blocking worker until publication.
    let (out, result) = tokio::task::spawn_blocking(move || {
        let result = crate::term_proc::as_file_user(service, |home| {
            let target = resolve(home, &open.text)?;
            ensure!(target != home, "expected a file");
            if open.what == What::Get {
                rt.block_on(send_one(&mut out, &target))?;
                return Ok(vec![]);
            }
            if matches!(open.text.rsplit_once('/'), Some(("~/Desktop" | "~/Downloads", _))) {
                Dir::open(target.parent().context("missing parent")?, true)?;
            }
            let dest = rt.block_on(receive_copy(&mut input, &target, true))?;
            Ok(file_name(&dest)?.as_bytes().to_vec())
        });
        (out, result)
    })
    .await?;
    finish(out, result).await
}

#[cfg(win_mac_desktop)]
pub(crate) use client::{Browser, panel};
#[cfg(win_mac_desktop)]
pub(crate) use remote::upload;

#[cfg(any(win_mac_desktop, test))]
mod remote {
    use super::*;
    use crate::i18n::tr;
    use iroh::EndpointId;
    use tokio::{io::AsyncWriteExt, net::TcpStream};

    // Use the node's existing authenticated loopback proxy. Unlike the CLI
    // fallback this never installs process-wide console/signal handlers, and
    // we can check the complete READY payload, not just its "v2" prefix.
    async fn connect(proxy: &str, peer: EndpointId, what: What, path: &str) -> Result<TcpStream> {
        let (addr, token) = proxy.trim().split_once('\t').context("missing terminal proxy")?;
        let addr: std::net::SocketAddr = addr.parse()?;
        ensure!(addr.ip().is_loopback(), "invalid terminal proxy");
        let token = protocol::decode_hex_32(token).context("invalid terminal proxy token")?;
        let mut open = Open::basic(what, path.to_owned(), String::new());
        let expected = if what == What::FileBrowse {
            BROWSE_READY
        } else {
            open.flags = protocol::FLAG_SAFE_FILE;
            protocol::COPY_READY
        };
        timeout(std::time::Duration::from_secs(90), async {
            let mut stream = TcpStream::connect(addr).await?;
            stream.set_nodelay(true)?;
            stream.write_all(&token).await?;
            stream.write_all(peer.as_bytes()).await?;
            write(&mut stream, protocol::OPEN, &open.encode()).await?;
            loop {
                match protocol::read_frame_io(&mut stream).await? {
                    Some((protocol::WAITING, _)) => continue,
                    Some((READY, data)) if data == expected => return Ok(stream),
                    Some((ERROR, data)) => bail!("{}", String::from_utf8_lossy(&data)),
                    _ => bail!("{}", tr("对端拒绝请求或不支持此版本", "Request refused or peer version unsupported")),
                }
            }
        })
        .await?
    }

    pub(super) async fn query(proxy: &str, peer: EndpointId, dir: &str) -> Result<Listing> {
        let mut stream = connect(proxy, peer, What::FileBrowse, dir).await?;
        Listing::decode(&read(&mut stream, DONE).await?, dir)
    }

    pub(crate) async fn upload(proxy: &str, peer: EndpointId, dir: &str, path: &Path) -> Result<String> {
        let target = child(dir, file_name(path)?)?;
        let meta = path.symlink_metadata()?;
        ensure!(meta.is_file() || meta.is_dir(), "expected a regular file or folder");
        let mut stream = connect(proxy, peer, What::Put, &target).await?;
        if meta.is_dir() {
            send_folder(&mut stream, path.to_owned()).await?;
        } else {
            send_one(&mut stream, path).await?;
        }
        let saved = String::from_utf8(read(&mut stream, DONE).await?)?;
        child(dir, &saved)
    }

    pub(super) async fn download(
        proxy: &str,
        peer: EndpointId,
        dir: &str,
        name: &str,
        local: &Path,
    ) -> Result<PathBuf> {
        let target = child(dir, name)?;
        let mut stream = connect(proxy, peer, What::Get, &target).await?;
        receive_copy(&mut stream, &local.join(name), false).await
    }
}

#[cfg(win_mac_desktop)]
mod client {
    use super::*;
    use crate::i18n::tr;
    use iroh::EndpointId;
    use std::sync::mpsc::{Receiver, TryRecvError};
    use tokio::sync::oneshot;

    enum Action {
        List(String),
        Download(String),
        Upload(Vec<PathBuf>),
    }

    enum Response {
        List(String, Listing),
        Message(String),
    }

    type Picker = Receiver<Result<Vec<PathBuf>>>;
    struct Job {
        result: Receiver<Result<Response>>,
        // Dropping a closed panel wakes the worker and closes its stream.
        _cancel: oneshot::Sender<()>,
    }

    pub(crate) struct Browser {
        pub(crate) peer: EndpointId,
        title: String,
        dir: String,
        listing: Option<Listing>,
        selected: Option<String>,
        message: String,
        job: Option<Job>,
        picker: Option<Picker>,
    }

    impl Browser {
        pub(crate) fn new(peer: EndpointId, name: &str) -> Self {
            Self {
                peer,
                title: format!("{} · {name} ({})", tr("远端目录", "Remote files"), peer.fmt_short()),
                dir: "~".into(),
                listing: None,
                selected: None,
                message: String::new(),
                job: None,
                picker: None,
            }
        }

        fn start(
            &mut self,
            ctx: egui::Context,
            proxy: impl FnOnce() -> Result<String> + Send + 'static,
            action: Action,
        ) {
            let (tx, result) = std::sync::mpsc::channel();
            let (cancel, cancelled) = oneshot::channel();
            let (peer, dir) = (self.peer, self.dir.clone());
            let started = std::thread::Builder::new().name("rcy-browser".into()).spawn(move || {
                let run = || -> Result<Response> {
                    let proxy = proxy()?;
                    let work = async {
                        match action {
                            Action::List(path) => {
                                let list = remote::query(&proxy, peer, &path).await?;
                                Ok(Response::List(path, list))
                            }
                            Action::Download(name) => {
                                let local = platform::default_dir(&crate::term_proc::home(false)?, None, true)?;
                                let saved = remote::download(&proxy, peer, &dir, &name, &local).await?;
                                Ok(Response::Message(format!(
                                    "{} {}",
                                    tr("已下载至", "Downloaded to"),
                                    saved.display()
                                )))
                            }
                            Action::Upload(paths) => {
                                let mut saved = Vec::new();
                                for path in paths {
                                    let name = remote::upload(&proxy, peer, &dir, &path).await.with_context(|| {
                                        format!("{} · {} {}", path.display(), tr("已上传", "Uploaded"), saved.len())
                                    })?;
                                    saved.push(name);
                                }
                                Ok(Response::Message(format!("{} {}", tr("已上传至", "Uploaded to"), saved.join(", "))))
                            }
                        }
                    };
                    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
                        tokio::select! {
                            _ = cancelled => bail!("panel closed"),
                            response = work => response,
                        }
                    })
                };
                let _ = tx.send(run());
                ctx.request_repaint();
            });
            match started {
                Ok(_) => {
                    self.job = Some(Job { result, _cancel: cancel });
                    self.message.clear();
                }
                Err(e) => self.message = e.to_string(),
            }
        }

        fn update(&mut self) -> Option<Action> {
            if let Some(job) = &self.job {
                match job.result.try_recv() {
                    Err(TryRecvError::Empty) => return None,
                    Err(_) => self.message = tr("任务中断", "Task interrupted").into(),
                    Ok(Err(e)) => self.message = format!("{e:#}"),
                    Ok(Ok(Response::Message(text))) => self.message = text,
                    Ok(Ok(Response::List(dir, list))) => {
                        self.dir = dir;
                        self.selected = None;
                        self.listing = Some(list);
                    }
                }
                self.job = None;
            }
            if let Some(picker) = &self.picker {
                let result = picker.try_recv();
                if matches!(result, Err(TryRecvError::Empty)) {
                    return None;
                }
                self.picker = None;
                match result {
                    Ok(Ok(paths)) if !paths.is_empty() => return Some(Action::Upload(paths)),
                    Ok(Err(e)) => self.message = e.to_string(),
                    _ => {}
                }
            }
            (self.listing.is_none() && self.message.is_empty()).then(|| Action::List(self.dir.clone()))
        }
    }

    pub(crate) fn panel(
        ctx: &egui::Context,
        browser: &mut Browser,
        proxy: impl FnOnce() -> Result<String> + Send + 'static,
        pick: fn(&egui::Ui, bool) -> Picker,
    ) -> bool {
        let b = browser;
        let mut open = true;
        let mut action = b.update();
        let busy = b.job.is_some() || b.picker.is_some();
        egui::Window::new(b.title.clone())
            .id(egui::Id::new("rcy-browser"))
            .open(&mut open)
            .collapsible(false)
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (dir, label) in [
                            ("~", tr("主目录", "Home")),
                            ("~/Desktop", tr("桌面", "Desktop")),
                            ("~/Downloads", tr("下载", "Downloads")),
                            ("~/Documents", tr("文档", "Documents")),
                        ] {
                            if ui.selectable_label(b.dir == dir, label).clicked() {
                                action = Some(Action::List(dir.into()));
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let parent = b.dir.rsplit_once('/').map(|(p, _)| p);
                        if ui.add_enabled(parent.is_some(), egui::Button::new(tr("上级", "Up"))).clicked()
                            && let Some(path) = parent
                        {
                            action = Some(Action::List(path.into()));
                        }
                        if ui.button(tr("刷新", "Refresh")).clicked() {
                            action = Some(Action::List(b.dir.clone()));
                        }
                        ui.add(egui::Label::new(&b.dir).truncate()).on_hover_text(&b.dir);
                    });
                    ui.separator();
                    if let Some(list) = &b.listing {
                        if list.entries.is_empty() {
                            ui.weak(tr("空目录", "Empty directory"));
                        }
                        egui::ScrollArea::vertical()
                            .id_salt((&b.peer, &b.dir))
                            .max_height(290.0)
                            .auto_shrink([false, false])
                            .show_rows(ui, 22.0, list.entries.len(), |ui, rows| {
                                for entry in &list.entries[rows] {
                                    ui.horizontal(|ui| {
                                        let label = if entry.directory {
                                            format!("{}/", entry.name)
                                        } else {
                                            entry.name.clone()
                                        };
                                        let selected = b.selected.as_ref() == Some(&entry.name);
                                        let button = egui::Button::selectable(selected, label).truncate();
                                        if ui
                                            .add_sized([(ui.available_width() - 94.0).max(1.0), 22.0], button)
                                            .on_hover_text(&entry.name)
                                            .clicked()
                                        {
                                            if entry.directory {
                                                if let Ok(dir) = child(&b.dir, &entry.name) {
                                                    action = Some(Action::List(dir));
                                                }
                                            } else {
                                                b.selected = Some(entry.name.clone());
                                            }
                                        }
                                        if !entry.directory {
                                            ui.weak(protocol::size_text(entry.size));
                                        }
                                    });
                                }
                            });
                        if list.truncated {
                            ui.weak(tr("仅列出前 512 项", "Showing the first 512 entries"));
                        }
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                b.selected.is_some(),
                                egui::Button::new(tr("下载选中文件", "Download selected")),
                            )
                            .clicked()
                            && let Some(name) = &b.selected
                        {
                            action = Some(Action::Download(name.clone()));
                        }
                        if ui
                            .add_enabled(b.listing.is_some(), egui::Button::new(tr("上传到此目录…", "Upload here…")))
                            .clicked()
                        {
                            b.picker = Some(pick(ui, false));
                        }
                    });
                });
                if busy {
                    ui.spinner();
                } else if !b.message.is_empty() {
                    ui.add(egui::Label::new(&b.message).wrap());
                }
            });
        if open && let Some(action) = action {
            b.start(ctx.clone(), proxy, action);
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Result<Self> {
            let path = std::env::temp_dir().join(format!("rcy-browse-{:032x}", super::super::nonce()?));
            std::fs::create_dir(&path)?;
            #[cfg(unix)]
            let path = path.canonicalize()?;
            Ok(Self(path))
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn loopback_proxy_requires_exact_ready_and_returns_the_published_name() -> Result<()> {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let token = [9; 32];
        let proxy = format!("{}\t{}", listener.local_addr()?, protocol::encode_hex_32(&token));
        let peer = iroh::SecretKey::from_bytes(&[12; 32]).public();
        let source = Temp::new()?;
        let host = Temp::new()?;
        let downloads = Temp::new()?;
        let path = source.0.join("file.txt");
        std::fs::write(&path, b"upload")?;
        std::fs::write(host.0.join("file.txt"), b"keep")?;
        let server = async {
            for (what, ready) in [
                (What::Put, protocol::READY_V2),
                (What::Put, protocol::COPY_READY),
                (What::FileBrowse, BROWSE_READY),
                (What::Get, protocol::COPY_READY),
            ] {
                let (mut stream, _) = listener.accept().await?;
                let mut credentials = [0; 64];
                stream.read_exact(&mut credentials).await?;
                assert_eq!(&credentials[..32], &token);
                assert_eq!(&credentials[32..], peer.as_bytes());
                let open = Open::decode(&read(&mut stream, protocol::OPEN).await?)?;
                assert_eq!(open.what, what);
                write(&mut stream, protocol::WAITING, &[]).await?;
                write(&mut stream, READY, ready).await?;
                if ready == protocol::READY_V2 {
                    assert!(protocol::read_frame_io(&mut stream).await?.is_none());
                    continue;
                }
                let target = resolve(&host.0, &open.text)?;
                match what {
                    What::FileBrowse => {
                        let bytes = serde_json::to_vec(&list(&host.0, &open.text)?)?;
                        write(&mut stream, DONE, &bytes).await?;
                    }
                    What::Put => {
                        assert_eq!(open.flags, protocol::FLAG_SAFE_FILE);
                        let dest = receive_copy(&mut stream, &target, true).await?;
                        write(&mut stream, DONE, file_name(&dest)?.as_bytes()).await?;
                    }
                    What::Get => send_one(&mut stream, &target).await?,
                    _ => unreachable!(),
                }
            }
            Ok::<_, anyhow::Error>(())
        };
        let client = async {
            assert!(remote::upload(&proxy, peer, "~", &path).await.is_err());
            assert_eq!(remote::upload(&proxy, peer, "~", &path).await?, "~/file (1).txt");
            let list = remote::query(&proxy, peer, "~").await?;
            assert_eq!(list.entries.len(), 2);
            let dest = remote::download(&proxy, peer, "~", "file (1).txt", &downloads.0).await?;
            assert_eq!(std::fs::read(dest)?, b"upload");
            assert_eq!(std::fs::read(host.0.join("file.txt"))?, b"keep");
            Ok::<_, anyhow::Error>(())
        };
        timeout(std::time::Duration::from_secs(10), async { tokio::try_join!(server, client) }).await??;
        Ok(())
    }

    #[test]
    fn home_paths_and_single_components_only() -> Result<()> {
        let home = Path::new("home");
        assert_eq!(resolve(home, "~")?, home);
        assert_eq!(resolve(home, "~/Documents/中文")?, home.join("Documents").join("中文"));
        assert_eq!(child("~/Downloads", "report.pdf")?, "~/Downloads/report.pdf");
        for path in [
            "",
            "~user",
            "~/",
            "//server",
            "C:/temp",
            "/tmp",
            "~/../x",
            "~/a/./b",
            "~/a//b",
            r"~/a\b",
            "~/NUL.txt",
            "~/a:stream",
        ] {
            assert!(resolve(home, path).is_err(), "{path:?}");
        }
        for name in ["", ".", "..", "a/b", r"a\b", "CON", "a.rcpart", "a:ads", "a.", "bad\n"] {
            assert!(child("~", name).is_err(), "{name:?}");
        }
        Ok(())
    }

    #[test]
    fn listing_round_trips_and_rejects_untrusted_names_and_overflow() -> Result<()> {
        let root = Temp::new()?;
        std::fs::create_dir(root.0.join("Documents"))?;
        for i in 0..=LIMIT {
            std::fs::write(root.0.join(format!("{i}.txt")), b"x")?;
        }
        let mut listing = list(&root.0, "~")?;
        assert!(listing.truncated);
        assert_eq!(listing.entries.len(), LIMIT);
        let bytes = serde_json::to_vec(&listing)?;
        assert_eq!(Listing::decode(&bytes, "~")?, listing);
        assert!(Listing::decode(&bytes[..bytes.len() - 1], "~").is_err());
        listing.entries.push(Entry { name: "more".into(), directory: false, size: 0 });
        assert!(Listing::decode(&serde_json::to_vec(&listing)?, "~").is_err());
        listing.entries.remove(0);
        listing.entries[0].name = "../escape".into();
        assert!(Listing::decode(&serde_json::to_vec(&listing)?, "~").is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn browsing_skips_links_and_rejects_linked_ancestors() -> Result<()> {
        let root = Temp::new()?;
        let outside = Temp::new()?;
        std::os::unix::fs::symlink(&outside.0, root.0.join("Desktop"))?;
        assert!(list(&root.0, "~")?.entries.is_empty());
        assert!(list(&root.0, "~/Desktop").is_err());
        Ok(())
    }

    #[tokio::test]
    async fn dropped_tree_reserves_a_fresh_directory_and_checks_each_component() -> Result<()> {
        let src = Temp::new()?;
        let dst = Temp::new()?;
        let from = src.0.join("work");
        let to = dst.0.join("work");
        std::fs::create_dir_all(from.join("sub"))?;
        std::fs::write(from.join("sub/file"), b"new")?;
        std::fs::create_dir(&to)?;
        let (mut out, mut input) = tokio::io::duplex(2048);
        let (_, published) = tokio::try_join!(send_folder(&mut out, from), receive_copy(&mut input, &to, true))?;
        assert_eq!(published, dst.0.join("work (1)"));
        assert_eq!(std::fs::read(published.join("sub/file"))?, b"new");
        assert_eq!(std::fs::read_dir(&to)?.count(), 0);
        for entry in ["work", "work/../escape"] {
            let mut head = vec![];
            protocol::put_str(&mut head, entry);
            write(&mut out, DIR, &head).await?;
        }
        assert!(receive_copy(&mut input, &to, true).await.is_err());
        assert!(!dst.0.join("escape").exists());
        Ok(())
    }

    #[tokio::test]
    async fn safe_copy_never_overwrites_or_publishes_partial_data() -> Result<()> {
        let src = Temp::new()?;
        let dst = Temp::new()?;
        let from = src.0.join("文档.md");
        let to = dst.0.join("文档.md");
        let data = vec![42; CHUNK + 1];
        std::fs::write(&from, &data)?;
        std::fs::write(&to, b"old")?;
        let (mut out, mut input) = tokio::io::duplex(2048);
        let (_, published) = tokio::try_join!(send_one(&mut out, &from), receive_copy(&mut input, &to, false))?;
        assert_eq!(published, dst.0.join("文档 (1).md"));
        assert_eq!(std::fs::read(&published)?, data);
        assert_eq!(std::fs::read(&to)?, b"old");
        let mut head = vec![];
        protocol::put_str(&mut head, "文档.md");
        head.extend_from_slice(&10u64.to_be_bytes());
        write(&mut out, FILE, &head).await?;
        write(&mut out, END, &[]).await?;
        assert!(receive_copy(&mut input, &to, false).await.is_err());
        assert_eq!(std::fs::read_dir(&dst.0)?.count(), 2);
        Ok(())
    }
}
