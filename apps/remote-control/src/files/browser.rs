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
pub(crate) struct Progress {
    pub(crate) bytes: std::sync::atomic::AtomicU64,
    #[cfg(any(win_mac_desktop, test))]
    pub(crate) total: std::sync::atomic::AtomicU64,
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
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) directory: bool,
    pub(crate) size: u64,
    #[serde(default)]
    pub(crate) modified: i64,
}

#[derive(Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Listing {
    pub(crate) entries: Vec<Entry>,
    pub(crate) truncated: bool,
    #[serde(default)]
    pub(crate) extended: bool,
    #[serde(default)]
    pub(crate) drives: Vec<String>,
    #[serde(default)]
    pub(crate) next: Option<Cursor>,
    #[serde(skip)]
    after: Option<Cursor>,
    #[serde(skip)]
    filter: String,
    #[serde(skip)]
    parent: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Cursor {
    directory: bool,
    name: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Request {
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
pub(crate) fn natural_cmp(left: &str, right: &str) -> std::cmp::Ordering {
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

pub(crate) fn child(parent: &str, name: &str) -> Result<String> {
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
pub(crate) use remote::upload;

#[cfg(any(win_mac_desktop, test))]
mod remote {
    use super::*;
    use crate::i18n::tr;
    use iroh::EndpointId;
    use std::time::Duration;
    use tokio::{
        io::AsyncWriteExt,
        net::TcpStream,
        time::{Instant, timeout_at},
    };

    // The node allows 15 seconds for a dial and 30 for human approval.
    // A silent peer never gets the approval allowance; repeated WAITING
    // frames cannot reset it. Large transfers retain their per-frame bound.
    const DIAL_WAIT: Duration = Duration::from_secs(18);
    const APPROVAL_WAIT: Duration = Duration::from_secs(35);

    pub(super) async fn await_ready(
        stream: &mut (impl AsyncRead + Unpin),
        expected: &[u8],
        mut deadline: Instant,
        approval: Duration,
    ) -> Result<()> {
        let mut waiting = false;
        loop {
            let frame = timeout_at(deadline, protocol::read_frame_io(stream))
                .await
                .context(if waiting {
                    tr("等待对方确认超时", "Peer approval timed out")
                } else {
                    tr("连接对方超时", "Connection to peer timed out")
                })??;
            match frame {
                Some((protocol::WAITING, _)) if !waiting => {
                    waiting = true;
                    deadline = Instant::now() + approval;
                }
                Some((protocol::WAITING, _)) => continue,
                Some((READY, data)) if data == expected => return Ok(()),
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
    }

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
        let deadline = Instant::now() + DIAL_WAIT;
        let mut stream = timeout_at(deadline, async {
            let mut stream = TcpStream::connect(addr).await?;
            stream.set_nodelay(true)?;
            stream.write_all(&token).await?;
            stream.write_all(peer.as_bytes()).await?;
            write(&mut stream, protocol::OPEN, &open.encode()).await?;
            Ok::<_, anyhow::Error>(stream)
        })
        .await
        .context(tr("连接本机节点超时", "Local node timed out"))??;
        await_ready(&mut stream, expected, deadline, APPROVAL_WAIT).await?;
        Ok(stream)
    }

    async fn read_listing(stream: &mut TcpStream) -> Result<Vec<u8>> {
        timeout(Duration::from_secs(30), read(stream, DONE))
            .await
            .context(tr("读取远端目录超时", "Remote folder timed out"))?
    }

    pub(super) async fn query(proxy: &str, peer: EndpointId, dir: &str) -> Result<Listing> {
        let mut stream = connect(proxy, peer, What::FileBrowse, dir, "").await?;
        Listing::decode(&read_listing(&mut stream).await?, dir)
    }

    #[cfg(any(win_mac_desktop, test))]
    pub(super) async fn request(proxy: &str, peer: EndpointId, dir: &str, action: Request) -> Result<Vec<u8>> {
        let mut stream = connect(proxy, peer, What::FileBrowse, dir, protocol::BROWSE_V2).await?;
        write(&mut stream, DATA, &serde_json::to_vec(&action)?).await?;
        if matches!(action, Request::Page { .. }) {
            read_listing(&mut stream).await
        } else {
            read(&mut stream, DONE).await
        }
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
pub(crate) enum Action {
    List(String),
    Page(Option<Cursor>, String),
    Download(Vec<Entry>),
    Change(Request),
    Upload(Vec<PathBuf>),
}

#[cfg(win_mac_desktop)]
pub(crate) enum Response {
    List(String, Listing),
    Page(Listing, Option<String>),
    Message(String),
    Uploaded(String, Result<Listing>),
}

#[cfg(win_mac_desktop)]
impl Action {
    pub(crate) async fn run(
        self,
        proxy: &str,
        peer: iroh::EndpointId,
        dir: String,
        key: PathBuf,
        extended: bool,
        updates: std::sync::Arc<Progress>,
    ) -> Result<Response> {
        match self {
            Action::List(path) => {
                let path = address(&path)?;
                ensure!(
                    !drive_path(&path) || extended,
                    "{}",
                    tr("对端版本不支持盘符切换", "Peer version does not support drives")
                );
                let list = remote::query(proxy, peer, &path).await?;
                Ok(Response::List(path, list))
            }
            Action::Page(after, filter) => {
                let request = Request::Page {
                    after: after.clone(),
                    filter: filter.clone(),
                };
                let data = remote::request(proxy, peer, &dir, request).await?;
                let page = Listing::decode(&data, &dir)?;
                if let Some(cursor) = after {
                    ensure!(
                        page.entries
                            .iter()
                            .all(|e| before(cursor.directory, &cursor.name, e.directory, &e.name)),
                        "{}",
                        tr("远端分页游标无效", "Invalid remote page cursor")
                    );
                    Ok(Response::Page(page, None))
                } else {
                    Ok(Response::Page(page, Some(filter)))
                }
            }
            Action::Download(items) => {
                let settings = crate::store::Settings::load_read_only(&crate::store::settings_path(&key))?;
                let local =
                    platform::default_dir(&crate::term_proc::home(false)?, settings.file_save_dir.as_deref(), true)?;
                if extended || !items.iter().any(|e| e.directory) {
                    let mut total = 0u64;
                    for entry in &items {
                        let size = if entry.directory {
                            let data = remote::request(proxy, peer, &dir, Request::Size(entry.name.clone())).await?;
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
                    let dest =
                        remote::download_progress(proxy, peer, &dir, &entry.name, &local, entry.directory, &updates)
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
                let (message, list) = remote::upload_batch(proxy, peer, &dir, &paths, &updates).await;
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
                    let reply = remote::request(proxy, peer, &dir, change).await?;
                    ensure!(
                        reply.is_empty(),
                        "{}",
                        tr("文件操作响应无效", "Invalid operation response")
                    );
                } else if let Request::Mkdir(name) = change {
                    remote::mkdir(proxy, peer, &dir, &name).await?;
                } else {
                    bail!("{}", tr("对端版本不支持", "Peer version unsupported"));
                }
                Ok(Response::Uploaded(message, remote::query(proxy, peer, &dir).await))
            }
        }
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
    async fn silent_open_times_out_and_waiting_cannot_extend_approval_forever() -> Result<()> {
        use tokio::time::{Duration, Instant};
        let (mut server, mut client) = tokio::io::duplex(1024);
        let result = remote::await_ready(&mut client, BROWSE_READY, Instant::now(), Duration::from_secs(1)).await;
        assert!(result.unwrap_err().is::<tokio::time::error::Elapsed>());
        for _ in 0..3 {
            write(&mut server, protocol::WAITING, &[]).await?;
        }
        let result = timeout(
            Duration::from_millis(500),
            remote::await_ready(
                &mut client,
                BROWSE_READY,
                Instant::now() + Duration::from_secs(2),
                Duration::from_millis(10),
            ),
        )
        .await?;
        assert!(result.unwrap_err().is::<tokio::time::error::Elapsed>());
        Ok(())
    }

    #[tokio::test]
    async fn cancelled_listing_releases_stream_before_retry() -> Result<()> {
        use tokio::{io::AsyncReadExt, time::Duration};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let proxy = format!("{}\t{}", listener.local_addr()?, protocol::encode_hex_32(&[12; 32]));
        let peer = iroh::SecretKey::generate().public();
        let (cancel, cancelled) = tokio::sync::oneshot::channel();
        let server = async {
            let (mut stream, _) = listener.accept().await?;
            stream.read_exact(&mut [0; 64]).await?;
            read(&mut stream, protocol::OPEN).await?;
            let _ = cancel.send(());
            assert_eq!(stream.read(&mut [0; 1]).await?, 0);
            let (mut stream, _) = listener.accept().await?;
            stream.read_exact(&mut [0; 64]).await?;
            read(&mut stream, protocol::OPEN).await?;
            write(&mut stream, READY, BROWSE_READY).await?;
            write(&mut stream, DONE, &serde_json::to_vec(&Listing::default())?).await
        };
        let client = async {
            tokio::select! {
                _ = cancelled => {},
                _ = remote::query(&proxy, peer, "~") => panic!("unresponsive peer completed"),
            }
            let listing = remote::query(&proxy, peer, "~").await?;
            assert!(listing.entries.is_empty());
            Ok::<_, anyhow::Error>(())
        };
        timeout(Duration::from_secs(2), async { tokio::try_join!(server, client) }).await??;
        Ok(())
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
