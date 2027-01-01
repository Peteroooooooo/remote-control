//! The local clipboard, on its own thread with a hidden message-only window:
//! reports text and image changes (AddClipboardFormatListener) and sets what
//! the other side copied. Kept apart from the network side (clipsync.rs)
//! because a host running as SYSTEM in the user's session (P1-4) has to run
//! this thread on the user's desktop.
//!
//! Text is CF_UNICODETEXT, sent as UTF-8. Images are read from CF_DIBV5 /
//! CF_DIB (24 or 32 bits per pixel), sent as PNG, and set as a 32-bit CF_DIB
//! (Windows makes CF_DIBV5 and CF_BITMAP from it). When both are on the
//! clipboard only the text is sent: apps such as Word put a picture of the
//! copied text next to it. Copied files and folders (CF_HDROP, what Explorer
//! puts there) come before both; the other side's are set as an OLE data
//! object of virtual files (`clipfiles`).

use std::{
    cell::RefCell,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicIsize, AtomicU32, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use tokio::sync::mpsc::UnboundedSender;
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, S_OK, WPARAM},
        System::{
            DataExchange::{
                AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner, GetClipboardSequenceNumber,
                IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, RemoveClipboardFormatListener,
                SetClipboardData,
            },
            LibraryLoader::GetModuleHandleW,
            Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Com::IDataObject,
            Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, OleInitialize, OleSetClipboard, OleUninitialize},
        },
        UI::WindowsAndMessaging::*,
    },
    core::{Interface, w},
};

use crate::{
    clipfiles::{self, Entry, Source},
    log,
};

/// Largest text sent, in UTF-8 bytes.
pub const MAX_TEXT: usize = 16 << 20;
/// Largest image sent: 40 megapixels (an 8K screenshot is 33).
pub const MAX_PIXELS: u64 = 40_000_000;
/// Largest transfer accepted, after PNG compression.
pub const MAX_TRANSFER: usize = 64 << 20;

pub const FORMAT_TEXT: u8 = 1;
pub const FORMAT_PNG: u8 = 2;
/// A list of files and folders (`clipfiles::encode_list`); their data comes when pasted.
pub const FORMAT_FILES: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// RGBA rows, top-down, straight alpha.
    pub rgba: Vec<u8>,
}

/// The other side's copied files, to paste here.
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
    /// Files and folders copied here (their paths).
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

    /// Lightweight digest for plain-text deduplication only (avoids hashing 40MP images on the STA).
    fn text_digest(&self) -> Option<u64> {
        match self {
            Content::Text(t) => {
                let mut h = DefaultHasher::new();
                t.hash(&mut h);
                Some(h.finish())
            }
            _ => None,
        }
    }

    /// Format byte and bytes on the wire (files are listed by `clipsync`).
    pub fn encode(&self) -> Result<(u8, Vec<u8>)> {
        Ok(match self {
            Content::Text(t) => (FORMAT_TEXT, t.as_bytes().to_vec()),
            Content::Image(i) => (FORMAT_PNG, png_encode(i)?),
            Content::Files(_) | Content::Remote(_) => bail!("files are not sent as clipboard data"),
        })
    }

    /// Owned variant of `encode` that transfers `Content::Text` bytes without copying.
    pub fn into_encoded(self) -> Result<(u8, Vec<u8>)> {
        Ok(match self {
            Content::Text(t) => (FORMAT_TEXT, t.into_bytes()),
            Content::Image(i) => (FORMAT_PNG, png_encode(&i)?),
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

    /// Owned variant of `decode` that reuses the UTF-8 buffer for valid text without copying.
    pub fn decode_owned(format: u8, data: Vec<u8>) -> Result<Content> {
        Ok(match format {
            FORMAT_TEXT => {
                if data.len() > MAX_TEXT {
                    bail!("text of {} bytes is too long", data.len());
                }
                let text = String::from_utf8(data)
                    .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
                Content::Text(text)
            }
            FORMAT_PNG => Content::Image(png_decode(&data)?),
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
    let (w, h) = (reader.info().width, reader.info().height);
    check_size(w as u64, h as u64)?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf)?;
    buf.truncate(frame.buffer_size());
    let rgba = match frame.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        c => bail!("PNG colour type {c:?} after expansion"),
    };
    Ok(Image { width: w, height: h, rgba })
}

fn u32_at(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(b.get(i..i + 4).context("DIB too short")?.try_into().expect("4 bytes")))
}

/// A packed DIB (BITMAPINFOHEADER, V4 or V5, then the pixels) to RGBA.
/// 24 and 32 bits per pixel; 32-bit images with no alpha at all are opaque.
pub fn dib_to_image(dib: &[u8]) -> Result<Image> {
    let size = u32_at(dib, 0)? as usize;
    if size < 40 {
        bail!("unknown DIB header of {size} bytes");
    }
    let width = u32_at(dib, 4)? as i32;
    let height = u32_at(dib, 8)? as i32;
    let bits = u16::from_le_bytes(dib.get(14..16).context("DIB too short")?.try_into().expect("2 bytes"));
    let compression = u32_at(dib, 16)?;
    let colors_used = u32_at(dib, 32)? as usize;
    if width <= 0 || height == 0 {
        bail!("DIB {width}x{height}");
    }
    let (w, h) = (width as usize, height.unsigned_abs() as usize);
    check_size(w as u64, h as u64)?;
    // BI_RGB = 0, BI_BITFIELDS = 3. A 40-byte header with BI_BITFIELDS has
    // its three masks after it; V4 and V5 headers hold them.
    let masks = match (compression, bits) {
        (0, _) => [0x00FF_0000, 0x0000_FF00, 0x0000_00FF],
        (3, 32) => [u32_at(dib, 40)?, u32_at(dib, 44)?, u32_at(dib, 48)?],
        (c, b) => bail!("DIB with {b} bits per pixel and compression {c} is not supported"),
    };
    if masks != [0x00FF_0000, 0x0000_FF00, 0x0000_00FF] {
        bail!("DIB colour masks {masks:08x?} are not supported");
    }
    if bits != 24 && bits != 32 {
        bail!("DIB with {bits} bits per pixel is not supported");
    }
    let extra = if compression == 3 && size == 40 { 12 } else { 0 };
    let start = size + extra + colors_used * 4;
    let stride = (w * bits as usize).div_ceil(32) * 4;
    let pixels = dib.get(start..start + stride * h).context("DIB shorter than its pixels")?;
    let bpp = bits as usize / 8;
    let mut rgba = Vec::with_capacity(w * h * 4);
    let mut any_alpha = false;
    for y in 0..h {
        let src = if height > 0 { h - 1 - y } else { y };
        let row = &pixels[src * stride..src * stride + w * bpp];
        for p in row.chunks_exact(bpp) {
            let a = if bpp == 4 { p[3] } else { 255 };
            any_alpha |= bpp == 4 && a != 0;
            rgba.extend_from_slice(&[p[2], p[1], p[0], a]);
        }
    }
    if bpp == 4 && !any_alpha {
        for p in rgba.chunks_exact_mut(4) {
            p[3] = 255;
        }
    }
    Ok(Image { width: w as u32, height: h as u32, rgba })
}

/// RGBA to a packed 32-bit bottom-up DIB for CF_DIB.
#[cfg(test)]
pub fn image_to_dib(img: &Image) -> Vec<u8> {
    let mut out = vec![0; dib_size(img)];
    fill_dib(img, &mut out);
    out
}

fn dib_size(img: &Image) -> usize {
    40 + img.width as usize * img.height as usize * 4
}

fn fill_dib(img: &Image, out: &mut [u8]) {
    let stride = img.width as usize * 4;
    let (header, pixels) = out.split_at_mut(40);
    header.fill(0);
    header[..4].copy_from_slice(&40u32.to_le_bytes());
    header[4..8].copy_from_slice(&(img.width as i32).to_le_bytes());
    header[8..12].copy_from_slice(&(img.height as i32).to_le_bytes());
    header[12..14].copy_from_slice(&1u16.to_le_bytes());
    header[14..16].copy_from_slice(&32u16.to_le_bytes());
    header[20..24].copy_from_slice(&(pixels.len() as u32).to_le_bytes());
    if stride == 0 { return; }
    for (row, dest) in img.rgba[..pixels.len()].chunks_exact(stride).rev().zip(pixels.chunks_exact_mut(stride)) {
        for (src, dst) in row.chunks_exact(4).zip(dest.chunks_exact_mut(4)) {
            dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
        }
    }
}

static SERVICE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const WM_APP_SET: u32 = WM_APP + 1;
const WM_APP_SYNC: u32 = WM_APP + 2;
const DEBOUNCE_TIMER: usize = 1;
const RESTORE_TIMER: usize = 2;
/// Apps often update non-text clipboard formats in several steps; read once it settles.
const DEBOUNCE: Duration = Duration::from_millis(150);
/// Delay overwriting a just-applied host remote text (e.g. voice-tool clipboard restore)
/// so the remote app's `Ctrl+V` reads the first text before it is restored.
const PASTE_RESTORE_DELAY: Duration = Duration::from_millis(55);
/// Maximum wait for the viewer-side paste fence (`WaitClipSeq`).
pub const PASTE_FENCE_TIMEOUT: Duration = Duration::from_millis(50);
/// Reads again when nothing known was on the clipboard (see `on_settled`).
const RETRIES: u8 = 5;

/// Wrap-safe `u32` sequence comparison: true when `done` has reached or passed `target`.
#[inline]
pub(crate) fn seq_reached(done: u32, target: u32) -> bool {
    done.wrapping_sub(target) < 0x8000_0000
}

/// Lock-free viewer paste-fence state backed by Windows `GetClipboardSequenceNumber`.
pub(crate) struct PasteFence {
    hwnd: AtomicIsize,
    wire_seq: AtomicU32,
    notify: (Mutex<()>, Condvar),
}

impl PasteFence {
    pub(crate) fn new() -> Self {
        Self {
            hwnd: AtomicIsize::new(0),
            wire_seq: AtomicU32::new(unsafe { GetClipboardSequenceNumber() }),
            notify: (Mutex::new(()), Condvar::new()),
        }
    }

    fn set_hwnd(&self, hwnd: isize) {
        self.hwnd.store(hwnd, Ordering::Release);
    }

    pub(crate) fn reset(&self, seq: u32) {
        self.wire_seq.store(seq, Ordering::Release);
        let _g = self.notify.0.lock().unwrap();
        self.notify.1.notify_all();
    }

    pub(crate) fn mark_done(&self, seq: u32) {
        if seq == 0 {
            return;
        }
        let mut cur = self.wire_seq.load(Ordering::Acquire);
        loop {
            if cur != 0 && seq_reached(cur, seq) {
                return;
            }
            match self.wire_seq.compare_exchange_weak(cur, seq, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
        let _g = self.notify.0.lock().unwrap();
        self.notify.1.notify_all();
    }

    /// Lock-free check against `GetClipboardSequenceNumber()`. If local clipboard just
    /// updated, nudges the STA and waits up to `timeout` (capped at 50 ms) until that
    /// sequence has been pushed onto the wire (or skipped).
    pub(crate) fn wait_clip_seq(&self, timeout: Duration) -> bool {
        let target = unsafe { GetClipboardSequenceNumber() };
        if target == 0 {
            return true;
        }
        let done = self.wire_seq.load(Ordering::Acquire);
        if done != 0 && seq_reached(done, target) {
            return true;
        }
        let hwnd = self.hwnd.load(Ordering::Acquire);
        if hwnd != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP_SYNC, WPARAM(0), LPARAM(0));
            }
        }
        let deadline = Instant::now() + timeout.min(PASTE_FENCE_TIMEOUT);
        let (lock, cv) = &self.notify;
        let mut guard = lock.lock().unwrap();
        loop {
            let cur = self.wire_seq.load(Ordering::Acquire);
            if cur != 0 && seq_reached(cur, target) {
                return true;
            }
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return false;
            }
            let (g, res) = cv.wait_timeout(guard, rem).unwrap();
            guard = g;
            if res.timed_out() {
                let cur = self.wire_seq.load(Ordering::Acquire);
                return cur != 0 && seq_reached(cur, target);
            }
        }
    }
}

/// Host-side paste fence: tracks the latest remote `ClipText` wire sequence applied by STA.
#[derive(Default)]
pub(crate) struct AppliedFence {
    applied_seq: AtomicU32,
    notify: (Mutex<()>, Condvar),
}

impl AppliedFence {
    pub(crate) fn mark_applied(&self, seq: u32) {
        if seq == 0 {
            return;
        }
        let mut cur = self.applied_seq.load(Ordering::Acquire);
        loop {
            if cur >= seq {
                return;
            }
            match self.applied_seq.compare_exchange_weak(cur, seq, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
        let _g = self.notify.0.lock().unwrap();
        self.notify.1.notify_all();
    }

    pub(crate) fn wait_applied(&self, target_seq: u32, timeout: Duration) -> bool {
        if target_seq == 0 || self.applied_seq.load(Ordering::Acquire) >= target_seq {
            return true;
        }
        let deadline = Instant::now() + timeout;
        let (lock, cv) = &self.notify;
        let mut guard = lock.lock().unwrap();
        while self.applied_seq.load(Ordering::Acquire) < target_seq {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return false;
            }
            let (g, res) = cv.wait_timeout(guard, rem).unwrap();
            guard = g;
            if res.timed_out() {
                return self.applied_seq.load(Ordering::Acquire) >= target_seq;
            }
        }
        true
    }
}

#[derive(Default)]
pub(crate) struct Selection {
    active: Option<crate::tabs::SessionId>,
    epoch: u64,
    remote_seq: Option<u32>,
}

#[derive(Clone)]
pub(crate) struct TabOwner {
    pub(crate) id: crate::tabs::SessionId,
    selection: Arc<Mutex<Selection>>,
    wake_hwnd: Arc<AtomicIsize>,
}

impl TabOwner {
    pub(crate) fn new(id: crate::tabs::SessionId, selection: Arc<Mutex<Selection>>) -> Self {
        Self { id, selection, wake_hwnd: Arc::new(AtomicIsize::new(0)) }
    }

    pub(crate) fn activate(&self) {
        {
            let mut selected = self.selection.lock().unwrap();
            if selected.active != Some(self.id) {
                selected.epoch = selected.epoch.wrapping_add(1);
                selected.active = Some(self.id);
            }
        }
        // Always nudge the STA on refocus so a copy made while the window was unfocused syncs.
        self.wake();
    }

    pub(crate) fn activate_if_unowned(&self) {
        let changed = {
            let mut selected = self.selection.lock().unwrap();
            if selected.active.is_some() {
                false
            } else {
                selected.epoch = selected.epoch.wrapping_add(1);
                selected.active = Some(self.id);
                true
            }
        };
        if changed {
            self.wake();
        }
    }

    pub(crate) fn set_wake_hwnd(&self, hwnd: isize) {
        self.wake_hwnd.store(hwnd, std::sync::atomic::Ordering::Release);
    }

    fn wake(&self) {
        let hwnd = self.wake_hwnd.load(std::sync::atomic::Ordering::Acquire);
        if hwnd != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP_SYNC, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub(crate) fn release(&self) {
        let mut selected = self.selection.lock().unwrap();
        if selected.active == Some(self.id) {
            selected.active = None;
        }
    }

    fn snapshot(&self) -> Option<(u64, Option<u32>)> {
        // OLE can reenter the STA while another write owns the selection.
        let selected = self.selection.try_lock().ok()?;
        (selected.active == Some(self.id)).then_some((selected.epoch, selected.remote_seq))
    }

    pub(crate) fn epoch(&self) -> Option<u64> {
        self.snapshot().map(|(epoch, _)| epoch)
    }

    /// Acquire only after opening the clipboard, never across retry delays.
    /// Selection changes and the OS commit share this critical section.
    fn commit(&self, epoch: u64) -> Result<MutexGuard<'_, Selection>> {
        let selected = self.selection.try_lock().map_err(|_| anyhow!("clipboard selection changed"))?;
        if selected.active != Some(self.id) || selected.epoch != epoch {
            bail!("clipboard selection expired");
        }
        Ok(selected)
    }
}

type Changes = UnboundedSender<(Content, u64, u32)>;

enum Command {
    Bind(Option<Changes>),
    Set(Changes, Content, u64, u32),
}

struct ThreadState {
    changed: Option<Changes>,
    owner: Option<TabOwner>,
    is_host: bool,
    paste_fence: Arc<PasteFence>,
    applied_fence: Arc<AppliedFence>,
    /// Ignore notifications/timers for a copy made before this binding.
    bind_sequence: u32,
    /// Sequence number last sent to the other side.
    last_sent_seq: Option<u32>,
    incoming: mpsc::Receiver<Command>,
    /// Lightweight text-only dedup: last sent or last set text digest & epoch.
    synced: Option<(u64, u64)>,
    /// When the host STA last wrote remote text (for paste-restore deferral).
    last_remote_text_at: Option<Instant>,
    /// Latest deferred remote text awaiting `RESTORE_TIMER`.
    deferred_set: Option<(Content, u64, u32)>,
    /// The other side's files, as last put on the clipboard here.
    files: Option<IDataObject>,
    /// Reads since the last update that found nothing known.
    retries: u8,
}

impl ThreadState {
    fn epoch(&self) -> Option<u64> {
        self.owner.as_ref().map_or(Some(0), TabOwner::epoch)
    }

    fn changed_epoch(&self) -> Option<(u64, u32)> {
        self.changed.as_ref()?;
        let sequence = unsafe { GetClipboardSequenceNumber() };
        if sequence == self.bind_sequence || Some(sequence) == self.last_sent_seq {
            return None;
        }
        let Some(owner) = &self.owner else { return Some((0, sequence)) };
        let (epoch, remote_seq) = owner.snapshot()?;
        (Some(sequence) != remote_seq).then_some((epoch, sequence))
    }
}

/// Whether the clipboard still holds the other side's files set here.
fn holds_ours() -> bool {
    // S_FALSE when it is not: the windows crate's wrapper calls that success.
    windows_core::link!("ole32.dll" "system" fn OleIsCurrentClipboard(pdataobj: *mut core::ffi::c_void) -> windows_core::HRESULT);
    let files = TS.with_borrow(|ts| ts.as_ref()?.files.clone());
    files.is_some_and(|d| unsafe { OleIsCurrentClipboard(d.as_raw()) } == S_OK)
}

thread_local! {
    static TS: RefCell<Option<ThreadState>> = const { RefCell::new(None) };
}

/// The clipboard thread. Dropping it stops the thread.
pub struct Clipboard {
    hwnd: isize,
    set_tx: mpsc::Sender<Command>,
    paste_fence: Arc<PasteFence>,
    applied_fence: Arc<AppliedFence>,
    thread: Option<JoinHandle<()>>,
}

impl Clipboard {
    pub(crate) fn start_with_fence(
        service: bool,
        owner: Option<TabOwner>,
        is_host: bool,
        paste_fence: Arc<PasteFence>,
    ) -> Result<Clipboard> {
        SERVICE.store(service, Ordering::Relaxed);
        let applied_fence = Arc::new(AppliedFence::default());
        let (set_tx, set_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<isize>>();
        let sink = crate::session_log::current();
        let thread_paste = paste_fence.clone();
        let thread_applied = applied_fence.clone();
        let thread = std::thread::Builder::new().name("clipboard".into()).spawn(move || crate::session_log::thread(sink, || {
            // The OLE clipboard (the other side's files) needs a single-threaded apartment.
            let ole = unsafe { OleInitialize(None) };
            if let Err(e) = &ole {
                log!("clipboard: OleInitialize: {e}; files cannot be pasted here");
            }
            let hwnd = match create_window() {
                Ok(h) => h,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            thread_paste.set_hwnd(hwnd.0 as isize);
            if let Some(owner) = &owner {
                owner.set_wake_hwnd(hwnd.0 as isize);
            }
            TS.set(Some(ThreadState {
                changed: None,
                owner,
                is_host,
                paste_fence: thread_paste,
                applied_fence: thread_applied,
                bind_sequence: 0,
                last_sent_seq: None,
                incoming: set_rx,
                synced: None,
                last_remote_text_at: None,
                deferred_set: None,
                files: None,
                retries: 0,
            }));
            let _ = ready_tx.send(Ok(hwnd.0 as isize));
            unsafe {
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    DispatchMessageW(&msg);
                }
                if ole.is_ok() {
                    OleUninitialize();
                }
            }
        }))?;
        let hwnd = ready_rx.recv().map_err(|_| anyhow!("clipboard thread ended"))??;
        Ok(Clipboard { hwnd, set_tx, paste_fence, applied_fence, thread: Some(thread) })
    }

    fn post(&self, cmd: Command) -> Result<()> {
        self.set_tx.send(cmd).map_err(|_| anyhow!("clipboard thread ended"))?;
        unsafe { PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_APP_SET, WPARAM(0), LPARAM(0))? };
        Ok(())
    }

    /// A bind (or disconnect) invalidates the previous channel on the STA.
    pub fn bind(&self, changed: Option<Changes>) -> Result<()> {
        self.post(Command::Bind(changed))
    }

    pub(crate) fn set_with_seq(&self, binding: &Changes, c: Content, epoch: u64, wire_seq: u32) -> Result<()> {
        self.post(Command::Set(binding.clone(), c, epoch, wire_seq))
    }

    pub(crate) fn mark_wire_sent(&self, win_seq: u32) {
        self.paste_fence.mark_done(win_seq);
    }

    pub(crate) fn applied_fence(&self) -> Arc<AppliedFence> {
        self.applied_fence.clone()
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            if tokio::runtime::Handle::try_current().is_ok() {
                let _ = std::thread::Builder::new().name("clipboard-join".into()).spawn(crate::session_log::log_worker(move || {
                    let _ = t.join();
                }));
            } else {
                let _ = t.join();
            }
        }
    }
}

fn create_window() -> Result<HWND> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let class = w!("remote-control-clipboard");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: class, ..Default::default() };
        // Fails harmlessly when an earlier session registered it.
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!(""),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(inst.into()),
            None,
        )?;
        AddClipboardFormatListener(hwnd)?;
        Ok(hwnd)
    }
}

/// The clipboard is shared by every program; another one may hold it for a moment.
fn open_retry(hwnd: HWND, attempts: usize, delay: Duration) -> Result<()> {
    for i in 0..attempts {
        if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
            return Ok(());
        }
        if i + 1 < attempts {
            std::thread::sleep(delay);
        }
    }
    bail!("the clipboard stayed busy")
}

fn open(hwnd: HWND) -> Result<()> {
    open_retry(hwnd, 20, Duration::from_millis(25))
}

fn open_fast(hwnd: HWND) -> Result<()> {
    for &ms in &[1u64, 2, 4, 8, 15] {
        if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(ms));
    }
    if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
        return Ok(());
    }
    bail!("the clipboard stayed busy")
}

fn open_ui(hwnd: HWND) -> Result<()> {
    open_retry(hwnd, 6, Duration::from_millis(5))
}

/// Borrow clipboard memory only while locked; the callback cannot return a borrowed slice.
fn with_global_bytes<T>(h: HANDLE, read: impl FnOnce(&[u8]) -> T) -> Result<T> {
    let g = HGLOBAL(h.0);
    unsafe {
        let p = GlobalLock(g).cast::<u8>();
        if p.is_null() { return Err(windows::core::Error::from_thread().into()); }
        let r = read(std::slice::from_raw_parts(p, GlobalSize(g)));
        let _ = GlobalUnlock(g);
        Ok(r)
    }
}

fn unicode_text() -> Result<Option<String>> {
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32) }.is_err() {
        return Ok(None);
    }
    let h = unsafe { GetClipboardData(CF_UNICODETEXT.0 as u32) }?;
    with_global_bytes(h, |bytes| {
        // GlobalLock returns naturally aligned storage; Windows UTF-16 is little-endian.
        let units = unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<u16>(), bytes.len() / 2) };
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    })
}

pub(crate) fn get_text(hwnd: HWND) -> Result<Option<String>> {
    open_ui(hwnd)?;
    let result = unicode_text();
    unsafe {
        let _ = CloseClipboard();
    }
    result
}

pub(crate) fn set_text(hwnd: HWND, text: String) -> Result<()> {
    replace_clipboard(hwnd, true, None, || write_text(&text))
}

fn read_text_fast(hwnd: HWND) -> Result<Option<String>> {
    open_fast(hwnd)?;
    let r = (|| unsafe {
        if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
            return Ok(None);
        }
        let Some(text) = unicode_text()? else { return Ok(None) };
        if text.is_empty() || text.len() > MAX_TEXT {
            return Ok(None);
        }
        Ok(Some(text))
    })();
    unsafe {
        let _ = CloseClipboard();
    }
    r
}

fn read(hwnd: HWND) -> Result<Option<Content>> {
    open(hwnd)?;
    let r = (|| unsafe {
        if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
            let h = GetClipboardData(CF_HDROP.0 as u32).context("no file list")?;
            let (paths, len) = with_global_bytes(h, |b| (clipfiles::dropfiles_paths(b), b.len()))?;
            if !paths.is_empty() {
                return Ok(Some(Content::Files(paths)));
            }
            log!("clipboard: an empty or unreadable list of copied files ({len} bytes)");
        }
        if let Some(text) = unicode_text()? {
            if text.len() > MAX_TEXT {
                bail!("text of {} bytes is too long to send", text.len());
            }
            return Ok(Some(Content::Text(text)));
        }
        for f in [CF_DIBV5, CF_DIB] {
            if IsClipboardFormatAvailable(f.0 as u32).is_ok()
                && let Ok(h) = GetClipboardData(f.0 as u32)
            {
                match with_global_bytes(h, dib_to_image) {
                    Ok(image) => return Ok(Some(Content::Image(image?))),
                    Err(e) => log!("clipboard: could not lock bitmap format {}: {e:#}", f.0),
                }
            }
        }
        Ok(None)
    })();
    unsafe {
        let _ = CloseClipboard();
    }
    r
}

/// Copied files on the clipboard, one path per line on stdout (`remote-control
/// clip-files`). Run as the user by a host running as SYSTEM, which Windows
/// does not show the files that programs copy through OLE (Explorer, for one).
pub fn print_copied_files() -> Result<()> {
    open(HWND::default())?;
    let paths = unsafe {
        let files = if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
            GetClipboardData(CF_HDROP.0 as u32).map_err(anyhow::Error::from)
                .and_then(|h| with_global_bytes(h, clipfiles::dropfiles_paths))
        } else { Ok(Vec::new()) };
        let _ = CloseClipboard();
        files?
    };
    let out: String = paths.iter().map(|p| format!("{}\n", p.display())).collect();
    std::io::Write::write_all(&mut std::io::stdout(), out.as_bytes())?;
    Ok(())
}

/// Files the user copied, for a host running as SYSTEM: Windows does not show
/// it what programs copy through OLE, nor tell it which formats those are.
fn user_files() -> Option<Vec<PathBuf>> {
    match crate::term_proc::self_as_user("clip-files", Duration::from_secs(3)) {
        Ok(out) => {
            let paths: Vec<PathBuf> = String::from_utf8_lossy(&out).lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect();
            (!paths.is_empty()).then_some(paths)
        }
        Err(e) => {
            log!("clipboard: could not look for copied files as the user: {e:#}");
            None
        }
    }
}

/// Copies an opaque RGBA image to the Windows clipboard in both `CF_DIB` and
/// `"PNG"` formats so chat apps (WeChat, QQ, Telegram, etc.) and image editors
/// paste it cleanly.
pub fn copy_image(hwnd: HWND, img: &Image) -> Result<()> {
    let png = png_encode(img)?;
    let cf_png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    replace_clipboard(hwnd, false, None, || {
        write_dib(img)?;
        if cf_png != 0 && let Err(e) = write_global(cf_png, png.len(), |out| out.copy_from_slice(&png)) {
            log!("clipboard: copied DIB, but could not publish optional PNG: {e:#}");
        }
        Ok(())
    })
}

fn write(hwnd: HWND, c: &Content, epoch: u64) -> Result<()> {
    let owner = TS.with_borrow(|ts| ts.as_ref()?.owner.clone());
    let grant = owner.as_ref().map(|tab| (tab, epoch));
    match c {
        Content::Text(t) => replace_clipboard(hwnd, false, grant, || write_text(t)),
        Content::Image(i) => replace_clipboard(hwnd, false, grant, || write_dib(i)),
        Content::Remote(r) => {
            let obj = clipfiles::data_object(r.src.clone(), r.entries.clone());
            let mut tries = 0;
            loop {
                if let Some(tab) = &owner {
                    // Validate ownership before entering OleSetClipboard; never hold the
                    // selection lock across OLE calls that can re-enter the STA pump.
                    drop(tab.commit(epoch)?);
                }
                let result = unsafe { OleSetClipboard(&obj) };
                if result.is_ok() {
                    if let Some(tab) = &owner {
                        let mut selected = tab.selection.lock().unwrap();
                        if selected.active == Some(tab.id) && selected.epoch == epoch {
                            selected.remote_seq = Some(unsafe { GetClipboardSequenceNumber() });
                        }
                    }
                    break;
                }
                let Err(e) = result else { unreachable!() };
                tries += 1;
                if tries == 20 {
                    bail!("OleSetClipboard: {e}");
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            TS.with_borrow_mut(|ts| {
                if let Some(ts) = ts {
                    ts.files = Some(obj);
                }
            });
            Ok(())
        }
        Content::Files(_) => bail!("files copied here are not set here"),
    }
}

fn replace_clipboard(
    hwnd: HWND, ui_budget: bool, grant: Option<(&TabOwner, u64)>, write: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if ui_budget { open_ui(hwnd)?; } else { open(hwnd)?; }
    let result = match grant {
        Some((tab, epoch)) => match tab.commit(epoch) {
            Ok(mut selected) => {
                let result = unsafe { EmptyClipboard() }.map_err(anyhow::Error::from).and_then(|_| write());
                if result.is_ok() {
                    selected.remote_seq = Some(unsafe { GetClipboardSequenceNumber() });
                }
                result
            }
            Err(e) => Err(anyhow!("{e}")),
        },
        None => unsafe { EmptyClipboard() }.map_err(anyhow::Error::from).and_then(|_| write()),
    };
    unsafe { let _ = CloseClipboard(); }
    result
}

fn write_text(text: &str) -> Result<()> {
    write_global(CF_UNICODETEXT.0 as u32, (text.encode_utf16().count() + 1) * 2, |out| {
        for (u, dst) in text.encode_utf16().chain([0]).zip(out.chunks_exact_mut(2)) {
            dst.copy_from_slice(&u.to_le_bytes());
        }
    })
}

fn write_dib(img: &Image) -> Result<()> {
    write_global(CF_DIB.0 as u32, dib_size(img), |out| fill_dib(img, out))
}

// SetClipboardData takes ownership only on success. Zero the allocation (including
// allocator padding) before passing a mutable byte slice to the format encoder.
fn write_global(format: u32, size: usize, fill: impl FnOnce(&mut [u8])) -> Result<()> {
    unsafe {
        let g = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size)?;
        let p = GlobalLock(g).cast::<u8>();
        if p.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(g));
            return Err(error.into());
        }
        fill(std::slice::from_raw_parts_mut(p, size));
        let _ = GlobalUnlock(g);
        if let Err(e) = SetClipboardData(format, Some(HANDLE(g.0))) {
            let _ = GlobalFree(Some(g));
            return Err(e.into());
        }
        Ok(())
    }
}

fn send_content(content: Content, epoch: u64, sequence: u32) {
    let text_digest = content.text_digest();
    TS.with_borrow_mut(|ts| {
        let Some(ts) = ts else { return };
        if ts.epoch() != Some(epoch) {
            ts.paste_fence.mark_done(sequence);
            return;
        }
        if let Some(digest) = text_digest && ts.synced == Some((digest, epoch)) {
            ts.last_sent_seq = Some(sequence);
            ts.paste_fence.mark_done(sequence);
            return;
        }
        let sent = ts.changed.as_ref().is_some_and(|changed| changed.send((content, epoch, sequence)).is_ok());
        if sent {
            ts.last_sent_seq = Some(sequence);
            ts.synced = text_digest.map(|digest| (digest, epoch));
        } else {
            ts.paste_fence.mark_done(sequence);
        }
    });
}

fn try_send_text_now(hwnd: HWND) -> bool {
    let Some((epoch, sequence)) = TS.with_borrow(|ts| ts.as_ref()?.changed_epoch()) else {
        let seq = unsafe { GetClipboardSequenceNumber() };
        TS.with_borrow(|ts| {
            if let Some(ts) = ts && ts.last_sent_seq != Some(seq) {
                ts.paste_fence.mark_done(seq);
            }
        });
        return true;
    };
    if unsafe { GetClipboardOwner() }.is_ok_and(|o| o == hwnd) || holds_ours() {
        TS.with_borrow(|ts| if let Some(ts) = ts { ts.paste_fence.mark_done(sequence); });
        return true;
    }
    let text_only = unsafe {
        IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok()
            && IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_err()
    };
    if !text_only {
        return false;
    }
    match read_text_fast(hwnd) {
        Ok(Some(text)) => {
            unsafe { let _ = KillTimer(Some(hwnd), DEBOUNCE_TIMER); }
            send_content(Content::Text(text), epoch, sequence);
            true
        }
        Ok(None) | Err(_) => false,
    }
}

fn on_settled(hwnd: HWND) {
    let Some((epoch, sequence)) = TS.with_borrow(|ts| ts.as_ref()?.changed_epoch()) else {
        let seq = unsafe { GetClipboardSequenceNumber() };
        TS.with_borrow(|ts| {
            if let Some(ts) = ts && ts.last_sent_seq != Some(seq) {
                ts.paste_fence.mark_done(seq);
            }
        });
        return;
    };
    // Our own write: the other side has it already.
    if unsafe { GetClipboardOwner() }.is_ok_and(|o| o == hwnd) || holds_ours() {
        TS.with_borrow(|ts| if let Some(ts) = ts { ts.paste_fence.mark_done(sequence); });
        return;
    }
    let content = match read(hwnd).map(|content| {
        content.or_else(|| {
            if SERVICE.load(std::sync::atomic::Ordering::Relaxed) { user_files().map(Content::Files) }
            else { None }
        })
    }) {
        Ok(Some(c)) => c,
        Ok(None) => {
            // Programs that copy through OLE (PowerShell's Set-Clipboard, for
            // one) list the real formats a moment after the first update, and
            // a host running as SYSTEM is not told again: look once more.
            let again = TS.with_borrow_mut(|ts| {
                let ts = ts.as_mut()?;
                ts.retries += 1;
                (ts.retries <= RETRIES).then_some(ts.retries)
            });
            if let Some(n) = again {
                unsafe { SetTimer(Some(hwnd), DEBOUNCE_TIMER, (DEBOUNCE.as_millis() as u32) << n, None) };
            } else {
                TS.with_borrow(|ts| if let Some(ts) = ts { ts.paste_fence.mark_done(sequence); });
            }
            return;
        }
        Err(e) => {
            TS.with_borrow(|ts| if let Some(ts) = ts { ts.paste_fence.mark_done(sequence); });
            return log!("clipboard: not sent: {e:#}");
        }
    };
    send_content(content, epoch, sequence);
}

/// OLE can re-enter the message pump; don't hold a RefCell borrow across a clear.
fn clear_owned_files() {
    let owner = TS.with_borrow(|ts| ts.as_ref()?.owner.clone());
    if holds_ours() {
        if let Err(e) = unsafe { OleSetClipboard(None) } {
            log!("clipboard: could not clear remote files: {e}");
            return;
        }
        if let Some(owner) = owner {
            let mut selected = owner.selection.lock().unwrap();
            selected.remote_seq = Some(unsafe { GetClipboardSequenceNumber() });
        }
    }
    TS.with_borrow_mut(|ts| {
        if let Some(ts) = ts { ts.files = None; }
    });
}

/// Coalesce pending data, never across a disconnect or a writer change.
fn take_current_set(hwnd: HWND) -> Option<(Content, u64, u32)> {
    let mut pending: Option<(Content, u64, u32)> = None;
    while let Some(cmd) = TS.with_borrow(|ts| ts.as_ref()?.incoming.try_recv().ok()) {
        match cmd {
            Command::Bind(changed) => {
                if let Some((_, _, old_seq)) = pending.take() && old_seq != 0 {
                    TS.with_borrow(|ts| if let Some(ts) = ts { ts.applied_fence.mark_applied(old_seq); });
                }
                clear_owned_files();
                unsafe {
                    let _ = KillTimer(Some(hwnd), DEBOUNCE_TIMER);
                    let _ = KillTimer(Some(hwnd), RESTORE_TIMER);
                }
                TS.with_borrow_mut(|ts| {
                    let ts = ts.as_mut().expect("clipboard thread running");
                    if let Some((_, _, old_seq)) = ts.deferred_set.take() && old_seq != 0 {
                        ts.applied_fence.mark_applied(old_seq);
                    }
                    ts.changed = changed;
                    ts.bind_sequence = unsafe { GetClipboardSequenceNumber() };
                    ts.paste_fence.reset(ts.bind_sequence);
                    ts.last_sent_seq = None;
                    ts.synced = None;
                    ts.last_remote_text_at = None;
                    ts.retries = 0;
                });
            }
            Command::Set(source, c, epoch, wire_seq) => {
                let valid = TS.with_borrow(|ts| ts.as_ref().is_some_and(|ts| {
                    ts.epoch() == Some(epoch)
                        && ts.changed.as_ref().is_some_and(|active| active.same_channel(&source))
                }));
                if valid {
                    if let Some((_, _, old_seq)) = pending.replace((c, epoch, wire_seq)) && old_seq != 0 {
                        TS.with_borrow(|ts| if let Some(ts) = ts { ts.applied_fence.mark_applied(old_seq); });
                    }
                } else if wire_seq != 0 {
                    TS.with_borrow(|ts| if let Some(ts) = ts { ts.applied_fence.mark_applied(wire_seq); });
                }
            }
        }
    }
    match pending {
        Some((c, epoch, wire_seq)) if TS.with_borrow(|ts| ts.as_ref()?.epoch()) == Some(epoch) => {
            Some((c, epoch, wire_seq))
        }
        Some((_, _, wire_seq)) => {
            if wire_seq != 0 {
                TS.with_borrow(|ts| if let Some(ts) = ts { ts.applied_fence.mark_applied(wire_seq); });
            }
            None
        }
        None => None,
    }
}

fn apply_set(hwnd: HWND, c: Content, epoch: u64, wire_seq: u32) {
    let is_text = matches!(c, Content::Text(_));
    match write(hwnd, &c, epoch) {
        Ok(()) => {
            let seq = unsafe { GetClipboardSequenceNumber() };
            TS.with_borrow_mut(|ts| {
                if let Some(ts) = ts {
                    ts.last_sent_seq = None;
                    ts.synced = c.text_digest().map(|d| (d, epoch));
                    if ts.is_host && is_text {
                        ts.last_remote_text_at = Some(Instant::now());
                    }
                    ts.paste_fence.mark_done(seq);
                    if wire_seq != 0 {
                        ts.applied_fence.mark_applied(wire_seq);
                    }
                }
            });
            log!("clipboard: set {}", c.describe());
        }
        Err(e) => {
            if wire_seq != 0 {
                TS.with_borrow(|ts| if let Some(ts) = ts { ts.applied_fence.mark_applied(wire_seq); });
            }
            log!("clipboard: could not set {}: {e:#}", c.describe());
        }
    }
}

fn on_set(hwnd: HWND) {
    let Some((c, epoch, wire_seq)) = take_current_set(hwnd) else { return };
    let mut item = Some((c, epoch, wire_seq));
    let defer_ms = TS.with_borrow_mut(|ts| {
        let ts = ts.as_mut()?;
        let is_text = matches!(item.as_ref().unwrap().0, Content::Text(_));
        if !ts.is_host || !is_text {
            if let Some((_, _, old_seq)) = ts.deferred_set.take() && old_seq != 0 {
                ts.applied_fence.mark_applied(old_seq);
            }
            return None;
        }
        let elapsed = ts.last_remote_text_at?.elapsed();
        if elapsed < PASTE_RESTORE_DELAY {
            let wait = (PASTE_RESTORE_DELAY - elapsed).as_millis().max(1) as u32;
            if let Some((_, _, old_seq)) = ts.deferred_set.replace(item.take().unwrap()) && old_seq != 0 {
                ts.applied_fence.mark_applied(old_seq);
            }
            return Some(wait);
        }
        None
    });
    if let Some(wait) = defer_ms {
        unsafe { SetTimer(Some(hwnd), RESTORE_TIMER, wait, None) };
        return;
    }
    unsafe { let _ = KillTimer(Some(hwnd), RESTORE_TIMER); }
    if let Some((c, epoch, wire_seq)) = item {
        apply_set(hwnd, c, epoch, wire_seq);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLIPBOARDUPDATE => {
            TS.with_borrow_mut(|ts| {
                if let Some(ts) = ts {
                    ts.retries = 0;
                }
            });
            if !try_send_text_now(hwnd) {
                unsafe {
                    SetTimer(Some(hwnd), DEBOUNCE_TIMER, DEBOUNCE.as_millis() as u32, None);
                }
            }
        }
        WM_TIMER if wparam.0 == DEBOUNCE_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), DEBOUNCE_TIMER);
            }
            on_settled(hwnd);
        }
        WM_TIMER if wparam.0 == RESTORE_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), RESTORE_TIMER);
            }
            let deferred = TS.with_borrow_mut(|ts| {
                let ts = ts.as_mut()?;
                let (c, epoch, wire_seq) = ts.deferred_set.take()?;
                if ts.epoch() == Some(epoch) {
                    Some((c, epoch, wire_seq))
                } else {
                    if wire_seq != 0 {
                        ts.applied_fence.mark_applied(wire_seq);
                    }
                    None
                }
            });
            if let Some((c, epoch, wire_seq)) = deferred {
                apply_set(hwnd, c, epoch, wire_seq);
            }
        }
        WM_APP_SET => on_set(hwnd),
        WM_APP_SYNC => {
            if !try_send_text_now(hwnd) {
                on_settled(hwnd);
            }
        }
        WM_DESTROY => unsafe {
            let _ = RemoveClipboardFormatListener(hwnd);
            // The other side's files cannot be pasted once the session is over.
            clear_owned_files();
            TS.with_borrow(|ts| {
                if let Some(ts) = ts {
                    ts.paste_fence.set_hwnd(0);
                    if let Some(owner) = ts.owner.as_ref() {
                        owner.set_wake_hwnd(0);
                    }
                }
            });
            TS.set(None);
            PostQuitMessage(0);
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebind_discards_queued_and_late_old_writes_before_touching_clipboard() {
        // Drive the real STA command queue without setting the system clipboard.
        let hwnd = create_window().unwrap();
        let (tx, incoming) = mpsc::channel();
        let (old, _old_rx) = tokio::sync::mpsc::unbounded_channel();
        let (new, _new_rx) = tokio::sync::mpsc::unbounded_channel();
        TS.set(Some(ThreadState {
            changed: None,
            owner: None,
            is_host: false,
            paste_fence: Arc::new(PasteFence::new()),
            applied_fence: Arc::new(AppliedFence::default()),
            bind_sequence: 0,
            last_sent_seq: None,
            incoming,
            synced: None,
            last_remote_text_at: None,
            deferred_set: None,
            files: None,
            retries: 0,
        }));
        let put = |binding: &Changes, text: &str| {
            tx.send(Command::Set(binding.clone(), Content::Text(text.into()), 0, 0)).unwrap();
        };
        tx.send(Command::Bind(Some(old.clone()))).unwrap();
        put(&old, "queued before disconnect");
        tx.send(Command::Bind(None)).unwrap();
        put(&old, "completed after disconnect");
        assert!(take_current_set(hwnd).is_none());
        tx.send(Command::Bind(Some(new.clone()))).unwrap();
        put(&new, "first");
        put(&new, "newest");
        put(&old, "completed after rebind");
        assert_eq!(take_current_set(hwnd), Some((Content::Text("newest".into()), 0, 0)));
        assert!(!holds_ours());
        unsafe { DestroyWindow(hwnd).unwrap(); }
    }

    #[test]
    fn sta_owner_check_drops_late_queued_write_from_inactive_tab() {
        let hwnd = create_window().unwrap();
        let (tx, incoming) = mpsc::channel();
        let (chan, _rx) = tokio::sync::mpsc::unbounded_channel();
        let owner = TabOwner::new(crate::tabs::SessionId(1), Arc::default());
        owner.activate();
        let old = owner.epoch().unwrap();
        TS.set(Some(ThreadState {
            changed: None,
            owner: Some(owner.clone()),
            is_host: false,
            paste_fence: Arc::new(PasteFence::new()),
            applied_fence: Arc::new(AppliedFence::default()),
            bind_sequence: 0,
            last_sent_seq: None,
            incoming,
            synced: None,
            last_remote_text_at: None,
            deferred_set: None,
            files: None,
            retries: 0,
        }));
        tx.send(Command::Bind(Some(chan.clone()))).unwrap();
        tx.send(Command::Set(chan.clone(), Content::Text("while active".into()), old, 1)).unwrap();
        // Tab switched away before STA drains the queued write.
        owner.release();
        assert!(take_current_set(hwnd).is_none());
        // Switching back allows fresh writes.
        owner.activate();
        let new = owner.epoch().unwrap();
        assert_ne!(old, new);
        assert!(owner.commit(old).is_err());
        tx.send(Command::Set(chan.clone(), Content::Text("stale".into()), old, 2)).unwrap();
        assert!(take_current_set(hwnd).is_none());
        tx.send(Command::Set(chan, Content::Text("active again".into()), new, 3)).unwrap();
        assert_eq!(take_current_set(hwnd), Some((Content::Text("active again".into()), new, 3)));
        unsafe { DestroyWindow(hwnd).unwrap(); }
    }

    #[test]
    fn activate_if_unowned_claims_idle_without_stealing_active_tab() {
        let selection = Arc::new(Mutex::new(Selection::default()));
        let first = TabOwner::new(crate::tabs::SessionId(1), selection.clone());
        let second = TabOwner::new(crate::tabs::SessionId(2), selection.clone());

        first.activate_if_unowned();
        let first_epoch = first.epoch().unwrap();
        assert_eq!(selection.lock().unwrap().active, Some(first.id));

        second.activate_if_unowned();
        assert_eq!(selection.lock().unwrap().active, Some(first.id));
        assert_eq!(second.epoch(), None);

        first.release();
        second.activate_if_unowned();
        assert_eq!(selection.lock().unwrap().active, Some(second.id));
        assert!(second.epoch().unwrap() > first_epoch);
    }

    fn probe_state(owner: Option<TabOwner>, bind_sequence: u32, last_sent_seq: Option<u32>) -> ThreadState {
        let (changed, _rx) = tokio::sync::mpsc::unbounded_channel();
        let (_tx, incoming) = mpsc::channel();
        ThreadState {
            changed: Some(changed),
            owner,
            is_host: false,
            paste_fence: Arc::new(PasteFence::new()),
            applied_fence: Arc::new(AppliedFence::default()),
            bind_sequence,
            last_sent_seq,
            incoming,
            synced: None,
            last_remote_text_at: None,
            deferred_set: None,
            files: None,
            retries: 0,
        }
    }

    #[test]
    fn seq_reached_handles_u32_wrap_and_applied_fence_unblocks() {
        assert!(seq_reached(5, 5));
        assert!(seq_reached(6, 5));
        assert!(!seq_reached(4, 5));
        assert!(seq_reached(0, u32::MAX));
        assert!(!seq_reached(u32::MAX, 0));

        let fence = Arc::new(AppliedFence::default());
        assert!(fence.wait_applied(0, Duration::from_millis(5)));
        fence.mark_applied(7);
        assert!(fence.wait_applied(7, Duration::from_millis(5)));
        assert!(!fence.wait_applied(8, Duration::from_millis(5)));
    }

    #[test]
    fn remote_sequence_blocks_echo_but_local_sequence_passes() {
        let sequence = unsafe { GetClipboardSequenceNumber() };
        let selection = Arc::new(Mutex::new(Selection::default()));
        let owner = TabOwner::new(crate::tabs::SessionId(3), selection.clone());
        owner.activate();
        selection.lock().unwrap().remote_seq = Some(sequence);
        let state = probe_state(Some(owner.clone()), sequence.wrapping_sub(1), None);
        assert_eq!(state.changed_epoch(), None);

        selection.lock().unwrap().remote_seq = Some(sequence.wrapping_sub(1));
        assert_eq!(state.changed_epoch(), Some((owner.epoch().unwrap(), sequence)));
    }

    #[test]
    fn last_sent_sequence_blocks_a_b_a_but_allows_updated_sequence() {
        let sequence = unsafe { GetClipboardSequenceNumber() };
        let mut state = probe_state(None, sequence.wrapping_sub(1), Some(sequence));
        assert_eq!(state.changed_epoch(), None);

        state.last_sent_seq = Some(sequence.wrapping_sub(1));
        assert_eq!(state.changed_epoch(), Some((0, sequence)));
    }

    #[test]
    fn bind_sequence_still_blocks_the_pre_bind_clipboard() {
        let sequence = unsafe { GetClipboardSequenceNumber() };
        let mut state = probe_state(None, sequence, None);
        assert_eq!(state.changed_epoch(), None);

        state.bind_sequence = sequence.wrapping_sub(1);
        assert_eq!(state.changed_epoch(), Some((0, sequence)));
    }

    fn sample(w: u32, h: u32) -> Image {
        let rgba = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 256) as u8, 200, (i % 3 * 100) as u8]).collect();
        Image { width: w, height: h, rgba }
    }

    #[test]
    fn png_round_trip() {
        let img = sample(37, 21);
        let png = png_encode(&img).unwrap();
        assert_eq!(png_decode(&png).unwrap(), img);
        let c = Content::Image(img.clone());
        let (f, b) = c.encode().unwrap();
        assert_eq!(Content::decode(f, &b).unwrap(), c);
    }

    #[test]
    fn text_round_trip() {
        let c = Content::Text("剪贴板 clipboard ✓".into());
        let (f, b) = c.encode().unwrap();
        assert_eq!(f, FORMAT_TEXT);
        assert_eq!(Content::decode(f, &b).unwrap(), c);
        assert!(Content::decode(9, &b).is_err());
    }

    #[test]
    fn short_dib_header_is_an_error() {
        for len in 12..16 {
            let mut data = vec![0; len];
            data[..4].copy_from_slice(&40u32.to_le_bytes());
            assert!(dib_to_image(&data).is_err());
        }
    }

    #[test]
    fn dib_round_trip_and_orientation() {
        let img = sample(5, 3);
        let dib = image_to_dib(&img);
        assert_eq!(dib.len(), 40 + 5 * 3 * 4);
        assert_eq!(dib_to_image(&dib).unwrap(), img);
        // Bottom-up: the first stored row is the image's last.
        assert_eq!(&dib[40..44], &[img.rgba[2 * 20 + 2], img.rgba[2 * 20 + 1], img.rgba[2 * 20], img.rgba[2 * 20 + 3]]);
    }

    #[test]
    fn dib_24_bit_top_down_and_no_alpha() {
        // 2x2, 24 bits: rows padded to 8 bytes; negative height = top-down.
        let mut dib = image_to_dib(&sample(1, 1))[..40].to_vec();
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&(-2i32).to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        dib.extend_from_slice(&[1, 2, 3, 4, 5, 6, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0]);
        let img = dib_to_image(&dib).unwrap();
        assert_eq!(img.rgba, vec![3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255]);
        // 32 bits with every alpha byte 0: opaque.
        let mut flat = sample(2, 1);
        for p in flat.rgba.chunks_exact_mut(4) {
            p[3] = 0;
        }
        let img = dib_to_image(&image_to_dib(&flat)).unwrap();
        assert!(img.rgba.chunks_exact(4).all(|p| p[3] == 255));
    }

    #[test]
    fn dib_bitfields_and_refusals() {
        let img = sample(2, 2);
        let plain = image_to_dib(&img);
        let mut bf = plain[..40].to_vec();
        bf[16..20].copy_from_slice(&3u32.to_le_bytes());
        for m in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF] {
            bf.extend_from_slice(&m.to_le_bytes());
        }
        bf.extend_from_slice(&plain[40..]);
        assert_eq!(dib_to_image(&bf).unwrap(), img);
        let mut odd = bf.clone();
        odd[40..44].copy_from_slice(&0x0000_00FFu32.to_le_bytes());
        assert!(dib_to_image(&odd).is_err());
        let mut eight = plain.clone();
        eight[14..16].copy_from_slice(&8u16.to_le_bytes());
        assert!(dib_to_image(&eight).is_err());
        assert!(dib_to_image(&plain[..50]).is_err());
        let mut huge = plain.clone();
        huge[4..8].copy_from_slice(&100_000i32.to_le_bytes());
        huge[8..12].copy_from_slice(&100_000i32.to_le_bytes());
        assert!(dib_to_image(&huge).is_err());
    }
}
