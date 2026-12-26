//! macOS: the clipboard, shared with the other side as on Windows: text,
//! images, and copied files (listed only; the other side fetches them when
//! it pastes). The other side's files go on the pasteboard as file URLs whose
//! data comes when asked for: when Finder pastes, AppKit asks (on the main
//! thread, which must run its run loop) and the files come over then, into a
//! temporary folder Finder copies from. `NSPasteboard` has no change
//! notification: its `changeCount` is polled every 250 ms.

#![allow(dead_code)]

use std::{
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{Arc, mpsc},
    thread::JoinHandle,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardItemDataProvider, NSPasteboardTypePNG, NSPasteboardTypeString,
    NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    clipfiles::{self, Entry, Source},
    log,
};

pub const MAX_STAGING_BYTES: u64 = 1 << 30;
pub const MAX_TEXT: usize = 16 << 20;
pub const MAX_PIXELS: u64 = 40_000_000;
pub const MAX_TRANSFER: usize = 256 << 20;

pub const FORMAT_TEXT: u8 = 1;
pub const FORMAT_PNG: u8 = 2;
pub const FORMAT_FILES: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// RGBA rows, top-down, straight alpha.
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
pub struct Remote {
    pub src: Arc<Source>,
    pub entries: Arc<Vec<Entry>>,
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Remote(copy {}, {})", self.src.seq, clipfiles::describe(&self.entries))
    }
}

impl PartialEq for Remote {
    fn eq(&self, o: &Remote) -> bool {
        Arc::ptr_eq(&self.src, &o.src)
    }
}

impl Eq for Remote {}

impl Hash for Remote {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.src.seq.hash(h);
        self.entries.hash(h);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Content {
    Text(String),
    Rich(String, Vec<u8>),
    Html(String, String),
    Image(Image),
    Files(Vec<PathBuf>),
    Remote(Remote),
}

impl Content {
    pub fn describe(&self) -> String {
        match self {
            Content::Html(_, h) => format!("HTML ({} bytes)", h.len()),
            Content::Rich(_, r) => format!("RTF ({} bytes)", r.len()),
            Content::Text(t) => format!("text ({} bytes)", t.len()),
            Content::Image(i) => format!("image {}x{}", i.width, i.height),
            Content::Files(p) => format!("{} copied files or folders", p.len()),
            Content::Remote(r) => clipfiles::describe(&r.entries),
        }
    }

    fn digest(&self) -> [u8; 32] {
        crate::rcy::clipboard_hash(self)
    }

    pub fn encode(&self) -> Result<(u8, Vec<u8>)> {
        Ok(match self {
            Content::Rich(t, r) => crate::rcy::rich(&t, &r),
            Content::Html(t, h) => (crate::rcy::HTML, crate::rcy::markup::encode(&t, &h, MAX_TEXT)?),
            Content::Text(t) => (FORMAT_TEXT, t.as_bytes().to_vec()),
            Content::Image(i) => (FORMAT_PNG, png_encode(i)?),
            Content::Files(_) | Content::Remote(_) => bail!("files are not sent as clipboard data"),
        })
    }

    pub fn decode(format: u8, data: &[u8]) -> Result<Content> {
        Ok(match format {
            FORMAT_TEXT => {
                if data.len() > MAX_TEXT {
                    bail!("text of {} bytes is too long", data.len());
                }
                Content::Text(String::from_utf8_lossy(data).into_owned())
            }
            crate::rcy::RTF => crate::rcy::decode_rich(&data)?,
            crate::rcy::HTML => crate::rcy::decode_html(&data)?,
            FORMAT_PNG => Content::Image(png_decode(data)?),
            f => bail!("unknown clipboard format {f}"),
        })
    }
}

fn check_size(width: u64, height: u64) -> Result<()> {
    if width == 0 || height == 0 || width * height > MAX_PIXELS {
        bail!("image {width}x{height} is empty or larger than {MAX_PIXELS} pixels");
    }
    Ok(())
}

pub fn png_encode(img: &Image) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header()?.write_image_data(&img.rgba)?;
    Ok(out)
}

pub fn png_decode(data: &[u8]) -> Result<Image> {
    let mut dec = png::Decoder::new_with_limits(data, png::Limits { bytes: (MAX_PIXELS * 4) as usize });
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info()?;
    let info = reader.info();
    check_size(info.width as u64, info.height as u64)?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf)?;
    let (w, h) = (frame.width, frame.height);
    let rgba = match frame.color_type {
        png::ColorType::Rgba => buf[..frame.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..frame.buffer_size()].chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..frame.buffer_size()].chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf[..frame.buffer_size()].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => bail!("indexed png after normalization"),
    };
    Ok(Image { width: w, height: h, rgba })
}

/// What the pasteboard holds now: copied files first (Finder also puts their
/// names as text), then text/RTF, then a possible image preview.
fn read(pb: &NSPasteboard) -> Option<Content> {
    // A different process can replace the pasteboard between the marker
    // check and the data read. Let the poller retry the new revision.
    let revision = pb.changeCount();
    let content = read_current(pb)?;
    (revision == pb.changeCount()).then_some(content)
}

fn read_current(pb: &NSPasteboard) -> Option<Content> {
    unsafe {
        {
            let items = pb.pasteboardItems()?;
            let mut files = Vec::new();
            for item in items.iter() {
                // Never materialize another rcY session's lazy file URLs while polling.
                if item.types().containsObject(&NSString::from_str(ENTRY_TYPE))
                    || item.types().containsObject(&NSString::from_str(LOCAL_UPLOAD)) { return None; }
                if let Some(s) = item.stringForType(&NSString::from_str("public.file-url")) {
                    if let Some(url) = NSURL::URLWithString(&s)
                        && url.isFileURL()
                        && let Some(resolved) = url.filePathURL()
                        && let Some(p) = resolved.path()
                    {
                        files.push(PathBuf::from(p.to_string()));
                    }
                }
            }
            if !files.is_empty() {
                return Some(Content::Files(files));
            }
        }
        if let Some(s) = pb.stringForType(NSPasteboardTypeString) {
            let t = s.to_string();
            if !t.is_empty() && t.len() <= MAX_TEXT {
                if let Some(data) = pb.dataForType(&NSString::from_str("public.html"))
                    && data.length() + t.len() + 4 <= MAX_TEXT
                    && let Ok(html) = String::from_utf8(data.to_vec())
                    && !html.is_empty() && !html.contains('\0')
                {
                    return Some(Content::Html(t, html));
                }
                if let Some(data) = pb.dataForType(&NSString::from_str("public.rtf"))
                    && data.length()<=MAX_TEXT {
                    let rtf = data.to_vec();
                    if rtf.starts_with(br"{\rtf") { return Some(Content::Rich(t,rtf)); }
                }
                return Some(Content::Text(t));
            }
        }
        for ty in [NSPasteboardTypePNG, NSPasteboardTypeTIFF] {
            if let Some(data) = pb.dataForType(ty) {
                if let Some(img) = image_from_data(&data, ty == NSPasteboardTypePNG) {
                    return Some(Content::Image(img));
                }
            }
        }
    }
    None
}

/// A PNG (or TIFF, through AppKit's image rep) as RGBA.
fn image_from_data(data: &NSData, is_png: bool) -> Option<Image> {
    let bytes = data.to_vec();
    if is_png {
        return png_decode(&bytes).ok();
    }
    // TIFF: let AppKit turn it into PNG.
    unsafe {
        use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
        let rep = NSBitmapImageRep::imageRepWithData(data)?;
        let props = objc2_foundation::NSDictionary::new();
        let png = rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props)?;
        png_decode(&png.to_vec()).ok()
    }
}

pub(crate) fn get_text() -> Option<String> {
    unsafe {
        let items = NSPasteboard::generalPasteboard().pasteboardItems()?;
        items
            .iter()
            .find_map(|item| item.stringForType(NSPasteboardTypeString))
            .map(|text| text.to_string())
    }
}

// Keep the existing marker name for older rcY listeners. A marker is local
// to the OS pasteboard, so it also works between the viewer and the lobby.
const LOCAL_UPLOAD: &str = "com.rcy.local-upload-path";

fn publish_item(pb: &NSPasteboard, item: Retained<NSPasteboardItem>, no_sync: bool) -> Result<()> {
    if no_sync && !item.setString_forType(&NSString::from_str("1"), &NSString::from_str(LOCAL_UPLOAD)) {
        bail!("cannot mark pasteboard data as local");
    }
    // Write all representations together. A second write would expose the
    // unmarked text or image to another session for one changeCount.
    let obj: Retained<ProtocolObject<dyn objc2_app_kit::NSPasteboardWriting>> = ProtocolObject::from_retained(item);
    pb.clearContents();
    anyhow::ensure!(pb.writeObjects(&NSArray::from_retained_slice(&[obj])), "NSPasteboard refused clipboard data");
    Ok(())
}

pub(crate) fn copy_upload_path(text: String) -> Result<()> {
    write(&NSPasteboard::generalPasteboard(), &Content::Text(text), true).map(drop)
}

pub(crate) fn set_text(text: String) -> Result<()> {
    let pb = NSPasteboard::generalPasteboard();
    write(&pb, &Content::Text(text), false).map(drop)
}

fn write(pb: &NSPasteboard, c: &Content, no_sync: bool) -> Result<Option<Held>> {
    unsafe {
        match c {
            Content::Rich(t, _) | Content::Html(t, _) => {
                let (ty, r) = match c {
                    Content::Rich(_, r) => ("public.rtf", r.as_slice()),
                    Content::Html(_, h) => ("public.html", h.as_bytes()),
                    _ => unreachable!(),
                };
                let item = NSPasteboardItem::new();
                if !item.setString_forType(&NSString::from_str(t), NSPasteboardTypeString)
                    || !item.setData_forType(&NSData::with_bytes(r), &NSString::from_str(ty)) {
                    bail!("NSPasteboardItem refused rich text");
                }
                publish_item(pb, item, no_sync)?;
            }
            Content::Text(t) => {
                let item = NSPasteboardItem::new();
                if !item.setString_forType(&NSString::from_str(t), NSPasteboardTypeString) {
                    bail!("NSPasteboard refused the text");
                }
                publish_item(pb, item, no_sync)?;
            }
            Content::Image(i) => {
                let png = png_encode(i)?;
                let item = NSPasteboardItem::new();
                let data = NSData::with_bytes(&png);
                if !item.setData_forType(&data, NSPasteboardTypePNG) {
                    bail!("NSPasteboard refused the image");
                }
                publish_item(pb, item, no_sync)?;
            }
            Content::Files(paths) => {
                anyhow::ensure!(!no_sync, "remote file copies require a paste provider");
                pb.clearContents();
                let urls: Vec<Retained<NSURL>> =
                    paths.iter().map(|p| NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))).collect();
                let objs: Vec<Retained<ProtocolObject<dyn objc2_app_kit::NSPasteboardWriting>>> =
                    urls.into_iter().map(ProtocolObject::from_retained).collect();
                let arr = NSArray::from_retained_slice(&objs);
                pb.writeObjects(&arr);
            }
            Content::Remote(r) => {
                let (items, provider) = paste_items(r)?;
                pb.clearContents();
                let objs: Vec<Retained<ProtocolObject<dyn objc2_app_kit::NSPasteboardWriting>>> =
                    items.into_iter().map(ProtocolObject::from_retained).collect();
                if !pb.writeObjects(&NSArray::from_retained_slice(&objs)) {
                    bail!("NSPasteboard refused the files");
                }
                return Ok(Some(Held { provider, revision: pb.changeCount() }));
            }
        }
    }
    Ok(None)
}

// ---- The other side's files, fetched when pasted

/// Never remove a sibling session's staging area or reuse a predictable file.
fn paste_dir(seq: u32) -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let path = std::env::temp_dir().join(format!("rcy-paste-{}-{seq}-{unique}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&path)?;
    Ok(path)
}

/// A private type on each pasteboard item: which top-level entry it is.
const ENTRY_TYPE: &str = "com.rc.remote-control.entry";
const FILE_URL: &str = "public.file-url";

/// One copy of the other side's, as the pasteboard items' data provider.
struct PasteJob {
    src: Arc<Source>,
    entries: Arc<Vec<Entry>>,
    dir: PathBuf,
    done: std::sync::Mutex<Vec<usize>>,
    cancel: tokio::sync::watch::Sender<bool>,
    busy: std::sync::Mutex<()>,
}

impl PasteJob {
    // Finder requires a synchronous URL. Keep all disk and network work off
    // AppKit, and service main-loop events until completion or cancellation.
    fn fetch(self: &Arc<Self>, top: usize) -> Result<PathBuf> {
        use crate::macsys::CFStringRef;
        unsafe extern "C" {
            static kCFRunLoopDefaultMode: CFStringRef;
            fn CFRunLoopRunInMode(mode: CFStringRef, seconds: f64, once: bool) -> i32;
        }
        let _busy = self.busy.try_lock().map_err(|_| anyhow::anyhow!("paste already active"))?;
        let root = self.entries.get(top).context("no such entry")?;
        anyhow::ensure!(!root.rel.contains('/') && !*self.cancel.borrow(), "paste unavailable");
        let path = self.dir.join(&root.rel);
        if self.done.lock().unwrap().contains(&top) { return Ok(path); }
        let job = self.clone();
        let mut cancel = self.cancel.subscribe();
        let (tx, rx) = mpsc::sync_channel(1);
        let work = self.src.rt.spawn(async move {
            let result = tokio::select! {
                biased;
                _ = cancel.wait_for(|stop| *stop) => Err(anyhow::anyhow!("clipboard session ended")),
                _ = job.src.conn.closed() => Err(anyhow::anyhow!("clipboard peer disconnected")),
                result = job.stage(top) => result,
            };
            let _ = tx.send(result);
        });
        loop {
            match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(Ok(())) if !*self.cancel.borrow() => {
                    self.done.lock().unwrap().push(top);
                    return Ok(path);
                }
                Ok(Err(e)) => return Err(e),
                Err(mpsc::RecvTimeoutError::Timeout) if !*self.cancel.borrow() => {
                    unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.005, true); }
                }
                _ => {
                    work.abort();
                    bail!("clipboard paste cancelled or timed out");
                }
            }
        }
    }

    async fn stage(&self, top: usize) -> Result<()> {
        let prefix = format!("{}/", self.entries[top].rel);
        let mut remaining = MAX_STAGING_BYTES;
        for (i, entry) in self.entries.iter().enumerate() {
            if i != top && !entry.rel.starts_with(&prefix) { continue; }
            remaining = remaining.checked_sub(entry.size).context("clipboard files exceed 1 GiB")?;
            let dest = self.dir.join(&entry.rel);
            if entry.dir {
                tokio::fs::create_dir_all(&dest).await?;
            } else {
                if let Some(parent) = dest.parent() {
                    tokio::fs::create_dir_all(parent).await?;
                }
                clipfiles::fetch_file(&self.src, i as u32, entry, &dest).await?;
            }
        }
        Ok(())
    }
}

// The session runtime may already be shutting down. Use one lazy cleanup
// thread per process, independent of both AppKit and the owning connection.
fn retire_paste(dir: PathBuf) {
    use std::{sync::OnceLock, time::Instant};
    static CLEANUP: OnceLock<mpsc::Sender<(Instant, PathBuf)>> = OnceLock::new();
    let cleanup = CLEANUP.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(Instant, PathBuf)>();
        if let Err(e) = std::thread::Builder::new().name("paste-cleanup".into()).spawn(move || {
            for (when, dir) in rx {
                std::thread::sleep(when.saturating_duration_since(Instant::now()));
                let _ = std::fs::remove_dir_all(dir);
            }
        }) {
            log!("{}: {e}", crate::i18n::tr("无法启动粘贴缓存清理", "Cannot start paste cache cleanup"));
        }
        tx
    });
    let _ = cleanup.send((Instant::now() + Duration::from_secs(300), dir));
}

impl Drop for PasteJob {
    fn drop(&mut self) {
        let dir = self.dir.clone();
        // Finder may not yet have opened all child URLs after updating
        // the pasteboard. Unpublished partial transfers need no grace period.
        if self.done.lock().unwrap().is_empty() {
            self.src.rt.spawn_blocking(move || { let _ = std::fs::remove_dir_all(dir); });
        } else {
            retire_paste(dir);
        }
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; the ivars are Rust's own.
    #[unsafe(super(NSObject))]
    #[name = "RcPasteProvider"]
    #[ivars = Arc<PasteJob>]
    struct PasteProvider;

    unsafe impl NSObjectProtocol for PasteProvider {}

    unsafe impl NSPasteboardItemDataProvider for PasteProvider {
        /// Finder pastes: the file comes over now (AppKit asks on the main
        /// thread and waits for it).
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide(&self, _pb: Option<&NSPasteboard>, item: &NSPasteboardItem, ty: &NSString) {
            let top = item.stringForType(&NSString::from_str(ENTRY_TYPE)).and_then(|s| s.to_string().parse::<usize>().ok());
            let Some(top) = top else { return };
            match self.ivars().fetch(top) {
                Ok(path) => {
                    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
                    if let Some(s) = url.absoluteString() {
                        item.setString_forType(&s, ty);
                    }
                }
                Err(e) => log!("clipboard: could not paste the other side's files: {e:#}"),
            }
        }
    }
);

impl PasteProvider {
    fn new(job: PasteJob) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Arc::new(job));
        unsafe { msg_send![super(this), init] }
    }
}

/// The clipboard thread owns just its own provider. A stale session must
/// never clear a newer copy or another session's lazy file list.
struct Held {
    provider: Retained<PasteProvider>,
    revision: isize,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.provider.ivars().cancel.send_replace(true);
    }
}

// The provider uses this index to resolve a paste. Other rcY sessions
// must see it before they consider requesting the item's lazy file URL.
fn marked_file_item(index: usize) -> Result<Retained<NSPasteboardItem>> {
    let item = NSPasteboardItem::new();
    anyhow::ensure!(
        item.setString_forType(&NSString::from_str(&index.to_string()), &NSString::from_str(ENTRY_TYPE)),
        "NSPasteboardItem refused the remote file marker"
    );
    Ok(item)
}

/// One pasteboard item per top-level file or folder of the other side's
/// copy, each a file URL that is fetched when pasted.
fn paste_items(r: &Remote) -> Result<(Vec<Retained<NSPasteboardItem>>, Retained<PasteProvider>)> {
    let job = PasteJob {
        src: r.src.clone(),
        entries: r.entries.clone(),
        dir: paste_dir(r.src.seq)?,
        done: Default::default(),
        cancel: tokio::sync::watch::channel(false).0,
        busy: Default::default(),
    };
    let provider = PasteProvider::new(job);
    let types = NSArray::from_retained_slice(&[NSString::from_str(FILE_URL)]);
    let mut items = Vec::new();
    for (i, e) in r.entries.iter().enumerate() {
        if e.rel.contains('/') {
            continue;
        }
        let item = marked_file_item(i)?;
        if !item.setDataProvider_forTypes(ProtocolObject::from_ref(&*provider), &types) {
            bail!("NSPasteboardItem refused the data provider");
        }
        items.push(item);
    }
    Ok((items, provider))
}

/// The clipboard thread. Dropping it stops the thread.
pub struct Clipboard {
    set_tx: mpsc::Sender<Option<Content>>,
    thread: Option<JoinHandle<()>>,
}

impl Clipboard {
    /// Local changes arrive on `changed`.
    pub fn start(changed: UnboundedSender<Content>, _service: bool) -> Result<Clipboard> {
        let (set_tx, set_rx) = mpsc::channel::<Option<Content>>();
        let thread = std::thread::Builder::new().name("clipboard".into()).spawn(move || {
            let pb = NSPasteboard::generalPasteboard();
            let mut seen = pb.changeCount();
            let mut held: Option<Held> = None;
            // What both sides have now (sent or written): not sent again when
            // the pasteboard says so once more (our own write, or a clipboard
            // sharer such as a VM's or another remote tool putting it back).
            let mut synced: Option<[u8; 32]> = None;
            loop {
                match set_rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(Some(c)) => {
                        match write(&pb, &c, true) {
                            Ok(provider) => {
                                held = provider;
                                synced = Some(c.digest());
                                log!("clipboard: set {}", c.describe());
                            }
                            Err(e) => log!("clipboard: {e:#}"),
                        }
                        seen = pb.changeCount();
                    }
                    Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                let now = pb.changeCount();
                if now != seen {
                    held = None;
                    seen = now;
                    if let Some(c) = read(&pb) {
                        let digest = c.digest();
                        // Files are listed again on each copy: they may have changed.
                        if synced == Some(digest) && !matches!(c, Content::Files(_)) {
                            continue;
                        }
                        synced = Some(digest);
                        if changed.send(c).is_err() {
                            break;
                        }
                    }
                }
            }
            if let Some(previous) = held {
                let revision = previous.revision;
                drop(previous);
                if pb.changeCount() == revision
                    && pb.types().is_some_and(|types| types.containsObject(&NSString::from_str(ENTRY_TYPE)))
                    && pb.changeCount() == revision {
                    pb.clearContents();
                }
            }
        })?;
        Ok(Clipboard { set_tx, thread: Some(thread) })
    }

    /// Puts what the other side copied on the local clipboard.
    pub fn set(&self, c: Content) {
        let _ = self.set_tx.send(Some(c));
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = self.set_tx.send(None);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Copied files on the clipboard, one path per line (the `clip-files` command).
pub fn print_copied_files() -> Result<()> {
    let pb = NSPasteboard::generalPasteboard();
    if let Some(Content::Files(paths)) = read(&pb) {
        let out: String = paths.iter().map(|p| format!("{}\n", p.display())).collect();
        std::io::Write::write_all(&mut std::io::stdout(), out.as_bytes())?;
    }
    Ok(())
}

/// Copies an RGBA image to the clipboard (the lobby's QR code "copy").
pub fn copy_image<W>(_window: W, img: &Image) -> Result<()> {
    let pb = NSPasteboard::generalPasteboard();
    write(&pb, &Content::Image(img.clone()), false).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_file_marker_keeps_provider_index_and_suppresses_resync() -> Result<()> {
        let pb = NSPasteboard::pasteboardWithUniqueName();
        let item = marked_file_item(17)?;
        let url = NSString::from_str("file:///tmp/example");
        assert!(item.setString_forType(&url, &NSString::from_str(FILE_URL)));
        // Only the file marker identifies this copy, even after Finder has
        // materialized a normal file URL.
        publish_item(&pb, item, false)?;
        let items = pb.pasteboardItems().unwrap();
        let posted = items.iter().next().unwrap();
        assert_eq!(posted.stringForType(&NSString::from_str(ENTRY_TYPE)).unwrap().to_string(), "17");
        assert_eq!(posted.stringForType(&NSString::from_str(FILE_URL)).unwrap().to_string(), "file:///tmp/example");
        assert!(read(&pb).is_none());
        pb.clearContents();
        Ok(())
    }

    #[test]
    fn remote_pasteboard_is_readable_by_apps_but_not_other_sessions() -> Result<()> {
        let pb = NSPasteboard::pasteboardWithUniqueName();
        for content in [
            Content::Text("你好".into()),
            Content::Rich("hello".into(), br"{\rtf1 hello}".to_vec()),
            Content::Html("hello".into(), "<em>hello</em>".into()),
            Content::Image(Image { width: 1, height: 1, rgba: vec![1, 2, 3, 255] }),
        ] {
            write(&pb, &content, true)?;
            assert!(read(&pb).is_none());
            match &content {
                Content::Text(t) | Content::Rich(t, _) | Content::Html(t, _) => {
                    let value = unsafe { pb.stringForType(NSPasteboardTypeString) }.unwrap();
                    assert_eq!(value.to_string(), t.as_str());
                }
                Content::Image(i) => {
                    let png = unsafe { pb.dataForType(NSPasteboardTypePNG) }.unwrap();
                    assert_eq!(&png_decode(&png.to_vec())?, i);
                }
                _ => unreachable!(),
            }
            write(&pb, &content, false)?;
            assert_eq!(read(&pb), Some(content));
        }
        pb.clearContents();
        Ok(())
    }

    #[test]
    fn html_pasteboard_round_trip_keeps_unicode_fallback() -> Result<()> {
        let pb = NSPasteboard::pasteboardWithUniqueName();
        let html = Content::Html("你好 🦀".into(), "<em>你好 🦀</em>".into());
        write(&pb, &html, false)?;
        assert_eq!(read(&pb), Some(html));
        assert_eq!(unsafe { pb.stringForType(NSPasteboardTypeString) }.unwrap().to_string(), "你好 🦀");
        pb.clearContents();
        Ok(())
    }

    #[test]
    fn rtf_round_trip_and_text_take_priority_over_image_previews() -> Result<()> {
        let pb = NSPasteboard::pasteboardWithUniqueName();
        let rich = Content::Rich("hello".into(), br"{\rtf1 hello}".to_vec());
        write(&pb, &rich, false)?;
        assert_eq!(read(&pb), Some(rich.clone()));
        let item = NSPasteboardItem::new();
        let png = png_encode(&Image { width: 1, height: 1, rgba: vec![0, 1, 2, 255] })?;
        unsafe {
            assert!(item.setString_forType(&NSString::from_str("hello"), NSPasteboardTypeString));
            assert!(item.setData_forType(&NSData::with_bytes(&png), NSPasteboardTypePNG));
        }
        assert!(item.setData_forType(&NSData::with_bytes(br"{\rtf1 hello}"), &NSString::from_str("public.rtf")));
        let obj: Retained<ProtocolObject<dyn objc2_app_kit::NSPasteboardWriting>> = ProtocolObject::from_retained(item);
        pb.clearContents();
        assert!(pb.writeObjects(&NSArray::from_retained_slice(&[obj])));
        assert_eq!(read(&pb), Some(rich));
        pb.clearContents();
        Ok(())
    }
}
