//! Attended Xorg host. Call only after the peer and this session have been
//! approved locally. A lock, layout change or loss of the session ends sharing.
#[path = "x11_clipboard.rs"]
mod clipboard;
#[cfg(test)]
#[path = "x11_clipfiles_tests.rs"]
mod clipfiles_tests;
#[path = "x11_image.rs"]
mod image;
#[path = "x11_input.rs"]
pub(crate) mod controls;

use std::{
    cell::Cell,
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::{Arc, atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering}},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use tokio::sync::{mpsc::{Receiver, Sender, error::{TryRecvError, TrySendError}}, watch};
use x11rb::{
    connection::Connection,
    protocol::{
        Event as XEvent,
        dpms,
        randr::{ConnectionExt as _, NotifyMask},
        screensaver::{self, ConnectionExt as _},
        xfixes::{ConnectionExt as _, CursorNotifyMask},
        xkb::ConnectionExt as _,
        xproto::{ConnectionExt as _, ScreenSaver},
    },
    rust_connection::RustConnection,
};

use crate::{
    host::{CaptureSink, ClipboardWrite, CursorShape, CursorSync, Input, InputReceiver, LocalClip},
    input,
    proto::{CursorImage, MAX_CURSOR_SIDE, Msg},
    wayland::Locked,
};

fn native_display(session: &str, display: &str, wayland: bool) -> bool {
    let Some(number) = display.strip_prefix(':') else { return false };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    session == "x11" && !wayland && match number.split_once('.') {
        Some((server, screen)) => digits(server) && digits(screen),
        None => digits(number),
    }
}

fn local_session() -> Result<()> {
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let display = std::env::var("DISPLAY").unwrap_or_default();
    ensure!(native_display(&session, &display, std::env::var_os("WAYLAND_DISPLAY").is_some()),
        "Xorg sharing requires a local X11 session; Wayland must use the portal");
    Ok(())
}

fn open_native_x11_lock() -> Option<(RustConnection, controls::XkbLockMap)> {
    local_session().ok()?;
    let (conn, _) = RustConnection::connect(None).ok()?;
    if conn.query_extension(b"XWAYLAND").ok()?.reply().ok()?.present {
        return None;
    }
    if !conn.xkb_use_extension(1, 0).ok()?.reply().ok()?.supported {
        return None;
    }
    let map = controls::XkbLockMap::probe(&conn).ok()?;
    Some((conn, map))
}

pub(crate) fn viewer_lock_keys_supported() -> u8 {
    open_native_x11_lock().map_or(0, |(_, map)| map.supported_mask())
}

pub(crate) fn viewer_lock_keys() -> Option<(u8, u8)> {
    let (conn, map) = open_native_x11_lock()?;
    let (valid, mask) = map.read_state(&conn).ok()?;
    (valid != 0).then_some((valid, mask))
}

pub(crate) fn screen_active(conn: &RustConnection, root: u32) -> Result<()> {
    let state = conn.screensaver_query_info(root)?.reply()?.state;
    ensure!(state == u8::from(screensaver::State::OFF) || state == u8::from(screensaver::State::DISABLED),
        Locked("X screen saver active"));
    Ok(())
}

pub(crate) fn wake_display() {
    let Ok((conn, _)) = RustConnection::connect(None) else { return };
    let _ = dpms::force_level(&conn, dpms::DPMSMode::ON);
    let _ = conn.force_screen_saver(ScreenSaver::RESET);
    let _ = conn.flush();
}

pub(crate) fn is_blanked() -> bool {
    let Ok((conn, screen)) = RustConnection::connect(None) else { return false };
    let root = conn.setup().roots[screen].root;
    if matches!(screen_active(&conn, root), Err(e) if e.is::<Locked>()) {
        return true;
    }
    dpms::info(&conn)
        .ok()
        .and_then(|c| c.reply().ok())
        .is_some_and(|info| info.state && u16::from(info.power_level) != u16::from(dpms::DPMSMode::ON))
}

// Subscribe before the synchronized initial sample. Any subsequent saver
// transition invalidates the grant, even if it is already off at the next frame.
fn watch_saver(conn: &RustConnection, root: u32) -> Result<()> {
    conn.screensaver_select_input(root, screensaver::Event::NOTIFY_MASK | screensaver::Event::CYCLE_MASK)?.check()?;
    screen_active(conn, root)?;
    check_display(conn, &Cell::new(false))
}

fn check_display(conn: &RustConnection, cursor_dirty: &Cell<bool>) -> Result<()> {
    while let Some(event) = conn.poll_for_event()? {
        match event {
            XEvent::RandrNotify(_) | XEvent::RandrScreenChangeNotify(_) =>
                bail!("Xorg monitor layout changed; authorize a new session"),
            XEvent::ScreensaverNotify(e) => {
                if e.state != screensaver::State::OFF
                    && e.state != screensaver::State::DISABLED
                {
                    bail!(Locked("X screen saver active"));
                }
            }
            XEvent::XfixesCursorNotify(_) => cursor_dirty.set(true),
            XEvent::Error(e) => bail!("Xorg protocol error: {e:?}"),
            _ => {}
        }
    }
    Ok(())
}

/// Convert XFixes premultiplied ARGB32 cursor pixels to protocol straight-alpha BGRA + 1-bit AND mask.
fn xfixes_to_cursor_image(width: u16, height: u16, xhot: u16, yhot: u16, pixels: &[u32]) -> Option<CursorImage> {
    if width == 0 || height == 0 || width > MAX_CURSOR_SIDE || height > MAX_CURSOR_SIDE {
        return None;
    }
    let w = usize::from(width);
    let h = usize::from(height);
    if pixels.len() != w * h {
        return None;
    }
    let mask_stride = CursorImage::stride(width);
    let mut color = vec![0u8; w * h * 4];
    let mut mask = vec![0u8; mask_stride * h];
    for (idx, &argb) in pixels.iter().enumerate() {
        let a = (argb >> 24) as u8;
        if a == 0 {
            let y = idx / w;
            let x = idx % w;
            mask[y * mask_stride + (x >> 3)] |= 0x80 >> (x & 7);
            continue;
        }
        let mut r = (argb >> 16) as u8;
        let mut g = (argb >> 8) as u8;
        let mut b = argb as u8;
        if a < 255 {
            let a32 = u32::from(a);
            r = ((u32::from(r) * 255 + a32 / 2) / a32).min(255) as u8;
            g = ((u32::from(g) * 255 + a32 / 2) / a32).min(255) as u8;
            b = ((u32::from(b) * 255 + a32 / 2) / a32).min(255) as u8;
        }
        let off = idx * 4;
        color[off] = b;
        color[off + 1] = g;
        color[off + 2] = r;
        color[off + 3] = a;
    }
    let img = CursorImage {
        width,
        height,
        hot_x: xhot.min(width - 1),
        hot_y: yhot.min(height - 1),
        disp_w: width,
        disp_h: height,
        color,
        mask,
    };
    img.valid().then_some(img)
}

fn normalize_pos(x: i16, y: i16, width: u16, height: u16) -> Option<(u16, u16)> {
    if width == 0 || height == 0 {
        return None;
    }
    let norm = |p: i16, side: u16| -> u16 {
        let max = u32::from(side - 1);
        if max == 0 {
            return 0;
        }
        let clamped = p.clamp(0, (side - 1) as i16) as u64;
        ((clamped * 65535 + u64::from(max) / 2) / u64::from(max)).min(65535) as u16
    };
    Some((norm(x, width), norm(y, height)))
}

struct X11Cursor {
    enabled: bool,
    sync: watch::Sender<CursorSync>,
    last_serial: Option<u32>,
    last_hash: Option<u64>,
    last_pos: Option<Option<(u16, u16)>>,
}

impl X11Cursor {
    fn new(conn: &RustConnection, root: u32, width: u16, height: u16, sync: watch::Sender<CursorSync>) -> Self {
        sync.send_modify(|s| s.monitors = Some((u32::from(width), u32::from(height))));
        let enabled = conn.xfixes_query_version(2, 0).ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|r| r.major_version >= 2)
            && conn.xfixes_select_cursor_input(root, CursorNotifyMask::DISPLAY_CURSOR).ok()
                .and_then(|c| c.check().ok())
                .is_some();
        let mut this = Self { enabled, sync, last_serial: None, last_hash: None, last_pos: None };
        if this.enabled {
            this.refresh_shape(conn);
        }
        this
    }

    fn refresh_shape(&mut self, conn: &RustConnection) {
        if !self.enabled {
            return;
        }
        let Ok(cookie) = conn.xfixes_get_cursor_image() else { return };
        let Ok(reply) = cookie.reply() else { return };
        if self.last_serial == Some(reply.cursor_serial) {
            return;
        }
        self.last_serial = Some(reply.cursor_serial);
        let Some(image) = xfixes_to_cursor_image(
            reply.width, reply.height, reply.xhot, reply.yhot, &reply.cursor_image,
        ) else {
            return;
        };
        let mut hasher = DefaultHasher::new();
        image.hash(&mut hasher);
        let hash = hasher.finish();
        if self.last_hash == Some(hash) {
            return;
        }
        self.last_hash = Some(hash);
        let image = Arc::new(image);
        self.sync.send_modify(|s| {
            s.shape = Some(CursorShape::Visible { hash, image });
            s.shape_seq += 1;
        });
    }

    fn poll_pos(&mut self, conn: &RustConnection, root: u32, width: u16, height: u16) {
        let Ok(cookie) = conn.query_pointer(root) else { return };
        let Ok(reply) = cookie.reply() else { return };
        let pos = if reply.same_screen { normalize_pos(reply.root_x, reply.root_y, width, height) } else { None };
        if self.last_pos != Some(pos) {
            self.last_pos = Some(pos);
            self.sync.send_modify(|s| {
                s.pos = Some(pos);
                s.pos_seq += 1;
            });
        }
    }
}

// Only wire validation and unsupported keyboard/pointer capabilities are
// recoverable. X11 errors and a failed authorization check always propagate.
fn apply(
    controls: &mut controls::Controls<'_>, msg: &Msg, width: u16, height: u16,
    mut allowed: impl FnMut() -> Result<()>,
) -> Result<Option<String>> {
    if let Msg::LockKeys { valid, mask } = *msg {
        allowed()?;
        controls.sync_lock_keys(valid, mask)?;
        return Ok(None);
    }
    let events = match input::translate(msg, width.into(), height.into()) {
        Ok(events) => events,
        Err(reason) => {
            allowed()?;
            return Ok(Some(reason.to_string()));
        }
    };
    Ok(match controls.dispatch(&events, allowed)? {
        controls::Delivery::Applied => None,
        controls::Delivery::Rejected(reason) => Some(reason.into()),
    })
}

// Closing an attempt wakes both the queue consumer and the parked capture thread,
// including on an early error or unwind. The session queue itself remains reusable.
#[derive(Clone)]
struct EndAttempt {
    stopped: Arc<AtomicBool>,
    input: InputReceiver,
    capture: std::thread::Thread,
}

impl Drop for EndAttempt {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.input.close_attempt();
        self.capture.unpark();
    }
}

fn prefer_locked(first: Result<()>, second: Result<()>) -> Result<()> {
    if second.as_ref().is_err_and(|e| e.is::<Locked>()) { second } else { first.and(second) }
}

fn run_input(
    conn: &RustConnection, root: u32, size: (u16, u16), input: &InputReceiver,
    wants_lock_keys: bool, response: &Sender<Msg>, open: impl Fn() -> bool,
) -> Result<()> {
    let mut controls = controls::Controls::new(conn, root)?;
    let supported = controls.lock_keys_supported();
    if wants_lock_keys && supported != 0 {
        let _ = response.try_send(Msg::LockKeysReady { supported });
    }
    let mut next_notice = Instant::now();
    let mut next_saver_check = next_notice;
    let dirty = Cell::new(false);
    let mut guard = || {
        check_display(conn, &dirty)?;
        let now = Instant::now();
        if now >= next_saver_check {
            screen_active(conn, root)?;
            next_saver_check = now + Duration::from_millis(500);
        }
        ensure!(open(), "Xorg session ended");
        Ok(())
    };
    while let Some(event) = input.recv_blocking() {
        if !open() { return Ok(()); }
        match event {
            Input::Pause(ack) => {
                controls.pause()?;
                guard()?;
                let _ = ack.send(());
            }
            Input::Event(msg) => {
                if let Some(message) = apply(&mut controls, &msg, size.0, size.1, &mut guard)?
                    && Instant::now() >= next_notice
                {
                    let _ = response.try_send(Msg::HostNotice { message });
                    next_notice = Instant::now() + Duration::from_secs(1);
                }
            }
        }
    }
    Ok(())
}

pub fn run(
    control: bool,
    wants_lock_keys: bool,
    sink: CaptureSink,
    input: InputReceiver,
    stopped: Arc<AtomicBool>,
    clipboard: Option<Receiver<ClipboardWrite>>,
    local_clips: Sender<LocalClip>,
    local_gen: Arc<AtomicU64>,
    ready: Arc<AtomicBool>,
    response: Sender<Msg>,
    cursor: watch::Sender<CursorSync>,
    target_fps: Arc<AtomicU32>,
    mut refresh: impl FnMut() -> bool,
) -> Result<()> {
    local_session()?;
    ensure!(control || clipboard.is_none(), "clipboard requires an explicit control grant");
    // One D-Bus connection for the grant. Keep the lock watcher running even
    // while this worker is blocked in X11 or dispatching a long input packet.
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build()?;
    let login = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let login = crate::wayland::Login::connect().await?;
            ensure!(login.active().await?, Locked("login session locked or inactive"));
            Ok::<_, anyhow::Error>(login)
        }).await
    }).context("login session check timed out")??;
    let end = EndAttempt { stopped: stopped.clone(), input: input.clone(), capture: std::thread::current() };
    let end_revoked = end.clone();
    let revoked = runtime.spawn(async move {
        let _end = end_revoked;
        login.revoked().await
    });
    let result = (|| {
        let (conn, screen) = RustConnection::connect(None)?;
        let screen = &conn.setup().roots[screen];
        let root = screen.root;
        ensure!(!conn.query_extension(b"XWAYLAND")?.reply()?.present, "XWayland is not a desktop capture backend");
        // Subscribe before capture samples the authorized geometry: a resize or
        // saver cycle during setup must be visible before the first input packet.
        let input_conn = if control {
            let (c, s) = RustConnection::connect(None)?;
            let r = c.setup().roots[s].root;
            c.randr_select_input(r, NotifyMask::SCREEN_CHANGE | NotifyMask::CRTC_CHANGE | NotifyMask::OUTPUT_CHANGE)?.check()?;
            watch_saver(&c, r)?;
            Some((c, r))
        } else { None };
        watch_saver(&conn, root)?;
        let mut image = image::Image::new(&conn, screen)?;
        let size = (image.width, image.height);
        let mut cursor = X11Cursor::new(&conn, root, size.0, size.1, cursor);
        let cursor_dirty = Cell::new(false);
        if let Some(incoming) = clipboard {
            clipboard::Clipboard::spawn(incoming, local_clips, local_gen, ready, stopped.clone())?;
        }
        let frames = &sink.frames;
        let open = || !stopped.load(Ordering::Acquire) && !frames.is_closed() && !input.is_closed() && !response.is_closed();
        let guard = || -> Result<()> {
            check_display(&conn, &cursor_dirty)?;
            ensure!(open(), "Xorg session ended");
            Ok(())
        };
        let mut capture = || -> Result<()> {
            let mut next_frame = Instant::now();
            let mut next_saver_check = next_frame;
            while open() {
                let now = Instant::now();
                if now >= next_saver_check {
                    screen_active(&conn, root)?;
                    next_saver_check = now + Duration::from_millis(500);
                }
                if now >= next_frame {
                    check_display(&conn, &cursor_dirty)?;
                    if !open() { break; }
                    if cursor_dirty.replace(false) {
                        cursor.refresh_shape(&conn);
                    }
                    if !control {
                        cursor.poll_pos(&conn, root, image.width, image.height);
                    }
                    let fps = target_fps.load(Ordering::Relaxed).clamp(1, 144);
                    let step = Duration::from_nanos(1_000_000_000 / u64::from(fps));
                    next_frame += step;
                    if next_frame <= Instant::now() {
                        next_frame = Instant::now() + step;
                    }
                    if !(sink.paused)() {
                        match frames.try_reserve() {
                            Ok(slot) => {
                                let frame = image.capture(refresh(), || sink.pool.try_recv().unwrap_or_default())?;
                                check_display(&conn, &cursor_dirty)?;
                                if !open() { break; }
                                if let Some(frame) = frame {
                                    slot.send(frame);
                                }
                            }
                            Err(TrySendError::Full(_)) => {} // Skip capture, never enqueue latency.
                            Err(TrySendError::Closed(_)) => break,
                        }
                    }
                }
                let paused = (sink.paused)();
                let deadline = if paused { next_saver_check } else { next_frame.min(next_saver_check) };
                let wait = deadline.saturating_duration_since(Instant::now());
                if control {
                    std::thread::park_timeout(if paused { wait.min(Duration::from_millis(50)) } else { wait });
                } else {
                    match input.recv_blocking_timeout(wait) {
                        Ok(Input::Pause(ack)) => { guard()?; let _ = ack.send(()); }
                        Err(TryRecvError::Disconnected) => break,
                        _ => {}
                    }
                }
            }
            Ok(())
        };
        std::thread::scope(|scope| {
            let worker = input_conn.map(|(c, root)| {
                let end_input = end.clone();
                let (input, response) = (&input, &response);
                scope.spawn(move || {
                    let _end = end_input;
                    run_input(&c, root, size, input, wants_lock_keys, response, open)
                })
            });
            let capture_result = { let _end = end; capture() };
            match worker {
                Some(w) => prefer_locked(capture_result, w.join().expect("Xorg input thread panicked")),
                None => capture_result,
            }
        })
    })();
    // Await cancellation too: no old monitor may close a later, reopened attempt.
    revoked.abort();
    match runtime.block_on(revoked) {
        Ok(Err(e)) => prefer_locked(Err(e), result),
        Ok(Ok(())) => prefer_locked(Err(anyhow::anyhow!("login monitor stopped")), result),
        Err(e) if e.is_cancelled() => result,
        Err(e) => prefer_locked(Err(e).context("login monitor task failed"), result),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Event;

    #[test]
    fn lock_reason_survives_peer_shutdown() {
        let locked = || Err(anyhow::Error::new(Locked("test")));
        let ended = || Err(anyhow::anyhow!("peer ended"));
        assert!(prefer_locked(locked(), ended()).unwrap_err().is::<Locked>());
        assert!(prefer_locked(ended(), locked()).unwrap_err().is::<Locked>());
    }

    #[test]
    #[ignore = "requires an isolated disposable Xvfb with RC_TEST_XVFB matching DISPLAY"]
    fn xvfb_independent_input() -> Result<()> {
        use x11rb::protocol::xproto::KeyButMask;
        local_session()?;
        ensure!(std::env::var("RC_TEST_XVFB")? == std::env::var("DISPLAY")?, "not a disposable display");
        let (observer, s) = RustConnection::connect(None)?;
        let root = observer.setup().roots[s].root;
        observer.warp_pointer(0u32, root, 0, 0, 0, 0, 32, 16)?.check()?;
        // Dropping a motion cookie must route protocol errors to the event stream.
        let mut invalid = controls::Controls::new(&observer, observer.generate_id()?)?;
        invalid.dispatch(&[Event::Move { x: 1.0, y: 1.0 }], || Ok(()))?;
        observer.get_input_focus()?.reply()?;
        assert!(check_display(&observer, &Cell::new(false)).unwrap_err().to_string().contains("Xorg protocol error"));
        let (conn, _) = RustConnection::connect(None)?;
        watch_saver(&conn, root)?;
        let (tx, rx) = crate::host::input_channel(8);
        rx.reopen_attempt();
        let (reply, _notices) = tokio::sync::mpsc::channel(8);
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build()?;
        std::thread::scope(|scope| -> Result<()> {
            let worker = scope.spawn(|| run_input(&conn, root, (640, 480), &rx, false, &reply, || !rx.is_closed()));
            let drive = (|| -> Result<()> {
                let send = |msg| rt.block_on(tx.send_event(1, msg, |_| true));
                let wait = |x: i16, y: i16, down: bool| -> Result<()> {
                    let until = Instant::now() + Duration::from_secs(2);
                    loop {
                        let p = observer.query_pointer(root)?.reply()?;
                        if (p.root_x, p.root_y, p.mask.contains(KeyButMask::BUTTON1)) == (x, y, down) { return Ok(()); }
                        ensure!(Instant::now() < until, "Xvfb did not observe ({x}, {y}, {down})");
                        std::thread::sleep(Duration::from_millis(2));
                    }
                };
                // No frame tick, reply on the injection connection, or following button flushes these moves.
                send(Msg::MouseMove { x: 0, y: 0 })?;
                wait(0, 0, false)?;
                send(Msg::MouseDelta { dx: 3, dy: 2 })?;
                wait(3, 2, false)?;
                send(Msg::MouseButton { button: 0, down: true })?;
                wait(3, 2, true)?;
                let (ack, done) = tokio::sync::oneshot::channel();
                rt.block_on(tx.send_pause(ack))?;
                rt.block_on(async { tokio::time::timeout(Duration::from_secs(2), done).await })??;
                wait(3, 2, false)?;
                send(Msg::MouseButton { button: 0, down: true })?;
                wait(3, 2, true)
            })();
            drop(tx);
            worker.join().unwrap()?;
            drive?;
            assert!(!observer.query_pointer(root)?.reply()?.mask.contains(KeyButMask::BUTTON1));
            Ok(())
        })
    }

    #[test]
    fn no_wayland_or_tcp_fallback() {
        assert!(native_display("x11", ":10.0", false));
        assert!(!native_display("wayland", ":0", false));
        assert!(!native_display("x11", ":0", true));
        assert!(!native_display("x11", "localhost:10.0", false));
        assert!(!native_display("", ":1", false));
    }

    #[test]
    fn xfixes_cursor_unpremultiplies_and_sets_transparent_mask() {
        // 2x1: pixel 0 is transparent (a=0), pixel 1 is 50% alpha premultiplied (a=128, r=64 -> ~128, g=0, b=32 -> ~64).
        let pixels = [0x00112233u32, 0x80400020u32];
        let img = xfixes_to_cursor_image(2, 1, 9, 5, &pixels).expect("valid cursor");
        assert_eq!((img.width, img.height, img.disp_w, img.disp_h), (2, 1, 2, 1));
        assert_eq!((img.hot_x, img.hot_y), (1, 0));
        assert_eq!(&img.color[0..4], &[0, 0, 0, 0]);
        assert_eq!(&img.color[4..8], &[64, 0, 128, 128]);
        assert_eq!(img.mask[0], 0x80);
        assert!(xfixes_to_cursor_image(0, 1, 0, 0, &[]).is_none());
        assert!(xfixes_to_cursor_image(2, 1, 0, 0, &[0]).is_none());
        assert_eq!(normalize_pos(0, 0, 1920, 1080), Some((0, 0)));
        assert_eq!(normalize_pos(1919, 1079, 1920, 1080), Some((65535, 65535)));
    }

    fn clipboard_roundtrip() -> Result<()> {
        use tokio::sync::mpsc;
        use crate::host::IncomingClip;
        let text_value = |copy: LocalClip| match copy {
            LocalClip::Text(text) => text,
            LocalClip::Files { .. } => panic!("expected text clipboard"),
        };
        use x11rb::{
            NONE,
            protocol::xproto::{
                Atom, AtomEnum, ChangeWindowAttributesAux, CreateWindowAux, EventMask, GetPropertyReply,
                PropMode, Property, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, WindowClass,
            },
            wrapper::ConnectionExt as _,
        };

        // Independent client. Check the wire types and bytes, never an in-process clipboard cache.
        let (peer, screen) = RustConnection::connect(None)?;
        let client = peer.generate_id()?;
        peer.create_window(0, client, peer.setup().roots[screen].root, 0, 0, 1, 1, 0,
            WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?.check()?;
        let atom = |name: &[u8]| -> Result<Atom> { Ok(peer.intern_atom(false, name)?.reply()?.atom) };
        let selection = atom(b"CLIPBOARD")?;
        let targets = atom(b"TARGETS")?;
        let timestamp = atom(b"TIMESTAMP")?;
        let multiple = atom(b"MULTIPLE")?;
        let pair = atom(b"ATOM_PAIR")?;
        let incr = atom(b"INCR")?;
        let gnome = atom(b"x-special/gnome-copied-files")?;
        let uri = atom(b"text/uri-list")?;
        let utf8 = atom(b"UTF8_STRING")?;
        let lower = atom(b"text/plain;charset=utf-8")?;
        let upper = atom(b"text/plain;charset=UTF-8")?;
        let plain = atom(b"text/plain")?;
        let text = atom(b"TEXT")?;
        let latin = u32::from(AtomEnum::STRING);
        let take = || peer.set_selection_owner(client, selection, x11rb::CURRENT_TIME)?.check();
        take()?;
        let (write, incoming) = mpsc::channel(2);
        let (local_tx, _before_write) = mpsc::channel(1);
        let ready = Arc::new(AtomicBool::new(true));
        let local_gen = Arc::new(AtomicU64::new(0));
        let mut clip = clipboard::Clipboard::new(incoming, local_tx, local_gen.clone(), ready.clone())?;
        clip.poll_local()?;
        assert!(peer.poll_for_event()?.is_none(), "must not export pre-subscription text");
        ready.store(false, Ordering::Release);

        let apply = |clip: &mut clipboard::Clipboard, value: &str| -> Result<Receiver<LocalClip>> {
            let (applied, mut ack) = tokio::sync::oneshot::channel();
            assert!(write.try_send(ClipboardWrite { content: IncomingClip::Text(value.to_owned()), applied }).is_ok());
            clip.apply_incoming()?;
            let rx = ack.try_recv()?;
            let owner = peer.get_selection_owner(selection)?.reply()?.owner;
            assert_ne!(owner, NONE);
            assert_ne!(owner, client);
            Ok(rx)
        };
        let get = |property| -> Result<GetPropertyReply> {
            Ok(peer.get_property(false, client, property, AtomEnum::ANY, 0, 262144)?.reply()?)
        };
        let request = |clip: &mut clipboard::Clipboard, target, property| -> Result<Option<GetPropertyReply>> {
            peer.convert_selection(client, selection, target, property, x11rb::CURRENT_TIME)?.check()?;
            clip.poll_local()?;
            let mut result = None;
            while let Some(event) = peer.poll_for_event()? {
                if let XEvent::SelectionNotify(e) = event {
                    assert_eq!((e.requestor, e.selection, e.target), (client, selection, target));
                    assert!(result.replace(e.property).is_none(), "duplicate SelectionNotify");
                }
            }
            let actual = result.context("missing SelectionNotify")?;
            if actual == NONE { return Ok(None); }
            assert_eq!(actual, if property == NONE { target } else { property });
            Ok(Some(get(actual)?))
        };

        let fixture = "Xvfb • 你好👋";
        let mut local_rx = apply(&mut clip, fixture)?;
        clip.poll_local()?;
        assert!(local_rx.try_recv().is_err());
        let list = request(&mut clip, targets, selection)?.unwrap();
        assert_eq!((list.type_, list.format), (u32::from(AtomEnum::ATOM), 32));
        let list: Vec<_> = list.value32().unwrap().collect();
        for target in [targets, timestamp, multiple, utf8, lower, upper, plain, text] {
            assert!(list.contains(&target));
        }
        assert!(!list.contains(&latin));
        assert!(request(&mut clip, latin, selection)?.is_none());
        for target in [utf8, lower, upper, plain, text] {
            let reply = request(&mut clip, target, NONE)?.unwrap();
            assert_eq!((reply.type_, reply.format), (if target == text { utf8 } else { target }, 8));
            assert_eq!(reply.value, fixture.as_bytes());
        }
        let stamp = request(&mut clip, timestamp, selection)?.unwrap();
        assert_eq!((stamp.type_, stamp.format, stamp.value_len), (u32::from(AtomEnum::INTEGER), 32, 1));
        assert_ne!(stamp.value32().unwrap().next(), Some(x11rb::CURRENT_TIME));
        peer.change_property32(PropMode::REPLACE, client, selection, pair,
            &[utf8, lower, latin, plain, multiple, pair, timestamp, upper])?.check()?;
        let result = request(&mut clip, multiple, selection)?.unwrap();
        assert_eq!((result.type_, result.format), (pair, 32));
        assert_eq!(result.value32().unwrap().collect::<Vec<_>>(),
            [utf8, lower, latin, NONE, multiple, NONE, timestamp, upper]);
        assert_eq!(get(lower)?.value, fixture.as_bytes());
        assert_eq!(get(upper)?.value, stamp.value);
        // A requestor can disappear between ConvertSelection and our ChangeProperty.
        let gone = peer.generate_id()?;
        peer.create_window(0, gone, peer.setup().roots[screen].root, 0, 0, 1, 1, 0,
            WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?.check()?;
        peer.convert_selection(gone, selection, utf8, selection, x11rb::CURRENT_TIME)?.check()?;
        peer.destroy_window(gone)?.check()?;
        clip.poll_local()?;
        assert_eq!(request(&mut clip, utf8, selection)?.unwrap().value, fixture.as_bytes());

        let _latin_rx = apply(&mut clip, "café ÿ")?;
        assert!(request(&mut clip, targets, selection)?.unwrap().value32().unwrap().any(|t| t == latin));
        let result = request(&mut clip, latin, selection)?.unwrap();
        assert_eq!((result.type_, result.format), (latin, 8));
        assert_eq!(result.value, b"caf\xe9 \xff");

        // Two transfers on one window. Lose ownership between the headers and the first DELETE.
        let large = "中👋".repeat(70_000);
        let _large_rx = apply(&mut clip, &large)?;
        for property in [lower, upper] {
            let header = request(&mut clip, utf8, property)?.unwrap();
            assert_eq!((header.type_, header.format), (incr, 32));
            assert_eq!(header.value32().unwrap().collect::<Vec<_>>(), [large.len() as u32]);
        }
        take()?;
        let mut received = [Vec::new(), Vec::new()];
        let mut blocks = 0;
        loop {
            for property in [lower, upper] { peer.delete_property(client, property)?.check()?; }
            clip.poll_local()?;
            let mut done = 0;
            for (dest, property) in received.iter_mut().zip([lower, upper]) {
                let block = get(property)?;
                assert_eq!((block.type_, block.format, block.bytes_after), (utf8, 8, 0));
                if block.value.is_empty() { done += 1; }
                dest.extend(block.value);
            }
            if done == 2 { break; }
            blocks += 1;
            assert!(blocks < 256);
        }
        assert!(blocks > 1);
        assert!(received.iter().all(|dest| dest == large.as_bytes()));

        // Act as a separate selection owner. Only the actual X server can deliver
        // requests, property deletions and replies between these two connections.
        enum Offer { Utf8, Fallback, Latin, Incremental, WrongEnd, NonText, Refuse, Gnome, Uri }
        let serve = |clip: &mut clipboard::Clipboard, offer: Offer, data: &[u8]| -> Result<Vec<Atom>> {
            std::thread::scope(|scope| {
                let reader = scope.spawn(|| clip.poll_local());
                let mut requests = Vec::new();
                let mut transfer = None;
                let mut chunks = data.chunks(32_769); // Deliberately split UTF-8 code points.
                while !reader.is_finished() {
                    match peer.poll_for_event()? {
                        Some(XEvent::SelectionRequest(e)) => {
                            assert_eq!((e.selection, e.owner), (selection, client));
                            requests.push(e.target);
                            let mut property = e.property;
                            if matches!(offer, Offer::Refuse) {
                                property = NONE;
                            } else if e.target == targets {
                                if matches!(offer, Offer::Fallback) {
                                    property = NONE;
                                } else {
                                    let supported: &[Atom] = match offer {
                                        Offer::Gnome => &[targets, utf8, uri, gnome],
                                        Offer::Uri => &[targets, utf8, uri],
                                        Offer::Latin => &[targets, latin],
                                        Offer::WrongEnd => &[targets, lower, utf8],
                                        Offer::NonText => &[targets, timestamp],
                                        _ => &[targets, utf8],
                                    };
                                    peer.change_property32(PropMode::REPLACE, e.requestor, property,
                                        AtomEnum::ATOM, supported)?.check()?;
                                }
                            } else if matches!(offer, Offer::Incremental | Offer::WrongEnd) && e.target == utf8 {
                                peer.change_window_attributes(e.requestor, &ChangeWindowAttributesAux::new()
                                    .event_mask(EventMask::PROPERTY_CHANGE))?.check()?;
                                transfer = Some((e.requestor, property));
                                peer.change_property32(PropMode::REPLACE, e.requestor, property, incr,
                                    &[data.len() as u32])?.check()?;
                            } else {
                                let bytes = match offer {
                                    Offer::Fallback if e.target == utf8 => &[0xff][..],
                                    Offer::Fallback if e.target == lower => b"nul\0byte",
                                    _ => data,
                                };
                                peer.change_property8(PropMode::REPLACE, e.requestor, property, e.target, bytes)?.check()?;
                            }
                            peer.send_event(false, e.requestor, EventMask::NO_EVENT, SelectionNotifyEvent {
                                response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: e.time,
                                requestor: e.requestor, selection, target: e.target, property,
                            })?.check()?;
                        }
                        Some(XEvent::PropertyNotify(e)) if e.state == Property::DELETE
                            && transfer == Some((e.window, e.atom)) => {
                            let bytes = chunks.next().unwrap_or_default();
                            if bytes.is_empty() { transfer = None; }
                            let ty = if matches!(offer, Offer::WrongEnd) && bytes.is_empty() { latin } else { utf8 };
                            peer.change_property8(PropMode::REPLACE, e.window, e.atom, ty, bytes)?.check()?;
                        }
                        Some(XEvent::Error(err)) => bail!("test peer: {err:?}"),
                        Some(_) => {}
                        None => std::thread::sleep(Duration::from_millis(1)),
                    }
                }
                reader.join().unwrap()?;
                Ok(requests)
            })
        };

        local_rx = apply(&mut clip, fixture)?;
        take()?;
        clip.poll_local()?;
        assert!(local_rx.try_recv().is_err());
        ready.store(true, Ordering::Release);
        assert_eq!(serve(&mut clip, Offer::Utf8, b"from-local-app")?, [targets, utf8]);
        take()?;
        clip.poll_local()?;
        assert_eq!(local_rx.try_recv().ok().map(text_value).as_deref(), Some("from-local-app"));
        assert_eq!(serve(&mut clip, Offer::Fallback, b"newer-copy")?, [targets, utf8, lower, upper]);
        assert_eq!(local_rx.try_recv().ok().map(text_value).as_deref(), Some("newer-copy"));
        clip.poll_local()?;
        assert!(local_rx.try_recv().is_err());

        take()?;
        assert_eq!(serve(&mut clip, Offer::Latin, b"caf\xe9")?, [targets, latin]);
        assert_eq!(text_value(local_rx.try_recv()?).as_str(), "café");
        take()?;
        assert_eq!(serve(&mut clip, Offer::Incremental, large.as_bytes())?, [targets, utf8]);
        assert!(text_value(local_rx.try_recv()?) == large);
        take()?;
        assert_eq!(serve(&mut clip, Offer::WrongEnd, b"fallback")?, [targets, utf8, lower]);
        assert_eq!(text_value(local_rx.try_recv()?), "fallback");
        take()?;
        assert_eq!(serve(&mut clip, Offer::NonText, &[])?, [targets]);
        assert!(local_rx.is_empty());

        let root = std::env::current_exe()?;
        let url = format!("file://{}", root.display()).replace(' ', "%20");
        for (offer, target, wire) in [
            (Offer::Gnome, gnome, format!("copy\n{url}\n")),
            (Offer::Uri, uri, format!("{url}\r\n")),
        ] {
            take()?;
            assert_eq!(serve(&mut clip, offer, wire.as_bytes())?, [targets, target]);
            let deadline = Instant::now() + Duration::from_secs(2);
            let item = loop {
                clip.poll_local()?;
                if let Ok(item) = local_rx.try_recv() { break item; }
                ensure!(Instant::now() < deadline, "file observation timed out");
                std::thread::sleep(Duration::from_millis(1));
            };
            let LocalClip::Files { roots, observed } = item else { bail!("file offer turned into text") };
            assert_eq!(roots, [root.clone()]);
            assert_eq!(observed.local_gen, local_gen.load(Ordering::Acquire));
        }
        take()?;
        assert_eq!(serve(&mut clip, Offer::Gnome, format!("cut\n{url}").as_bytes())?, [targets, gnome]);
        std::thread::sleep(Duration::from_millis(35));
        assert!(serve(&mut clip, Offer::Gnome, b"should not retry cut")?.is_empty());
        assert!(local_rx.is_empty());

        // A clipboard manager immediately takes over; a later explicit copy of
        // exactly the same string must still sync. A transient refusal gets a retry.
        local_rx = apply(&mut clip, fixture)?;
        take()?;
        assert_eq!(serve(&mut clip, Offer::Utf8, fixture.as_bytes())?, [targets, utf8]);
        assert!(local_rx.is_empty());
        take()?;
        assert_eq!(serve(&mut clip, Offer::Refuse, &[])?, [targets, utf8, lower, upper, plain, text, latin]);
        assert!(local_rx.is_empty());
        std::thread::sleep(Duration::from_millis(35));
        assert_eq!(serve(&mut clip, Offer::Utf8, fixture.as_bytes())?, [targets, utf8]);
        assert_eq!(text_value(local_rx.try_recv()?), fixture);

        // A real selection owner that never answers ConvertSelection.
        let (stall, screen) = RustConnection::connect(None)?;
        let window = stall.generate_id()?;
        stall.create_window(0, window, stall.setup().roots[screen].root, 0, 0, 1, 1, 0,
            WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?.check()?;
        let atom = stall.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
        stall.set_selection_owner(window, atom, x11rb::CURRENT_TIME)?.check()?;
        let start = Instant::now();
        clip.poll_local()?;
        assert!(start.elapsed() <= Duration::from_millis(500));
        assert!(matches!(stall.poll_for_event()?, Some(XEvent::SelectionRequest(_))));
        assert!(local_rx.is_empty());

        stall.set_selection_owner(window, atom, x11rb::CURRENT_TIME)?.check()?;
        let (applied, mut reply) = tokio::sync::oneshot::channel();
        let start = Instant::now();
        std::thread::scope(|scope| -> Result<()> {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(25));
                assert!(write.try_send(ClipboardWrite { content: IncomingClip::Text("interrupt".into()), applied }).is_ok());
            });
            clip.poll_local()
        })?;
        clip.apply_incoming()?;
        assert!(reply.try_recv().is_ok());
        assert!(start.elapsed() < Duration::from_millis(250));
        assert_eq!(request(&mut clip, utf8, selection)?.unwrap().value, b"interrupt");
        Ok(())
    }

    fn reject_only_one_request(controls: &mut controls::Controls<'_>) -> Result<()> {
        let send = |controls: &mut controls::Controls<'_>, msg: &Msg| apply(controls, msg, 640, 480, || Ok(()));
        for msg in [
            Msg::Key { scan: 0xffff, down: true },
            Msg::MouseButton { button: 5, down: true },
            Msg::TextInput { text: "valid prefix 中".into() },
        ] {
            assert!(send(controls, &msg)?.is_some());
        }
        let text = Msg::TextInput { text: "Ab!".into() };
        // Caps Lock makes this layout ambiguous. Reject the entire string,
        // then allow it again on this same control session once Caps is off.
        for expected_rejection in [true, false] {
            for down in [true, false] {
                assert!(send(controls, &Msg::Key { scan: 0x3a, down })?.is_none());
            }
            assert_eq!(send(controls, &text)?.is_some(), expected_rejection);
        }
        assert!(apply(controls, &text, 640, 480, || bail!("authorization revoked")).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires an isolated disposable Xvfb with RC_TEST_XVFB matching DISPLAY"]
    fn xvfb_shm_and_release() -> Result<()> {
        use x11rb::protocol::xproto::{CreateGCAux, Rectangle};
        local_session()?;
        ensure!(std::env::var("RC_TEST_XVFB")? == std::env::var("DISPLAY")?, "not a disposable display");
        let (conn, screen) = RustConnection::connect(None)?;
        let screen = &conn.setup().roots[screen];
        let root = screen.root;
        watch_saver(&conn, root)?;
        let mut image = image::Image::new(&conn, screen)?;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, root, &CreateGCAux::new().foreground(0x123456))?.check()?;
        conn.poly_fill_rectangle(root, gc, &[Rectangle { x: 0, y: 0, width: 8, height: 8 }])?.check()?;
        let frame = image.capture(false, Vec::new)?.expect("first frame");
        assert_eq!(&frame.bgra[..3], &[0x56, 0x34, 0x12]);
        let visible = frame.stride * frame.height as usize;
        assert_eq!(&frame.bgra[visible..], &[0; 16]);

        let pressed = || -> Result<bool> { Ok(conn.query_keymap()?.reply()?.keys[4] & 0x40 != 0) };
        assert!(!pressed()?);
        {
            let mut controls = controls::Controls::new(&conn, root)?;
            let key = Event::Key { code: 30, down: true };
            assert!(controls.dispatch(&[key], || bail!("revoked")).is_err());
            assert!(!pressed()?);
            reject_only_one_request(&mut controls)?;
            assert!(!pressed()?, "typed text must not leave a key down");
            controls.dispatch(&[Event::Move { x: 23.0, y: 37.0 }, key,
                Event::Button { code: 0x110, down: true }], || Ok(()))?;
            let pointer = conn.query_pointer(root)?.reply()?;
            assert_eq!((pointer.root_x, pointer.root_y), (23, 37));
            assert!(pointer.mask.contains(x11rb::protocol::xproto::KeyButMask::BUTTON1));
            assert!(pressed()?);
            controls.pause()?;
            assert!(!pressed()?, "a prompt must wait for releases");
            assert!(!conn.query_pointer(root)?.reply()?.mask.contains(x11rb::protocol::xproto::KeyButMask::BUTTON1));
            controls.dispatch(&[key, Event::Button { code: 0x110, down: true }], || Ok(()))?;
        }
        assert!(!pressed()?, "disconnect must release pressed keys");
        clipboard_roundtrip()?;
        assert!(!conn.query_pointer(root)?.reply()?.mask.contains(x11rb::protocol::xproto::KeyButMask::BUTTON1));
        // A complete saver cycle between two frames still invalidates the grant.
        use x11rb::protocol::xproto::ScreenSaver;
        let cursor_dirty = Cell::new(false);
        check_display(&conn, &cursor_dirty)?;
        conn.force_screen_saver(ScreenSaver::ACTIVE)?.check()?;
        conn.force_screen_saver(ScreenSaver::RESET)?.check()?;
        screen_active(&conn, root)?;
        assert!(check_display(&conn, &cursor_dirty).unwrap_err().is::<Locked>(), "missed screen saver transition");
        Ok(())
    }
}
