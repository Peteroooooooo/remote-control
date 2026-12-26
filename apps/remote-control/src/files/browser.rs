//! A listing is one admitted rc/term/1 OPEN, not a persistent file session.
//! Copies use Get/Put with the existing FILE/DATA/END framing and a separate
//! READY for exclusive publication. Plain CLI copies keep their old semantics.
use super::platform::{self, Dir, Part};
use crate::i18n::tr;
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
const DROP_V1: &str = "rcy/desktop-drop/1";
const TREE_V1: &str = "rcy/download-tree/1";

/// A desktop approval covers only a no-clobber drop to one of these folders.
/// It never authorizes a command, CLI copy, arbitrary path, listing or read.
pub(crate) fn is_desktop_drop(open: &Open) -> bool {
    open.what == What::Put
        && open.cwd == DROP_V1
        && open.flags == protocol::FLAG_SAFE_FILE
        && matches!(open.text.rsplit_once('/'), Some(("~/Desktop" | "~/Downloads", name)) if platform::validate(name).is_ok())
}

#[derive(Default)]
struct Progress {
    bytes: std::sync::atomic::AtomicU64,
    #[cfg(any(win_mac_desktop, test))]
    total: std::sync::atomic::AtomicU64,
}

impl Progress {
    fn add(&self, bytes: usize) {
        self.bytes.fetch_add(bytes as u64, std::sync::atomic::Ordering::Relaxed);
    }
    #[cfg(any(win_mac_desktop, test))]
    fn plan(&self, bytes: u64) {
        self.total.store(bytes, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    name: String,
    directory: bool,
    size: u64,
    #[serde(default)]
    modified: i64,
}

#[derive(Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Listing {
    entries: Vec<Entry>,
    truncated: bool,
    #[serde(default)]
    extended: bool,
    #[serde(default)]
    drives: Vec<String>,
    #[serde(default)]
    next: Option<Cursor>,
    #[serde(skip)]
    after: Option<Cursor>,
    #[serde(skip)]
    filter: String,
    #[serde(skip)]
    parent: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Cursor {
    directory: bool,
    name: String,
}

#[derive(Serialize, Deserialize)]
enum Request {
    Page { after: Option<Cursor>, filter: String },
    Size(String),
    Mkdir(String),
    Rename { name: String, to: String },
    Delete(String),
}

fn drives() -> Vec<String> {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
        let mask = unsafe { GetLogicalDrives() };
        // No UNC, network shares or DOS device namespaces.
        (0..26)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| format!("{}:/", (b'A' + i) as char))
            .filter(|root| unsafe {
                matches!(
                    GetDriveTypeW(&windows::core::HSTRING::from(root.replace('/', "\\"))),
                    2 | 3 | 5 | 6
                )
            })
            .collect()
    }
    #[cfg(not(windows))]
    Vec::new()
}

// Compare runs of digits without parsing into a bounded integer. A bytewise
// tie-breaker makes cursor order unambiguous on case-sensitive filesystems.
fn natural_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    let (a, b) = (left.to_lowercase(), right.to_lowercase());
    let (mut x, mut y) = (a.as_str(), b.as_str());
    while !x.is_empty() && !y.is_empty() {
        let (l, r) = (x.as_bytes()[0], y.as_bytes()[0]);
        if l.is_ascii_digit() && r.is_ascii_digit() {
            let split = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
            let (xl, xr) = x.split_at(split(x));
            let (yl, yr) = y.split_at(split(y));
            let (n, m) = (xl.trim_start_matches('0'), yl.trim_start_matches('0'));
            let order = n.len().cmp(&m.len()).then(n.cmp(m));
            if !order.is_eq() {
                return order;
            }
            (x, y) = (xr, yr);
        } else {
            let (c, d) = (x.chars().next().unwrap(), y.chars().next().unwrap());
            if c != d {
                return c.cmp(&d);
            }
            (x, y) = (&x[c.len_utf8()..], &y[d.len_utf8()..]);
        }
    }
    x.len().cmp(&y.len()).then_with(|| left.cmp(right))
}

fn before(directory: bool, name: &str, other_dir: bool, other: &str) -> bool {
    directory > other_dir || (directory == other_dir && natural_cmp(name, other).is_lt())
}

// Windows KFM can relocate these shortcuts under OneDrive without leaving
// a link at the original path. Resolve for the signed-in file user only and
// retain the home boundary, including for a manually approved desktop drop.
#[cfg(windows)]
fn known_folder(home: &Path, name: &str) -> Option<PathBuf> {
    use windows::Win32::{
        Foundation::{CloseHandle, ERROR_NO_TOKEN, HANDLE},
        Security::{TOKEN_IMPERSONATE, TOKEN_QUERY},
        System::{
            Com::CoTaskMemFree,
            Threading::{GetCurrentThread, OpenThreadToken},
        },
        UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath},
    };
    let folder = match name {
        "Desktop" => FOLDERID_Desktop,
        "Documents" => FOLDERID_Documents,
        _ => return None,
    };
    unsafe {
        let mut token = HANDLE::default();
        let user = match OpenThreadToken(GetCurrentThread(), TOKEN_QUERY | TOKEN_IMPERSONATE, true, &mut token) {
            Ok(()) => Some(token),
            Err(e) if e.code() == ERROR_NO_TOKEN.to_hresult() => None,
            Err(_) => return None,
        };
        let result = SHGetKnownFolderPath(&folder, KF_FLAG_DONT_VERIFY, user);
        if let Some(token) = user {
            let _ = CloseHandle(token);
        }
        let raw = result.ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0.cast()));
        path.filter(|path| path.starts_with(home) && path != home && home.is_absolute())
    }
}

// Address input is normalized client-side. Protocol paths always use "/"
// and are either home-relative or begin with a complete logical-drive root.
fn drive_path(path: &str) -> bool {
    matches!(path.as_bytes(), [b'A'..=b'Z', b':', b'/', ..])
}

#[cfg(any(win_mac_desktop, test))]
fn address(text: &str) -> Result<String> {
    let mut path = text.replace('\\', "/");
    if path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic() {
        path[..1].make_ascii_uppercase();
    }
    if path.ends_with('/') && !(path.len() == 3 && drive_path(&path)) {
        path.pop();
    }
    validate_path(&path)?;
    Ok(path)
}

fn validate_path(path: &str) -> Result<()> {
    if path == "~" {
        return Ok(());
    }
    let relative = if drive_path(path) {
        &path[3..]
    } else {
        path.strip_prefix("~/")
            .filter(|s| !s.is_empty())
            .context(tr("请输入主目录或盘符路径", "Use a home or drive path"))?
    };
    platform::resolve(Path::new(""), relative)?;
    Ok(())
}

fn resolve(home: &Path, path: &str) -> Result<PathBuf> {
    validate_path(path)?;
    if path == "~" {
        return Ok(home.to_owned());
    }
    if drive_path(path) {
        ensure!(
            drives().iter().any(|root| root == &path[..3]),
            "{}",
            tr("盘符不可用或不受支持", "Drive unavailable or unsupported")
        );
        return platform::resolve(Path::new(&path[..3]), &path[3..]);
    }
    let rel = &path[2..];
    #[cfg(windows)]
    if home.is_absolute() {
        let (name, rest) = rel.split_once('/').unwrap_or((rel, ""));
        if let Some(dir) = known_folder(home, name) {
            platform::resolve(home, rel)?;
            return platform::resolve(&dir, rest);
        }
    }
    platform::resolve(home, rel)
}

fn child(parent: &str, name: &str) -> Result<String> {
    platform::validate(name)?;
    validate_path(parent)?;
    let path = format!("{}/{name}", parent.trim_end_matches('/'));
    validate_path(&path)?;
    Ok(path)
}

impl Listing {
    fn add(&mut self, name: String, directory: bool, size: u64, modified: i64) {
        if platform::validate(&name).is_err()
            || !self.filter.is_empty() && !name.to_lowercase().contains(&self.filter)
            || !self.parent.is_empty() && child(&self.parent, &name).is_err()
            || self
                .after
                .as_ref()
                .is_some_and(|c| !before(c.directory, &c.name, directory, &name))
        {
            return;
        }
        // Retain the globally first 512 entries in bounded memory. Enumerators
        // return arbitrary order, so even the very last directory may win.
        let at = self
            .entries
            .partition_point(|old| before(old.directory, &old.name, directory, &name));
        if self.entries.len() == LIMIT {
            self.truncated = true;
            if at == LIMIT {
                return;
            }
            self.entries.pop();
        }
        self.entries.insert(
            at,
            Entry {
                name,
                directory,
                size: if directory { 0 } else { size },
                modified,
            },
        );
    }

    #[cfg(any(win_mac_desktop, test))]
    fn decode(bytes: &[u8], parent: &str) -> Result<Self> {
        let list: Self = serde_json::from_slice(bytes)?;
        ensure!(list.entries.len() <= LIMIT, "too many directory entries");
        ensure!(
            list.drives.len() <= 26 && list.drives.iter().all(|d| d.len() == 3 && drive_path(d)),
            "{}",
            tr("远端盘符列表无效", "Invalid remote drive list")
        );
        if let Some(next) = &list.next {
            ensure!(
                list.entries
                    .last()
                    .is_some_and(|e| e.directory == next.directory && e.name == next.name),
                "{}",
                tr("远端分页游标无效", "Invalid remote page cursor")
            );
        }
        for entry in &list.entries {
            child(parent, &entry.name)?;
        }
        Ok(list)
    }
}

fn list(home: &Path, path: &str) -> Result<Listing> {
    page(home, path, None, "")
}

fn page(home: &Path, path: &str, after: Option<Cursor>, filter: &str) -> Result<Listing> {
    ensure!(filter.len() <= 1024, "{}", tr("搜索文字过长", "Search too long"));
    let dir = Dir::open(&resolve(home, path)?, false)?;
    let mut listing = Listing {
        parent: path.to_owned(),
        filter: filter.to_lowercase(),
        after,
        extended: true,
        drives: drives(),
        ..Default::default()
    };
    scan(&dir, &mut listing)?;
    // Cursor, search and validation are server-local state, never wire fields.
    listing.after = None;
    listing.parent.clear();
    listing.filter.clear();
    if listing.truncated {
        listing.next = listing.entries.last().map(|e| Cursor {
            directory: e.directory,
            name: e.name.clone(),
        });
    }
    Ok(listing)
}

// Dir::entries collects an entire directory and isn't built on headless
// hosts. Keep the ancestor guards live while scanning into the bounded list.
#[cfg(windows)]
fn scan(dir: &Dir, list: &mut Listing) -> Result<()> {
    for item in std::fs::read_dir(&dir.path)? {
        let item = item?;
        let (Ok(name), Ok(m)) = (item.file_name().into_string(), item.metadata()) else {
            continue;
        };
        if platform::safe_entry(&item.path(), &m)
            && (m.is_dir() || m.is_file() && single_link(&item.path(), &m).unwrap_or(false))
        {
            list.add(
                name,
                m.is_dir(),
                m.len(),
                platform::modified(&m).unwrap_or_default() / 1000,
            );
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
        if kind == libc::S_IFDIR || kind == libc::S_IFREG && stat.st_nlink == 1 {
            list.add(
                text.to_owned(),
                kind == libc::S_IFDIR,
                stat.st_size as u64,
                stat.st_mtime as i64,
            );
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
    let (kind, bytes) = timeout(super::IO_WAIT, protocol::read_frame_io(input))
        .await??
        .context("file stream closed")?;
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

fn browse(home: &Path, path: &str, request: Option<Request>) -> Result<Vec<u8>> {
    let Some(request) = request else {
        return Ok(serde_json::to_vec(&list(home, path)?)?);
    };
    match request {
        Request::Page { after, filter } => {
            if let Some(cursor) = &after {
                child(path, &cursor.name)?;
            }
            return Ok(serde_json::to_vec(&page(home, path, after, &filter)?)?);
        }
        Request::Size(name) => {
            let target = resolve(home, &child(path, &name)?)?;
            return Ok(tree_size(&target)?.to_be_bytes().to_vec());
        }
        Request::Mkdir(name) => {
            let dir = resolve(home, path)?;
            child(path, &name)?;
            reserve_folder(&dir.join(&name), false)?;
        }
        Request::Delete(_) | Request::Rename { .. } => {
            let (name, to) = match &request {
                Request::Delete(name) => (name, None),
                Request::Rename { name, to } => (name, Some(to.as_str())),
                _ => unreachable!(),
            };
            child(path, name)?;
            if let Some(to) = to {
                child(path, to)?;
            }
            let dir = Dir::open(&resolve(home, path)?, false)?;
            dir.change(name, to, home)?;
        }
    }
    Ok(Vec::new())
}

pub(crate) async fn serve(mut out: SendStream, mut input: RecvStream, service: bool, open: Open) -> Result<()> {
    let request = if open.cwd == protocol::BROWSE_V2 {
        write(&mut out, READY, protocol::BROWSE_READY_V2).await?;
        let data = read(&mut input, DATA).await?;
        Some(serde_json::from_slice(&data).context(tr("文件操作请求无效", "Invalid file operation"))?)
    } else {
        write(&mut out, READY, BROWSE_READY).await?;
        None
    };
    let result = tokio::task::spawn_blocking(move || {
        crate::term_proc::as_file_user(service, |home| browse(home, &open.text, request))
    })
    .await?;
    finish(out, result).await
}

fn file_name(path: &Path) -> Result<&str> {
    let name = path.file_name().and_then(|s| s.to_str()).context("invalid file name")?;
    platform::validate(name)?;
    Ok(name)
}

fn single_link(_path: &Path, meta: &std::fs::Metadata) -> Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(meta.is_file() && meta.nlink() == 1)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};
        if !meta.is_file() || !platform::safe_entry(_path, meta) {
            return Ok(false);
        }
        let handle = std::fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(_path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe {
            GetFileInformationByHandle(HANDLE(handle.as_raw_handle()), &mut info)?;
        }
        Ok(info.nNumberOfLinks == 1 && platform::safe_handle(&handle, info.dwFileAttributes)?)
    }
}

async fn send_one(out: &mut (impl AsyncWrite + Unpin), path: &Path) -> Result<()> {
    send_file(out, path, file_name(path)?, &Progress::default()).await?;
    write(out, END, &[]).await
}

async fn send_file(out: &mut (impl AsyncWrite + Unpin), path: &Path, rel: &str, progress: &Progress) -> Result<()> {
    let (mut file, stamp) = Dir::source(path)?;
    let mut header = Vec::new();
    protocol::put_str(&mut header, rel);
    header.extend_from_slice(&stamp.len.to_be_bytes());
    write(out, FILE, &header).await?;
    let mut remaining = stamp.len;
    let mut buf = vec![0u8; CHUNK];
    while remaining != 0 {
        let n = remaining.min(CHUNK as u64) as usize;
        file.read_exact(&mut buf[..n])?;
        write(out, DATA, &buf[..n]).await?;
        remaining -= n as u64;
        progress.add(n);
    }
    ensure!(platform::identity(&file)? == stamp, "file changed during transfer");
    Ok(())
}

async fn receive_part(
    input: &mut (impl AsyncRead + Unpin),
    path: &Path,
    size: u64,
    progress: &Progress,
) -> Result<Part> {
    let mut part = Part::create(path, size)?;
    let mut left = size;
    while left != 0 {
        let data = read(input, DATA).await?;
        ensure!(
            !data.is_empty() && data.len() <= CHUNK && data.len() as u64 <= left,
            "invalid file data"
        );
        part.file.write_all(&data)?;
        progress.add(data.len());
        left -= data.len() as u64;
    }
    part.sync(size)?;
    Ok(part)
}

// Reserve a new top-level folder atomically. Never merge a dropped tree into
// an existing directory. Unix paths are relative to a pinned parent.
fn reserve_folder(path: &Path, numbered: bool) -> Result<PathBuf> {
    let (parent, name) = Dir::parent(path)?;
    #[cfg(unix)]
    let fd = cursor_fd(&parent)?;
    for i in 0..10000 {
        let candidate = if i == 0 {
            name.to_owned()
        } else {
            format!("{name} ({i})")
        };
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
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && numbered => continue,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => bail!(
                "{}",
                tr(
                    "同名文件或文件夹已存在",
                    "A file or folder with this name already exists"
                )
            ),
            Err(e) => return Err(e.into()),
        }
    }
    bail!("too many folder name collisions")
}

async fn receive_copy(input: &mut (impl AsyncRead + Unpin), path: &Path, allow_folder: bool) -> Result<PathBuf> {
    receive_with_progress(input, path, allow_folder, &Progress::default()).await
}

async fn receive_with_progress(
    input: &mut (impl AsyncRead + Unpin),
    path: &Path,
    allow_folder: bool,
    progress: &Progress,
) -> Result<PathBuf> {
    let (kind, header) = next_frame(input).await?;
    let mut fields = Fields::new(&header);
    let name = file_name(path)?;
    ensure!(fields.str()? == name, "unexpected file name");
    if kind == FILE {
        ensure!(header.len() == 12 + name.len(), "invalid file header");
        let mut part = receive_part(input, path, fields.u64()?, progress).await?;
        ensure!(read(input, END).await?.is_empty(), "invalid file end");
        return part.publish();
    }
    ensure!(
        allow_folder && kind == DIR && header.len() == 4 + name.len(),
        "expected a regular file"
    );
    let root = reserve_folder(path, true)?;
    let prefix = format!("{name}/");
    loop {
        let (kind, header) = next_frame(input).await?;
        if kind == END && header.is_empty() {
            return Ok(root);
        }
        let mut fields = Fields::new(&header);
        let rel = fields.str()?;
        let leaf = rel.strip_prefix(&prefix).context("entry outside dropped folder")?;
        ensure!(
            !leaf.is_empty() && leaf.split('/').count() <= 64,
            "invalid folder depth"
        );
        let dest = platform::resolve(&root, leaf)?;
        match kind {
            DIR if header.len() == 4 + rel.len() => {
                Dir::open(&dest, true)?;
            }
            FILE if header.len() == 12 + rel.len() => {
                receive_part(input, &dest, fields.u64()?, progress).await?.publish()?;
            }
            _ => bail!("unexpected folder entry"),
        }
    }
}

#[cfg(test)]
async fn send_folder(out: &mut (impl AsyncWrite + Unpin), path: PathBuf) -> Result<()> {
    send_tree(out, &path, &Progress::default()).await
}

// Metadata preflight skips exactly the same links and unsupported names as
// the actual transfer. Do not hydrate cloud file contents while counting.
fn tree_size(root: &Path) -> Result<u64> {
    fn count(path: &Path, depth: usize) -> Result<u64> {
        ensure!(depth <= 64, "{}", tr("目录层级过深", "Folder too deep"));
        let meta = path.symlink_metadata()?;
        #[cfg(windows)]
        if depth > 0 && !platform::safe_entry(path, &meta) {
            return Ok(0);
        }
        if !meta.is_dir() {
            return Ok(if single_link(path, &meta)? { meta.len() } else { 0 });
        }
        let _guard = Dir::open(path, false)?;
        let mut total = 0u64;
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            let path = entry.path();
            if file_name(&path).is_ok() {
                total = total.saturating_add(count(&path, depth + 1)?);
            }
        }
        Ok(total)
    }
    let _parent = Dir::parent(root)?;
    count(root, 0)
}

async fn send_tree(out: &mut (impl AsyncWrite + Unpin), path: &Path, progress: &Progress) -> Result<()> {
    // Called inside as_file_user for downloads. Do not move impersonated
    // filesystem operations to a different OS thread.
    let mut stack = vec![(path.to_owned(), file_name(path)?.to_string(), 0)];
    while let Some((current, rel, depth)) = stack.pop() {
        ensure!(depth <= 64, "folder too deep");
        let metadata = current.symlink_metadata()?;
        #[cfg(windows)]
        if depth > 0 && !platform::safe_entry(&current, &metadata) {
            continue;
        }
        if metadata.is_dir() {
            let _guard = Dir::open(&current, false)?;
            let mut header = Vec::new();
            protocol::put_str(&mut header, &rel);
            write(out, DIR, &header).await?;
            for (index, entry) in std::fs::read_dir(&current)?.enumerate() {
                if index % 256 == 0 {
                    tokio::task::yield_now().await;
                }
                let entry = entry?;
                let path = entry.path();
                let Ok(name) = file_name(&path) else { continue };
                let ty = entry.file_type()?;
                if !(ty.is_dir() || ty.is_file()) {
                    continue;
                }
                let next = format!("{rel}/{name}");
                stack.push((path, next, depth + 1));
            }
        } else if single_link(&current, &metadata)? {
            send_file(out, &current, &rel, progress).await?;
        }
    }
    write(out, END, &[]).await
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
                if open.cwd == TREE_V1 && target.symlink_metadata()?.is_dir() {
                    rt.block_on(send_tree(&mut out, &target, &Progress::default()))?;
                } else {
                    rt.block_on(send_one(&mut out, &target))?;
                }
                return Ok(vec![]);
            }
            if matches!(open.text.rsplit_once('/'), Some(("~/Desktop" | "~/Downloads", _))) {
                Dir::open(target.parent().context("missing parent")?, true)?;
            }
            let dest = rt.block_on(receive_copy(&mut input, &target, true))?;
            if is_desktop_drop(&open) {
                return Ok(dest.to_str().context("non-Unicode destination")?.as_bytes().to_vec());
            }
            Ok(file_name(&dest)?.as_bytes().to_vec())
        });
        (out, result)
    })
    .await?;
    finish(out, result).await
}

#[cfg(any(win_mac_desktop, test))]
pub(crate) fn native_path(path: &str) -> bool {
    let drive = matches!(path.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\', ..]);
    (path.starts_with('/') || drive)
        && !path.chars().any(char::is_control)
        && path.split(['/', '\\']).all(|segment| !matches!(segment, "." | ".."))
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
    async fn connect(proxy: &str, peer: EndpointId, what: What, path: &str, capability: &str) -> Result<TcpStream> {
        let (addr, token) = proxy.trim().split_once('\t').context("missing terminal proxy")?;
        let addr: std::net::SocketAddr = addr.parse()?;
        ensure!(addr.ip().is_loopback(), "invalid terminal proxy");
        let token = protocol::decode_hex_32(token).context("invalid terminal proxy token")?;
        let mut open = Open::basic(what, path.to_owned(), capability.into());
        let expected = if what == What::FileBrowse {
            if capability == protocol::BROWSE_V2 {
                protocol::BROWSE_READY_V2
            } else {
                BROWSE_READY
            }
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
                    _ => bail!(
                        "{}",
                        tr(
                            "对端拒绝请求或不支持此版本",
                            "Request refused or peer version unsupported"
                        )
                    ),
                }
            }
        })
        .await?
    }

    pub(super) async fn query(proxy: &str, peer: EndpointId, dir: &str) -> Result<Listing> {
        let mut stream = connect(proxy, peer, What::FileBrowse, dir, "").await?;
        Listing::decode(&read(&mut stream, DONE).await?, dir)
    }

    #[cfg(any(win_mac_desktop, test))]
    pub(super) async fn request(proxy: &str, peer: EndpointId, dir: &str, action: Request) -> Result<Vec<u8>> {
        let mut stream = connect(proxy, peer, What::FileBrowse, dir, protocol::BROWSE_V2).await?;
        write(&mut stream, DATA, &serde_json::to_vec(&action)?).await?;
        read(&mut stream, DONE).await
    }

    pub(crate) async fn upload(proxy: &str, peer: EndpointId, dir: &str, path: &Path) -> Result<String> {
        upload_progress(proxy, peer, dir, path, true, &Progress::default()).await
    }

    pub(super) async fn upload_progress(
        proxy: &str,
        peer: EndpointId,
        dir: &str,
        path: &Path,
        drop: bool,
        progress: &Progress,
    ) -> Result<String> {
        let target = child(dir, file_name(path)?)?;
        let meta = path.symlink_metadata()?;
        ensure!(meta.is_file() || meta.is_dir(), "expected a regular file or folder");
        let capability = if drop { DROP_V1 } else { "" };
        let mut stream = connect(proxy, peer, What::Put, &target, capability).await?;
        if meta.is_dir() {
            send_tree(&mut stream, path, progress).await?;
        } else {
            send_file(&mut stream, path, file_name(path)?, progress).await?;
            write(&mut stream, END, &[]).await?;
        }
        let saved = String::from_utf8(read(&mut stream, DONE).await?)?;
        if drop && native_path(&saved) {
            return Ok(saved);
        }
        child(dir, &saved)
    }

    /// Re-list the actual directory, including server-side collision renames
    /// and completed entries of a partially successful batch.
    pub(super) async fn upload_batch(
        proxy: &str,
        peer: EndpointId,
        dir: &str,
        paths: &[PathBuf],
        progress: &Progress,
    ) -> (String, Result<Listing>) {
        let mut saved = Vec::new();
        let message = 'upload: {
            let mut total = 0u64;
            for path in paths {
                match tree_size(path) {
                    Ok(size) => total = total.saturating_add(size),
                    Err(e) => break 'upload format!("{} · {e:#}", path.display()),
                }
                tokio::task::yield_now().await;
            }
            progress.plan(total);
            for path in paths {
                match upload_progress(proxy, peer, dir, path, false, progress).await {
                    Ok(name) => saved.push(name),
                    Err(e) => {
                        break 'upload format!(
                            "{} · {e:#} · {} {}",
                            path.display(),
                            tr("已上传", "Uploaded"),
                            saved.len()
                        );
                    }
                }
            }
            format!("{} {}", tr("已上传至", "Uploaded to"), saved.join(", "))
        };
        (message, query(proxy, peer, dir).await)
    }

    #[cfg(win_mac_desktop)]
    pub(super) async fn mkdir(proxy: &str, peer: EndpointId, dir: &str, name: &str) -> Result<String> {
        let target = child(dir, name)?;
        // An empty tree uses the existing exclusive folder publication.
        let mut stream = connect(proxy, peer, What::Put, &target, "").await?;
        let mut header = Vec::new();
        protocol::put_str(&mut header, name);
        write(&mut stream, DIR, &header).await?;
        write(&mut stream, END, &[]).await?;
        let saved = String::from_utf8(read(&mut stream, DONE).await?)?;
        ensure!(
            name == saved,
            "{} · {saved}",
            tr(
                "同名项已存在，旧版主机已另建文件夹",
                "Name already exists. The older host created a separate folder"
            )
        );
        child(dir, &saved)
    }

    #[cfg(test)]
    pub(super) async fn download(
        proxy: &str,
        peer: EndpointId,
        dir: &str,
        name: &str,
        local: &Path,
    ) -> Result<PathBuf> {
        download_progress(proxy, peer, dir, name, local, false, &Progress::default()).await
    }

    pub(super) async fn download_progress(
        proxy: &str,
        peer: EndpointId,
        dir: &str,
        name: &str,
        local: &Path,
        folder: bool,
        progress: &Progress,
    ) -> Result<PathBuf> {
        let target = child(dir, name)?;
        let mut stream = connect(proxy, peer, What::Get, &target, if folder { TREE_V1 } else { "" }).await?;
        receive_with_progress(&mut stream, &local.join(name), folder, progress).await
    }
}

#[cfg(win_mac_desktop)]
mod client {
    use super::*;
    use crate::i18n::tr;
    use iroh::EndpointId;
    use std::sync::{
        Arc,
        atomic::Ordering::Relaxed,
        mpsc::{Receiver, TryRecvError},
    };
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use tokio::sync::oneshot;

    enum Action {
        List(String),
        Page(Option<Cursor>, String),
        Download(Vec<Entry>),
        Change(Request),
        Upload(Vec<PathBuf>),
    }

    enum Response {
        List(String, Listing),
        Page(Listing, Option<String>),
        Message(String),
        Uploaded(String, Result<Listing>),
    }

    type Picker = Receiver<Result<Vec<PathBuf>>>;
    struct Job {
        result: Receiver<Result<Response>>,
        progress: Arc<Progress>,
        // Dropping a closed panel wakes the worker and closes its stream.
        _cancel: oneshot::Sender<()>,
    }

    #[derive(Copy, Clone, PartialEq)]
    enum Column {
        Name,
        Size,
        Modified,
    }

    fn age(modified: i64) -> String {
        if modified <= 0 {
            return "–".into();
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let secs = now.saturating_sub(modified as u64);
        match secs {
            0..60 => tr("刚刚", "Now").into(),
            60..3600 => format!("{} {}", secs / 60, tr("分钟前", "min ago")),
            3600..86400 => format!("{} {}", secs / 3600, tr("小时前", "h ago")),
            _ => format!("{} {}", secs / 86400, tr("天前", "days ago")),
        }
    }

    pub(crate) struct Browser {
        pub(crate) peer: EndpointId,
        title: String,
        key: PathBuf,
        dir: String,
        address: String,
        folder: Option<String>,
        sort: Column,
        reverse: bool,
        listing: Option<Listing>,
        selected: std::collections::BTreeSet<String>,
        filter: String,
        search: String,
        confirm: Option<Request>,
        message: String,
        job: Option<Job>,
        picker: Option<Picker>,
    }

    impl Browser {
        pub(crate) fn new(peer: EndpointId, name: &str, key: &Path) -> Self {
            Self {
                peer,
                title: format!("{} · {name} ({})", tr("远端目录", "Remote files"), peer.fmt_short()),
                key: key.to_owned(),
                dir: "~".into(),
                address: "~".into(),
                folder: None,
                sort: Column::Name,
                reverse: false,
                listing: None,
                selected: Default::default(),
                filter: String::new(),
                search: String::new(),
                confirm: None,
                message: String::new(),
                job: None,
                picker: None,
            }
        }

        fn sort(&mut self) {
            if let Some(list) = &mut self.listing {
                list.entries.sort_unstable_by(|a, b| {
                    let order = match self.sort {
                        Column::Name => std::cmp::Ordering::Equal,
                        Column::Size => a.size.cmp(&b.size),
                        Column::Modified => a.modified.cmp(&b.modified),
                    }
                    .then_with(|| natural_cmp(&a.name, &b.name));
                    b.directory
                        .cmp(&a.directory)
                        .then(if self.reverse { order.reverse() } else { order })
                });
            }
        }

        fn start(
            &mut self,
            ctx: egui::Context,
            proxy: impl FnOnce() -> Result<String> + Send + 'static,
            action: Action,
        ) {
            self.confirm = None;
            self.folder = None;
            let extended = self.listing.as_ref().is_some_and(|l| l.extended);
            let (tx, result) = std::sync::mpsc::channel();
            let (cancel, cancelled) = oneshot::channel();
            let (peer, dir, key) = (self.peer, self.dir.clone(), self.key.clone());
            let progress = Arc::new(Progress::default());
            let updates = progress.clone();
            let started = std::thread::Builder::new().name("rcy-browser".into()).spawn(move || {
                let run = || -> Result<Response> {
                    let proxy = proxy()?;
                    let work = async {
                        match action {
                            Action::List(path) => {
                                let path = address(&path)?;
                                ensure!(
                                    !drive_path(&path) || extended,
                                    "{}",
                                    tr("对端版本不支持盘符切换", "Peer version does not support drives")
                                );
                                let list = remote::query(&proxy, peer, &path).await?;
                                Ok(Response::List(path, list))
                            }
                            Action::Page(after, filter) => {
                                let request = Request::Page {
                                    after: after.clone(),
                                    filter: filter.clone(),
                                };
                                let data = remote::request(&proxy, peer, &dir, request).await?;
                                let page = Listing::decode(&data, &dir)?;
                                if let Some(cursor) = after {
                                    ensure!(
                                        page.entries.iter().all(|e| before(
                                            cursor.directory,
                                            &cursor.name,
                                            e.directory,
                                            &e.name
                                        )),
                                        "{}",
                                        tr("远端分页游标无效", "Invalid remote page cursor")
                                    );
                                    Ok(Response::Page(page, None))
                                } else {
                                    Ok(Response::Page(page, Some(filter)))
                                }
                            }
                            Action::Download(items) => {
                                let settings =
                                    crate::store::Settings::load_read_only(&crate::store::settings_path(&key))?;
                                let local = platform::default_dir(
                                    &crate::term_proc::home(false)?,
                                    settings.file_save_dir.as_deref(),
                                    true,
                                )?;
                                if extended || !items.iter().any(|e| e.directory) {
                                    let mut total = 0u64;
                                    for entry in &items {
                                        let size = if entry.directory {
                                            let data =
                                                remote::request(&proxy, peer, &dir, Request::Size(entry.name.clone()))
                                                    .await?;
                                            u64::from_be_bytes(data.as_slice().try_into()?)
                                        } else {
                                            entry.size
                                        };
                                        total = total.saturating_add(size);
                                    }
                                    updates.plan(total);
                                }
                                let mut saved = Vec::new();
                                for entry in &items {
                                    let dest = remote::download_progress(
                                        &proxy,
                                        peer,
                                        &dir,
                                        &entry.name,
                                        &local,
                                        entry.directory,
                                        &updates,
                                    )
                                    .await?;
                                    saved.push(dest.display().to_string());
                                }
                                Ok(Response::Message(format!(
                                    "{} {}",
                                    tr("已下载至", "Downloaded to"),
                                    saved.join(", ")
                                )))
                            }
                            Action::Upload(paths) => {
                                let (message, list) = remote::upload_batch(&proxy, peer, &dir, &paths, &updates).await;
                                Ok(Response::Uploaded(message, list))
                            }
                            Action::Change(change) => {
                                let message = match &change {
                                    Request::Mkdir(name) => format!("{} {name}", tr("已创建", "Created")),
                                    Request::Delete(name) => format!("{} {name}", tr("已删除", "Deleted")),
                                    Request::Rename { name, to } => {
                                        format!("{} {name} → {to}", tr("已重命名", "Renamed"))
                                    }
                                    _ => unreachable!(),
                                };
                                if extended {
                                    let reply = remote::request(&proxy, peer, &dir, change).await?;
                                    ensure!(
                                        reply.is_empty(),
                                        "{}",
                                        tr("文件操作响应无效", "Invalid operation response")
                                    );
                                } else if let Request::Mkdir(name) = change {
                                    remote::mkdir(&proxy, peer, &dir, &name).await?;
                                } else {
                                    bail!("{}", tr("对端版本不支持", "Peer version unsupported"));
                                }
                                Ok(Response::Uploaded(message, remote::query(&proxy, peer, &dir).await))
                            }
                        }
                    };
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?
                        .block_on(async {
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
                    self.job = Some(Job {
                        result,
                        progress,
                        _cancel: cancel,
                    });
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
                        self.address.clone_from(&dir);
                        self.filter.clear();
                        self.search.clear();
                        self.dir = dir;
                        self.selected.clear();
                        self.listing = Some(list);
                        self.sort();
                    }
                    Ok(Ok(Response::Page(page, search))) => {
                        if let Some(filter) = search {
                            self.selected.clear();
                            self.search = filter;
                            self.listing = Some(page);
                            self.sort();
                        } else if let Some(list) = &mut self.listing {
                            list.entries.extend(page.entries);
                            list.next = page.next;
                            list.truncated = page.truncated;
                            self.sort();
                        }
                    }
                    Ok(Ok(Response::Uploaded(message, list))) => {
                        self.message = message;
                        match list {
                            Ok(list) => {
                                self.listing = Some(list);
                                self.search.clear();
                                self.filter.clear();
                                self.selected.clear();
                                self.sort();
                            }
                            Err(e) => self
                                .message
                                .push_str(&format!(" · {} {e:#}", tr("刷新失败", "Refresh failed"))),
                        }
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
        take_drop: fn(&egui::Ui, egui::Rect) -> Vec<PathBuf>,
    ) -> bool {
        let b = browser;
        let mut open = true;
        let mut action = b.update();
        let busy = b.job.is_some() || b.picker.is_some();
        egui::Window::new(b.title.clone())
            .id(egui::Id::new("rcy-browser"))
            .open(&mut open)
            .collapsible(false)
            .default_width(550.0)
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
                        if let Some(list) = &b.listing {
                            for root in &list.drives {
                                if ui.selectable_label(b.dir == *root, root.replace('/', "\\")).clicked() {
                                    action = Some(Action::List(root.clone()));
                                }
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let parent = b.dir.trim_end_matches('/').rsplit_once('/').map(|(p, _)| {
                            if p.ends_with(':') {
                                format!("{p}/")
                            } else {
                                p.to_owned()
                            }
                        });
                        if ui
                            .add_enabled(parent.is_some(), egui::Button::new(tr("上级", "Up")))
                            .clicked()
                            && let Some(path) = parent
                        {
                            action = Some(Action::List(path.into()));
                        }
                        if ui.button(tr("刷新", "Refresh")).clicked() {
                            action = Some(Action::List(b.dir.clone()));
                        }
                        let address = ui.add(
                            egui::TextEdit::singleline(&mut b.address)
                                .desired_width((ui.available_width() - 70.0).max(90.0)),
                        );
                        if ui.button(tr("转到", "Go")).clicked()
                            || address.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            action = Some(Action::List(b.address.clone()));
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let mut path = String::new();
                        for part in b.dir.trim_end_matches('/').split('/') {
                            if !path.is_empty() {
                                ui.weak("/");
                                path.push('/');
                            }
                            path.push_str(part);
                            if ui.link(part).clicked() {
                                action = Some(Action::List(if part.ends_with(':') {
                                    format!("{path}/")
                                } else {
                                    path.clone()
                                }));
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let filter = ui.add(
                            egui::TextEdit::singleline(&mut b.filter)
                                .hint_text(tr("按名称过滤已加载的项目", "Filter loaded items by name")),
                        );
                        if filter.changed() {
                            b.selected.clear();
                            b.confirm = None;
                        }
                        if b.listing.as_ref().is_some_and(|l| l.extended)
                            && (ui.button(tr("搜索整个目录", "Search whole folder")).clicked()
                                || filter.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            action = Some(Action::Page(None, b.filter.clone()));
                        }
                        if !b.search.is_empty() && ui.button(format!("× {}", b.search)).clicked() {
                            action = Some(Action::List(b.dir.clone()));
                        }
                    });
                    ui.horizontal(|ui| {
                        for (col, label) in [
                            (Column::Name, tr("名称", "Name")),
                            (Column::Size, tr("大小", "Size")),
                            (Column::Modified, tr("修改时间", "Modified")),
                        ] {
                            let suffix = if col != b.sort {
                                ""
                            } else if b.reverse {
                                " ↓"
                            } else {
                                " ↑"
                            };
                            if ui.selectable_label(b.sort == col, format!("{label}{suffix}")).clicked() {
                                b.reverse = if col == b.sort { !b.reverse } else { col != Column::Name };
                                b.sort = col;
                                b.sort();
                            }
                        }
                    });
                    ui.separator();
                    if let Some(list) = &b.listing {
                        let filter = b.filter.to_lowercase();
                        let rows: Vec<_> = list
                            .entries
                            .iter()
                            .filter(|e| filter.is_empty() || e.name.to_lowercase().contains(&filter))
                            .collect();
                        if rows.is_empty() {
                            ui.weak(if filter.is_empty() {
                                tr("空目录", "Empty directory")
                            } else {
                                tr("没有匹配项", "No matches")
                            });
                        }
                        egui::ScrollArea::vertical()
                            .id_salt((&b.peer, &b.dir))
                            .max_height(290.0)
                            .auto_shrink([false, false])
                            .show_rows(ui, 22.0, rows.len(), |ui, range| {
                                for entry in &rows[range] {
                                    ui.horizontal(|ui| {
                                        let label = if entry.directory {
                                            format!("{}/", entry.name)
                                        } else {
                                            entry.name.clone()
                                        };
                                        let selected = b.selected.contains(&entry.name);
                                        let button = egui::Button::selectable(selected, label).truncate();
                                        let response = ui
                                            .add_sized([(ui.available_width() - 208.0).max(1.0), 22.0], button)
                                            .on_hover_text(&entry.name);
                                        if response.clicked() {
                                            b.confirm = None;
                                            let multi = ui.input(|i| i.modifiers.command);
                                            if !multi {
                                                b.selected.clear();
                                            }
                                            if multi && selected {
                                                b.selected.remove(&entry.name);
                                            } else {
                                                b.selected.insert(entry.name.clone());
                                            }
                                        }
                                        if entry.directory {
                                            if (ui.link(tr("打开", "Open")).clicked() || response.double_clicked())
                                                && let Ok(dir) = child(&b.dir, &entry.name)
                                            {
                                                action = Some(Action::List(dir));
                                            }
                                        } else {
                                            ui.weak(protocol::size_text(entry.size));
                                        }
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.weak(age(entry.modified));
                                        });
                                    });
                                }
                            });
                        if list.truncated {
                            if let Some(cursor) = &list.next {
                                if ui.button(tr("加载更多", "Load more")).clicked() {
                                    action = Some(Action::Page(Some(cursor.clone()), b.search.clone()));
                                }
                            } else {
                                ui.weak(tr(
                                    "旧版对端仅列出前 512 项",
                                    "Older peer only lists the first 512 entries",
                                ));
                            }
                        }
                    }
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                !b.selected.is_empty(),
                                egui::Button::new(tr("下载选中项", "Download selected")),
                            )
                            .clicked()
                            && let Some(list) = &b.listing
                        {
                            action = Some(Action::Download(
                                list.entries
                                    .iter()
                                    .filter(|e| b.selected.contains(&e.name))
                                    .cloned()
                                    .collect(),
                            ));
                        }
                        if b.selected.len() == 1
                            && let Some(name) = b.selected.first()
                        {
                            if b.listing.as_ref().is_some_and(|l| l.extended) {
                                if ui.button(tr("重命名…", "Rename…")).clicked() {
                                    b.folder = None;
                                    b.confirm = Some(Request::Rename {
                                        name: name.clone(),
                                        to: name.clone(),
                                    });
                                }
                                if ui.button(tr("删除…", "Delete…")).clicked() {
                                    b.folder = None;
                                    b.confirm = Some(Request::Delete(name.clone()));
                                }
                            } else {
                                ui.weak(tr(
                                    "对端版本不支持删除或重命名",
                                    "Peer version does not support delete or rename",
                                ));
                            }
                        }
                        for (folder, title) in [
                            (false, tr("上传文件…", "Upload files…")),
                            (true, tr("上传文件夹…", "Upload folder…")),
                        ] {
                            if ui.add_enabled(b.listing.is_some(), egui::Button::new(title)).clicked() {
                                b.picker = Some(pick(ui, folder));
                            }
                        }
                        if ui
                            .add_enabled(b.listing.is_some(), egui::Button::new(tr("新建文件夹", "New folder")))
                            .clicked()
                        {
                            b.confirm = None;
                            b.folder = Some(String::new());
                        }
                    });
                    if let Some(request) = &mut b.confirm {
                        let mut ready = false;
                        let mut cancel = false;
                        ui.group(|ui| {
                            match request {
                                Request::Rename { name, to } => {
                                    ui.label(format!("{} {name}", tr("重命名", "Rename")));
                                    ui.text_edit_singleline(to);
                                    ready = ui
                                        .add_enabled(
                                            name != to && platform::validate(to).is_ok(),
                                            egui::Button::new(tr("确认重命名", "Confirm rename")),
                                        )
                                        .clicked();
                                }
                                Request::Delete(name) => {
                                    ui.label(format!(
                                        "{} {name}",
                                        tr(
                                            "永久删除此文件或空文件夹？此操作无法撤销。",
                                            "Permanently delete this file or empty folder? This cannot be undone."
                                        )
                                    ));
                                    ready = ui.button(tr("确认永久删除", "Confirm permanent deletion")).clicked();
                                }
                                _ => unreachable!(),
                            }
                            cancel = ui.button(tr("取消", "Cancel")).clicked();
                        });
                        if ready {
                            action = b.confirm.take().map(Action::Change);
                        } else if cancel {
                            b.confirm = None;
                        }
                    }
                    if let Some(name) = &mut b.folder {
                        let mut close = false;
                        ui.horizontal(|ui| {
                            let field = ui.text_edit_singleline(name);
                            let valid = platform::validate(name).is_ok();
                            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if ui.add_enabled(valid, egui::Button::new(tr("创建", "Create"))).clicked()
                                || (valid && enter)
                            {
                                if b.listing
                                    .as_ref()
                                    .is_some_and(|list| list.entries.iter().any(|e| &e.name == name))
                                {
                                    b.message = tr(
                                        "同名文件或文件夹已存在",
                                        "A file or folder with this name already exists",
                                    )
                                    .into();
                                    return;
                                }
                                action = Some(Action::Change(Request::Mkdir(name.clone())));
                                close = true;
                            }
                            close |= ui.button(tr("取消", "Cancel")).clicked();
                        });
                        if close {
                            b.folder = None;
                        }
                    }
                    ui.weak(tr(
                        "拖入文件或文件夹上传，双击打开目录，按住 Ctrl 或 ⌘ 多选",
                        "Drop files to upload, double-click folders to open, Ctrl/⌘-click to select multiple items.",
                    ));
                    if !busy && b.listing.is_some() {
                        let paths = take_drop(ui, ui.min_rect());
                        if !paths.is_empty() {
                            action = Some(Action::Upload(paths));
                        }
                    }
                });
                if busy {
                    ctx.request_repaint_after(Duration::from_millis(150));
                    ui.horizontal(|ui| {
                        if let Some(job) = &b.job {
                            let total = job.progress.total.load(Relaxed);
                            let done = job.progress.bytes.load(Relaxed);
                            if total > 0 {
                                ui.add(
                                    egui::ProgressBar::new((done as f32 / total as f32).min(1.0))
                                        .desired_width(280.0)
                                        .text(format!(
                                            "{} / {}",
                                            protocol::size_text(done),
                                            protocol::size_text(total)
                                        )),
                                );
                            } else {
                                ui.spinner();
                                if done > 0 {
                                    ui.label(protocol::size_text(done));
                                }
                            }
                            if ui.button(tr("取消", "Cancel")).clicked() {
                                b.job = None;
                                b.message =
                                    tr("已取消，已完成的文件会保留", "Cancelled. Completed files are kept.").into();
                            }
                        } else {
                            ui.spinner();
                        }
                    });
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
    async fn loopback_upload_refreshes_listing_with_exclusive_name_after_exact_ready() -> Result<()> {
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
            let progress = Progress::default();
            let (notice, listing) = remote::upload_batch(&proxy, peer, "~", &[path], &progress).await;
            assert!(notice.contains("~/file (1).txt"));
            assert_eq!(progress.bytes.load(std::sync::atomic::Ordering::Relaxed), 6);
            assert_eq!(progress.total.load(std::sync::atomic::Ordering::Relaxed), 6);
            let list = listing?;
            assert_eq!(list.entries.len(), 2);
            assert!(list.entries.iter().any(|e| e.name == "file (1).txt"));
            let dest = remote::download(&proxy, peer, "~", "file (1).txt", &downloads.0).await?;
            assert_eq!(std::fs::read(dest)?, b"upload");
            assert_eq!(std::fs::read(host.0.join("file.txt"))?, b"keep");
            Ok::<_, anyhow::Error>(())
        };
        timeout(std::time::Duration::from_secs(10), async {
            tokio::try_join!(server, client)
        })
        .await??;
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
            "C:temp",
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
    fn drive_paths_are_canonical_and_reject_device_names() -> Result<()> {
        assert_eq!(address(r"d:\Documents\中文")?, "D:/Documents/中文");
        assert_eq!(address(r"C:\")?, "C:/");
        assert_eq!(child("E:/", "dir")?, "E:/dir");
        for path in [
            r"C:relative",
            r"\\server\dir",
            r"\\?\C:\tmp",
            r"D:\..\x",
            "Z:/a//b",
            "Z:/CON",
            "C:/NUL.txt",
            "D:/a:stream",
        ] {
            assert!(address(path).is_err(), "{path}");
        }
        assert!(natural_cmp("file2", "FILE10").is_lt());
        assert!(natural_cmp("x1", "x00001").is_ne());
        assert!(natural_cmp("x9", &format!("x{}", "1".repeat(128))).is_lt());
        Ok(())
    }

    #[test]
    fn v1_listings_remain_readable_but_untrusted_drives_and_cursors_are_rejected() -> Result<()> {
        let list = Listing::decode(br#"{"entries":[],"truncated":true}"#, "~")?;
        assert!(!list.extended && list.drives.is_empty() && list.next.is_none());
        for data in [
            r#"{"entries":[],"truncated":false,"drives":[".."]}"#,
            r#"{"entries":[],"truncated":true,"next":{"directory":true,"name":"escape"}}"#,
        ] {
            assert!(Listing::decode(data.as_bytes(), "~").is_err());
        }
        Ok(())
    }

    #[tokio::test]
    async fn old_ready_never_receives_a_mutation() -> Result<()> {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let proxy = format!("{}\t{}", listener.local_addr()?, protocol::encode_hex_32(&[1; 32]));
        let peer = iroh::SecretKey::generate().public();
        let server = async {
            for ready in [BROWSE_READY, protocol::BROWSE_READY_V2] {
                let (mut stream, _) = listener.accept().await?;
                stream.read_exact(&mut [0; 64]).await?;
                let open = Open::decode(&read(&mut stream, protocol::OPEN).await?)?;
                assert_eq!(open.cwd, protocol::BROWSE_V2);
                write(&mut stream, READY, ready).await?;
                if ready == BROWSE_READY {
                    assert!(protocol::read_frame_io(&mut stream).await?.is_none());
                } else {
                    let req = serde_json::from_slice::<Request>(&read(&mut stream, DATA).await?)?;
                    assert!(matches!(req, Request::Delete(name) if name == "file"));
                    write(&mut stream, DONE, &[]).await?;
                }
            }
            Ok::<_, anyhow::Error>(())
        };
        let client = async {
            assert!(
                remote::request(&proxy, peer, "~", Request::Delete("file".into()))
                    .await
                    .is_err()
            );
            assert!(
                remote::request(&proxy, peer, "~", Request::Delete("file".into()))
                    .await?
                    .is_empty()
            );
            Ok::<_, anyhow::Error>(())
        };
        timeout(std::time::Duration::from_secs(10), async {
            tokio::try_join!(server, client)
        })
        .await??;
        Ok(())
    }

    #[test]
    fn controlled_changes_are_single_component_no_clobber_and_nonrecursive() -> Result<()> {
        use std::fs;
        let root = Temp::new()?;
        let apply = |request| browse(&root.0, "~", Some(request));
        apply(Request::Mkdir("work".into()))?;
        assert!(apply(Request::Mkdir("work".into())).is_err());
        assert!(!root.0.join("work (1)").exists());
        fs::write(root.0.join("work/child"), "abc")?;
        fs::write(root.0.join("a"), "hello")?;
        fs::write(root.0.join("b"), "keep")?;
        assert_eq!(apply(Request::Size("work".into()))?, 3u64.to_be_bytes());
        assert!(apply(Request::Delete("work".into())).is_err());
        for invalid in ["", ".", "..", "~/", "a/b", "../a", "NUL", "b"] {
            assert!(
                apply(Request::Rename {
                    name: "a".into(),
                    to: invalid.into()
                })
                .is_err()
            );
            if invalid != "b" {
                assert!(apply(Request::Delete(invalid.into())).is_err());
            }
        }
        assert_eq!(fs::read(root.0.join("b"))?, b"keep");
        apply(Request::Rename {
            name: "a".into(),
            to: "new".into(),
        })?;
        assert_eq!(fs::read(root.0.join("new"))?, b"hello");
        apply(Request::Delete("new".into()))?;
        assert!(!root.0.join("new").exists());
        browse(&root.0, "~/work", Some(Request::Delete("child".into())))?;
        apply(Request::Delete("work".into()))?;
        assert!(!root.0.join("work").exists());
        Ok(())
    }

    #[test]
    fn preflight_counts_file_sizes_but_skips_hard_links() -> Result<()> {
        let temp = Temp::new()?;
        std::fs::create_dir(temp.0.join("folder"))?;
        std::fs::write(temp.0.join("a"), "123")?;
        std::fs::write(temp.0.join("folder/b"), "1234")?;
        std::fs::write(temp.0.join("skip"), "12345")?;
        std::fs::hard_link(temp.0.join("skip"), temp.0.join("link"))?;
        let progress = Progress::default();
        progress.plan(tree_size(&temp.0)?);
        for current in [3, 4] {
            progress.add(current);
            assert_eq!(progress.total.load(std::sync::atomic::Ordering::Relaxed), 7);
        }
        Ok(())
    }

    #[test]
    fn late_directories_displace_files_before_truncation() {
        let mut list = Listing::default();
        for i in (0..=LIMIT).rev() {
            list.add(format!("{i:04}"), false, 0, 0);
        }
        list.add("zzz".into(), true, 0, 0);
        assert_eq!(list.entries.len(), LIMIT);
        assert_eq!(list.entries[0].name, "zzz");
        assert_eq!(list.entries[1].name, "0000");
        assert!(list.truncated);
    }

    #[test]
    fn desktop_drop_cannot_authorize_other_operations_or_paths() {
        let mut open = Open::basic(What::Put, "~/Desktop/test".into(), DROP_V1.into());
        assert!(!is_desktop_drop(&open));
        open.flags = protocol::FLAG_SAFE_FILE;
        assert!(is_desktop_drop(&open));
        open.what = What::Get;
        assert!(!is_desktop_drop(&open));
        open.what = What::Put;
        for path in [
            "~/Documents/x",
            "~/Desktop/../x",
            "~/Downloads/foo/bar",
            "~/Desktop/COM1",
        ] {
            open.text = path.into();
            assert!(!is_desktop_drop(&open));
        }
        assert!(native_path(r"C:\Users\Bob\Downloads\test"));
        assert!(native_path("/Users/Bob/Desktop/test"));
        assert!(!native_path("~/Desktop/test"));
        assert!(!native_path("/a\n/b"));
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
        assert_eq!(listing.entries[0].name, "Documents");
        assert!(
            listing.entries[1..]
                .windows(2)
                .all(|pair| natural_cmp(&pair[0].name, &pair[1].name).is_lt())
        );
        let rest = page(&root.0, "~", listing.next.clone(), "")?;
        let results = browse(
            &root.0,
            "~",
            Some(Request::Page {
                after: None,
                filter: "512.TXT".into(),
            }),
        )?;
        let results = Listing::decode(&results, "~")?;
        assert_eq!(results.entries.len(), 1);
        assert_eq!(results.entries[0].name, "512.txt");
        assert_eq!(
            rest.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["511.txt", "512.txt"]
        );
        assert!(!rest.truncated && rest.next.is_none());
        assert_eq!(listing.entries.len(), LIMIT);
        let bytes = serde_json::to_vec(&listing)?;
        assert_eq!(Listing::decode(&bytes, "~")?, listing);
        assert!(Listing::decode(&bytes[..bytes.len() - 1], "~").is_err());
        listing.entries.push(Entry {
            name: "more".into(),
            directory: false,
            size: 0,
            modified: 0,
        });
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
        assert!(browse(&root.0, "~", Some(Request::Delete("Desktop".into()))).is_err());
        assert!(
            browse(
                &root.0,
                "~",
                Some(Request::Rename {
                    name: "Desktop".into(),
                    to: "new".into()
                })
            )
            .is_err()
        );
        assert!(root.0.join("Desktop").is_symlink());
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
        std::fs::write(from.join("skip"), b"linked")?;
        std::fs::hard_link(from.join("skip"), from.join("skip2"))?;
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let fifo = std::ffi::CString::new(from.join("pipe").as_os_str().as_bytes())?;
            assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        }
        std::fs::create_dir(&to)?;
        let (mut out, mut input) = tokio::io::duplex(2048);
        let (_, published) = tokio::try_join!(send_folder(&mut out, from), receive_copy(&mut input, &to, true))?;
        assert_eq!(published, dst.0.join("work (1)"));
        assert_eq!(std::fs::read(published.join("sub/file"))?, b"new");
        assert!(!published.join("skip").exists() && !published.join("skip2").exists());
        assert!(!published.join("pipe").exists());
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
