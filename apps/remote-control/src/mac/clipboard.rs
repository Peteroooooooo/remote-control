//! macOS: the clipboard, shared with the other side as on Windows (text and
//! images; copied files are listed so the other side can paste them, files
//! from the other side cannot be pasted on the Mac yet). `NSPasteboard` has
//! no change notification: its `changeCount` is polled every 250 ms.

#![allow(dead_code)]

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{Arc, mpsc},
    thread::JoinHandle,
    time::Duration,
};

use anyhow::{Result, bail};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    clipfiles::{self, Entry, Source},
    log,
};

pub const MAX_TEXT: usize = 16 << 20;
pub const MAX_PIXELS: u64 = 40_000_000;
pub const MAX_TRANSFER: usize = 64 << 20;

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
    Image(Image),
    Files(Vec<PathBuf>),
    Remote(Remote),
}

impl Content {
    pub fn describe(&self) -> String {
        match self {
            Content::Text(t) => format!("text ({} bytes)", t.len()),
            Content::Image(i) => format!("image {}x{}", i.width, i.height),
            Content::Files(p) => format!("{} copied files or folders", p.len()),
            Content::Remote(r) => clipfiles::describe(&r.entries),
        }
    }

    fn digest(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }

    pub fn encode(&self) -> Result<(u8, Vec<u8>)> {
        Ok(match self {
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
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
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
/// names as text), then an image, then text.
fn read(pb: &NSPasteboard) -> Option<Content> {
    unsafe {
        if let Some(items) = pb.pasteboardItems() {
            let mut files = Vec::new();
            for item in items.iter() {
                if let Some(s) = item.stringForType(&NSString::from_str("public.file-url")) {
                    if let Some(url) = NSURL::URLWithString(&s)
                        && let Some(p) = url.path()
                    {
                        files.push(PathBuf::from(p.to_string()));
                    }
                }
            }
            if !files.is_empty() {
                return Some(Content::Files(files));
            }
        }
        for ty in [NSPasteboardTypePNG, NSPasteboardTypeTIFF] {
            if let Some(data) = pb.dataForType(ty) {
                if let Some(img) = image_from_data(&data, ty == NSPasteboardTypePNG) {
                    return Some(Content::Image(img));
                }
            }
        }
        if let Some(s) = pb.stringForType(NSPasteboardTypeString) {
            let t = s.to_string();
            if !t.is_empty() && t.len() <= MAX_TEXT {
                return Some(Content::Text(t));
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

fn write(pb: &NSPasteboard, c: &Content) -> Result<()> {
    unsafe {
        match c {
            Content::Text(t) => {
                pb.clearContents();
                if !pb.setString_forType(&NSString::from_str(t), NSPasteboardTypeString) {
                    bail!("NSPasteboard refused the text");
                }
            }
            Content::Image(i) => {
                let png = png_encode(i)?;
                pb.clearContents();
                let data = NSData::with_bytes(&png);
                if !pb.setData_forType(Some(&data), NSPasteboardTypePNG) {
                    bail!("NSPasteboard refused the image");
                }
            }
            Content::Files(paths) => {
                pb.clearContents();
                let urls: Vec<Retained<NSURL>> =
                    paths.iter().map(|p| NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))).collect();
                let objs: Vec<Retained<ProtocolObject<dyn objc2_app_kit::NSPasteboardWriting>>> =
                    urls.into_iter().map(ProtocolObject::from_retained).collect();
                let arr = NSArray::from_retained_slice(&objs);
                pb.writeObjects(&arr);
            }
            Content::Remote(r) => {
                bail!("pasting the other side's files ({}) is not supported on a Mac yet", clipfiles::describe(&r.entries));
            }
        }
    }
    Ok(())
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
            // What both sides have now (sent or written): not sent again when
            // the pasteboard says so once more (our own write, or a clipboard
            // sharer such as a VM's or another remote tool putting it back).
            let mut synced: Option<u64> = None;
            loop {
                match set_rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(Some(c)) => {
                        match write(&pb, &c) {
                            Ok(()) => {
                                synced = Some(c.digest());
                                log!("clipboard: set {}", c.describe());
                            }
                            Err(e) => log!("clipboard: {e:#}"),
                        }
                        seen = pb.changeCount();
                    }
                    Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                let now = pb.changeCount();
                if now != seen {
                    seen = now;
                    if let Some(c) = read(&pb) {
                        let digest = c.digest();
                        // Files are listed again on each copy: they may have changed.
                        if synced == Some(digest) && !matches!(c, Content::Files(_)) {
                            continue;
                        }
                        synced = Some(digest);
                        if changed.send(c).is_err() {
                            return;
                        }
                    }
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
    write(&pb, &Content::Image(img.clone()))
}
