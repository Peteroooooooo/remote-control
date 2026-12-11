//! macOS viewer: the session window (AppKit). The picture is a layer-backed
//! view whose layer shows the decoded IOSurface (`Handle::show`, from the
//! render thread). Keyboard and mouse go to the host as on Windows. On a PC
//! the modifiers go where they sit: ⌘ is the Windows key, ⌃ is Ctrl, ⌥ is
//! Alt (or, with `Settings::cmd_as_ctrl`, ⌘ is Ctrl and ⌃ the Windows key);
//! a Mac host gets ⌘ as ⌘. Shortcuts with both ⌃ and ⌘ stay on the Mac (the
//! Session menu: full screen ⌃⌘F, Ctrl+Alt+Del ⌃⌘⌫, disconnect ⌃⌘W).

#![allow(dead_code)]

use std::{
    cell::RefCell,
    collections::VecDeque,
    ffi::c_void,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use anyhow::{Result, bail};
use objc2::{
    AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSControlStateValueOff, NSControlStateValueOn, NSCursor,
    NSEvent, NSEventMask, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem, NSMenuItemValidation, NSResponder,
    NSScreen, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSNotification, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CALayer, CATransaction, kCAGravityResizeAspect};

use crate::{
    i18n::tr,
    log,
    macdecode::Picture,
    proto::Msg,
    window::{self, WindowState},
};

/// The picture's layer, for the render thread.
#[derive(Clone, Copy)]
pub struct Handle {
    layer: usize,
}

unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferGetIOSurface(pb: *mut c_void) -> *mut c_void;
}

/// Pictures the layer may still be showing (kept alive until replaced).
static SHOWN: Mutex<VecDeque<Picture>> = Mutex::new(VecDeque::new());

impl Handle {
    /// Shows a decoded picture (any thread).
    pub fn show(&self, pic: Picture) {
        if self.layer == 0 {
            return;
        }
        let surface = unsafe { CVPixelBufferGetIOSurface(pic.pixel_buffer()) };
        if surface.is_null() {
            return;
        }
        let layer = unsafe { &*(self.layer as *const CALayer) };
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        unsafe { layer.setContents(Some(&*(surface as *const AnyObject))) };
        CATransaction::commit();
        let mut shown = SHOWN.lock().unwrap();
        shown.push_back(pic);
        while shown.len() > 3 {
            shown.pop_front();
        }
    }
}

static CLOSE_REQ: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicBool = AtomicBool::new(false);
static FULLSCREEN_REQ: AtomicBool = AtomicBool::new(false);
static FULLSCREEN: AtomicBool = AtomicBool::new(false);
static CHROME_DIRTY: AtomicBool = AtomicBool::new(true);
static CURSOR_DIRTY: AtomicBool = AtomicBool::new(true);
static LAYER: AtomicUsize = AtomicUsize::new(0);

struct Ui {
    app: Retained<NSApplication>,
    window: Retained<NSWindow>,
    view: Retained<PictureView>,
    target: Retained<Target>,
    displays: Retained<NSMenu>,
    menus: HostMenus,
    /// What `menus` were last set up for (None: not yet).
    menus_mac: Option<bool>,
    cursor: Option<Retained<NSCursor>>,
    cursor_gen: u64,
}

/// Session menu items that depend on the host: a PC gets Ctrl+Alt+Del and
/// "⌘ acts as Ctrl", a Mac gets its shortcuts (which this Mac would keep for
/// itself if typed).
struct HostMenus {
    pc_only: Vec<Retained<NSMenuItem>>,
    mac_only: Vec<Retained<NSMenuItem>>,
}

impl HostMenus {
    fn show(&self, mac: bool) {
        for it in &self.pc_only {
            it.setHidden(mac);
        }
        for it in &self.mac_only {
            it.setHidden(!mac);
        }
    }
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

// ---- keyboard

/// A Mac key code as a PC set-1 scan code (the inverse of `inject::scan_to_mac`).
fn mac_to_scan(key: u16) -> Option<u16> {
    static TABLE: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = vec![0u16; 128];
        let scans = (1u16..0x80).chain(0xE000u16..0xE080);
        for scan in scans {
            if let Some(m) = crate::inject::scan_to_mac(scan)
                && (m as usize) < t.len()
                && t[m as usize] == 0
            {
                t[m as usize] = scan;
            }
        }
        // Preferred where several PC keys land on one Mac key.
        t[0x6B] = 0x65; // F14
        t[0x68] = 0x70; // Kana
        t[0x69] = 0x64; // F13
        t
    });
    t.get(key as usize).copied().filter(|&s| s != 0)
}

/// Device-dependent modifier bits (which side), from IOKit's NX_DEVICE*KEYMASK.
fn modifier_bit(key: u16) -> Option<u64> {
    Some(match key {
        0x3B => 0x0001,  // left control
        0x38 => 0x0002,  // left shift
        0x3C => 0x0004,  // right shift
        0x37 => 0x0008,  // left command
        0x36 => 0x0010,  // right command
        0x3A => 0x0020,  // left option
        0x3D => 0x0040,  // right option
        0x3E => 0x2000,  // right control
        _ => return None,
    })
}

static HELD: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// `Settings::cmd_as_ctrl`, and the settings file it is kept in.
static CMD_AS_CTRL: AtomicBool = AtomicBool::new(false);
static SETTINGS: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Reads how ⌘ and ⌃ go to a PC (`Settings::cmd_as_ctrl`).
pub fn init_keys(settings: std::path::PathBuf) {
    CMD_AS_CTRL.store(crate::store::Settings::load(&settings).cmd_as_ctrl, Ordering::Relaxed);
    let _ = SETTINGS.set(settings);
}

fn set_cmd_as_ctrl(on: bool) {
    release_all();
    CMD_AS_CTRL.store(on, Ordering::Relaxed);
    if let Some(path) = SETTINGS.get() {
        let mut s = crate::store::Settings::load(path);
        s.cmd_as_ctrl = on;
        if let Err(e) = s.save(path) {
            log!("settings: {e:#}");
        }
    }
}

/// The PC key a Mac key is sent as. `mac_to_scan` is the inverse of what a
/// Mac host does (Ctrl is ⌘, Win is ⌃), so a Mac host gets ⌘ as ⌘. A PC
/// gets the keys where they sit (⌘ is the Windows key, ⌃ is Ctrl), unless
/// ⌘ should act as Ctrl there (`cmd_as_ctrl`).
fn key_scan(key: u16) -> Option<u16> {
    let scan = mac_to_scan(key)?;
    let host_mac = crate::quality::streaming().is_some_and(|(_, s)| s.host_mac);
    if host_mac || CMD_AS_CTRL.load(Ordering::Relaxed) {
        return Some(scan);
    }
    Some(match scan {
        0x1D => 0xE05B,
        0xE01D => 0xE05C,
        0xE05B => 0x1D,
        0xE05C => 0xE01D,
        s => s,
    })
}

fn send_key(scan: u16, down: bool) {
    {
        let mut h = HELD.lock().unwrap();
        if down {
            if !h.contains(&scan) {
                h.push(scan);
            }
        } else {
            h.retain(|&s| s != scan);
        }
    }
    window::send_input(Msg::Key { scan, down });
}

fn release_all() {
    HELD.lock().unwrap().clear();
    window::send_input(Msg::ReleaseAll);
}

fn is_local_shortcut(ev: &NSEvent) -> bool {
    let f = ev.modifierFlags();
    f.contains(NSEventModifierFlags::Control) && f.contains(NSEventModifierFlags::Command)
}

// ---- pointer

/// Where the picture is in a view of `bounds` (the stream, fit and centred).
fn picture_rect(bounds: NSSize) -> NSRect {
    let (sw, sh) = window::stream_size();
    let (sw, sh) = (sw.max(1) as f64, sh.max(1) as f64);
    let scale = (bounds.width / sw).min(bounds.height / sh);
    let (w, h) = (sw * scale, sh * scale);
    NSRect::new(NSPoint::new((bounds.width - w) / 2.0, (bounds.height - h) / 2.0), NSSize::new(w, h))
}

/// A point in the view (flipped: y down) as a stream position.
fn to_stream(bounds: NSSize, p: NSPoint) -> (u16, u16) {
    let r = picture_rect(bounds);
    let nx = ((p.x - r.origin.x) / r.size.width.max(1.0)).clamp(0.0, 1.0);
    let ny = ((p.y - r.origin.y) / r.size.height.max(1.0)).clamp(0.0, 1.0);
    ((nx * 65535.0).round() as u16, (ny * 65535.0).round() as u16)
}

static SCROLL: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));

// ---- the picture view

define_class!(
    // SAFETY: NSView may be subclassed; no Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcPictureView"]
    struct PictureView;

    unsafe impl NSObjectProtocol for PictureView {}

    impl PictureView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _ev: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, ev: &NSEvent) {
            self.key(ev, true);
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, ev: &NSEvent) {
            self.key(ev, false);
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, ev: &NSEvent) -> bool {
            if is_local_shortcut(ev) {
                false
            } else {
                // ⌘ shortcuts go to the host, not to the menus.
                self.key(ev, true);
                true
            }
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, ev: &NSEvent) {
            let key = ev.keyCode();
            let Some(scan) = key_scan(key) else { return };
            if key == 0x39 {
                // Caps Lock: one event per toggle.
                send_key(scan, true);
                send_key(scan, false);
                return;
            }
            let Some(bit) = modifier_bit(key) else { return };
            let down = (ev.modifierFlags().0 as u64) & bit != 0;
            send_key(scan, down);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, ev: &NSEvent) {
            self.pointer(ev);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, ev: &NSEvent) {
            self.pointer(ev);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, ev: &NSEvent) {
            self.pointer(ev);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, ev: &NSEvent) {
            self.pointer(ev);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, ev: &NSEvent) {
            self.button(ev, 0, true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, ev: &NSEvent) {
            self.button(ev, 0, false);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, ev: &NSEvent) {
            self.button(ev, 1, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, ev: &NSEvent) {
            self.button(ev, 1, false);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, ev: &NSEvent) {
            let b = match ev.buttonNumber() {
                2 => 2,
                3 => 3,
                4 => 4,
                _ => return,
            };
            self.button(ev, b, true);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, ev: &NSEvent) {
            let b = match ev.buttonNumber() {
                2 => 2,
                3 => 3,
                4 => 4,
                _ => return,
            };
            self.button(ev, b, false);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, ev: &NSEvent) {
            // Windows units: 120 a notch (3 lines); content follows the
            // fingers as the Mac's own scrolling does.
            let k = if ev.hasPreciseScrollingDeltas() { 2.5 } else { 40.0 };
            let mut acc = SCROLL.lock().unwrap();
            acc.0 += ev.scrollingDeltaY() * k;
            acc.1 += -ev.scrollingDeltaX() * k;
            let (v, h) = (acc.0.trunc(), acc.1.trunc());
            acc.0 -= v;
            acc.1 -= h;
            drop(acc);
            if v != 0.0 {
                window::send_input(Msg::Wheel { delta: v.clamp(-32000.0, 32000.0) as i16, horizontal: false });
            }
            if h != 0.0 {
                window::send_input(Msg::Wheel { delta: h.clamp(-32000.0, 32000.0) as i16, horizontal: true });
            }
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let cursor = UI.with_borrow(|ui| ui.as_ref().and_then(|u| u.cursor.clone()));
            if let Some(c) = cursor {
                self.addCursorRect_cursor(self.bounds(), &c);
            }
        }
    }
);

impl PictureView {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    fn key(&self, ev: &NSEvent, down: bool) {
        let key = ev.keyCode();
        match key_scan(key) {
            Some(scan) => send_key(scan, down),
            None => log!("input: no PC key for Mac key 0x{key:02x}"),
        }
    }

    fn pointer(&self, ev: &NSEvent) {
        let p = self.convertPoint_fromView(ev.locationInWindow(), None);
        let (x, y) = to_stream(self.bounds().size, p);
        window::send_input(Msg::MouseMove { x, y });
    }

    fn button(&self, ev: &NSEvent, button: u8, down: bool) {
        self.pointer(ev);
        window::send_input(Msg::MouseButton { button, down });
    }
}

// ---- window delegate and menu actions

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcSessionTarget"]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSMenuItemValidation for Target {
        /// The switches show what they are now each time the menu opens.
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let on = |b: bool| if b { NSControlStateValueOn } else { NSControlStateValueOff };
            let action = item.action();
            if action == Some(sel!(togglePrivacy:)) {
                item.setState(on(window::privacy_screen()));
                window::privacy_allowed()
            } else if action == Some(sel!(toggleAutoPrivacy:)) {
                item.setState(on(crate::quality::current_device_id().is_some_and(|dev| crate::quality::vdisp_pref(&dev).auto_privacy)));
                true
            } else if action == Some(sel!(toggleLockOnDisconnect:)) {
                item.setState(on(crate::quality::lock_on_disconnect()));
                window::privacy_allowed() && !window::privacy_screen()
            } else if action == Some(sel!(toggleSharp:)) {
                item.setState(on(crate::quality::choice().sharp));
                crate::quality::streaming().is_some_and(|(_, s)| s.can444)
            } else if action == Some(sel!(toggleCmdAsCtrl:)) {
                item.setState(on(CMD_AS_CTRL.load(Ordering::Relaxed)));
                true
            } else {
                true
            }
        }
    }

    unsafe impl NSWindowDelegate for Target {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _n: &NSNotification) {
            release_all();
            CLOSED.store(true, Ordering::SeqCst);
            if let Some(s) = window::STATE.get() {
                s.closed.store(true, Ordering::SeqCst);
            }
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _n: &NSNotification) {
            if let Some(s) = window::STATE.get() {
                s.focused.store(s.input, Ordering::Relaxed);
            }
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _n: &NSNotification) {
            // Keys held when the window loses the keyboard would stay down on the host.
            release_all();
            if let Some(s) = window::STATE.get() {
                s.focused.store(false, Ordering::Relaxed);
            }
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn window_did_enter_full_screen(&self, _n: &NSNotification) {
            FULLSCREEN.store(true, Ordering::SeqCst);
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_full_screen(&self, _n: &NSNotification) {
            FULLSCREEN.store(false, Ordering::SeqCst);
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _n: &NSNotification) {
            CURSOR_DIRTY.store(true, Ordering::Relaxed);
        }
    }

    impl Target {
        #[unsafe(method(toggleFull:))]
        fn toggle_full(&self, _sender: Option<&AnyObject>) {
            FULLSCREEN_REQ.store(true, Ordering::SeqCst);
        }

        #[unsafe(method(sendSas:))]
        fn send_sas(&self, _sender: Option<&AnyObject>) {
            window::send_sas();
        }

        /// A Mac host's shortcut (`mac_keys::SHORTCUTS[tag]`).
        #[unsafe(method(sendShortcut:))]
        fn send_shortcut(&self, sender: Option<&NSMenuItem>) {
            let Some(k) = sender.and_then(|it| crate::mac_keys::SHORTCUTS.get(it.tag().max(0) as usize)) else { return };
            release_all();
            for &scan in k.scans {
                window::send_input(Msg::Key { scan, down: true });
            }
            for &scan in k.scans.iter().rev() {
                window::send_input(Msg::Key { scan, down: false });
            }
        }

        #[unsafe(method(disconnect:))]
        fn disconnect(&self, _sender: Option<&AnyObject>) {
            window::disconnect();
        }

        #[unsafe(method(toggleSharp:))]
        fn toggle_sharp(&self, _sender: Option<&AnyObject>) {
            crate::quality::choose(|c| c.sharp = !c.sharp);
        }

        #[unsafe(method(togglePrivacy:))]
        fn toggle_privacy(&self, _sender: Option<&AnyObject>) {
            if window::privacy_allowed() {
                window::request_privacy_screen(!window::privacy_screen());
            }
        }

        #[unsafe(method(toggleAutoPrivacy:))]
        fn toggle_auto_privacy(&self, _sender: Option<&AnyObject>) {
            crate::quality::toggle_auto_privacy();
        }

        #[unsafe(method(toggleLockOnDisconnect:))]
        fn toggle_lock_on_disconnect(&self, _sender: Option<&AnyObject>) {
            if window::privacy_allowed() && !window::privacy_screen() {
                let on = crate::quality::toggle_lock_on_disconnect();
                window::send_ctrl(Msg::SetLockOnDisconnect { on });
            }
        }

        #[unsafe(method(toggleCmdAsCtrl:))]
        fn toggle_cmd_as_ctrl(&self, sender: Option<&NSMenuItem>) {
            let on = !CMD_AS_CTRL.load(Ordering::Relaxed);
            set_cmd_as_ctrl(on);
            if let Some(item) = sender {
                item.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
            }
        }

        #[unsafe(method(pickDisplay:))]
        fn pick_display(&self, sender: Option<&NSMenuItem>) {
            if let Some(item) = sender {
                window::select_monitor_index(item.tag().max(0) as usize);
            }
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

fn item(mtm: MainThreadMarker, title: &str, action: Option<Sel>, key: &str, target: Option<&Target>) -> Retained<NSMenuItem> {
    let it = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), action, &NSString::from_str(key))
    };
    if let Some(t) = target {
        unsafe { it.setTarget(Some(t)) };
    }
    it
}

fn build_menus(mtm: MainThreadMarker, app: &NSApplication, target: &Target) -> (Retained<NSMenu>, HostMenus) {
    let bar = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(""));
    let ctl_cmd = NSEventModifierFlags::Control | NSEventModifierFlags::Command;

    let app_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Remote Control"));
    let quit = item(mtm, tr("断开并退出", "Disconnect and Quit"), Some(sel!(disconnect:)), "q", Some(target));
    quit.setKeyEquivalentModifierMask(ctl_cmd);
    app_menu.addItem(&quit);
    let app_item = item(mtm, "Remote Control", None, "", None);
    app_item.setSubmenu(Some(&app_menu));
    bar.addItem(&app_item);

    let session = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("会话", "Session")));
    let full = item(mtm, tr("全屏", "Full Screen"), Some(sel!(toggleFull:)), "f", Some(target));
    full.setKeyEquivalentModifierMask(ctl_cmd);
    session.addItem(&full);
    let sas = item(mtm, tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"), Some(sel!(sendSas:)), "\u{8}", Some(target));
    sas.setKeyEquivalentModifierMask(ctl_cmd);
    session.addItem(&sas);
    let keys = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("发送快捷键", "Send Shortcut")));
    for (i, k) in crate::mac_keys::SHORTCUTS.iter().enumerate() {
        let it = item(mtm, &format!("{}（{}）", k.label(), k.mac), Some(sel!(sendShortcut:)), "", Some(target));
        it.setTag(i as isize);
        keys.addItem(&it);
    }
    let keys_item = item(mtm, tr("发送快捷键", "Send Shortcut"), None, "", None);
    keys_item.setSubmenu(Some(&keys));
    keys_item.setHidden(true);
    session.addItem(&keys_item);
    let displays = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("显示器", "Displays")));
    let displays_item = item(mtm, tr("显示器", "Displays"), None, "", None);
    displays_item.setSubmenu(Some(&displays));
    session.addItem(&displays_item);
    session.addItem(&item(mtm, tr("文字清晰（4:4:4）", "Sharp Text (4:4:4)"), Some(sel!(toggleSharp:)), "", Some(target)));
    session.addItem(&NSMenuItem::separatorItem(mtm));
    session.addItem(&item(mtm, tr("隐私屏", "Privacy Screen"), Some(sel!(togglePrivacy:)), "", Some(target)));
    session.addItem(&item(
        mtm,
        tr("连接时自动开启隐私屏", "Privacy Screen on Connect"),
        Some(sel!(toggleAutoPrivacy:)),
        "",
        Some(target),
    ));
    session.addItem(&item(mtm, tr("断开后锁屏", "Lock on Disconnect"), Some(sel!(toggleLockOnDisconnect:)), "", Some(target)));
    session.addItem(&NSMenuItem::separatorItem(mtm));
    let cmd = item(
        mtm,
        tr("⌘ 当作 Ctrl（Mac 习惯，控制 Windows 时）", "⌘ Acts as Ctrl (Mac Habits, on Windows)"),
        Some(sel!(toggleCmdAsCtrl:)),
        "",
        Some(target),
    );
    session.addItem(&cmd);
    let cmd_sep = NSMenuItem::separatorItem(mtm);
    session.addItem(&cmd_sep);
    let close = item(mtm, tr("断开连接", "Disconnect"), Some(sel!(disconnect:)), "w", Some(target));
    close.setKeyEquivalentModifierMask(ctl_cmd);
    session.addItem(&close);
    let session_item = item(mtm, tr("会话", "Session"), None, "", None);
    session_item.setSubmenu(Some(&session));
    bar.addItem(&session_item);

    app.setMainMenu(Some(&bar));
    (displays, HostMenus { pc_only: vec![sas, cmd, cmd_sep], mac_only: vec![keys_item] })
}

/// Makes the session window (on the main thread).
pub fn create(state: Arc<WindowState>, title: &str, client: (u32, u32)) -> Result<Handle> {
    let Some(mtm) = MainThreadMarker::new() else {
        bail!("the session window must be made on the main thread");
    };
    *state.title.lock().unwrap() = title.to_string();
    window::init_state(state)?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.finishLaunching();
    let target = Target::new(mtm);
    let (displays, menus) = build_menus(mtm, &app, &target);
    let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(client.0 as f64, client.1 as f64));
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let win = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect, style, NSBackingStoreType::Buffered, false)
    };
    unsafe { win.setReleasedWhenClosed(false) };
    win.setTitle(&NSString::from_str(title));
    win.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    win.setAcceptsMouseMovedEvents(true);
    let view = PictureView::new(mtm, rect);
    view.setWantsLayer(true);
    let layer = view.layer().ok_or_else(|| anyhow::anyhow!("the picture view has no layer"))?;
    layer.setContentsGravity(unsafe { kCAGravityResizeAspect });
    let black = objc2_core_graphics::CGColor::new_generic_gray(0.0, 1.0);
    layer.setBackgroundColor(Some(&black));
    let layer_ptr = Retained::into_raw(layer) as usize;
    LAYER.store(layer_ptr, Ordering::SeqCst);
    win.setContentView(Some(&view));
    win.center();
    win.makeKeyAndOrderFront(None);
    win.makeFirstResponder(Some(&view));
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    UI.with_borrow_mut(|ui| {
        *ui = Some(Ui { app, window: win, view, target, displays, menus, menus_mac: None, cursor: None, cursor_gen: u64::MAX });
    });
    Ok(Handle { layer: layer_ptr })
}

pub fn picture() -> Handle {
    Handle { layer: LAYER.load(Ordering::SeqCst) }
}

/// 85% of the main screen, with the stream's aspect.
pub fn initial_client_size(stream: (u32, u32)) -> (u32, u32) {
    let avail = MainThreadMarker::new()
        .and_then(NSScreen::mainScreen)
        .map(|s| s.visibleFrame().size)
        .unwrap_or(NSSize::new(1280.0, 800.0));
    let (sw, sh) = (stream.0.max(1) as f64, stream.1.max(1) as f64);
    let scale = (avail.width * 0.85 / sw).min(avail.height * 0.85 / sh);
    (((sw * scale) as u32).max(320), ((sh * scale) as u32).max(180))
}

pub fn fullscreen() -> bool {
    FULLSCREEN.load(Ordering::SeqCst)
}

/// Full screen on or off (any thread).
pub fn toggle_fullscreen() {
    FULLSCREEN_REQ.store(true, Ordering::SeqCst);
}

/// Closes the session window (any thread).
pub fn close() {
    CLOSE_REQ.store(true, Ordering::SeqCst);
}

/// The title and menus need updating (any thread).
pub fn refresh_chrome() {
    CHROME_DIRTY.store(true, Ordering::Relaxed);
}

/// The host's cursor changed (any thread).
pub fn cursor_changed() {
    CURSOR_DIRTY.store(true, Ordering::Relaxed);
}

fn update_chrome(ui: &Ui, mtm: MainThreadMarker) {
    let info = crate::toolbar::info();
    let mut title = window::name();
    if let Some(why) = &info.closed {
        title = format!("{title} — {why}");
    } else if !info.badge.is_empty() {
        title = format!("{title} — {}", info.badge);
    }
    ui.window.setTitle(&NSString::from_str(&title));
    ui.displays.removeAllItems();
    let (current, list) = window::monitors_list();
    for (i, m) in list.iter().enumerate() {
        let label = format!("{} {} ({}x{}{})", tr("显示器", "Display"), i + 1, m.width, m.height, if m.primary { ", main" } else { "" });
        let it = item(mtm, &label, Some(sel!(pickDisplay:)), "", Some(&ui.target));
        it.setTag(i as isize);
        it.setState(if i == current { 1 } else { 0 });
        ui.displays.addItem(&it);
    }
}

/// The host's cursor as an NSCursor at the size it has on the host's screen.
fn build_cursor(ui: &Ui) -> Option<Retained<NSCursor>> {
    let g = window::CURSORS.lock().unwrap();
    let c = g.as_ref()?;
    let img = if c.hidden { None } else { c.current.and_then(|id| c.shapes.get(&id)) };
    let bounds = ui.view.bounds().size;
    let pic = picture_rect(bounds);
    let Some(img) = img else {
        // Hidden on the host: an empty cursor here.
        let empty = NSImage::initWithSize(NSImage::alloc(), NSSize::new(1.0, 1.0));
        return Some(NSCursor::initWithImage_hotSpot(NSCursor::alloc(), &empty, NSPoint::new(0.0, 0.0)));
    };
    let (current, list) = window::monitors_list();
    let host_w = list.get(current).map(|m| m.width).filter(|&w| w > 0).unwrap_or(window::stream_size().0).max(1) as f64;
    let scale = pic.size.width / host_w;
    let (dw, dh) = img.display_size();
    let size = NSSize::new((dw as f64 * scale).max(4.0), (dh as f64 * scale).max(4.0));
    let bgra = crate::cursor::to_bgra(img);
    let (w, h) = (img.width as usize, img.height as usize);
    let cg = unsafe { cg_image_bgra(&bgra, w, h)? };
    let ns = NSImage::initWithCGImage_size(NSImage::alloc(), &cg, size);
    let hot = NSPoint::new(img.hot_x as f64 * size.width / w as f64, img.hot_y as f64 * size.height / h as f64);
    Some(NSCursor::initWithImage_hotSpot(NSCursor::alloc(), &ns, hot))
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(cs: *mut c_void);
    fn CGDataProviderCreateWithData(info: *mut c_void, data: *const c_void, size: usize, release: *const c_void) -> *mut c_void;
    fn CGDataProviderRelease(p: *mut c_void);
    fn CGImageCreate(
        width: usize,
        height: usize,
        bits_per_component: usize,
        bits_per_pixel: usize,
        bytes_per_row: usize,
        space: *mut c_void,
        info: u32,
        provider: *mut c_void,
        decode: *const f64,
        interpolate: bool,
        intent: i32,
    ) -> *mut objc2_core_graphics::CGImage;
}

/// A CGImage from premultiplied BGRA (copied: the image may outlive `px`).
unsafe fn cg_image_bgra(px: &[u8], w: usize, h: usize) -> Option<objc2_core_foundation::CFRetained<objc2_core_graphics::CGImage>> {
    unsafe {
        let data = Box::leak(px.to_vec().into_boxed_slice());
        let cs = CGColorSpaceCreateDeviceRGB();
        let provider = CGDataProviderCreateWithData(std::ptr::null_mut(), data.as_ptr() as *const c_void, data.len(), std::ptr::null());
        let img = CGImageCreate(w, h, 8, 32, w * 4, cs, 2 | (2 << 12), provider, std::ptr::null(), false, 0);
        CGDataProviderRelease(provider);
        CGColorSpaceRelease(cs);
        std::ptr::NonNull::new(img).map(|p| objc2_core_foundation::CFRetained::from_raw(p))
    }
}

/// Runs the window's events until it is closed.
pub fn run_loop() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    loop {
        autoreleasepool(|_| {
            let app = NSApplication::sharedApplication(mtm);
            let until = NSDate::dateWithTimeIntervalSinceNow(0.03);
            let mode = unsafe { NSDefaultRunLoopMode };
            if let Some(ev) = app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&until), mode, true) {
                app.sendEvent(&ev);
            }
            UI.with_borrow_mut(|ui| {
                let Some(ui) = ui.as_mut() else { return };
                if CLOSE_REQ.swap(false, Ordering::SeqCst) && !CLOSED.load(Ordering::SeqCst) {
                    ui.window.close();
                }
                if FULLSCREEN_REQ.swap(false, Ordering::SeqCst) {
                    ui.window.toggleFullScreen(None);
                }
                if CHROME_DIRTY.swap(false, Ordering::Relaxed) {
                    update_chrome(ui, mtm);
                }
                // Known once the host has said what it is; until then a PC.
                let mac = crate::quality::host_mac();
                if ui.menus_mac != Some(mac) {
                    ui.menus_mac = Some(mac);
                    ui.menus.show(mac);
                }
                let generation = window::CURSORS.lock().unwrap().as_ref().map_or(0, |c| c.generation);
                if CURSOR_DIRTY.swap(false, Ordering::Relaxed) || generation != ui.cursor_gen {
                    ui.cursor_gen = generation;
                    ui.cursor = build_cursor(ui);
                    ui.window.invalidateCursorRectsForView(&ui.view);
                }
            });
        });
        if CLOSED.load(Ordering::SeqCst) {
            break;
        }
    }
    UI.with_borrow_mut(|ui| *ui = None);
}
