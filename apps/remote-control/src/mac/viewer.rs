//! macOS viewer: the session window (AppKit). The picture is a layer-backed
//! view whose layer commits the latest decoded IOSurface on the main thread.
//! Keyboard and mouse go to the host as on Windows. On a PC
//! the modifiers go where they sit: ⌘ is the Windows key, ⌃ is Ctrl, ⌥ is
//! Alt (or, with this device’s swap preference, ⌘ is Ctrl and ⌃ the Windows key);
//! a Mac host gets ⌘ as ⌘. Shortcuts with both ⌃ and ⌘ stay on the Mac (the
//! Session menu: full screen ⌃⌘F, Ctrl+Alt+Del ⌃⌘⌫, disconnect ⌃⌘W).

#![allow(dead_code)]

use std::{
    cell::{Cell, OnceCell, RefCell},
    ffi::c_void,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

#[path = "files_popover.rs"]
mod files_popover;
#[path = "session_menu.rs"]
mod session_menu;
use session_menu::{Action, Row, SliderKind};

use anyhow::{Result, bail};
use objc2::{
    AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertThirdButtonReturn, NSAppearance,
    NSAppearanceCustomization, NSAppearanceNameDarkAqua,
    NSApplication, NSApplicationActivationPolicy, NSApplicationPresentationOptions, NSAutoresizingMaskOptions,
    NSBackingStoreType, NSButton, NSCellImagePosition, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSCursor, NSDragOperation, NSDraggingDestination, NSDraggingInfo,
    NSEvent, NSEventMask, NSEventModifierFlags, NSEventPhase, NSEventType, NSFloatingWindowLevel, NSFont,
    NSFontWeightMedium, NSFontWeightSemibold, NSImage, NSImageSymbolConfiguration, NSMenu, NSMenuDelegate, NSMenuItem,
    NSMenuItemValidation, NSMenuToolbarItem, NSModalResponse, NSModalResponseCancel,
    NSModalResponseOK, NSNormalWindowLevel, NSOpenPanel,
    NSPasteboardTypeFileURL, NSResponder, NSScreen, NSSecureTextField,
    NSControlSize, NSGestureRecognizerState, NSPanGestureRecognizer,
    NSSegmentedControl, NSSegmentSwitchTracking, NSSlider, NSStackView,
    NSTextAlignment,
    NSTextField, NSTitlebarSeparatorStyle, NSToolbar, NSToolbarDelegate, NSToolbarDisplayMode,
    NSToolbarFlexibleSpaceItemIdentifier, NSToolbarItem, NSToolbarItemIdentifier,
    NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
    NSWindowDelegate, NSWindowStyleMask, NSWindowTitleVisibility, NSWindowToolbarStyle,
};
use objc2_foundation::{NSArray, NSDate, NSDefaultRunLoopMode, NSNotification, NSPoint, NSRect, NSSet, NSSize, NSString};
use objc2_quartz_core::{CALayer, CATransaction, kCAGravityResizeAspect};

use crate::{
    i18n::tr,
    hotkeys::{self, Action as Shortcut, KeyboardPrefs},
    keys::{self, KeyRouter, Mods, Route},
    lobby::{ViewerSocket, profile_id},
    macdecode::Picture,
    proto::Msg,
    view::actions as viewer_actions,
    viewer_menu::{self, HostOs, NoDisplayButton, PC_SHORTCUTS},
    window::{self, WindowState},
};

/// An opaque window generation, never an AppKit object pointer.
#[derive(Clone, Copy)]
pub struct Handle {
    generation: usize,
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferGetIOSurface(pb: *mut c_void) -> *mut c_void;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGAssociateMouseAndMouseCursorPosition(connected: u32) -> i32;
    fn CGDisplayHideCursor(display: u32) -> i32;
    fn CGDisplayShowCursor(display: u32) -> i32;
    fn CGMainDisplayID() -> u32;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

const K_CG_EVENT_SOURCE_STATE_HID: i32 = 1;
const K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT: u64 = 0x0001_0000;

fn local_caps_lock() -> bool {
    unsafe { CGEventSourceFlagsState(K_CG_EVENT_SOURCE_STATE_HID) & K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT != 0 }
}

#[derive(Debug, PartialEq, Eq)]
enum PendingFrame<P> {
    Show(P, u64),
    Clear,
}

/// Only the main thread takes a picture or updates the committed picture. A stale
/// handle or a delayed callback cannot consume work for a different window.
struct FrameSlot<P> {
    generation: usize,
    shown: Option<(P, u64)>,
    pending: Option<PendingFrame<P>>,
    scheduled: bool,
}

impl<P> FrameSlot<P> {
    const fn new(generation: usize) -> Self {
        Self { generation, shown: None, pending: None, scheduled: false }
    }

    fn enqueue(&mut self, generation: usize, pic: P, epoch: u64) -> Option<(bool, bool)> {
        if generation == 0 || generation != self.generation { return None; }
        let displaced = matches!(
            self.pending.replace(PendingFrame::Show(pic, epoch)),
            Some(PendingFrame::Show(..))
        );
        Some((!std::mem::replace(&mut self.scheduled, true), displaced))
    }

    fn clear(&mut self, generation: usize) -> Option<bool> {
        if generation == 0 || generation != self.generation { return None; }
        self.shown = None;
        self.pending = Some(PendingFrame::Clear);
        Some(!std::mem::replace(&mut self.scheduled, true))
    }

    fn take(&mut self, generation: usize) -> Option<PendingFrame<P>> {
        if self.generation != generation { return None; }
        self.scheduled = false;
        self.pending.take()
    }
}

#[test]
fn macviewer_frame_slot_coalesces_and_invalidates_stale_generation() {
    let mut slot: FrameSlot<u8> = FrameSlot::new(4);
    assert_eq!(slot.enqueue(0, 10, 0), None);
    assert_eq!(slot.enqueue(3, 10, 0), None);
    assert_eq!(slot.enqueue(4, 10, 0), Some((true, false)));
    assert_eq!(slot.enqueue(4, 20, 0), Some((false, true)));
    assert_eq!(slot.take(3), None);
    assert_eq!(slot.take(4), Some(PendingFrame::Show(20, 0)));
    assert_eq!(slot.take(4), None);
    assert_eq!(slot.enqueue(4, 30, 2), Some((true, false)));
    slot.shown = Some((20, 0));
    assert_eq!(slot.clear(3), None);
    assert_eq!(slot.clear(4), Some(false));
    assert!(slot.shown.is_none());
    assert_eq!(slot.take(4), Some(PendingFrame::Clear));
    assert_eq!(slot.clear(4), Some(true));
    assert_eq!(slot.enqueue(4, 35, 2), Some((false, false)));
    assert_eq!(slot.take(4), Some(PendingFrame::Show(35, 2)));
    slot = FrameSlot::new(5);
    assert_eq!(slot.take(4), None);
    assert_eq!(slot.enqueue(4, 40, 2), None);
    assert_eq!(slot.enqueue(5, 50, 2), Some((true, false)));
    assert_eq!(slot.take(5), Some(PendingFrame::Show(50, 2)));
}

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

fn schedule_commit(generation: usize, wake: bool) {
    if let Some(mtm) = MainThreadMarker::new() {
        autoreleasepool(|_| commit_latest(generation, mtm));
    } else if wake {
        let handle = window::bound_handle();
        dispatch2::DispatchQueue::main().exec_async(move || {
            let _scope = handle.as_ref().map(window::ViewerWindowHandle::bind);
            autoreleasepool(|_| commit_latest(generation, MainThreadMarker::new().expect("main queue")));
        });
    }
}

pub(crate) fn clear_current_picture() {
    let (generation, wake) = {
        let instance = window::current_instance();
        let mut slot = instance.viewer.frames.lock().unwrap();
        let generation = slot.generation;
        let Some(wake) = slot.clear(generation) else { return };
        (generation, wake)
    };
    schedule_commit(generation, wake);
}

fn commit_latest(generation: usize, _mtm: MainThreadMarker) {
    let instance = window::current_instance();
    crate::view::with_present_epoch(|cur_epoch| {
        let Some(pending) = instance.viewer.frames.lock().unwrap().take(generation) else { return };
        if instance.is_closed() || instance.viewer.close_req.load(Ordering::Acquire) { return; }
        let layer = with_ui(|slot| {
            slot.as_ref().filter(|ui| ui.generation == generation).map(|ui| ui.layer.clone())
        });
        let Some(layer) = layer else { return };
        match pending {
            PendingFrame::Show(pic, pic_epoch) if cur_epoch & 1 == 0 && pic_epoch == cur_epoch
                && instance.visible.load(Ordering::Acquire) => {
                let surface = unsafe { CVPixelBufferGetIOSurface(pic.pixel_buffer()) };
                if surface.is_null() { return; }
                // Both the old and new pixel buffers stay alive through the transaction.
                CATransaction::begin();
                CATransaction::setDisableActions(true);
                unsafe { layer.setContents(Some(&*(surface as *const AnyObject))) };
                CATransaction::commit();
                let pb = pic.pixel_buffer();
                let size = unsafe {
                    (
                        crate::macmedia::CVPixelBufferGetWidth(pb) as u32,
                        crate::macmedia::CVPixelBufferGetHeight(pb) as u32,
                    )
                };
                let mut slot = instance.viewer.frames.lock().unwrap();
                if slot.generation == generation {
                    slot.shown = Some((pic, pic_epoch));
                }
                drop(slot);
                if ui_ctx().committed_size.replace(Some(size)) != Some(size) { host_cursor_changed(); }
            }
            PendingFrame::Clear | PendingFrame::Show(..) => {
                CATransaction::begin();
                CATransaction::setDisableActions(true);
                unsafe { layer.setContents(None) };
                CATransaction::commit();
                let mut slot = instance.viewer.frames.lock().unwrap();
                if slot.generation == generation {
                    slot.shown = None;
                }
                drop(slot);
                if ui_ctx().committed_size.replace(None).is_some() { host_cursor_changed(); }
            }
        }
    });
}

impl Handle {
    // The UI and render loops both need the restore edge,
    // even if no picture arrived while the window was minimized.
    pub(crate) fn take_gap_reset(&self) -> bool {
        window::current_instance().viewer.reset_gap.swap(false, Ordering::AcqRel)
    }

    pub(crate) fn shown_picture(&self, epoch: u64) -> Option<Picture> {
        let instance = window::current_instance();
        let slot = instance.viewer.frames.lock().unwrap();
        if slot.generation != self.generation || instance.is_closed() { return None; }
        slot.shown.as_ref().filter(|(_, e)| *e == epoch).map(|(p, _)| Picture(p.0.clone()))
    }

    pub(crate) fn clear(&self) {
        let generation = self.generation;
        let Some(wake) = window::current_instance().viewer.frames.lock().unwrap().clear(generation) else { return };
        schedule_commit(generation, wake);
    }

    /// Enqueues the latest decoded picture for main-thread presentation without blocking.
    /// Returns `Some(displaced)` when accepted (`displaced` is true if an unpresented frame was overwritten).
    pub fn show(&self, pic: Picture, epoch: u64) -> Option<bool> {
        let instance = window::current_instance();
        let pb = pic.pixel_buffer();
        if pb.is_null()
            || unsafe { CVPixelBufferGetIOSurface(pb) }.is_null()
            || !instance.visible.load(Ordering::Acquire)
            || instance.is_closed()
            || instance.viewer.close_req.load(Ordering::Acquire)
        {
            return None;
        }
        let generation = self.generation;
        let (wake, displaced) = instance.viewer.frames.lock().unwrap().enqueue(generation, pic, epoch)?;
        schedule_commit(generation, wake);
        Some(displaced)
    }
}

static WAKE_PENDING: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_minimized() -> bool {
    window::current_instance().viewer.miniaturized.load(Ordering::Acquire)
}

pub(crate) fn sync_lock_keys_soon() {
    window::current_instance().viewer.lock_keys_dirty.store(true, Ordering::Release);
    wake_ui();
}

pub(crate) fn wake_game_mouse() {
    window::current_instance().viewer.game_mouse_dirty.store(true, Ordering::Release);
    wake_ui();
}

pub(crate) fn stop_game_mouse() {
    window::current_instance().viewer.game_mouse_stop_req.store(true, Ordering::Release);
    wake_ui();
}

struct Ui {
    app: Retained<NSApplication>,
    menus: (Retained<NSMenu>, Retained<NSMenu>),
    generation: usize,
    layer: Retained<CALayer>,
    window: Retained<NSWindow>,
    view: Retained<PictureView>,
    hud: Retained<HudView>,
    target: Retained<Target>,
    viewer: Option<ViewerSocket>,
    sigterm: Option<SigtermGuard>,
    started_minimized: bool,
    /// Last host classification shown in the session menus (None: no Info yet).
    menus_mac: Option<bool>,
    cursor: Option<Retained<NSCursor>>,
    cursor_gen: u64,
}

/// Session menu items that depend on the host: a PC gets Ctrl+Alt+Del and
/// "⌘ acts as Ctrl", a Mac gets Force Quit and its shortcuts (which this Mac
/// would keep for itself if typed).
#[derive(Clone)]
struct HostMenus {
    sas: Retained<NSMenuItem>,
    pc_only: Vec<Retained<NSMenuItem>>,
    mac_only: Vec<Retained<NSMenuItem>>,
    cmd: Retained<NSMenuItem>,
}

impl HostMenus {
    fn show(&self, mac: Option<bool>, show_swap: bool) {
        let is_mac = mac == Some(true);
        self.sas.setTitle(&NSString::from_str(if is_mac {
            tr("强制退出", "Force Quit")
        } else {
            tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del")
        }));
        for it in &self.pc_only {
            it.setHidden(is_mac);
        }
        for it in &self.mac_only {
            it.setHidden(!is_mac);
        }
        self.cmd.setHidden(!show_swap);
    }
}

#[derive(Default)]
pub(crate) struct ViewerState {
    frames: Mutex<FrameSlot<Picture>>,
    close_req: AtomicBool,
    fullscreen_req: AtomicBool,
    fullscreen: AtomicBool,
    transition: AtomicBool,
    miniaturized: AtomicBool,
    restored: AtomicBool,
    reset_gap: AtomicBool,
    pub(crate) chrome_dirty: AtomicBool,
    cursor_dirty: AtomicBool,
    host_cursor_dirty: AtomicBool,
    lock_keys_dirty: AtomicBool,
    game_mouse_dirty: AtomicBool,
    game_mouse_stop_req: AtomicBool,
    input_released: AtomicBool,
    scroll: Mutex<(f64, f64)>,
    reveal: AtomicBool,
}

impl<P> Default for FrameSlot<P> {
    fn default() -> Self { Self::new(0) }
}

// NSWindow, its retained content and all input-routing state belong to one tab.
// AppKit can synchronously dispatch a different window's delegate during a call.
#[derive(Default)]
struct UiContext {
    ui: RefCell<Option<Ui>>,
    router: RefCell<KeyRouter>,
    mod_tracker: Cell<ModifierTracker>,
    mod_swap: RefCell<keys::ModSwapLatch>,
    passthrough_paused: Cell<bool>,
    forwarded_buttons: Cell<u8>,
    committed_size: Cell<Option<(u32, u32)>>,
    esc_hold_state: Cell<EscHold>,
    game_mouse_cursor_hidden: Cell<bool>,
    game_mouse_manual: Cell<bool>,
    game_mouse_remote_want: Cell<bool>,
    game_mouse_auto_suppressed: Cell<bool>,
    no_display_prompted: Cell<Option<u8>>,
    group: RefCell<GroupWindows>,
}

struct Owner(Option<window::ViewerWindowHandle>);

impl Default for Owner {
    fn default() -> Self { Self(window::bound_handle()) }
}

impl Owner {
    fn bind(&self) -> Option<window::Binding> {
        self.0.as_ref().map(window::ViewerWindowHandle::bind)
    }
}

thread_local! {
    static STANDALONE: std::rc::Rc<UiContext> = Default::default();
    static TABS: RefCell<Vec<HostedTab>> = const { RefCell::new(Vec::new()) };
    static LAST_KEY: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone)]
struct HostedTab {
    handle: window::ViewerWindowHandle,
    context: std::rc::Rc<UiContext>,
}

fn ui_ctx() -> std::rc::Rc<UiContext> {
    if let Some(instance) = window::bound_instance() {
        return TABS.with_borrow(|tabs| tabs.iter()
            .find(|t| Arc::ptr_eq(&t.handle.0, &instance))
            .map(|t| t.context.clone()).unwrap_or_default());
    }
    STANDALONE.with(Clone::clone)
}

fn with_ui<R>(f: impl FnOnce(&Option<Ui>) -> R) -> R { f(&ui_ctx().ui.borrow()) }
fn with_ui_mut<R>(f: impl FnOnce(&mut Option<Ui>) -> R) -> R { f(&mut ui_ctx().ui.borrow_mut()) }
fn with_ui_cell<R>(f: impl FnOnce(&RefCell<Option<Ui>>) -> R) -> R { f(&ui_ctx().ui) }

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

#[derive(Clone, Copy, Default)]
struct ModifierTracker {
    ctrl: bool,
    alt: bool,
    shift: bool,
    cmd: bool,
}

impl ModifierTracker {
    const fn empty() -> Self {
        Self { ctrl: false, alt: false, shift: false, cmd: false }
    }

    /// Resolves `flagsChanged:` transitions, handling both hardware device-side bits
    /// and synthetic generic-flag-only events (including `key == 0` with left-side fallback).
    fn update(&mut self, key: u16, raw_flags: u64) -> Vec<(u16, bool)> {
        let now_ctrl = raw_flags & (NSEventModifierFlags::Control.0 as u64) != 0;
        let now_alt = raw_flags & (NSEventModifierFlags::Option.0 as u64) != 0;
        let now_shift = raw_flags & (NSEventModifierFlags::Shift.0 as u64) != 0;
        let now_cmd = raw_flags & (NSEventModifierFlags::Command.0 as u64) != 0;

        if let Some(bit) = modifier_bit(key) {
            let (group_mask, now_on, slot) = match key {
                0x3B | 0x3E => (0x0001 | 0x2000, now_ctrl, &mut self.ctrl),
                0x38 | 0x3C => (0x0002 | 0x0004, now_shift, &mut self.shift),
                0x37 | 0x36 => (0x0008 | 0x0010, now_cmd, &mut self.cmd),
                0x3A | 0x3D => (0x0020 | 0x0040, now_alt, &mut self.alt),
                _ => unreachable!(),
            };
            let down = if raw_flags & bit != 0 {
                *slot = true;
                Some(true)
            } else if raw_flags & group_mask != 0 {
                *slot = now_on;
                Some(false)
            } else if now_on != *slot {
                *slot = now_on;
                Some(now_on)
            } else {
                None
            };
            return down.into_iter().map(|d| (key, d)).collect();
        }

        if key == 0x39 {
            return Vec::new();
        }

        // Generic-flag-only event without a modifier keyCode (e.g. keyCode == 0):
        // emit left-side keyCodes for every generic modifier that transitioned.
        let mut out = Vec::new();
        for (fallback_key, now_on, slot) in [
            (0x3B, now_ctrl, &mut self.ctrl),
            (0x3A, now_alt, &mut self.alt),
            (0x38, now_shift, &mut self.shift),
            (0x37, now_cmd, &mut self.cmd),
        ] {
            if now_on != *slot {
                *slot = now_on;
                out.push((fallback_key, now_on));
            }
        }
        out
    }
}

#[test]
fn modifier_tracker_handles_generic_flags_and_zero_keycode() {
    let mut t = ModifierTracker::empty();
    let ctrl_flag = NSEventModifierFlags::Control.0 as u64;
    let shift_flag = NSEventModifierFlags::Shift.0 as u64;
    let cmd_flag = NSEventModifierFlags::Command.0 as u64;

    // Generic-flag-only event with a valid keyCode (no low-16-bit side bit).
    assert_eq!(t.update(0x3B, ctrl_flag), vec![(0x3B, true)]);
    assert_eq!(t.update(0x3B, ctrl_flag), vec![]);
    assert_eq!(t.update(0x3B, 0), vec![(0x3B, false)]);

    // Zero keyCode falls back consistently to left-side modifier keyCodes.
    assert_eq!(t.update(0, ctrl_flag | cmd_flag), vec![(0x3B, true), (0x37, true)]);
    assert_eq!(t.update(0, cmd_flag), vec![(0x3B, false)]);
    assert_eq!(t.update(0, 0), vec![(0x37, false)]);

    // Hardware two-sided Shift with device bits.
    assert_eq!(t.update(0x38, shift_flag | 0x0002), vec![(0x38, true)]);
    assert_eq!(t.update(0x3C, shift_flag | 0x0006), vec![(0x3C, true)]);
    assert_eq!(t.update(0x3C, shift_flag | 0x0002), vec![(0x3C, false)]);
    assert_eq!(t.update(0x38, 0x0100), vec![(0x38, false)]);

    // Reset clears tracked state so a subsequent press is seen cleanly.
    assert_eq!(t.update(0, ctrl_flag), vec![(0x3B, true)]);
    t = ModifierTracker::empty();
    assert_eq!(t.update(0x3B, ctrl_flag), vec![(0x3B, true)]);
}

// AppKit preflight and KeyRouter must both filter via keys::shortcut
// before the router records a swallowed key-down.
#[test]
fn game_mouse_chord_triggers_shortcut_on_mac() {
    assert!(Shortcut::GameMouse.supported_on_current_platform());
    let prefs = KeyboardPrefs::default();
    let mods = Mods { ctrl: true, alt: true, shift: true, win: false };
    let vk = u32::from(b'G');
    assert_eq!(keys::shortcut(prefs.actions, vk, mods, true), Some(Shortcut::GameMouse));
    let mut router = KeyRouter::default();
    assert_eq!(router.appkit_down(vk, 0x22, false, mods, prefs), (None, Route::Shortcut(Shortcut::GameMouse)));
    assert_eq!(router.appkit_down(vk, 0x22, true, mods, prefs), (None, Route::Drop));
    assert_eq!(router.route(vk, 0x22, false, mods, prefs), Route::Drop);
    let custom = prefs.actions.with(Shortcut::GameMouse, Some("Ctrl+Alt+Shift+K".parse().unwrap())).unwrap();
    assert_eq!(keys::shortcut(custom, b'K'.into(), mods, true), Some(Shortcut::GameMouse));
    assert_eq!(keys::shortcut(custom, b'Q'.into(), mods, true), Some(Shortcut::Quit));
}

const ESC_HOLD: Duration = Duration::from_secs(1);
const ESC_REPEAT_GAP: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Default)]
struct EscHold {
    since: Option<(Instant, Instant)>,
    fired: bool,
}

impl EscHold {
    fn on_esc(&mut self, down: bool, now: Instant) -> bool {
        if !down {
            *self = Self::default();
            return false;
        }
        let since = match self.since {
            Some((since, last)) if now.duration_since(last) <= ESC_REPEAT_GAP => since,
            _ => {
                self.fired = false;
                now
            }
        };
        self.since = Some((since, now));
        if self.fired || now.duration_since(since) < ESC_HOLD {
            return false;
        }
        self.fired = true;
        true
    }
}

thread_local! {

    static HOTKEYS: Cell<KeyboardPrefs> = Cell::new(KeyboardPrefs::default());

}

static PROFILE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

static MINIMIZE_LOCAL: AtomicBool = AtomicBool::new(false);

static SETTINGS_PATH: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Local shortcuts use physical modifiers regardless of the PC command-key preference.
pub fn init_keys(key: &std::path::Path) {
    let _ = PROFILE.set(profile_id(key));
    let _ = SETTINGS_PATH.set(crate::store::settings_path(key));
    reload_hotkeys();
}

fn reload_hotkeys() {
    let Some(path) = SETTINGS_PATH.get() else { return };
    match crate::store::Settings::load_read_only(path) {
        Ok(s) => HOTKEYS.set(s.keyboard_prefs()),
        Err(e) => crate::log!("mac viewer: failed to reload hotkeys: {e:#}"),
    }
}

fn effective_keyboard_prefs() -> KeyboardPrefs {
    let mut prefs = HOTKEYS.get();
    if ui_ctx().passthrough_paused.get() {
        prefs.local_passthrough = hotkeys::LocalPassthrough::EMPTY;
    }
    prefs
}

/// mac_to_scan is the inverse of the Mac injector: its wire Ctrl already means ⌘.
fn map_mac_scan(latch: &mut keys::ModSwapLatch, scan: u16, down: bool, host: Option<bool>, swap: bool) -> u16 {
    latch.map(scan, down, host == Some(false) && !swap)
}

#[test]
fn mac_modifiers_keep_their_destination_through_release() {
    let mut latch = keys::ModSwapLatch::default();
    for (key, pc_physical, pc_swapped) in [
        (0x37, 0xE05B, 0x1D), (0x36, 0xE05C, 0xE01D),
        (0x3B, 0x1D, 0xE05B), (0x3E, 0xE01D, 0xE05C),
    ] {
        let scan = mac_to_scan(key).unwrap();
        for (host, swap, expected) in [
            (Some(false), false, pc_physical), (Some(false), true, pc_swapped),
            (Some(true), false, scan), (Some(true), true, scan), (None, false, scan),
        ] {
            assert_eq!(map_mac_scan(&mut latch, scan, true, host, swap), expected);
            assert_eq!(map_mac_scan(&mut latch, scan, false, Some(false), !swap), expected);
        }
    }
}

fn key_scan(key: u16, down: bool) -> Option<u16> {
    let scan = mac_to_scan(key)?;
    let q = crate::quality::current();
    Some(map_mac_scan(&mut ui_ctx().mod_swap.borrow_mut(), scan, down, q.host_mac_state(), q.effective_swap_ctrl_cmd()))
}

fn reset_keys() {
    ui_ctx().mod_tracker.set(ModifierTracker::empty());
    ui_ctx().mod_swap.borrow_mut().clear();
    {
        let ctx = ui_ctx();
        let mut router = ctx.router.borrow_mut();
        router.clear();
        router.reset_shortcuts();
    }
}

pub fn release_all() {
    ui_ctx().forwarded_buttons.set(0);
    reset_keys();
    window::send_input(Msg::ReleaseAll);
}

fn caps_event(negotiated: bool, on: bool, mut send: impl FnMut(Msg)) {
    if negotiated {
        send(Msg::LockKeys { valid: 1, mask: u8::from(on) });
    } else {
        send(Msg::Key { scan: 0x3A, down: true });
        send(Msg::Key { scan: 0x3A, down: false });
    }
}

#[test]
fn caps_event_never_sends_both_state_and_press() {
    for on in [false, true] {
        let mut sent = Vec::new();
        caps_event(true, on, |m| sent.push(m));
        assert_eq!(sent, [Msg::LockKeys { valid: 1, mask: u8::from(on) }]);
        sent.clear();
        caps_event(false, on, |m| sent.push(m));
        assert_eq!(sent, [Msg::Key { scan: 0x3A, down: true }, Msg::Key { scan: 0x3A, down: false }]);
    }
}

fn local_mods(ev: &NSEvent) -> Mods {
    let flags = ev.modifierFlags();
    Mods {
        ctrl: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        shift: flags.contains(NSEventModifierFlags::Shift),
        win: flags.contains(NSEventModifierFlags::Command),
    }
}

fn custom_shortcut(ev: &NSEvent) -> Option<Shortcut> {
    let vk = crate::hotkeys::mac::vk(ev.keyCode())?;
    keys::shortcut(HOTKEYS.get().actions, vk.into(), local_mods(ev), true)
}

fn is_key_window() -> bool {
    with_ui_cell(|cell| cell.try_borrow().ok().and_then(|ui| ui.as_ref().map(|u| u.window.isKeyWindow())).unwrap_or(false))
}

fn enter_game_mouse(manual: bool) {
    if !input_active()
        || window::is_closed()
        || window::no_display()
        || window::current_instance().viewer.transition.load(Ordering::Acquire)
        || !is_key_window()
    {
        return;
    }
    if window::game_mouse::active() {
        if manual {
            ui_ctx().game_mouse_manual.set(true);
        }
        return;
    }
    unsafe { CGAssociateMouseAndMouseCursorPosition(0) };
    if !ui_ctx().game_mouse_cursor_hidden.replace(true) {
        unsafe { CGDisplayHideCursor(CGMainDisplayID()) };
    }
    window::game_mouse::set_active(true);
    ui_ctx().game_mouse_manual.set(manual);
    ui_ctx().game_mouse_auto_suppressed.set(false);
    ui_ctx().esc_hold_state.set(EscHold::default());
    refresh_chrome();
}

fn leave_game_mouse(manual_release: bool) {
    if ui_ctx().game_mouse_cursor_hidden.replace(false) {
        unsafe { CGDisplayShowCursor(CGMainDisplayID()) };
    }
    if window::game_mouse::active() {
        unsafe { CGAssociateMouseAndMouseCursorPosition(1) };
        window::game_mouse::set_active(false);
    }
    ui_ctx().game_mouse_manual.set(false);
    if manual_release && ui_ctx().game_mouse_remote_want.get() {
        ui_ctx().game_mouse_auto_suppressed.set(true);
    }
    ui_ctx().esc_hold_state.set(EscHold::default());
    reset_local_cursor();
    refresh_chrome();
}

fn handle_game_mouse_hint(want: bool) {
    ui_ctx().game_mouse_remote_want.set(want);
    if want {
        if !ui_ctx().game_mouse_auto_suppressed.get() && !window::game_mouse::active() {
            enter_game_mouse(false);
        }
    } else {
        ui_ctx().game_mouse_auto_suppressed.set(false);
        if window::game_mouse::active() && !ui_ctx().game_mouse_manual.get() {
            leave_game_mouse(false);
        }
    }
}

fn set_released(released: bool) {
    if released {
        release_all();
        leave_game_mouse(false);
    }
    window::current_instance().viewer.input_released.store(released, Ordering::Release);
    if let Some(s) = window::current_instance().state.get() {
        s.focused.store(s.input && !released, Ordering::Relaxed);
    }
    if !released {
        window::sync_lock_keys_mask(local_caps_lock());
        if ui_ctx().game_mouse_remote_want.get() && !ui_ctx().game_mouse_auto_suppressed.get() && !window::game_mouse::active() {
            enter_game_mouse(false);
        }
    }
    cursor_changed();
    refresh_chrome();
}

fn input_active() -> bool {
    window::input() && !window::current_instance().viewer.input_released.load(Ordering::Acquire)
}

fn cycle_native_tab(action: Shortcut) {
    let Some(win) = with_ui(|ui| ui.as_ref().map(|ui| ui.window.clone())) else { return };
    let Some(group) = win.tabGroup() else { return };
    let windows = group.windows();
    let count = windows.count();
    if count < 2 { return; }
    let selected = group.selectedWindow().unwrap_or_else(|| win.clone());
    let Some(index) = windows.iter().position(|candidate| std::ptr::eq(&*candidate, &*selected)) else { return };
    let next = if action == Shortcut::PrevTab {
        (index + count - 1) % count
    } else {
        (index + 1) % count
    };
    let target = windows.objectAtIndex(next);
    release_all();
    leave_game_mouse(false);
    group.setSelectedWindow(Some(&target));
    show_viewer_window(&target);
}

fn run_shortcut(action: Shortcut) {
    if window::is_closed() { return; }
    match action {
        Shortcut::Boss => {
            release_all();
            leave_game_mouse(false);
            // Do not block AppKit on the lobby's request/reply socket.
            let result = std::thread::Builder::new().name("minimize-local".into()).spawn(|| {
                if !PROFILE.get().is_some_and(|&id| ViewerSocket::toggle(id)) {
                    MINIMIZE_LOCAL.store(true, Ordering::Release);
                    wake_ui();
                }
            });
            if result.is_err() { MINIMIZE_LOCAL.store(true, Ordering::Release); wake_ui(); }
        }
        Shortcut::Fullscreen => toggle_fullscreen(),
        Shortcut::Release if window::input() => set_released(true),
        Shortcut::Sas if input_active() => {
            window::send_sas();
        }
        Shortcut::GameMouse if input_active() && !window::no_display() => {
            if window::game_mouse::active() {
                leave_game_mouse(true);
            } else {
                enter_game_mouse(true);
            }
        }
        Shortcut::PrevTab | Shortcut::NextTab => cycle_native_tab(action),
        Shortcut::Quit => window::disconnect(),
        _ => {}
    }
}

// ---- pointer

/// Where the picture is in a view of `bounds` (the stream, fit and centred).
fn picture_rect(bounds: NSSize) -> NSRect {
    fit_picture(bounds, window::stream_size())
}

fn fit_picture(bounds: NSSize, (sw, sh): (u32, u32)) -> NSRect {
    if sw == 0 || sh == 0 { return NSRect::default(); }
    let (sw, sh) = (sw as f64, sh as f64);
    let scale = (bounds.width / sw).min(bounds.height / sh);
    let (w, h) = (sw * scale, sh * scale);
    NSRect::new(NSPoint::new((bounds.width - w) / 2.0, (bounds.height - h) / 2.0), NSSize::new(w, h))
}

fn resume_hit(bounds: NSSize, committed: Option<(u32, u32)>, p: NSPoint) -> bool {
    let Some(size) = committed else { return false };
    let r = fit_picture(bounds, size);
    (r.origin.x..r.origin.x + r.size.width).contains(&p.x)
        && (r.origin.y..r.origin.y + r.size.height).contains(&p.y)
}

#[test]
fn resume_hit_excludes_letterbox_and_empty_frames() {
    let bounds = NSSize::new(1280.0, 720.0);
    let center = NSPoint::new(640.0, 360.0);
    assert!(!resume_hit(bounds, None, center));
    assert!(!resume_hit(bounds, Some((0, 720)), center));
    assert!(resume_hit(bounds, Some((1280, 720)), center));
    let hit = |x, y| resume_hit(bounds, Some((960, 720)), NSPoint::new(x, y));
    assert!(hit(160.0, 0.0));
    assert!(hit(640.0, 360.0));
    for (x, y) in [(159.0, 360.0), (1120.0, 360.0), (640.0, -1.0), (640.0, 720.0)] {
        assert!(!hit(x, y));
    }
}

/// A point in the view (flipped: y down) mapped in backing pixels so the
/// rightmost/bottommost display pixels reach 65535 on both 1x and 2x Retina.
fn to_stream_in(bounds: NSSize, stream: (u32, u32), p: NSPoint, scale: f64) -> (u16, u16) {
    let r = fit_picture(bounds, stream);
    let scale = scale.max(1.0);
    let span_x = ((r.size.width * scale).round() - 1.0).max(1.0);
    let span_y = ((r.size.height * scale).round() - 1.0).max(1.0);
    let nx = ((p.x - r.origin.x) * scale / span_x).clamp(0.0, 1.0);
    let ny = ((p.y - r.origin.y) * scale / span_y).clamp(0.0, 1.0);
    ((nx * 65535.0).round() as u16, (ny * 65535.0).round() as u16)
}

fn host_cursor_point(r: NSRect, x: u16, y: u16, scale: f64) -> NSPoint {
    let offset = |value: u16, span: f64| {
        f64::from(value) / f64::from(u16::MAX) * ((span * scale).round() - 1.0).max(0.0) / scale
    };
    NSPoint::new(r.origin.x + offset(x, r.size.width), r.origin.y + offset(y, r.size.height))
}

#[test]
fn host_cursor_uses_the_picture_not_the_letterbox() {
    let bounds = NSSize::new(1280.0, 720.0);
    let stream = (960, 720);
    let r = fit_picture(bounds, stream);
    for scale in [1.0, 2.0] {
        for (x, y) in [(0, 0), (0, 65535), (32768, 12345), (65535, 65535)] {
            let p = host_cursor_point(r, x, y, scale);
            assert!(resume_hit(bounds, Some(stream), p));
            assert_eq!(to_stream_in(bounds, stream, p, scale), (x, y));
        }
    }
}

#[test]
fn to_stream_maps_1x_and_2x_corners_and_edges() {
    let bounds = NSSize::new(1280.0, 720.0);
    // 1x: backing pixels 0..=1279 x 0..=719
    assert_eq!(to_stream_in(bounds, (1280, 720), NSPoint::new(0.0, 0.0), 1.0), (0, 0));
    assert_eq!(to_stream_in(bounds, (1280, 720), NSPoint::new(1279.0, 719.0), 1.0), (65535, 65535));
    assert_eq!(to_stream_in(bounds, (1280, 720), NSPoint::new(1280.0, 720.0), 1.0), (65535, 65535));
    // 2x Retina: backing pixels 0..=2559 x 0..=1439 -> last pixel at (1279.5, 719.5) pt
    assert_eq!(to_stream_in(bounds, (2560, 1440), NSPoint::new(0.0, 0.0), 2.0), (0, 0));
    assert_eq!(to_stream_in(bounds, (2560, 1440), NSPoint::new(1279.5, 719.5), 2.0), (65535, 65535));
    // Letterboxed 4:3 inside 16:9 (x: 160..1120)
    assert_eq!(to_stream_in(bounds, (960, 720), NSPoint::new(160.0, 0.0), 2.0), (0, 0));
    assert_eq!(to_stream_in(bounds, (960, 720), NSPoint::new(1119.5, 719.5), 2.0), (65535, 65535));
    // Safe at 1px bounds
    assert_eq!(to_stream_in(NSSize::new(1.0, 1.0), (1, 1), NSPoint::new(0.0, 0.0), 1.0), (0, 0));
}

// Pair each release with a forwarded press, including after a drag outside.
fn route_button(held: &mut u8, button: u8, down: bool, can_press: bool) -> bool {
    let bit = 1 << button;
    if down {
        if !can_press { return false; }
        *held |= bit;
    } else {
        if *held & bit == 0 { return false; }
        *held &= !bit;
    }
    true
}

#[test]
fn only_forwarded_presses_release_even_across_a_picture_edge() {
    let mut held = 0;
    assert!(!route_button(&mut held, 0, true, false));
    assert!(!route_button(&mut held, 0, false, true));
    assert!(route_button(&mut held, 0, true, true));
    assert!(!route_button(&mut held, 1, true, false));
    assert!(!route_button(&mut held, 1, false, true));
    assert!(route_button(&mut held, 2, true, true));
    assert!(route_button(&mut held, 0, false, false));
    assert!(route_button(&mut held, 2, false, false));
    assert_eq!(held, 0);
}

// ---- the picture view

struct PictureState {
    marker: Retained<CALayer>,
    owner: Owner,
}

define_class!(
    // SAFETY: NSView may be subclassed; no Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcPictureView"]
    #[ivars = PictureState]
    struct PictureView;

    unsafe impl NSObjectProtocol for PictureView {}

    impl PictureView {
        #[unsafe(method(layout))]
        fn layout(&self) {
            let _scope = self.ivars().owner.bind();
            let _: () = unsafe { msg_send![super(self), layout] };
            self.update_host_cursor();
        }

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
            let _scope = self.ivars().owner.bind();
            if !self.key(ev, true) {
                let _: () = unsafe { msg_send![super(self), keyDown: ev] };
            }
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            if !self.key(ev, false) {
                let _: () = unsafe { msg_send![super(self), keyUp: ev] };
            }
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, ev: &NSEvent) -> bool {
            let _scope = self.ivars().owner.bind();
            if !self.window().is_some_and(|win| self.has_keyboard_focus(&win)) {
                false
            } else {
                let mods = local_mods(ev);
                if (mods.ctrl && mods.win || window::current_instance().viewer.input_released.load(Ordering::Acquire))
                    && custom_shortcut(ev).is_none()
                {
                    false // Leave AppKit menu equivalents available.
                } else {
                    // ⌘ shortcuts go to the host, not to the menus.
                    self.key(ev, true)
                }
            }
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            // AppKit may suppress a Command chord's keyUp. End the chord even if
            // this shortcut released input; late repeats must stay local.
            let key = ev.keyCode();
            let raw = ev.modifierFlags().0 as u64;
            let mut tracker = ui_ctx().mod_tracker.get();
            let events = tracker.update(key, raw);
            if events.iter().any(|&(_, down)| !down) || modifier_bit(key).is_some_and(|bit| raw & bit == 0) {
                ui_ctx().router.borrow_mut().reset_shortcuts();
            }
            if window::current_instance().viewer.input_released.load(Ordering::Acquire) {
                ui_ctx().mod_tracker.set(ModifierTracker::empty());
                return;
            }
            ui_ctx().mod_tracker.set(tracker);
            if key == 0x39 {
                caps_event(window::lock_keys_enabled(), ev.modifierFlags().contains(NSEventModifierFlags::CapsLock), window::send_input);
            } else {
                for (k, down) in events {
                    if let Some(scan) = key_scan(k, down) {
                        window::send_input(Msg::Key { scan, down });
                    }
                }
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            self.pointer(ev);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            self.pointer(ev);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            self.pointer(ev);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            self.pointer(ev);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            self.button(ev, 0, true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            self.button(ev, 0, false);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            self.button(ev, 1, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            self.button(ev, 1, false);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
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
            let _scope = self.ivars().owner.bind();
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
            let _scope = self.ivars().owner.bind();
            if window::current_instance().viewer.input_released.load(Ordering::Acquire) { return; }
            // Windows units: 120 a notch (3 lines); content follows the
            // fingers as the Mac's own scrolling does.
            let k = if ev.hasPreciseScrollingDeltas() { 2.5 } else { 40.0 };
            let instance = window::current_instance();
            let mut acc = instance.viewer.scroll.lock().unwrap();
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

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify_with_event(&self, ev: &NSEvent) {
            let _scope = self.ivars().owner.bind();
            if window::current_instance().viewer.input_released.load(Ordering::Acquire) { return; }
            let phase = match ev.phase() {
                NSEventPhase::Began => crate::proto::MAGNIFY_BEGAN,
                NSEventPhase::Changed => crate::proto::MAGNIFY_CHANGED,
                NSEventPhase::Ended => crate::proto::MAGNIFY_ENDED,
                NSEventPhase::Cancelled => crate::proto::MAGNIFY_CANCELLED,
                _ => return,
            };
            let mag = ev.magnification();
            if !mag.is_finite() { return; }
            let delta = (mag * 10_000.0).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
            window::send_input(Msg::Magnify { phase, delta });
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let _scope = self.ivars().owner.bind();
            let cursor = with_ui_cell(|cell| match cell.try_borrow() {
                Ok(ui) => ui.as_ref().and_then(|u| u.cursor.clone()),
                Err(_) => {
                    cursor_changed();
                    None
                }
            });
            if let Some(c) = cursor {
                self.addCursorRect_cursor(picture_rect(self.bounds().size), &c);
            }
        }
    }
);

impl PictureView {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        // A two-tone location marker stays distinct from the local system pointer.
        let marker = CALayer::layer();
        marker.setBounds(NSRect::new(NSPoint::default(), NSSize::new(10.0, 10.0)));
        marker.setCornerRadius(5.0);
        marker.setBackgroundColor(Some(&objc2_core_graphics::CGColor::new_generic_gray(1.0, 1.0)));
        marker.setBorderColor(Some(&objc2_core_graphics::CGColor::new_generic_gray(0.0, 1.0)));
        marker.setBorderWidth(1.5);
        marker.setHidden(true);
        let this = Self::alloc(mtm).set_ivars(PictureState { marker, owner: Owner::default() });
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    fn update_host_cursor(&self) {
        let marker = &self.ivars().marker;
        let point = window::host_cursor().zip(ui_ctx().committed_size.get()).map(|((x, y), size)| {
            let r = fit_picture(self.bounds().size, size);
            let scale = self.window().map_or(1.0, |w| w.backingScaleFactor());
            self.convertPointToLayer(host_cursor_point(r, x, y, scale))
        });
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        if let Some(p) = point { marker.setPosition(p); }
        marker.setHidden(point.is_none());
        CATransaction::commit();
    }

    fn has_keyboard_focus(&self, win: &NSWindow) -> bool {
        win.isKeyWindow() && win.attachedSheet().is_none()
            && win.firstResponder().is_some_and(|r| std::ptr::eq(&*r, self as &NSResponder))
    }

    fn key(&self, ev: &NSEvent, down: bool) -> bool {
        let key = ev.keyCode();
        if key == 0x35 && window::game_mouse::active() {
            let mut hold = ui_ctx().esc_hold_state.get();
            let fired = hold.on_esc(down, Instant::now());
            ui_ctx().esc_hold_state.set(hold);
            if fired {
                leave_game_mouse(true);
            }
        }
        let Some(scan) = key_scan(key, down) else { return true };
        let vk = u32::from(crate::hotkeys::mac::vk(key).unwrap_or(0));
        let mods = local_mods(ev);
        let repeat = down && ev.isARepeat();
        let prefs = effective_keyboard_prefs();
        let (release, route, release_mods) = {
            let ctx = ui_ctx();
            let mut r = ctx.router.borrow_mut();
            let (release, route) = if down {
                r.appkit_down(vk, scan, repeat, mods, prefs)
            } else {
                (None, r.route(vk, scan, false, mods, prefs))
            };
            (release, route, r.take_passthrough_release())
        };
        if !window::current_instance().viewer.input_released.load(Ordering::Acquire) {
            if let Some(scan) = release {
                window::send_input(Msg::Key { scan, down: false });
            }
            for mod_scan in release_mods {
                window::send_input(Msg::Key { scan: mod_scan, down: false });
            }
        }
        match route {
            Route::Local => return false,
            Route::Shortcut(action) => run_shortcut(action),
            Route::Monitor(m) if !window::is_closed() => {
                release_all();
                window::pick_monitor(m);
            }
            Route::Remote { scan, down } if !window::current_instance().viewer.input_released.load(Ordering::Acquire) => {
                window::send_input(Msg::Key { scan, down });
            }
            _ => {}
        }
        true
    }

    fn pointer(&self, ev: &NSEvent) {
        if window::current_instance().viewer.input_released.load(Ordering::Acquire) { return; }
        if window::game_mouse::active() {
            let dx = ev.deltaX().round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
            let dy = ev.deltaY().round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
            if dx != 0 || dy != 0 {
                window::send_input(Msg::MouseDelta { dx, dy });
            }
            return;
        }
        if let Some((x, y)) = self.absolute_pointer(ev, ui_ctx().forwarded_buttons.get() != 0) {
            window::send_input(Msg::MouseMove { x, y });
        }
    }

    fn absolute_pointer(&self, ev: &NSEvent, allow_outside: bool) -> Option<(u16, u16)> {
        let size = ui_ctx().committed_size.get()?;
        let p = self.convertPoint_fromView(ev.locationInWindow(), None);
        let bounds = self.bounds().size;
        if !allow_outside && !resume_hit(bounds, Some(size), p) { return None; }
        let scale = self.window().map_or(1.0, |w| w.backingScaleFactor());
        Some(to_stream_in(bounds, size, p, scale))
    }

    fn button(&self, ev: &NSEvent, button: u8, down: bool) {
        if window::current_instance().viewer.input_released.load(Ordering::Acquire) {
            if down && button == 0 && !window::current_instance().viewer.transition.load(Ordering::Acquire) {
                let p = self.convertPoint_fromView(ev.locationInWindow(), None);
                if !resume_hit(self.bounds().size, ui_ctx().committed_size.get(), p) { return; }
                reset_keys();
                set_released(false);
            }
            return;
        }
        let relative = window::game_mouse::active();
        let pos = if relative { None } else { self.absolute_pointer(ev, !down) };
        let mut held = ui_ctx().forwarded_buttons.get();
        if !route_button(&mut held, button, down, relative || pos.is_some()) { return; }
        ui_ctx().forwarded_buttons.set(held);
        if let Some((x, y)) = pos { window::send_input(Msg::MouseMove { x, y }); }
        window::send_input(Msg::MouseButton { button, down });
    }
}

define_class!(
    // SAFETY: NSVisualEffectView subclass on main thread; no Drop.
    #[unsafe(super(NSVisualEffectView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcHudOverlayView"]
    #[ivars = Retained<NSTextField>]
    struct HudView;

    unsafe impl NSObjectProtocol for HudView {}

    impl HudView {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> Option<Retained<NSView>> {
            None
        }
    }
);

impl HudView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        label.setAlignment(NSTextAlignment::Center);
        label.setFont(Some(&NSFont::systemFontOfSize_weight(12.5, unsafe { NSFontWeightMedium })));
        label.setTextColor(Some(&NSColor::labelColor()));

        let frame = NSRect::new(NSPoint::new(0.0, 14.0), NSSize::new(0.0, 28.0));
        let this = Self::alloc(mtm).set_ivars(label.clone());
        let hud: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        hud.setMaterial(NSVisualEffectMaterial::HUDWindow);
        hud.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
        hud.setState(NSVisualEffectState::Active);
        hud.setWantsLayer(true);
        if let Some(layer) = hud.layer() {
            layer.setCornerRadius(14.0);
            layer.setMasksToBounds(true);
        }
        hud.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin
                | NSAutoresizingMaskOptions::ViewMaxXMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        hud.addSubview(&label);
        hud.setHidden(true);
        hud
    }

    fn set_notice(&self, view_width: f64, text: Option<&str>) {
        let Some(text) = text.filter(|t| !t.is_empty()) else {
            self.setHidden(true);
            return;
        };
        let label = self.ivars();
        label.setStringValue(&NSString::from_str(text));
        label.sizeToFit();
        let label_size = label.frame().size;
        let pill_h = 28.0;
        let pill_w = (label_size.width + 28.0).min((view_width - 24.0).max(80.0));
        let label_w = (pill_w - 20.0).max(40.0);
        label.setFrame(NSRect::new(
            NSPoint::new((pill_w - label_w) * 0.5, (pill_h - label_size.height) * 0.5),
            NSSize::new(label_w, label_size.height),
        ));
        let x = ((view_width - pill_w) * 0.5).max(12.0);
        self.setFrame(NSRect::new(NSPoint::new(x, 14.0), NSSize::new(pill_w, pill_h)));
        self.setHidden(false);
    }
}

fn allowed_drop_paths(sender: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<std::path::PathBuf> {
    if !viewer_menu::files_caps(window::input(), crate::toolbar::has_file_peer()).can_drop {
        return Vec::new();
    }
    crate::clipboard::pasteboard_file_paths(&sender.draggingPasteboard())
}

impl Owner {
    fn drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        let _scope = self.bind();
        if allowed_drop_paths(sender).is_empty() { NSDragOperation::None } else { NSDragOperation::Copy }
    }

    fn perform_drop(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
        let _scope = self.bind();
        send_files_with_popover(allowed_drop_paths(sender))
    }
}

fn send_files_with_popover(paths: Vec<std::path::PathBuf>) -> bool {
    if paths.is_empty() { return false; }
    show_files_popover();
    crate::toolbar::send_files(paths);
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Panel {
    Status,
    Displays,
    Picture,
    Sound,
    Pull,
    Passthrough,
}

impl Panel {
    fn title(self) -> &'static str {
        match self {
            Self::Status => tr("连接信息", "Connection Info"),
            Self::Displays => tr("显示器", "Displays"),
            Self::Picture => tr("画面", "Picture"),
            Self::Sound => tr("声音", "Sound"),
            Self::Pull => tr("拉窗口到当前屏", "Move Window to This Display"),
            Self::Passthrough => tr("快捷键透传", "Hotkey passthrough"),
        }
    }
}

// Commands retain typed, immutable row values instead of indexing a stale snapshot.
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcSessionMenuCommand"]
    #[ivars = Action]
    struct Command;
    unsafe impl NSObjectProtocol for Command {}
);

struct SliderRowState {
    owner: Owner,
    kind: SliderKind,
    slider: RefCell<Option<Retained<NSSlider>>>,
    button: RefCell<Option<Retained<NSButton>>>,
    pct: RefCell<Option<Retained<NSTextField>>>,
}

define_class!(
    // SAFETY: NSView subclass on main thread; no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcSliderRowView"]
    #[ivars = SliderRowState]
    struct SliderRow;

    unsafe impl NSObjectProtocol for SliderRow {}

    impl SliderRow {
        #[unsafe(method(sliderChanged:))]
        fn slider_changed(&self, sender: &NSSlider) {
            let _scope = self.ivars().owner.bind();
            let val = sender.doubleValue().round().clamp(0.0, 100.0) as u8;
            self.sync_ui(val, val == 0, false);
            let commit = NSApplication::sharedApplication(self.mtm())
                .currentEvent()
                .is_none_or(|ev| ev.r#type() == NSEventType::LeftMouseUp);
            match self.ivars().kind {
                SliderKind::Viewer => {
                    crate::audio::config::set_volume_live(val);
                    if commit {
                        crate::audio::config::commit_volume();
                    }
                }
                SliderKind::Host => {
                    if window::input() {
                        crate::audio::config::set_host_volume_live(val);
                        if commit {
                            crate::audio::config::commit_host_volume();
                        }
                    }
                }
            }
        }

        #[unsafe(method(muteClicked:))]
        fn mute_clicked(&self, _sender: &NSButton) {
            let _scope = self.ivars().owner.bind();
            let (vol, muted) = match self.ivars().kind {
                SliderKind::Viewer => {
                    crate::audio::config::toggle_enabled();
                    let vol = crate::audio::config::display_volume();
                    (vol, !crate::audio::config::viewer_enabled() || vol == 0)
                }
                SliderKind::Host => {
                    if !window::input() {
                        return;
                    }
                    crate::audio::config::toggle_host_mute();
                    let vol = crate::audio::config::display_host_volume();
                    (vol, crate::audio::config::host_muted() || vol == 0)
                }
            };
            self.sync_ui(vol, muted, true);
        }
    }
);

pub(self) fn symbol_image(name: &str, pt: f64, desc: Option<&str>, color: Option<&NSColor>) -> Option<Retained<NSImage>> {
    let d = desc.map(NSString::from_str);
    let base = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), d.as_deref())?;
    let mut cfg = NSImageSymbolConfiguration::configurationWithPointSize_weight(pt, unsafe { NSFontWeightMedium });
    if let Some(c) = color {
        let color_cfg = NSImageSymbolConfiguration::configurationWithHierarchicalColor(c);
        cfg = cfg.configurationByApplyingConfiguration(&color_cfg);
    }
    base.imageWithSymbolConfiguration(&cfg).or(Some(base))
}

fn sf_symbol_tinted(name: &str, desc: Option<&str>, color: Option<&NSColor>) -> Option<Retained<NSImage>> {
    symbol_image(name, 15.0, desc, color)
}

fn sf_symbol(name: &str, desc: Option<&str>) -> Option<Retained<NSImage>> {
    symbol_image(name, 15.0, desc, None)
}

fn menu_symbol_tinted(name: &str, color: Option<&NSColor>) -> Option<Retained<NSImage>> {
    symbol_image(name, 13.0, None, color)
}

fn menu_symbol(name: &str) -> Option<Retained<NSImage>> {
    symbol_image(name, 13.0, None, None)
}

fn status_color(tone: crate::toolbar::Tone) -> Retained<NSColor> {
    match tone {
        crate::toolbar::Tone::Good => NSColor::systemGreenColor(),
        crate::toolbar::Tone::Fair => NSColor::systemOrangeColor(),
        crate::toolbar::Tone::Bad => NSColor::systemRedColor(),
    }
}

fn status_dot(tone: crate::toolbar::Tone) -> Option<Retained<NSImage>> {
    symbol_image("circle.fill", 8.0, None, Some(&status_color(tone)))
}

fn slider_fill_color(enabled: bool, muted: bool) -> Retained<NSColor> {
    if enabled && !muted { NSColor::labelColor() } else { NSColor::tertiaryLabelColor() }
}

impl SliderRow {
    fn sync_ui(&self, vol: u8, muted: bool, update_slider: bool) {
        if let Some(slider) = self.ivars().slider.borrow().as_ref() {
            if update_slider {
                slider.setDoubleValue(f64::from(vol));
            }
            slider.setTrackFillColor(Some(&slider_fill_color(slider.isEnabled(), muted)));
        }
        if let Some(pct) = self.ivars().pct.borrow().as_ref() {
            pct.setStringValue(&NSString::from_str(&format!("{vol}%")));
        }
        if let Some(btn) = self.ivars().button.borrow().as_ref()
            && let Some(img) = sf_symbol(if muted { "speaker.slash" } else { "speaker.wave.2" }, None)
        {
            btn.setImage(Some(&img));
        }
    }

    fn new(
        mtm: MainThreadMarker,
        title: &str,
        kind: SliderKind,
        value: u8,
        enabled: bool,
        muted: bool,
    ) -> Retained<Self> {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(216.0, 48.0));
        let this = Self::alloc(mtm).set_ivars(SliderRowState {
            owner: Owner::default(),
            kind,
            slider: RefCell::new(None),
            button: RefCell::new(None),
            pct: RefCell::new(None),
        });
        let row: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };

        let btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(title),
                Some(&*row),
                Some(sel!(muteClicked:)),
                mtm,
            )
        };
        btn.setFrame(NSRect::new(NSPoint::new(14.0, 24.0), NSSize::new(144.0, 20.0)));
        btn.setBordered(false);
        btn.setAlignment(NSTextAlignment::Left);
        btn.setImagePosition(NSCellImagePosition::ImageLeading);
        btn.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        btn.setEnabled(enabled);
        if let Some(img) = sf_symbol(if muted { "speaker.slash" } else { "speaker.wave.2" }, Some(title)) {
            btn.setImage(Some(&img));
        }
        row.addSubview(&btn);

        let pct = NSTextField::labelWithString(&NSString::from_str(&format!("{value}%")), mtm);
        pct.setFrame(NSRect::new(NSPoint::new(162.0, 24.0), NSSize::new(40.0, 18.0)));
        pct.setAlignment(NSTextAlignment::Right);
        pct.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        pct.setTextColor(Some(&NSColor::secondaryLabelColor()));
        row.addSubview(&pct);

        let slider = unsafe {
            NSSlider::sliderWithValue_minValue_maxValue_target_action(
                f64::from(value),
                0.0,
                100.0,
                Some(&*row),
                Some(sel!(sliderChanged:)),
                mtm,
            )
        };
        slider.setFrame(NSRect::new(NSPoint::new(14.0, 4.0), NSSize::new(188.0, 20.0)));
        slider.setContinuous(true);
        slider.setEnabled(enabled);
        slider.setTrackFillColor(Some(&slider_fill_color(enabled, muted)));
        row.addSubview(&slider);

        row.ivars().button.replace(Some(btn));
        row.ivars().pct.replace(Some(pct));
        row.ivars().slider.replace(Some(slider));
        row
    }
}

#[derive(Default)]
struct DisplayTabs {
    chips: Vec<viewer_menu::MonitorChip>,
    control: Option<Retained<NSStackView>>,
    native_tab: bool,
    can_popout: bool,
}

impl DisplayTabs {
    fn source(&self, sender: &NSView) -> Option<&viewer_menu::MonitorChip> {
        let index = usize::try_from(sender.tag()).ok()?;
        if !sender.isDescendantOf(self.control.as_deref()?) { return None; }
        self.chips.get(index)
    }
}

#[derive(Default)]
struct TargetState {
    owner: Owner,
    sessions: RefCell<Vec<HostMenus>>,
    display_tabs: RefCell<DisplayTabs>,
    title_label: RefCell<Option<Retained<NSTextField>>>,
    status_wrap: RefCell<Option<Retained<NSView>>>,
    status_item: RefCell<Option<Retained<NSToolbarItem>>>,
    status_button: RefCell<Option<Retained<NSButton>>>,
    status_rtt_min_w: Cell<f64>,
    status_menu: RefCell<Option<Retained<NSMenu>>>,
    sound_item: RefCell<Option<Retained<NSToolbarItem>>>,
    files_item: RefCell<Option<Retained<NSToolbarItem>>>,
    files_button: RefCell<Option<Retained<NSButton>>>,
    files_popover: OnceCell<Retained<files_popover::FilesPopover>>,
    pinned: Cell<bool>,
    fullscreen_item: RefCell<Option<Retained<NSToolbarItem>>>,
    session_item: RefCell<Option<Retained<NSToolbarItem>>>,
    watching: Cell<bool>,
    window_baseline: Cell<Option<u64>>,
    guide: Cell<Option<Retained<NSWindow>>>,
    file_panel_sheet: Cell<Option<Retained<NSWindow>>>,
    unlock_sheet: Cell<Option<Retained<NSWindow>>>,
}

fn privacy_view() -> crate::viewer_menu::PrivacyView {
    crate::viewer_menu::privacy_policy(crate::viewer_menu::PrivacyState {
        host: HostOs::current(),
        detached: window::detached(),
        input: window::input(),
        allowed: window::privacy_allowed(),
        on: window::privacy_screen(),
        pending: window::pending_privacy(),
        privacy_physical: window::privacy_physical(),
        overlay_pref: crate::quality::current().privacy_overlay(),
    })
}

fn privacy_note() -> &'static str {
    let mac = crate::quality::host_mac();
    if !window::privacy_allowed() {
        tr("仅免确认设备（我的设备）可用", "Only auto-accept devices (My devices)")
    } else if !window::input() {
        tr("只读会话不能更改隐私屏", "Privacy screen is unavailable in a read-only session")
    } else if window::privacy_screen() && mac {
        tr("断开后先锁屏再移除遮挡", "Locks the Mac before uncovering it")
    } else if window::privacy_screen() {
        tr("断开后自动锁屏并恢复对方显示", "Locks PC and restores display on disconnect")
    } else if mac {
        tr("开启后，Mac 屏幕被遮挡且本机键鼠失效", "Covers the Mac's screens and blocks its input")
    } else {
        tr("遮住对方桌面并阻止本地键鼠输入", "Covers the remote desktop and blocks local input")
    }
}

/// Tags of the rows under "Privacy Screen" in a session menu (found again by
/// tag, also in a copy AppKit makes of a toolbar menu).
const PRIVACY_PARENT_TAG: isize = 0x5243_0100;
const PRIVACY_MODE_HEADER_TAG: isize = 0x5243_0103;
const PRIVACY_MODE_OVERLAY_TAG: isize = 0x5243_0104;
const PRIVACY_MODE_PHYSICAL_TAG: isize = 0x5243_0105;
const UNLOCK_NOW_TAG: isize = 0x5243_0106;
const PASSTHROUGH_PARENT_TAG: isize = 0x5243_0107;
/// The "Privacy Screen" item's tag: what clicking it asks for, as shown when the
/// menu opened (the state may change before the click).
const PRIVACY_TURN_ON: isize = 1;
const PRIVACY_TURN_OFF: isize = 2;

fn update_privacy_rows(menu: &NSMenu) {
    let view = privacy_view();
    if let Some(parent) = menu.itemWithTag(PRIVACY_PARENT_TAG) {
        let sub = if window::privacy_screen() {
            tr("已开启", "On")
        } else {
            tr("已关闭", "Off")
        };
        set_subtitle(&parent, Some(sub));
        parent.setHidden(!view.visible);
    }
    if let Some(header) = menu.itemWithTag(PRIVACY_MODE_HEADER_TAG) {
        let title = if window::privacy_screen() {
            format!("{} · {}", tr("隐私方式", "Privacy mode"), tr("关闭隐私屏后可切换", "Turn off privacy to switch"))
        } else {
            tr("隐私方式", "Privacy mode").into()
        };
        header.setTitle(&NSString::from_str(&title));
        let sub = if view.overlay_selected {
            tr("黑屏遮罩", "Black-screen overlay")
        } else {
            tr("物理熄屏", "Physical screen off")
        };
        set_subtitle(&header, Some(sub));
        header.setHidden(!view.mode_visible);
    }
    if let Some(unlock) = menu.itemWithTag(UNLOCK_NOW_TAG) {
        unlock.setHidden(!(window::input() && window::remote_can_unlock()));
    }
    if let Some(parent) = menu.itemWithTag(PASSTHROUGH_PARENT_TAG) {
        let active = !HOTKEYS.get().local_passthrough.is_empty() && !ui_ctx().passthrough_paused.get();
        let sub = if active { tr("已开启", "On") } else { tr("已关闭", "Off") };
        set_subtitle(&parent, Some(sub));
    }
}

// Preserve identity across language changes and AppKit's toolbar overflow copies:
// a private disabled, hidden item carries the stable tag along with the copied rows.
fn panel_tag(panel: Panel) -> isize {
    0x5243_0000 + panel as isize
}

fn panel_kind(menu: &NSMenu) -> Option<Panel> {
    [Panel::Status, Panel::Displays, Panel::Picture, Panel::Sound, Panel::Pull, Panel::Passthrough]
        .into_iter()
        .find(|panel| menu.itemWithTag(panel_tag(*panel)).is_some())
}

fn add_panel_tag(mtm: MainThreadMarker, menu: &NSMenu, kind: Panel) {
    let marker = item(mtm, "", None, "", None);
    marker.setTag(panel_tag(kind));
    marker.setEnabled(false);
    marker.setHidden(true);
    menu.addItem(&marker);
}

fn dynamic_menu(mtm: MainThreadMarker, target: &Target, kind: Panel) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(kind.title()));
    menu.setAutoenablesItems(false);
    add_panel_tag(mtm, &menu, kind);
    menu.setDelegate(Some(ProtocolObject::from_ref(target)));
    // AppKit treats an entirely empty submenu as disabled before asking its delegate.
    let placeholder = item(mtm, kind.title(), None, "", None);
    placeholder.setEnabled(false);
    menu.addItem(&placeholder);
    menu
}

fn add_rows(mtm: MainThreadMarker, dst: &NSMenu, target: &Target, rows: Vec<Row>) {
    for row in rows {
        match row {
            Row::Section(title) => {
                dst.addItem(&section_header(mtm, &title));
            }
            Row::Separator => {
                dst.addItem(&NSMenuItem::separatorItem(mtm));
            }
            Row::Note(text) => {
                let it = item(mtm, &text, None, "", None);
                it.setEnabled(false);
                dst.addItem(&it);
            }
            Row::Option { title, subtitle, icon, action, checked, enabled } => {
                let this = Command::alloc(mtm).set_ivars(action);
                let command: Retained<Command> = unsafe { msg_send![super(this), init] };
                let it = item(mtm, &title, Some(sel!(applySessionChoice:)), "", Some(target));
                if let Some(sub) = subtitle {
                    set_subtitle(&it, Some(&sub));
                }
                if let Some(img) = icon.and_then(menu_symbol) {
                    it.setImage(Some(&img));
                }
                // SAFETY: Command is an NSObject, retained by this item for its lifetime.
                unsafe { it.setRepresentedObject(Some(&command)) };
                it.setState(if checked { NSControlStateValueOn } else { NSControlStateValueOff });
                it.setEnabled(enabled);
                dst.addItem(&it);
            }
            Row::Slider { title, kind, value, enabled, muted } => {
                let it = item(mtm, &title, None, "", None);
                let view = SliderRow::new(mtm, &title, kind, value, enabled, muted);
                it.setView(Some(&view));
                dst.addItem(&it);
            }
            Row::Group { title, subtitle, icon, children } => {
                let submenu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&title));
                submenu.setAutoenablesItems(false);
                add_rows(mtm, &submenu, target, children);
                let it = item(mtm, &title, None, "", None);
                if let Some(sub) = subtitle {
                    set_subtitle(&it, Some(&sub));
                }
                if let Some(img) = icon.and_then(menu_symbol) {
                    it.setImage(Some(&img));
                }
                it.setSubmenu(Some(&submenu));
                dst.addItem(&it);
            }
            Row::Pull => {
                let it = item(mtm, Panel::Pull.title(), None, "", None);
                if let Some(img) = menu_symbol("rectangle.on.rectangle") {
                    it.setImage(Some(&img));
                }
                it.setSubmenu(Some(&dynamic_menu(mtm, target, Panel::Pull)));
                dst.addItem(&it);
            }
        }
    }
}

fn panel_rows(kind: Panel, window_baseline: Option<u64>) -> Vec<Row> {
    use crate::{audio::config as audio, quality};
    match kind {
        Panel::Picture => {
            let stream = quality::streaming();
            let sharp = stream.as_ref().is_some_and(|(_, s)| s.can444);
            session_menu::picture(quality::choice(), sharp, quality::line_offered(), stream)
        }
        Panel::Sound => session_menu::sound(
            audio::choice(),
            audio::display_volume(),
            audio::display_host_volume(),
            audio::host_muted(),
            window::input(),
            audio::active_rate_hz(),
        ),
        Panel::Status => {
            let i = crate::toolbar::info();
            let title = if i.badge.is_empty() { tr("连接信息", "Connection Info").into() } else { i.badge };
            let mut rows = vec![Row::Section(title)];
            rows.extend(i.rows.into_iter().map(|(k, v)| Row::Note(format!("{k}   {v}"))));
            if let Some((_, feedback)) = window::unlock_feedback() {
                rows.push(Row::Separator);
                rows.push(Row::Note(feedback));
            }
            if let Some(why) = i.closed {
                rows.push(Row::Separator);
                rows.push(Row::Note(why));
            }
            rows
        }
        Panel::Passthrough => {
            let lp = HOTKEYS.get().local_passthrough;
            let configured = !lp.is_empty();
            let active = configured && !ui_ctx().passthrough_paused.get();
            let input = window::input();
            let note = if !input {
                tr("只读会话不能更改快捷键透传", "Read-only session cannot change passthrough")
            } else if !configured {
                tr("尚未在设置中添加透传按键", "No passthrough keys configured yet")
            } else if active {
                tr("以下按键直接交由本机处理", "Listed keys pass directly to local OS")
            } else {
                tr("本次会话已暂停，按键照常发往远端", "Paused for this session; keys go to host")
            };
            let mut rows = vec![
                Row::Option {
                    title: if active {
                        tr("关闭快捷键透传", "Turn Off Hotkey Passthrough").into()
                    } else {
                        tr("开启快捷键透传", "Turn On Hotkey Passthrough").into()
                    },
                    subtitle: Some(note.into()),
                    icon: Some("keyboard"),
                    action: Action::TogglePassthrough,
                    checked: active,
                    enabled: input && configured,
                },
                Row::Separator,
            ];
            if configured {
                rows.push(Row::Section(tr("已配置按键", "Configured Keys").into()));
                for key in lp.keys() {
                    rows.push(Row::Note(key.label()));
                }
            } else {
                rows.push(Row::Note(tr("暂未添加透传快捷键", "No passthrough keys added").into()));
            }
            rows.push(Row::Separator);
            rows.push(Row::Note(tr("可在大厅「设置」中修改", "Configure in Lobby Settings").into()));
            rows
        }
        Panel::Pull => {
            let (idx, list) = window::monitors_list();
            let Some((revision, windows)) = window_baseline.and_then(window::remote_windows_since) else {
                return vec![Row::Note(tr("正在获取窗口…", "Loading windows…").into())];
            };
            let mut rows = if window::input() {
                session_menu::pull(idx, &list, &windows, revision)
            } else {
                vec![]
            };
            if rows.is_empty() {
                rows.push(Row::Note(tr("暂无可移动的窗口", "No Windows Available").into()));
            }
            rows
        }
        Panel::Displays => {
            let (current, list) = window::monitors_list();
            let pref = quality::current_device_id().map(|d| quality::vdisp_pref(&d)).unwrap_or_default();
            let scale = list.get(current).map_or(0, |m| window::active_monitor_dpi(&m.id, &pref));
            let (driver, driver_error) = window::vdriver_status();
            let mut rows: Vec<Row> = Vec::new();
            if let Some(err) = window::vdisplay_error() {
                rows.push(Row::Note(err));
                rows.push(Row::Option {
                    title: tr("忽略错误提示", "Dismiss Error").into(),
                    subtitle: None,
                    icon: Some("xmark.circle"),
                    action: Action::DismissVdisplayError,
                    checked: false,
                    enabled: true,
                });
            }
            if let Some(err) = window::privacy_error() {
                rows.push(Row::Note(err));
                rows.push(Row::Option {
                    title: tr("忽略隐私屏提示", "Dismiss Privacy Notice").into(),
                    subtitle: None,
                    icon: Some("xmark.circle"),
                    action: Action::DismissPrivacyError,
                    checked: false,
                    enabled: true,
                });
            }
            if !driver_error.is_empty() {
                rows.push(Row::Note(driver_error));
            }
            let mut opening = window::opening_ids();
            for id in crate::view::pending_popouts() {
                if !opening.contains(&id) {
                    opening.push(id);
                }
            }
            let failed = window::failed_ids();
            rows.extend(session_menu::displays(&session_menu::DisplayState {
                host: HostOs::current(),
                input: window::input(),
                current,
                list: &list,
                scale,
                remember: pref.remember_monitor_dpi,
                vdisp_mem_supported: window::vdisplay_memory_supported(),
                remember_vdisplays: pref.remember_vdisplays,
                remembered_vdisplay_count: pref.remembered_vdisplays.len(),
                privacy: window::privacy_screen() || window::pending_privacy().is_some(),
                privacy_physical: window::privacy_physical() || window::pending_privacy() == Some(true),
                can_switch: window::other_displays_selectable(&list),
                closing: &window::closing_displays(),
                driver,
                follow: quality::follow_vdisplay_spec(),
                detached: window::detached(),
                detached_ids: &crate::view::detached_displays(),
                can_popout: crate::view::can_detach_display() && window::pending_privacy() != Some(false),
                opening: &opening,
                failed: &failed,
            }));
            rows
        }
    }
}

fn choose_session(action: &Action, window_baseline: Option<u64>) {
    use crate::{audio::config as audio, quality};
    use Action::*;
    if window::is_closed() {
        return;
    }
    match action {
        Res(r) => quality::choose(|c| c.res = *r),
        Fps(f) => quality::choose(|c| c.fps = *f),
        Rate(v) => quality::choose(|c| c.mbps = *v),
        Sharp(on) if quality::streaming().is_some_and(|(_, s)| s.can444) => quality::choose(|c| c.sharp = *on),
        Relay(on) if quality::line_offered() => quality::choose(|c| c.relay_only = *on),
        RelayTcp(tcp) if quality::line_offered() => quality::choose(|c| c.relay_tcp = *tcp),
        Sound(on) => audio::choose(|c| c.enabled = *on),
        Lossless(on) => audio::choose(|c| c.lossless = *on),
        Channels(n) => audio::choose(|c| c.channels = *n),
        Display(idx, id) => window::select_monitor_row(*idx, id),
        PopOut(id, label) if window::can_leave_screen_for_popout(id) => crate::view::detach_display(id.clone(), label.clone(), false),
        Dpi(id, d) if window::input() => window::set_monitor_dpi(id.clone(), *d),
        RememberDpi if window::input() => {
            window::toggle_remember_monitor_dpi();
        }
        RememberVdisplays if window::input() => {
            window::toggle_remember_vdisplays();
        }
        DismissVdisplayError => window::clear_vdisplay_error(),
        DismissPrivacyError => window::clear_privacy_error(),
        TogglePassthrough => {
            if window::input() && !HOTKEYS.get().local_passthrough.is_empty() {
                ui_ctx().passthrough_paused.set(!ui_ctx().passthrough_paused.get());
            }
        }
        Move(hwnd, to, shown_revision) if window::input() => {
            let Some((revision, windows)) = window_baseline.and_then(window::remote_windows_since) else {
                return;
            };
            let (i, ms) = window::monitors_list();
            if revision == *shown_revision && ms.get(i).is_some_and(|m| m.id == *to)
                && windows.iter()
                    .any(|w| w.hwnd == *hwnd && usize::from(w.monitor) != i && usize::from(w.monitor) < ms.len())
            {
                window::move_window_to_monitor(*hwnd, i);
            }
        }
        Create(s, follow) => {
            viewer_actions::create_vdisplay((!*follow).then_some((s.width, s.height, s.hz)));
        }
        CustomVdisplay
            if window::input()
                && window::vdriver_status().0 == crate::proto::VDRIVER_INSTALLED =>
        {
            show_custom_vdisplay_dialog();
        }
        Close(id) => window::request_close_virtual(id),
        VirtualMain(on) => viewer_actions::set_virtual_main(*on),
        InstallDriver => viewer_actions::install_vdisplay_driver(),
        _ => {}
    }
}

fn close_files_popover() {
    let pop = with_ui_cell(|cell| {
        cell.try_borrow().ok().and_then(|ui| {
            ui.as_ref().and_then(|u| u.target.ivars().files_popover.get().cloned())
        })
    });
    if let Some(pop) = pop {
        pop.close();
    }
}

fn show_files_popover() {
    let ui = with_ui_cell(|cell| {
        cell.try_borrow().ok().and_then(|ui| ui.as_ref().map(|u| (u.target.clone(), u.view.clone())))
    });
    if let Some((target, picture)) = ui {
        let pop = target.ivars().files_popover.get_or_init(|| files_popover::FilesPopover::new(target.mtm()));
        let button = target.ivars().files_button.borrow().clone();
        pop.show(button.as_deref(), &picture);
    }
}

pub(self) fn open_send_files_panel() {
    if !crate::viewer_menu::files_caps(window::input(), crate::toolbar::has_file_peer()).can_send {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    let owner = with_ui_cell(|cell| {
        cell.try_borrow().ok().and_then(|ui| ui.as_ref().map(|ui| (ui.window.clone(), ui.target.clone())))
    });
    let Some((win, target)) = owner else { return };
    if window::is_closed() || win.attachedSheet().is_some() {
        return;
    }
    close_files_popover();
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(true);
    panel.setAllowsMultipleSelection(true);
    let panel_win: &NSWindow = &panel;
    target.ivars().file_panel_sheet.set(Some(panel_win.retain()));
    let target_cb = target.retain();
    let panel_cb = panel.clone();
    let owner = Owner::default();
    let block = block2::RcBlock::new(move |resp: NSModalResponse| {
        let _scope = owner.bind();
        target_cb.ivars().file_panel_sheet.set(None);
        if resp != NSModalResponseOK {
            return;
        }
        let paths: Vec<std::path::PathBuf> = panel_cb
            .URLs()
            .iter()
            .filter_map(|url| crate::clipboard::file_url_path(&url))
            .collect();
        send_files_with_popover(paths);
    });
    panel.beginSheetModalForWindow_completionHandler(&win, &block);
    wake_ui();
}

fn show_custom_vdisplay_dialog() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let owner = with_ui_cell(|cell| {
        cell.try_borrow().ok().and_then(|ui| ui.as_ref().map(|ui| (ui.window.clone(), ui.target.clone())))
    });
    let Some((win, target)) = owner else { return };
    if window::is_closed() || win.attachedSheet().is_some() {
        return;
    }
    let pref = crate::quality::current_device_id()
        .map(|d| crate::quality::vdisp_pref(&d))
        .unwrap_or_default();
    let def_w = if pref.custom_w > 0 { pref.custom_w } else { 1920 };
    let def_h = if pref.custom_h > 0 { pref.custom_h } else { 1080 };
    let def_hz = if pref.custom_hz > 0 { pref.custom_hz } else { 60 };

    let accessory = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(260.0, 96.0)),
    );
    let make_row = |y: f64, label_text: &str, val: u16| -> Retained<NSTextField> {
        let lbl = NSTextField::labelWithString(&NSString::from_str(label_text), mtm);
        lbl.setFrame(NSRect::new(NSPoint::new(0.0, y + 2.0), NSSize::new(112.0, 20.0)));
        lbl.setAlignment(NSTextAlignment::Right);
        accessory.addSubview(&lbl);
        let field = NSTextField::initWithFrame(
            NSTextField::alloc(mtm),
            NSRect::new(NSPoint::new(120.0, y), NSSize::new(128.0, 24.0)),
        );
        field.setStringValue(&NSString::from_str(&val.to_string()));
        accessory.addSubview(&field);
        field
    };
    let w_field = make_row(66.0, tr("宽度（像素）", "Width (px)"), def_w);
    let h_field = make_row(34.0, tr("高度（像素）", "Height (px)"), def_h);
    let hz_field = make_row(2.0, tr("刷新率（Hz）", "Refresh Rate (Hz)"), def_hz);

    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(tr("自定义虚拟显示器", "Custom Virtual Display")));
    alert.setInformativeText(&NSString::from_str(tr(
        "输入分辨率与刷新率后点击创建。",
        "Enter resolution and refresh rate, then click Create.",
    )));
    alert.setAccessoryView(Some(&accessory));
    alert.addButtonWithTitle(&NSString::from_str(tr("创建", "Create")));
    alert.addButtonWithTitle(&NSString::from_str(tr("取消", "Cancel")));
    target.ivars().guide.set(Some(alert.window()));
    let owner = Owner::default();
    let block = block2::RcBlock::new(move |resp: NSModalResponse| {
        let _scope = owner.bind();
        if resp != NSAlertFirstButtonReturn {
            return;
        }
        let width = w_field.stringValue().to_string();
        let height = h_field.stringValue().to_string();
        let hz = hz_field.stringValue().to_string();
        match crate::viewer_menu::parse_display_draft(false, &width, &height, &hz) {
            Ok(Some(spec)) => {
                viewer_actions::create_vdisplay(Some(spec));
            }
            Ok(None) => unreachable!("custom display dialog cannot submit follow mode"),
            Err(message) => {
                window::set_vdisplay_error(message.into());
                refresh_chrome();
            }
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&win, Some(&*block));
    wake_ui();
}

fn open_unlock_sheet(win: &NSWindow, target: &Target, error: Option<String>) {
    if window::is_closed() || !win.isVisible() || win.isMiniaturized() || win.attachedSheet().is_some() {
        return;
    }
    if let Some(existing) = target.ivars().unlock_sheet.take() {
        target.ivars().unlock_sheet.set(Some(existing));
        return;
    }
    let mtm = target.mtm();
    let accessory = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(280.0, 56.0)),
    );
    let field = NSSecureTextField::initWithFrame(
        NSSecureTextField::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 28.0), NSSize::new(280.0, 24.0)),
    );
    field.setPlaceholderString(Some(&NSString::from_str(tr("输入登录密码", "Enter login password"))));
    accessory.addSubview(&field);

    let remember_cb = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(tr("记住密码（下次自动解锁）", "Remember (auto-unlock next time)")),
            None,
            None,
            mtm,
        )
    };
    remember_cb.setFrame(NSRect::new(NSPoint::new(0.0, 2.0), NSSize::new(280.0, 20.0)));
    remember_cb.setState(NSControlStateValueOff);
    accessory.addSubview(&remember_cb);

    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(tr("解锁远程电脑", "Unlock Remote Computer")));
    let info = error.as_deref().unwrap_or_else(|| {
        tr(
            "输入远程电脑的登录密码以解锁屏幕。",
            "Enter the login password for the remote computer to unlock.",
        )
    });
    alert.setInformativeText(&NSString::from_str(info));
    alert.setAccessoryView(Some(&accessory));
    alert.addButtonWithTitle(&NSString::from_str(tr("解锁", "Unlock")));
    alert.addButtonWithTitle(&NSString::from_str(tr("取消", "Cancel")));
    let has_saved = crate::quality::current_device_id()
        .is_some_and(|id| crate::unlock_vault::list_meta().contains_key(&id));
    if has_saved {
        alert.addButtonWithTitle(&NSString::from_str(tr("使用已保存凭据", "Use Saved Credential")));
    }

    target.ivars().unlock_sheet.set(Some(alert.window()));
    window::set_unlock_dialog_active(true);
    let target_cb = target.retain();
    let field_cb = field.clone();
    let owner = Owner::default();
    let block = block2::RcBlock::new(move |resp: NSModalResponse| {
        let _scope = owner.bind();
        target_cb.ivars().unlock_sheet.set(None);
        window::set_unlock_dialog_active(false);
        if resp == NSAlertFirstButtonReturn {
            let mut secret = field_cb.stringValue().to_string();
            if !secret.is_empty() {
                let remember = remember_cb.state() == NSControlStateValueOn;
                window::submit_unlock_password(secret, remember);
            } else {
                crate::unlock_vault::wipe_string(&mut secret);
                window::clear_pending_save();
            }
        } else if has_saved && resp == NSAlertThirdButtonReturn {
            window::clear_pending_save();
            let _ = window::request_manual_unlock();
        } else {
            window::clear_pending_save();
        }
    });
    alert.beginSheetModalForWindow_completionHandler(win, Some(&*block));
    let _ = alert.window().makeFirstResponder(Some(&field));
    wake_ui();
}

fn centered_toolbar_ids() -> Retained<NSSet<NSToolbarItemIdentifier>> {
    let mut ids = vec![
        NSString::from_str("rc.displays"),
        NSString::from_str("rc.picture"),
    ];
    if !window::detached() {
        ids.push(NSString::from_str("rc.sound"));
    } else if crate::popout_link::has_parent_pipe() {
        ids.push(NSString::from_str("rc.dock"));
    }
    ids.push(NSString::from_str("rc.files"));
    ids.push(NSString::from_str("rc.fullscreen"));
    ids.push(NSString::from_str("rc.session"));
    NSSet::from_retained_slice(&ids)
}

fn toolbar_ids(allowed: bool) -> Retained<NSArray<NSToolbarItemIdentifier>> {
    let flex = || NSString::from_str(&unsafe { NSToolbarFlexibleSpaceItemIdentifier }.to_string());
    let mut ids = vec![
        NSString::from_str("rc.status"),
        NSString::from_str("rc.pin"),
        flex(),
        NSString::from_str("rc.displays"),
        NSString::from_str("rc.picture"),
    ];
    if !window::detached() {
        ids.push(NSString::from_str("rc.sound"));
    } else if crate::popout_link::has_parent_pipe() {
        ids.push(NSString::from_str("rc.dock"));
    }
    ids.push(NSString::from_str("rc.files"));
    ids.push(NSString::from_str("rc.fullscreen"));
    ids.push(NSString::from_str("rc.session"));
    ids.push(flex());
    if allowed && !window::detached() {
        ids.push(NSString::from_str("rc.screenTabs"));
    }
    NSArray::from_retained_slice(&ids)
}

fn toolbar_item(target: &Target, id: &NSToolbarItemIdentifier, insert: bool) -> Option<Retained<NSToolbarItem>> {
    let mtm = target.mtm();
    let key = id.to_string();
    if key == "rc.dock" {
        // Native window-server moves may consume mouseUp. The explicit grip
        // follows the same click/drag recognizer arrangement as screen tabs.
        let title = NSString::from_str(tr("放回", "Dock"));
        let grip = unsafe { NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
            &NSArray::from_slice(&[&*title]), NSSegmentSwitchTracking::Momentary, Some(target), Some(sel!(dockDisplay:)), mtm,
        ) };
        grip.setControlSize(NSControlSize::Small);
        grip.setRefusesFirstResponder(true);
        let pan = unsafe { NSPanGestureRecognizer::initWithTarget_action(
            NSPanGestureRecognizer::alloc(mtm), Some(target), Some(sel!(dockDisplayDrag:)),
        ) };
        grip.addGestureRecognizer(&pan);
        let it = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), id);
        it.setLabel(&title);
        it.setToolTip(Some(&NSString::from_str(tr("点按放回，或拖到原窗口标题栏", "Click to dock, or drag to the original window’s title bar"))));
        it.setView(Some(&grip));
        let overflow = item(mtm, tr("放回", "Dock"), Some(sel!(dockDisplay:)), "", Some(target));
        it.setMenuFormRepresentation(Some(&overflow));
        return Some(it);
    }
    if key == "rc.screenTabs" {
        let control = target.ivars().display_tabs.borrow().control.clone()?;
        let it = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), id);
        it.setLabel(&NSString::from_str(Panel::Displays.title()));
        it.setView(Some(&control));
        let overflow = item(mtm, Panel::Displays.title(), None, "", None);
        overflow.setSubmenu(Some(&dynamic_menu(mtm, target, Panel::Displays)));
        it.setMenuFormRepresentation(Some(&overflow));
        return Some(it);
    }
    let (title, symbol, kind) = match key.as_str() {
        "rc.status" => (Panel::Status.title(), "circle.fill", Some(Panel::Status)),
        "rc.displays" => (Panel::Displays.title(), "display", Some(Panel::Displays)),
        "rc.picture" => (Panel::Picture.title(), "slider.horizontal.3", Some(Panel::Picture)),
        "rc.sound" => (Panel::Sound.title(), "speaker.wave.2", Some(Panel::Sound)),
        "rc.files" => (tr("文件", "Files"), "arrow.up.arrow.down.circle", None),
        "rc.pin" => (tr("置顶", "Pin"), "pin", None),
        "rc.fullscreen" => (tr("全屏", "Full Screen"), "arrow.up.left.and.arrow.down.right", None),
        "rc.session" => (tr("会话", "Session"), "ellipsis.circle", None),
        _ => return None,
    };
    if key == "rc.files" {
        let btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(""),
                Some(target),
                Some(sel!(toggleFilesPopover:)),
                mtm,
            )
        };
        btn.setBordered(false);
        btn.setImagePosition(NSCellImagePosition::ImageOnly);
        btn.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(28.0, 24.0)));
        let item = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), id);
        item.setBordered(false);
        item.setLabel(&NSString::from_str(title));
        item.setPaletteLabel(&NSString::from_str(title));
        item.setView(Some(&btn));
        update_files_chrome(&item, &btn, &crate::toolbar::file_jobs());
        if insert {
            target.ivars().files_item.replace(Some(item.clone()));
            target.ivars().files_button.replace(Some(btn));
        }
        return Some(item);
    }
    if matches!(key.as_str(), "rc.pin" | "rc.fullscreen") {
        let item = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), id);
        item.setBordered(false);
        item.setLabel(&NSString::from_str(title));
        item.setPaletteLabel(&NSString::from_str(title));
        let action = if key == "rc.pin" {
            update_pin_chrome(&item, target.ivars().pinned.get());
            sel!(togglePin:)
        } else {
            update_fullscreen_chrome(&item);
            if insert {
                target.ivars().fullscreen_item.replace(Some(item.clone()));
            }
            sel!(toggleFull:)
        };
        unsafe {
            item.setTarget(Some(target));
            item.setAction(Some(action));
        }
        return Some(item);
    }
    if key == "rc.status" {
        let info = crate::toolbar::info();
        let name = window::name();
        let title_lbl = NSTextField::labelWithString(&NSString::from_str(&name), mtm);
        title_lbl.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightSemibold })));
        title_lbl.setTextColor(Some(&NSColor::labelColor()));
        let btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(status_short_label(&info.badge)),
                Some(target),
                Some(sel!(openStatusMenu:)),
                mtm,
            )
        };
        btn.setBordered(false);
        btn.setImagePosition(NSCellImagePosition::ImageLeading);
        btn.setAlignment(NSTextAlignment::Left);
        btn.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(12.0, unsafe { NSFontWeightMedium })));
        if let Some(dot) = status_dot(crate::toolbar::Tone::Good) {
            btn.setImage(Some(&dot));
        }
        btn.setTitle(&NSString::from_str("888 ms"));
        btn.sizeToFit();
        let min_rtt_w = btn.frame().size.width.ceil();
        let wrap = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(120.0, 24.0)),
        );
        wrap.addSubview(&title_lbl);
        wrap.addSubview(&btn);
        let item = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), id);
        item.setBordered(false);
        item.setNavigational(true);
        item.setLabel(&NSString::from_str(title));
        item.setPaletteLabel(&NSString::from_str(title));
        item.setView(Some(&wrap));
        update_status_chrome(&item, &wrap, &title_lbl, &btn, &name, &info, min_rtt_w);
        if insert {
            let menu = dynamic_menu(mtm, target, Panel::Status);
            target.ivars().status_menu.replace(Some(menu));
            target.ivars().title_label.replace(Some(title_lbl));
            target.ivars().status_wrap.replace(Some(wrap));
            target.ivars().status_item.replace(Some(item.clone()));
            target.ivars().status_button.replace(Some(btn));
            target.ivars().status_rtt_min_w.set(min_rtt_w);
        }
        return Some(item);
    }
    let button = NSMenuToolbarItem::initWithItemIdentifier(NSMenuToolbarItem::alloc(mtm), id);
    let menu = if let Some(k) = kind {
        dynamic_menu(mtm, target, k)
    } else {
        session(mtm, target, false, insert)
    };
    button.setMenu(&menu);
    button.setShowsIndicator(false);
    let it: Retained<NSToolbarItem> = Retained::into_super(button);
    it.setBordered(false);
    it.setLabel(&NSString::from_str(title));
    it.setPaletteLabel(&NSString::from_str(title));
    it.setToolTip(Some(&NSString::from_str(title)));
    if key == "rc.sound" {
        update_sound_chrome(&it);
        if insert {
            target.ivars().sound_item.replace(Some(it.clone()));
        }
    } else if key == "rc.session" {
        update_session_chrome(&it);
        if insert {
            target.ivars().session_item.replace(Some(it.clone()));
        }
    } else if let Some(img) = sf_symbol(symbol, Some(title)) {
        it.setImage(Some(&img));
    }
    Some(it)
}

fn status_short_label(badge: &str) -> &str {
    if badge.is_empty() {
        return Panel::Status.title();
    }
    if let Some((_, tail)) = badge.rsplit_once(" · ")
        && tail.ends_with(" ms")
    {
        return tail;
    }
    badge
}

fn update_status_chrome(
    item: &NSToolbarItem,
    wrap: &NSView,
    title_lbl: &NSTextField,
    btn: &NSButton,
    title: &str,
    info: &crate::toolbar::Info,
    min_rtt_w: f64,
) {
    let label = status_short_label(&info.badge);
    let tip = if info.badge.is_empty() { Panel::Status.title() } else { &info.badge };
    title_lbl.setStringValue(&NSString::from_str(title));
    title_lbl.sizeToFit();
    btn.setTitle(&NSString::from_str(label));
    if let Some(dot) = status_dot(info.tone) {
        btn.setImage(Some(&dot));
    }
    btn.sizeToFit();
    let h = 24.0;
    let tw = if title.is_empty() { 0.0 } else { title_lbl.frame().size.width };
    let th = title_lbl.frame().size.height;
    title_lbl.setFrame(NSRect::new(NSPoint::new(0.0, ((h - th) * 0.5).round()), NSSize::new(tw, th)));
    let gap = if tw > 0.0 { 8.0 } else { 0.0 };
    let mut bw = btn.frame().size.width;
    if crate::viewer_menu::badge_width_sample(label).is_some() {
        bw = bw.max(min_rtt_w);
    }
    let bh = btn.frame().size.height;
    btn.setFrame(NSRect::new(NSPoint::new(tw + gap, ((h - bh) * 0.5).round()), NSSize::new(bw, bh)));
    let new_size = NSSize::new(tw + gap + bw, h);
    let cur = wrap.frame().size;
    if (cur.width - new_size.width).abs() > 0.5 || (cur.height - new_size.height).abs() > 0.5 {
        wrap.setFrameSize(new_size);
    }
    item.setToolTip(Some(&NSString::from_str(tip)));
}

fn update_sound_chrome(item: &NSToolbarItem) {
    let local_muted = !crate::audio::config::viewer_enabled();
    let host_muted = crate::audio::config::host_muted();
    let title = Panel::Sound.title();
    let (img, tip) = if local_muted {
        (sf_symbol("speaker.slash", Some(title)), title)
    } else if host_muted {
        (
            sf_symbol_tinted("speaker.slash", Some(title), Some(&NSColor::systemOrangeColor())),
            tr("声音（对方已静音）", "Sound (Host muted)"),
        )
    } else {
        (sf_symbol("speaker.wave.2", Some(title)), title)
    };
    if let Some(img) = img {
        item.setImage(Some(&img));
    }
    item.setToolTip(Some(&NSString::from_str(tip)));
}

fn update_files_chrome(item: &NSToolbarItem, btn: &NSButton, jobs: &[crate::files::TransferJobSnapshot]) {
    let title = tr("文件", "Files");
    let active = jobs.iter().any(|j| files_popover::is_active_phase(j.phase));
    let color = active.then(NSColor::controlAccentColor);
    if let Some(img) = sf_symbol_tinted("arrow.up.arrow.down.circle", Some(title), color.as_deref()) {
        btn.setImage(Some(&img));
    }
    let tip = if active { tr("文件（传输中）", "Files (Transferring)") } else { title };
    item.setToolTip(Some(&NSString::from_str(tip)));
    btn.setToolTip(Some(&NSString::from_str(tip)));
}

fn toolbar_item_index(items: &NSArray<NSToolbarItem>, id: &str) -> Option<usize> {
    let id = NSString::from_str(id);
    items.iter().position(|item| item.itemIdentifier() == id)
}

fn update_pin_chrome(item: &NSToolbarItem, pinned: bool) {
    let (symbol, tip) = if pinned {
        ("pin.fill", tr("取消置顶", "Stop keeping window on top"))
    } else {
        ("pin", tr("置顶窗口", "Keep window on top"))
    };
    let tint = pinned.then(NSColor::controlAccentColor);
    item.setImage(sf_symbol_tinted(symbol, Some(tip), tint.as_deref()).as_deref());
    item.setToolTip(Some(&NSString::from_str(tip)));
}

fn update_fullscreen_chrome(item: &NSToolbarItem) {
    let full = window::current_instance().viewer.fullscreen.load(Ordering::Relaxed);
    let (sym, tip) = if full {
        ("arrow.down.right.and.arrow.up.left", tr("退出全屏", "Exit Full Screen"))
    } else {
        ("arrow.up.left.and.arrow.down.right", tr("全屏", "Full Screen"))
    };
    if let Some(img) = sf_symbol(sym, Some(tip)) {
        item.setImage(Some(&img));
    }
    item.setToolTip(Some(&NSString::from_str(tip)));
}

fn update_session_chrome(item: &NSToolbarItem) {
    let title = tr("会话", "Session");
    let color = window::privacy_screen().then(NSColor::systemGreenColor);
    if let Some(img) = sf_symbol_tinted("ellipsis.circle", Some(title), color.as_deref()) {
        item.setImage(Some(&img));
    }
}

// ---- window delegate and menu actions

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcSessionTarget"]
    #[ivars = TargetState]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSMenuDelegate for Target {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            let _scope = self.ivars().owner.bind();
            if let Some(kind) = panel_kind(menu) {
                menu.removeAllItems();
                add_panel_tag(self.mtm(), menu, kind);
                add_rows(self.mtm(), menu, self, panel_rows(kind, self.ivars().window_baseline.get()));
            } else {
                // A session menu (menubar or toolbar): its privacy rows.
                update_privacy_rows(menu);
            }
        }

        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, menu: &NSMenu) {
            let _scope = self.ivars().owner.bind();
            if panel_kind(menu) == Some(Panel::Displays)
                && window::input()
                && window::monitors().1 > 1
                && !self.ivars().watching.replace(true)
            {
                self.ivars().window_baseline.set(Some(window::remote_windows_revision()));
                window::request_remote_windows(true);
            }
        }

        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, menu: &NSMenu) {
            let _scope = self.ivars().owner.bind();
            if panel_kind(menu) == Some(Panel::Displays) && self.ivars().watching.replace(false) {
                window::request_remote_windows(false);
            }
        }
    }

    unsafe impl NSToolbarDelegate for Target {
        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_ids(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            let _scope = self.ivars().owner.bind();
            toolbar_ids(false)
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_ids(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            let _scope = self.ivars().owner.bind();
            toolbar_ids(true)
        }

        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn item_for_id(
            &self,
            _bar: &NSToolbar,
            id: &NSToolbarItemIdentifier,
            insert: bool,
        ) -> Option<Retained<NSToolbarItem>> {
            let _scope = self.ivars().owner.bind();
            toolbar_item(self, id, insert)
        }
    }

    unsafe impl NSMenuItemValidation for Target {
        /// The switches show what they are now each time the menu opens.
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let _scope = self.ivars().owner.bind();
            let on = |b: bool| if b { NSControlStateValueOn } else { NSControlStateValueOff };
            let action = item.action();
            if action == Some(sel!(togglePrivacy:)) {
                let view = privacy_view();
                item.setTitle(&NSString::from_str(view.title));
                set_subtitle(item, Some(privacy_note()));
                item.setState(on(window::privacy_screen()));
                item.setTag(if window::privacy_screen() { PRIVACY_TURN_OFF } else { PRIVACY_TURN_ON });
                view.toggle_enabled
            } else if action == Some(sel!(toggleAutoPrivacy:)) {
                let auto = crate::quality::current_device_id()
                    .is_some_and(|dev| crate::quality::vdisp_pref(&dev).auto_privacy);
                item.setState(on(auto));
                window::input() && window::privacy_allowed()
            } else if action == Some(sel!(toggleLockOnDisconnect:)) {
                let privacy_on = window::privacy_screen();
                item.setTitle(&NSString::from_str(if privacy_on {
                    tr("断开后自动锁屏 · 已强制", "Auto-lock on disconnect · Required")
                } else {
                    tr("断开后自动锁屏", "Auto-lock on disconnect")
                }));
                item.setState(on(privacy_on || crate::quality::lock_on_disconnect()));
                window::input() && window::privacy_allowed() && !privacy_on
            } else if action == Some(sel!(selectPrivacyMode:)) {
                let view = privacy_view();
                let is_overlay = item.tag() == PRIVACY_MODE_OVERLAY_TAG;
                item.setHidden(!view.mode_visible);
                item.setState(on(if is_overlay { view.overlay_selected } else { !view.overlay_selected }));
                if is_overlay { view.mode_enabled } else { view.physical_enabled }
            } else if action == Some(sel!(sendFiles:)) {
                crate::viewer_menu::files_caps(window::input(), crate::toolbar::has_file_peer()).can_send
            } else if action == Some(sel!(openRemoteFolder:)) {
                crate::viewer_menu::files_caps(window::input(), crate::toolbar::has_file_peer()).can_open_remote_dir
            } else if action == Some(sel!(sendSas:)) {
                input_active()
            } else if action == Some(sel!(toggleGameMouse:)) {
                item.setState(on(window::game_mouse::active()));
                input_active() && !window::no_display()
            } else if action == Some(sel!(unlockNow:)) {
                input_active() && window::remote_can_unlock()
            } else if action == Some(sel!(sendShortcut:)) {
                input_active() && crate::quality::host_mac()
            } else if action == Some(sel!(sendPcShortcut:)) {
                input_active() && !crate::quality::host_mac()
            } else if action == Some(sel!(toggleSharp:)) {
                item.setState(on(crate::quality::choice().sharp));
                crate::quality::streaming().is_some_and(|(_, s)| s.can444)
            } else if action == Some(sel!(toggleCmdAsCtrl:)) {
                let q = crate::quality::current();
                item.setState(on(q.effective_swap_ctrl_cmd()));
                window::input() && q.show_swap_ctrl_cmd()
            } else if action == Some(sel!(toggleClipboardSync:)) {
                item.setState(on(crate::quality::clipboard_sync()));
                window::input() && !window::detached()
            } else if action == Some(sel!(toggleInvertScroll:)) {
                item.setState(on(crate::quality::current().invert_scroll()));
                window::input()
            } else {
                true
            }
        }
    }

    // AppKit sends a registered window's destination messages to its delegate.
    unsafe impl NSDraggingDestination for Target {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.ivars().owner.drag_operation(sender)
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            self.ivars().owner.perform_drop(sender)
        }
    }

    unsafe impl NSWindowDelegate for Target {
        #[unsafe(method(window:willUseFullScreenPresentationOptions:))]
        fn full_presentation(
            &self,
            _window: &NSWindow,
            options: NSApplicationPresentationOptions,
        ) -> NSApplicationPresentationOptions {
            let required = NSApplicationPresentationOptions::FullScreen
                | NSApplicationPresentationOptions::AutoHideMenuBar;
            if options.contains(required) {
                options
                    | NSApplicationPresentationOptions::AutoHideToolbar
                    | NSApplicationPresentationOptions::AutoHideDock
            } else {
                options
            }
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            if let Some(pop) = self.ivars().files_popover.get() {
                pop.close();
            }
            if self.ivars().watching.replace(false) {
                window::request_remote_windows(false);
            }
            leave_game_mouse(false);
            release_all();
            reset_local_cursor();
            crate::audio::config::set_boss_muted(false);
            self.ivars().file_panel_sheet.set(None);
            self.ivars().unlock_sheet.set(None);
            window::clear_pending_save();
            window::set_unlock_dialog_active(false);
            window::current_instance().finish();
            wake_ui();
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            let instance = window::current_instance();
            if instance.is_closed() { return; }
            show_session_menu();
            if let Some(tab) = &instance.tab { tab.activate(); }
            if let Some(s) = instance.state.get() {
                s.focused.store(s.input && !instance.viewer.input_released.load(Ordering::Acquire), Ordering::Relaxed);
            }
            if input_active() {
                window::sync_lock_keys_mask(local_caps_lock());
                if ui_ctx().game_mouse_remote_want.get() && !ui_ctx().game_mouse_auto_suppressed.get() && !window::game_mouse::active() {
                    enter_game_mouse(false);
                }
            }
            cursor_changed();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            // Keys held when the window loses the keyboard would stay down on the host.
            leave_game_mouse(false);
            release_all();
            reset_local_cursor();
            if let Some(s) = window::current_instance().state.get() {
                s.focused.store(false, Ordering::Relaxed);
            }
        }

        #[unsafe(method(windowDidMiniaturize:))]
        fn window_did_miniaturize(&self, _n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            leave_game_mouse(false);
            window::current_instance().viewer.miniaturized.store(true, Ordering::Release);
            reset_local_cursor();
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn window_did_deminiaturize(&self, _n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            window::current_instance().viewer.reset_gap.store(true, Ordering::Release);
            window::current_instance().viewer.miniaturized.store(false, Ordering::Release);
            window::current_instance().viewer.restored.store(true, Ordering::Release);
            cursor_changed();
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn window_did_change_occlusion_state(&self, _n: &NSNotification) {
            // A hidden window may become visible without becoming key.
            wake_ui();
        }

        #[unsafe(method(windowDidEndSheet:))]
        fn window_did_end_sheet(&self, _n: &NSNotification) {
            self.ivars().guide.set(None);
            wake_ui();
        }

        #[unsafe(method(windowWillEnterFullScreen:))]
        fn window_will_enter_full_screen(&self, n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            window::current_instance().viewer.transition.store(true, Ordering::Release);
            if let Some(win) = n.object().and_then(|o| o.downcast::<NSWindow>().ok()) {
                self.set_pin_windowed(&win, false);
            }
            leave_game_mouse(false);
            release_all();
            reset_local_cursor();
        }

        #[unsafe(method(windowWillExitFullScreen:))]
        fn window_will_exit_full_screen(&self, _n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            window::current_instance().viewer.transition.store(true, Ordering::Release);
            leave_game_mouse(false);
            release_all();
            reset_local_cursor();
        }

        #[unsafe(method(windowDidFailToEnterFullScreen:))]
        fn failed_to_enter(&self, win: &NSWindow) {
            let _scope = self.ivars().owner.bind();
            self.set_pin_windowed(win, true);
            window::current_instance().viewer.transition.store(false, Ordering::Release);
            cursor_changed();
        }

        #[unsafe(method(windowDidFailToExitFullScreen:))]
        fn failed_to_exit(&self, _win: &NSWindow) {
            let _scope = self.ivars().owner.bind();
            window::current_instance().viewer.transition.store(false, Ordering::Release);
            cursor_changed();
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn window_did_enter_full_screen(&self, _n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            window::current_instance().viewer.fullscreen.store(true, Ordering::SeqCst);
            window::current_instance().viewer.transition.store(false, Ordering::Release);
            cursor_changed();
            refresh_chrome();
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_full_screen(&self, n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            if let Some(win) = n.object().and_then(|o| o.downcast::<NSWindow>().ok()) {
                self.set_pin_windowed(&win, true);
            }
            // Finishing the transition resumes queued fullscreen and group work even without input.
            finish_fullscreen_exit(&window::current_instance().viewer.fullscreen, &window::current_instance().viewer.transition, reset_and_mark_local_cursor, wake_ui);
            refresh_chrome();
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            // AppKit updates the cursor rectangles using the retained cursor during the drag.
            if n.object().and_then(|o| o.downcast::<NSWindow>().ok()).is_some_and(|w| w.inLiveResize()) {
                return;
            }
            cursor_changed();
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        fn window_did_end_live_resize(&self, _n: &NSNotification) {
            let _scope = self.ivars().owner.bind();
            // Rebuild at the final picture scale even if the last resize was delivered mid-drag.
            cursor_changed();
        }
    }

    impl Target {
        #[unsafe(method(applySessionChoice:))]
        fn apply_session_choice(&self, sender: &NSMenuItem) {
            let _scope = self.ivars().owner.bind();
            if let Some(obj) = sender.representedObject()
                && let Some(cmd) = obj.downcast_ref::<Command>()
            {
                choose_session(cmd.ivars(), self.ivars().window_baseline.get());
            }
        }

        #[unsafe(method(shortcutGuide:))]
        fn shortcut_guide(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            // Release the UI borrow before calling AppKit: presenting a sheet can re-enter the delegate.
            let owner = with_ui_cell(|cell| {
                cell.try_borrow().ok().and_then(|ui| ui.as_ref().map(|ui| ui.window.clone()))
            });
            let Some(owner) = owner else { return };
            if window::is_closed() || owner.attachedSheet().is_some() {
                return;
            }
            let alert = NSAlert::new(self.mtm());
            alert.setMessageText(&NSString::from_str(tr("快捷键指南", "Keyboard Shortcuts")));
            let bindings = HOTKEYS.get().actions;
            let mut shortcuts = String::new();
            for action in Shortcut::ALL {
                if !action.supported_on_current_platform() { continue; }
                let title = match action {
                    Shortcut::Boss => tr("隐藏 / 恢复本机窗口", "Hide / restore local windows"),
                    Shortcut::Fullscreen => tr("进入 / 退出全屏", "Toggle fullscreen"),
                    Shortcut::Release if window::input() => tr("释放键鼠，点击画面恢复", "Release input; click to resume"),
                    Shortcut::Sas if window::input() => if crate::quality::host_mac() {
                        tr("强制退出（⌥⌘Esc）", "Force Quit (⌥⌘Esc)")
                    } else {
                        tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del")
                    },
                    Shortcut::GameMouse if window::input() => tr("切换游戏鼠标", "Toggle game mouse"),
                    Shortcut::PrevTab => tr("上一个标签页", "Previous tab"),
                    Shortcut::NextTab => tr("下一个标签页", "Next tab"),
                    Shortcut::Quit => tr("断开连接", "Disconnect"),
                    _ => continue,
                };
                let key = bindings.get(action).map_or_else(|| tr("已禁用", "Disabled").to_owned(), |h| h.label());
                shortcuts.push_str(&format!("{title}   {key}\n"));
            }
            shortcuts.push_str(tr(
                "切换显示器   Ctrl+Option+Shift+← / → / 1–9\n菜单：⌃⌘F 全屏，⌃⌘W / ⌃⌘Q 断开",
                "Switch display   Ctrl+Option+Shift+← / → / 1–9\nMenu: ⌃⌘F full screen, ⌃⌘W / ⌃⌘Q disconnect",
            ));
            let q = crate::quality::current();
            let keys = match q.host_mac_state() {
                Some(true) => tr("⌘、⌃、⌥ 原样发送到另一台 Mac。", "⌘, ⌃ and ⌥ retain their meanings on the remote Mac."),
                Some(false) if q.effective_swap_ctrl_cmd() => tr(
                    "⌃⌘⌫ 发送 Ctrl+Alt+Del；⌘ → Ctrl，⌃ → Win，⌥ → Alt。",
                    "⌃⌘⌫ sends Ctrl+Alt+Del; ⌘ → Ctrl, ⌃ → Win, ⌥ → Alt.",
                ),
                Some(false) => tr(
                    "⌃⌘⌫ 发送 Ctrl+Alt+Del；⌘ → Win，⌃ → Ctrl，⌥ → Alt。",
                    "⌃⌘⌫ sends Ctrl+Alt+Del; ⌘ → Win, ⌃ → Ctrl, ⌥ → Alt.",
                ),
                None => tr("连接就绪后显示对端按键映射。", "Remote key mappings appear once connected."),
            };
            alert.setInformativeText(&NSString::from_str(&format!("{shortcuts}\n\n{keys}")));
            alert.addButtonWithTitle(&NSString::from_str(tr("好", "OK")));
            self.ivars().guide.set(Some(alert.window()));
            alert.beginSheetModalForWindow_completionHandler(&owner, None);
            wake_ui();
        }

        #[unsafe(method(togglePin:))]
        fn toggle_pin(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            let win = with_ui(|ui| ui.as_ref().map(|ui| ui.window.clone()));
            let Some(win) = win else { return };
            let pinned = !self.ivars().pinned.get();
            self.ivars().pinned.set(pinned);
            win.setLevel(if pinned { NSFloatingWindowLevel } else { NSNormalWindowLevel });
            if let Some(items) = win.toolbar().map(|bar| bar.items())
                && let Some(i) = toolbar_item_index(&items, "rc.pin")
            {
                update_pin_chrome(&items.objectAtIndex(i), pinned);
            }
        }

        #[unsafe(method(toggleFull:))]
        fn toggle_full(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            toggle_fullscreen();
        }

        #[unsafe(method(sendSas:))]
        fn send_sas(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            run_shortcut(Shortcut::Sas);
        }

        #[unsafe(method(toggleGameMouse:))]
        fn toggle_game_mouse(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            run_shortcut(Shortcut::GameMouse);
        }

        #[unsafe(method(unlockNow:))]
        fn unlock_now(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            if input_active() && window::remote_can_unlock() {
                if !window::request_manual_unlock() {
                    window::open_unlock_dialog();
                }
            }
        }

        #[unsafe(method(openStatusMenu:))]
        fn open_status_menu(&self, sender: &NSButton) {
            let _scope = self.ivars().owner.bind();
            let menu = self.ivars().status_menu.borrow().clone();
            if let Some(menu) = menu {
                let pt = NSPoint::new(0.0, sender.bounds().size.height);
                menu.popUpMenuPositioningItem_atLocation_inView(None, pt, Some(sender));
            }
        }

        #[unsafe(method(toggleFilesPopover:))]
        fn toggle_files_popover(&self, _sender: &NSButton) {
            let _scope = self.ivars().owner.bind();
            if let Some(pop) = self.ivars().files_popover.get().filter(|p| p.is_shown()) {
                pop.close();
            } else {
                show_files_popover();
            }
        }

        #[unsafe(method(sendFiles:))]
        fn send_files_menu(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            open_send_files_panel();
        }

        #[unsafe(method(openRemoteFolder:))]
        fn open_remote_folder_menu(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            if crate::viewer_menu::files_caps(window::input(), crate::toolbar::has_file_peer()).can_open_remote_dir {
                window::send_ctrl(Msg::OpenFileTransferDir);
            }
        }

        /// A Mac host's shortcut (`mac_keys::SHORTCUTS[tag]`).
        #[unsafe(method(sendShortcut:))]
        fn send_shortcut(&self, sender: Option<&NSMenuItem>) {
            let _scope = self.ivars().owner.bind();
            if !input_active() || !crate::quality::host_mac() {
                return;
            }
            let Some(k) = sender.and_then(|it| crate::mac_keys::SHORTCUTS.get(it.tag().max(0) as usize)) else { return };
            release_all();
            for &scan in k.scans {
                window::send_input(Msg::Key { scan, down: true });
            }
            for &scan in k.scans.iter().rev() {
                window::send_input(Msg::Key { scan, down: false });
            }
        }

        /// A Windows host's shortcut (`PC_SHORTCUTS[tag]`).
        #[unsafe(method(sendPcShortcut:))]
        fn send_pc_shortcut(&self, sender: Option<&NSMenuItem>) {
            let _scope = self.ivars().owner.bind();
            if !input_active() || crate::quality::host_mac() {
                return;
            }
            let Some(k) = sender.and_then(|it| PC_SHORTCUTS.get(it.tag().max(0) as usize)) else { return };
            release_all();
            for &scan in k.scans {
                window::send_input(Msg::Key { scan, down: true });
            }
            for &scan in k.scans.iter().rev() {
                window::send_input(Msg::Key { scan, down: false });
            }
        }

        #[unsafe(method(disconnectAll:))]
        fn disconnect_all(&self, _sender: Option<&AnyObject>) {
            if self.ivars().owner.0.is_some() {
                for tab in TABS.with_borrow(Clone::clone) { tab.handle.close(); }
            } else {
                window::disconnect();
            }
        }

        #[unsafe(method(disconnect:))]
        fn disconnect(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            window::disconnect();
        }

        #[unsafe(method(toggleSharp:))]
        fn toggle_sharp(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            crate::quality::choose(|c| c.sharp = !c.sharp);
        }

        #[unsafe(method(togglePrivacy:))]
        fn toggle_privacy(&self, sender: Option<&NSMenuItem>) {
            let _scope = self.ivars().owner.bind();
            let on = window::privacy_screen();
            // What the menu offered: if the host changed it meanwhile, do not
            // send the opposite of what was chosen.
            let want = match sender.map(|it| it.tag()) {
                Some(PRIVACY_TURN_ON) => true,
                Some(PRIVACY_TURN_OFF) => false,
                _ => !on,
            };
            if want != on && privacy_view().toggle_enabled {
                window::request_privacy_screen(want);
            }
        }

        /// A Terminal window with `remote-control shell` to the host (as the
        /// Windows viewer's "Open remote terminal"; the host decides whether to allow it).
        #[unsafe(method(openTerminal:))]
        fn open_terminal(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            crate::term::open_for_session();
        }

        #[unsafe(method(toggleAutoPrivacy:))]
        fn toggle_auto_privacy(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            if window::input() && window::privacy_allowed() {
                crate::quality::toggle_auto_privacy();
            }
        }

        #[unsafe(method(toggleLockOnDisconnect:))]
        fn toggle_lock_on_disconnect(&self, _sender: Option<&AnyObject>) {
            let _scope = self.ivars().owner.bind();
            if window::input() && window::privacy_allowed() && !window::privacy_screen() {
                let on = crate::quality::toggle_lock_on_disconnect();
                window::send_ctrl(Msg::SetLockOnDisconnect { on });
            }
        }

        #[unsafe(method(selectPrivacyMode:))]
        fn select_privacy_mode(&self, sender: Option<&NSMenuItem>) {
            let _scope = self.ivars().owner.bind();
            let view = privacy_view();
            if !view.mode_enabled {
                return;
            }
            let overlay = match sender.map(|it| it.tag()) {
                Some(PRIVACY_MODE_OVERLAY_TAG) => true,
                Some(PRIVACY_MODE_PHYSICAL_TAG) if view.physical_enabled => false,
                _ => return,
            };
            crate::quality::current().set_privacy_overlay(overlay);
        }

        #[unsafe(method(toggleCmdAsCtrl:))]
        fn toggle_cmd_as_ctrl(&self, sender: Option<&NSMenuItem>) {
            let _scope = self.ivars().owner.bind();
            if let Some(on) = viewer_actions::toggle_swap_ctrl_cmd() && let Some(item) = sender {
                item.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
            }
        }

        #[unsafe(method(toggleClipboardSync:))]
        fn toggle_clipboard_sync(&self, sender: Option<&NSMenuItem>) {
            let _scope = self.ivars().owner.bind();
            if let Some(enabled) = viewer_actions::toggle_clipboard_sync() && let Some(item) = sender {
                item.setState(if enabled { NSControlStateValueOn } else { NSControlStateValueOff });
            }
        }

        #[unsafe(method(toggleInvertScroll:))]
        fn toggle_invert_scroll(&self, sender: Option<&NSMenuItem>) {
            let _scope = self.ivars().owner.bind();
            if let Some(on) = viewer_actions::toggle_invert_scroll() && let Some(item) = sender {
                item.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
            }
        }

        #[unsafe(method(dockDisplayDrag:))]
        fn dock_display_drag(&self, pan: &NSPanGestureRecognizer) {
            if pan.state() != NSGestureRecognizerState::Ended { return; }
            let _scope = self.ivars().owner.bind();
            let Some(win) = pan.view().and_then(|view| view.window()) else { return };
            if win.attachedSheet().is_some() { return; }
            let p = win.convertPointToScreen(pan.locationInView(None));
            window::propose_dock(Some((p.x, p.y)));
        }

        #[unsafe(method(dockDisplay:))]
        fn dock_display(&self, _sender: &AnyObject) {
            let _scope = self.ivars().owner.bind();
            if with_ui(|ui| ui.as_ref().is_some_and(|ui| ui.window.attachedSheet().is_none())) {
                window::propose_dock(None);
            }
        }

        #[unsafe(method(selectDisplayTab:))]
        fn select_display_tab(&self, sender: &NSSegmentedControl) {
            let _scope = self.ivars().owner.bind();
            let (index, id, active) = {
                let tabs = self.ivars().display_tabs.borrow();
                let Some(chip) = tabs.source(sender) else { return };
                (chip.index, chip.display_id.clone(), chip.active)
            };
            // Keep the highlight on the host-confirmed screen until its next roster.
            sender.setSelected_forSegment(active, 0);
            let Some(win) = with_ui(|s| s.as_ref().map(|ui| ui.window.clone())) else { return };
            if window::is_closed() || win.attachedSheet().is_some() { return; }
            if let Some(group) = win.tabGroup()
                && let Some(selected) = group.selectedWindow()
                && !std::ptr::eq(&*selected, &*win)
            {
                if selected.attachedSheet().is_some() || !window::tab_screen_available(index, &id) { return; }
                group.setSelectedWindow(Some(&win));
                if !selected_tab(&win) { return; }
            }
            choose_session(&Action::Display(index, id), None);
        }

        #[unsafe(method(dragDisplayTab:))]
        fn drag_display_tab(&self, pan: &NSPanGestureRecognizer) {
            if pan.state() != NSGestureRecognizerState::Ended { return; }
            let Some(source) = pan.view() else { return };
            let Some(presented) = source.window() else { return };
            let p = pan.locationInView(None);
            let row = source.convertRect_toView(source.bounds(), None);
            // Releasing over a neighboring chip or just above/below the row is not a tear-off.
            const TAB_TEAR_MARGIN: f64 = 14.0;
            if (0.0..presented.frame().size.width).contains(&p.x)
                && (row.origin.y - TAB_TEAR_MARGIN..=row.origin.y + row.size.height + TAB_TEAR_MARGIN).contains(&p.y) { return; }
            let _scope = self.ivars().owner.bind();
            let Some(win) = with_ui(|s| s.as_ref().map(|ui| ui.window.clone())) else { return };
            if window::is_closed() || win.attachedSheet().is_some() || presented.attachedSheet().is_some()
                || win.tabGroup().and_then(|g| g.selectedWindow()).is_some_and(|s| s.attachedSheet().is_some())
            { return; }
            let id = {
                let tabs = self.ivars().display_tabs.borrow();
                let Some(chip) = tabs.source(&source) else { return };
                chip.display_id.clone()
            };
            // A background chip belongs to its device; do not select its window or its screen.
            if window::can_leave_screen_for_popout(&id) { crate::view::detach_screen_tab(&id, None); }
        }
    }
);

impl Target {
    fn set_pin_windowed(&self, win: &NSWindow, windowed: bool) {
        if self.ivars().pinned.get() {
            win.setLevel(if windowed { NSFloatingWindowLevel } else { NSNormalWindowLevel });
        }
        let Some(bar) = win.toolbar() else { return };
        let items = bar.items();
        match (windowed, toolbar_item_index(&items, "rc.pin")) {
            (false, Some(i)) => bar.removeItemAtIndex(i as isize),
            (true, None) => {
                let i = toolbar_item_index(&items, "rc.status").map_or(0, |i| i + 1);
                bar.insertItemWithItemIdentifier_atIndex(&NSString::from_str("rc.pin"), i as isize);
            }
            _ => {}
        }
    }

    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetState::default());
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

fn section_header(mtm: MainThreadMarker, title: &str) -> Retained<NSMenuItem> {
    let supported: bool = unsafe { msg_send![NSMenuItem::class(), respondsToSelector: sel!(sectionHeaderWithTitle:)] };
    if supported {
        NSMenuItem::sectionHeaderWithTitle(&NSString::from_str(title), mtm)
    } else {
        let header = item(mtm, title, None, "", None);
        header.setEnabled(false);
        header
    }
}

fn set_subtitle(item: &NSMenuItem, subtitle: Option<&str>) {
    if item.respondsToSelector(sel!(setSubtitle:)) {
        item.setSubtitle(subtitle.map(NSString::from_str).as_deref());
    }
}

fn build_menus(mtm: MainThreadMarker, target: &Target) -> (Retained<NSMenu>, Retained<NSMenu>) {
    let bar = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(""));
    let ctl_cmd = NSEventModifierFlags::Control | NSEventModifierFlags::Command;

    let app_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Remote Control"));
    app_menu.addItem(&item(mtm, tr("隐藏 Remote Control", "Hide Remote Control"), Some(sel!(hide:)), "h", None));
    let hide_others = item(mtm, tr("隐藏其他", "Hide Others"), Some(sel!(hideOtherApplications:)), "h", None);
    hide_others.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    app_menu.addItem(&hide_others);
    app_menu.addItem(&item(mtm, tr("全部显示", "Show All"), Some(sel!(unhideAllApplications:)), "", None));
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    let quit = item(mtm, tr("断开并退出", "Disconnect and Quit"), Some(sel!(disconnectAll:)), "q", Some(target));
    quit.setKeyEquivalentModifierMask(ctl_cmd);
    app_menu.addItem(&quit);
    let app_item = item(mtm, "Remote Control", None, "", None);
    app_item.setSubmenu(Some(&app_menu));
    bar.addItem(&app_item);

    let edit_title = tr("编辑", "Edit");
    let edit_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(edit_title));
    edit_menu.addItem(&item(mtm, tr("撤销", "Undo"), Some(sel!(undo:)), "z", None));
    let redo = item(mtm, tr("重做", "Redo"), Some(sel!(redo:)), "z", None);
    redo.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    edit_menu.addItem(&redo);
    edit_menu.addItem(&NSMenuItem::separatorItem(mtm));
    edit_menu.addItem(&item(mtm, tr("剪切", "Cut"), Some(sel!(cut:)), "x", None));
    edit_menu.addItem(&item(mtm, tr("复制", "Copy"), Some(sel!(copy:)), "c", None));
    edit_menu.addItem(&item(mtm, tr("粘贴", "Paste"), Some(sel!(paste:)), "v", None));
    edit_menu.addItem(&item(mtm, tr("全选", "Select All"), Some(sel!(selectAll:)), "a", None));
    let edit_item = item(mtm, edit_title, None, "", None);
    edit_item.setSubmenu(Some(&edit_menu));
    bar.addItem(&edit_item);

    let panels: &[Panel] = if window::detached() {
        &[Panel::Displays, Panel::Picture]
    } else {
        &[Panel::Displays, Panel::Picture, Panel::Sound]
    };
    for &kind in panels {
        let it = item(mtm, kind.title(), None, "", None);
        it.setSubmenu(Some(&dynamic_menu(mtm, target, kind)));
        bar.addItem(&it);
    }
    let files_title = tr("文件", "Files");
    let files_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(files_title));
    let send_it = item(mtm, tr("发送文件…", "Send Files…"), Some(sel!(sendFiles:)), "", Some(target));
    set_menu_icon(&send_it, "paperplane");
    files_menu.addItem(&send_it);
    let folder_it = item(mtm, tr("打开文件目录", "Open File Folder"), Some(sel!(openRemoteFolder:)), "", Some(target));
    set_menu_icon(&folder_it, "folder");
    files_menu.addItem(&folder_it);
    let files_item = item(mtm, files_title, None, "", None);
    files_item.setSubmenu(Some(&files_menu));
    bar.addItem(&files_item);
    let session = session(mtm, target, true, true);
    let session_item = item(mtm, tr("会话", "Session"), None, "", None);
    session_item.setSubmenu(Some(&session));
    bar.addItem(&session_item);

    let win_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("窗口", "Window")));
    win_menu.addItem(&item(mtm, tr("最小化", "Minimize"), Some(sel!(performMiniaturize:)), "m", None));
    win_menu.addItem(&item(mtm, tr("缩放", "Zoom"), Some(sel!(performZoom:)), "", None));
    if window::bound_instance().is_some() {
        win_menu.addItem(&NSMenuItem::separatorItem(mtm));
        win_menu.addItem(&item(mtm, tr("新建会话", "New Session"), Some(sel!(newWindowForTab:)), "", None));
        win_menu.addItem(&item(mtm, tr("将标签页移到新窗口", "Move Tab to New Window"), Some(sel!(moveTabToNewWindow:)), "", None));
        win_menu.addItem(&item(mtm, tr("合并所有窗口", "Merge All Windows"), Some(sel!(mergeAllWindows:)), "", None));
    }
    win_menu.addItem(&NSMenuItem::separatorItem(mtm));
    win_menu.addItem(&item(mtm, tr("前置全部窗口", "Bring All to Front"), Some(sel!(arrangeInFront:)), "", None));
    let win_item = item(mtm, tr("窗口", "Window"), None, "", None);
    win_item.setSubmenu(Some(&win_menu));
    bar.addItem(&win_item);

    (bar, win_menu)
}

fn set_menu_icon(it: &NSMenuItem, name: &str) {
    if let Some(img) = menu_symbol(name) {
        it.setImage(Some(&img));
    }
}

fn session(mtm: MainThreadMarker, target: &Target, shortcuts: bool, keep: bool) -> Retained<NSMenu> {
    let ctl_cmd = NSEventModifierFlags::Control | NSEventModifierFlags::Command;
    let session = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("会话", "Session")));
    if window::detached() && crate::popout_link::has_parent_pipe() {
        session.addItem(&item(mtm, tr("放回原窗口", "Dock in Original Window"), Some(sel!(dockDisplay:)), "", Some(target)));
    }
    if shortcuts {
        let full = item(
            mtm,
            tr("全屏", "Full Screen"),
            Some(sel!(toggleFull:)),
            "f",
            Some(target),
        );
        full.setKeyEquivalentModifierMask(ctl_cmd);
        set_menu_icon(&full, "arrow.up.left.and.arrow.down.right");
        session.addItem(&full);
    }
    let unlock = item(
        mtm,
        tr("一键解锁", "Unlock Now"),
        Some(sel!(unlockNow:)),
        "",
        Some(target),
    );
    unlock.setTag(UNLOCK_NOW_TAG);
    unlock.setHidden(!(window::input() && window::remote_can_unlock()));
    set_menu_icon(&unlock, "lock.open");
    session.addItem(&unlock);
    let sas = item(
        mtm,
        tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"),
        Some(sel!(sendSas:)),
        if shortcuts { "\u{8}" } else { "" },
        Some(target),
    );
    sas.setKeyEquivalentModifierMask(ctl_cmd);
    set_menu_icon(&sas, "key.horizontal");
    session.addItem(&sas);
    let keys = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("发送快捷键", "Send Shortcut")));
    for (i, k) in crate::mac_keys::SHORTCUTS.iter().enumerate() {
        let it = item(mtm, &format!("{}（{}）", k.label(), k.mac), Some(sel!(sendShortcut:)), "", Some(target));
        it.setTag(i as isize);
        keys.addItem(&it);
    }
    let keys_item = item(mtm, tr("发送快捷键", "Send Shortcut"), None, "", None);
    set_menu_icon(&keys_item, "command");
    keys_item.setSubmenu(Some(&keys));
    keys_item.setHidden(true);
    session.addItem(&keys_item);
    let pc_keys = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("发送快捷键", "Send Shortcut")));
    for (i, k) in PC_SHORTCUTS.iter().enumerate() {
        let it = item(mtm, &format!("{}（{}）", tr(k.zh, k.en), k.keys), Some(sel!(sendPcShortcut:)), "", Some(target));
        it.setTag(i as isize);
        pc_keys.addItem(&it);
    }
    let pc_keys_item = item(mtm, tr("发送快捷键", "Send Shortcut"), None, "", None);
    set_menu_icon(&pc_keys_item, "command");
    pc_keys_item.setSubmenu(Some(&pc_keys));
    session.addItem(&pc_keys_item);
    let game_mouse = item(
        mtm,
        tr("游戏鼠标", "Game Mouse"),
        Some(sel!(toggleGameMouse:)),
        "",
        Some(target),
    );
    set_menu_icon(&game_mouse, "computermouse");
    session.addItem(&game_mouse);
    let terminal = item(
        mtm,
        tr("打开远程终端", "Open Remote Terminal"),
        Some(sel!(openTerminal:)),
        "",
        Some(target),
    );
    set_menu_icon(&terminal, "terminal");
    session.addItem(&terminal);
    session.addItem(&NSMenuItem::separatorItem(mtm));
    // Privacy screen submenu, matching the Windows More menu hierarchy and copy.
    let privacy_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("隐私屏", "Privacy screen")));
    let privacy = item(mtm, tr("隐私屏", "Privacy screen"), Some(sel!(togglePrivacy:)), "", Some(target));
    set_menu_icon(&privacy, "eye.slash");
    set_subtitle(&privacy, Some(privacy_note()));
    privacy_menu.addItem(&privacy);
    let auto_privacy = item(
        mtm,
        tr("连接时自动开启", "Auto-enable on connect"),
        Some(sel!(toggleAutoPrivacy:)),
        "",
        Some(target),
    );
    set_menu_icon(&auto_privacy, "bolt.shield");
    privacy_menu.addItem(&auto_privacy);
    let lock_disconnect = item(
        mtm,
        tr("断开后自动锁屏", "Auto-lock on disconnect"),
        Some(sel!(toggleLockOnDisconnect:)),
        "",
        Some(target),
    );
    set_menu_icon(&lock_disconnect, "lock");
    privacy_menu.addItem(&lock_disconnect);
    privacy_menu.addItem(&NSMenuItem::separatorItem(mtm));
    let mode_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("隐私模式", "Privacy mode")));
    let mode_overlay = item(
        mtm,
        tr("黑屏遮罩（推荐）", "Black-screen overlay (Recommended)"),
        Some(sel!(selectPrivacyMode:)),
        "",
        Some(target),
    );
    set_subtitle(&mode_overlay, Some(tr("兼容性强", "Best compatibility")));
    set_menu_icon(&mode_overlay, "rectangle.inset.filled");
    mode_overlay.setTag(PRIVACY_MODE_OVERLAY_TAG);
    mode_menu.addItem(&mode_overlay);
    let mode_physical = item(
        mtm,
        tr("物理熄屏", "Physical screen off"),
        Some(sel!(selectPrivacyMode:)),
        "",
        Some(target),
    );
    set_menu_icon(&mode_physical, "moon");
    mode_physical.setTag(PRIVACY_MODE_PHYSICAL_TAG);
    mode_menu.addItem(&mode_physical);
    let mode_header = item(mtm, tr("隐私模式", "Privacy mode"), None, "", None);
    mode_header.setTag(PRIVACY_MODE_HEADER_TAG);
    set_menu_icon(&mode_header, "shield.lefthalf.filled");
    mode_header.setSubmenu(Some(&mode_menu));
    privacy_menu.addItem(&mode_header);
    update_privacy_rows(&privacy_menu);
    privacy_menu.setDelegate(Some(ProtocolObject::from_ref(target)));
    let privacy_parent = item(mtm, tr("隐私屏", "Privacy screen"), None, "", None);
    privacy_parent.setTag(PRIVACY_PARENT_TAG);
    set_menu_icon(&privacy_parent, "eye.slash");
    privacy_parent.setSubmenu(Some(&privacy_menu));
    session.addItem(&privacy_parent);
    session.addItem(&NSMenuItem::separatorItem(mtm));
    update_privacy_rows(&session);
    session.setDelegate(Some(ProtocolObject::from_ref(target)));
    let cmd = item(
        mtm,
        tr("⌘ 当作 Ctrl", "⌘ Acts as Ctrl"),
        Some(sel!(toggleCmdAsCtrl:)),
        "",
        Some(target),
    );
    set_subtitle(&cmd, Some(tr("控制非 Mac 设备时", "On a non-Mac host")));
    set_menu_icon(&cmd, "keyboard");
    session.addItem(&cmd);
    if window::input() {
        let invert = item(
            mtm,
            tr("反转滚轮方向", "Invert Scroll Direction"),
            Some(sel!(toggleInvertScroll:)),
            "",
            Some(target),
        );
        set_subtitle(&invert, Some(tr("上下和左右", "Vertical & horizontal")));
        set_menu_icon(&invert, "arrow.up.arrow.down");
        session.addItem(&invert);
        if !window::detached() {
            let clip = item(mtm, tr("剪贴板同步", "Clipboard Sync"), Some(sel!(toggleClipboardSync:)), "", Some(target));
            set_menu_icon(&clip, "doc.on.clipboard");
            session.addItem(&clip);
        }
        let pt_parent = item(mtm, Panel::Passthrough.title(), None, "", None);
        pt_parent.setTag(PASSTHROUGH_PARENT_TAG);
        set_menu_icon(&pt_parent, "keyboard");
        pt_parent.setSubmenu(Some(&dynamic_menu(mtm, target, Panel::Passthrough)));
        session.addItem(&pt_parent);
        update_privacy_rows(&session);
        session.addItem(&NSMenuItem::separatorItem(mtm));
    }
    let status_item = item(mtm, Panel::Status.title(), None, "", None);
    set_menu_icon(&status_item, "info.circle");
    status_item.setSubmenu(Some(&dynamic_menu(mtm, target, Panel::Status)));
    session.addItem(&status_item);
    let guide = item(
        mtm,
        tr("快捷键指南", "Keyboard Shortcuts"),
        Some(sel!(shortcutGuide:)),
        "",
        Some(target),
    );
    set_menu_icon(&guide, "questionmark.circle");
    session.addItem(&guide);
    session.addItem(&NSMenuItem::separatorItem(mtm));
    let close = item(
        mtm,
        tr("断开连接", "Disconnect"),
        Some(sel!(disconnect:)),
        if shortcuts { "w" } else { "" },
        Some(target),
    );
    close.setKeyEquivalentModifierMask(ctl_cmd);
    if let Some(img) = menu_symbol_tinted("power", Some(&NSColor::systemRedColor())) {
        close.setImage(Some(&img));
    }
    session.addItem(&close);

    let items = HostMenus { sas, pc_only: vec![pc_keys_item], mac_only: vec![keys_item], cmd };
    let q = crate::quality::current();
    items.show(q.host_mac_state(), window::input() && q.show_swap_ctrl_cmd());
    if keep {
        target.ivars().sessions.borrow_mut().push(items);
    }
    session
}


define_class!(
    // AppKit sends the native tab bar's + action down the responder chain.
    #[unsafe(super(NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcTabbedWindow"]
    #[ivars = Cell<bool>]
    struct TabbedWindow;

    unsafe impl NSObjectProtocol for TabbedWindow {}
    impl TabbedWindow {
        #[unsafe(method(newWindowForTab:))]
        fn new_window_for_tab(&self, _sender: Option<&AnyObject>) {
            crate::viewer_host_ipc::show_lobby();
        }
    }
);

fn show_viewer_window(win: &NSWindow) {
    win.makeKeyAndOrderFront(None);
    // Initialize the native + button on first display, which can be a boss-key
    // restore. Later activations must respect a manually hidden tab bar.
    if let Some(tab) = win.downcast_ref::<TabbedWindow>()
        && !tab.ivars().replace(true)
        && win.tabGroup().is_none_or(|group| !group.isTabBarVisible())
    {
        win.toggleTabBar(None);
    }
}

fn show_session_menu() {
    if let Some((app, (menu, windows), id)) = with_ui(|slot| {
        slot.as_ref().map(|ui| (ui.app.clone(), ui.menus.clone(), ui.generation))
    }) {
        LAST_KEY.set(id);
        app.setMainMenu(Some(&menu));
        app.setWindowsMenu(Some(&windows));
    }
}

/// Makes the session window (on the main thread).
pub fn create(state: Arc<WindowState>, title: &str, client: (u32, u32)) -> Result<Handle> {
    let Some(mtm) = MainThreadMarker::new() else {
        bail!("the session window must be made on the main thread");
    };
    // Subscribe before asking the lobby: a viewer may have been connecting
    // when the boss key was pressed. Keep this same socket through run_loop.
    let (viewer, started_minimized) = if let Some(&profile) = PROFILE.get() {
        let socket = ViewerSocket::open(profile)?;
        (Some(socket), ViewerSocket::initial_minimized(profile)?)
    } else {
        (None, false)
    };
    let sigterm = if window::detached() {
        crate::popout_link::set_dock_close_handler(|ticket| {
            dispatch2::DispatchQueue::main().exec_async(move || autoreleasepool(|_| {
                // Consume even when a sheet opened after the proposal; never defer that close.
                if window::take_dock_close(ticket)
                    && let Some(win) = with_ui(|ui| ui.as_ref().map(|ui| ui.window.clone()))
                    && win.attachedSheet().is_none()
                {
                    win.close();
                }
            }));
        });
        // Ignore default disposition and install the GCD SIGTERM source immediately.
        unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_IGN);
        }
        Some(SigtermGuard::start())
    } else {
        None
    };
    launch_app(mtm, started_minimized)?;
    make_window(state, title, client, None, viewer, sigterm, started_minimized, mtm)
}

fn launch_app(mtm: MainThreadMarker, started_minimized: bool) -> Result<()> {
    let app = NSApplication::sharedApplication(mtm);

    // Suppress implicit activation during finishLaunching only when starting minimized.
    if started_minimized {
        if app.activationPolicy() != NSApplicationActivationPolicy::Prohibited
            && !app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited)
        {
            bail!("cannot launch the viewer without activating it");
        }
        app.finishLaunching();
        if app.activationPolicy() != NSApplicationActivationPolicy::Regular
            && !app.setActivationPolicy(NSApplicationActivationPolicy::Regular)
        {
            bail!("cannot enable the session window");
        }
    } else {
        if app.activationPolicy() != NSApplicationActivationPolicy::Regular
            && !app.setActivationPolicy(NSApplicationActivationPolicy::Regular)
        {
            bail!("cannot enable the session window");
        }
        app.finishLaunching();
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn make_window(
    state: Arc<WindowState>,
    title: &str,
    client: (u32, u32),
    anchor: Option<Retained<NSWindow>>,
    viewer: Option<ViewerSocket>,
    sigterm: Option<SigtermGuard>,
    mut started_minimized: bool,
    mtm: MainThreadMarker,
) -> Result<Handle> {
    *state.title.lock().unwrap() = title.to_string();
    window::init_state(state)?;
    let app = NSApplication::sharedApplication(mtm);
    let target = Target::new(mtm);
    let menus = build_menus(mtm, &target);
    let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(client.0 as f64, client.1 as f64));
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let hosted = window::bound_instance().is_some();
    let win = if hosted {
        let this = TabbedWindow::alloc(mtm).set_ivars(Cell::new(false));
        let window: Retained<TabbedWindow> = unsafe {
            msg_send![super(this), initWithContentRect: rect, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
        };
        let win = Retained::into_super(window);
        win.setTabbingIdentifier(&NSString::from_str("RcViewerSessions"));
        win
    } else {
        unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect, style, NSBackingStoreType::Buffered, false) }
    };
    unsafe { win.setReleasedWhenClosed(false) };
    win.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
    win.setBackgroundColor(Some(&NSColor::blackColor()));
    win.setTitle(&NSString::from_str(title));
    win.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    win.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    win.setAcceptsMouseMovedEvents(true);
    let view = PictureView::new(mtm, rect);
    win.registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
    view.setWantsLayer(true);
    let layer = view.layer().ok_or_else(|| anyhow::anyhow!("the picture view has no layer"))?;
    layer.setContentsGravity(unsafe { kCAGravityResizeAspect });
    let black = objc2_core_graphics::CGColor::new_generic_gray(0.0, 1.0);
    layer.setBackgroundColor(Some(&black));
    layer.addSublayer(&view.ivars().marker);
    let hud = HudView::new(mtm);
    view.addSubview(&hud);
    let generation = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    win.setContentView(Some(&view));
    // AppKit synchronizes item sets for equal identifiers. Screens and pin are per window.
    let toolbar_id = NSString::from_str(&format!("RcSessionToolbar.{generation}"));
    let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &toolbar_id);
    toolbar.setAllowsUserCustomization(false);
    toolbar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
    toolbar.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    toolbar.setCenteredItemIdentifiers(&centered_toolbar_ids());
    win.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
    win.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::Automatic);
    win.setToolbar(Some(&toolbar));
    let fitted_frame = NSScreen::mainScreen(mtm).map(|screen| {
        let visible = screen.visibleFrame();
        let max_content = win.contentRectForFrameRect(visible);
        let (sw, sh) = (client.0.max(1) as f64, client.1.max(1) as f64);
        let scale = (max_content.size.width * 0.85 / sw).min(max_content.size.height * 0.85 / sh);
        let content_size = NSSize::new((sw * scale).max(320.0), (sh * scale).max(180.0));
        let mut frame = win.frameRectForContentRect(NSRect::new(NSPoint::new(0.0, 0.0), content_size));
        frame.origin.x = visible.origin.x + ((visible.size.width - frame.size.width) * 0.5).max(0.0);
        frame.origin.y = visible.origin.y + ((visible.size.height - frame.size.height) * 0.5).max(0.0);
        frame
    });
    if let Some(frame) = fitted_frame {
        win.setFrame_display(frame, false);
    } else {
        win.setContentSize(rect.size);
        win.center();
    }
    #[cfg(not(feature = "preview"))]
    if !title.is_empty() {
        let autosave = if window::detached() {
            format!("RcViewer.detached.{title}")
        } else {
            format!("RcViewer.{title}")
        };
        let _ = win.setFrameAutosaveName(&NSString::from_str(&autosave));
    }
    if let Some(socket) = &viewer {
        let (reload, latest) = socket.poll();
        if reload {
            reload_hotkeys();
        }
        if let Some(on) = latest {
            started_minimized = on;
        }
    }
    win.makeFirstResponder(Some(&view));
    let instance = window::current_instance();
    instance.viewer.chrome_dirty.store(true, Ordering::Release);
    instance.viewer.cursor_dirty.store(true, Ordering::Release);
    *instance.viewer.frames.lock().unwrap() = FrameSlot::new(generation);
    with_ui_mut(|ui| {
        *ui = Some(Ui {
            app: app.clone(), menus, generation, layer, window: win.clone(), view, hud, target,
            viewer, sigterm, started_minimized, menus_mac: None, cursor: None, cursor_gen: u64::MAX,
        });
    });
    if let Some(anchor) = anchor {
        anchor.addTabbedWindow_ordered(&win, objc2_app_kit::NSWindowOrderingMode::Above);
        if let Some(group) = anchor.tabGroup() { group.setSelectedWindow(Some(&win)); }
    }
    if started_minimized {
        window::current_instance().viewer.miniaturized.store(true, Ordering::Release);
        crate::audio::config::set_boss_muted(true);
        win.orderOut(None);
    } else {
        app.unhide(None);
        show_viewer_window(&win);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
    if hosted {
        win.tab().setTitle(Some(&NSString::from_str(title)));
    }
    Ok(Handle { generation })
}

pub fn picture() -> Handle {
    Handle { generation: window::current_instance().viewer.frames.lock().unwrap().generation }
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
    window::current_instance().viewer.fullscreen.load(Ordering::SeqCst)
}

/// Wake nextEvent itself, not just a CFRunLoop source inside nextEvent.
pub(crate) fn wake_ui() {
    if WAKE_PENDING.swap(true, Ordering::AcqRel) { return; }
    dispatch2::DispatchQueue::main().exec_async(|| autoreleasepool(|_| {
        if !WAKE_PENDING.load(Ordering::Acquire) { return; }
        let mtm = MainThreadMarker::new().expect("main queue");
        let app = NSApplication::sharedApplication(mtm);
        #[allow(deprecated)]
        let ev = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined, NSPoint::new(0.0, 0.0), NSEventModifierFlags::empty(),
            0.0, 0, None, 0, 0, 0,
        );
        if let Some(ev) = ev { app.postEvent_atStart(&ev, false); }
    }));
}

/// Full screen on or off (any thread).
pub fn toggle_fullscreen() {
    window::current_instance().viewer.fullscreen_req.store(true, Ordering::SeqCst);
    wake_ui();
}

/// Closes the session window (any thread).
pub fn close() {
    window::current_instance().viewer.close_req.store(true, Ordering::SeqCst);
    wake_ui();
}

/// The title and menus need updating (any thread).
pub fn refresh_chrome() {
    window::current_instance().viewer.chrome_dirty.store(true, Ordering::Release);
    wake_ui();
}

pub(crate) fn host_cursor_changed() {
    publish_cursor_change(&window::current_instance().viewer.host_cursor_dirty, wake_ui);
}

/// The host's cursor changed (any thread).
pub fn cursor_changed() {
    publish_cursor_change(&window::current_instance().viewer.cursor_dirty, wake_ui);
}

fn publish_cursor_change(dirty: &AtomicBool, wake_ui: impl FnOnce()) {
    dirty.store(true, Ordering::Release);
    wake_ui();
}

fn finish_fullscreen_exit(
    fullscreen: &AtomicBool,
    transition: &AtomicBool,
    reset_and_mark_cursor: impl FnOnce(),
    wake_ui: impl FnOnce(),
) {
    fullscreen.store(false, Ordering::SeqCst);
    transition.store(false, Ordering::Release);
    reset_and_mark_cursor();
    wake_ui();
}

#[test]
fn macviewer_cursor_invalidation_is_visible_before_wake() {
    let dirty = AtomicBool::new(false);
    let wakes = Cell::new(0);
    for expected in 1..=2 {
        publish_cursor_change(&dirty, || {
            assert!(dirty.swap(false, Ordering::AcqRel));
            wakes.set(wakes.get() + 1);
        });
        assert_eq!(wakes.get(), expected);
    }
}

#[test]
fn macviewer_fullscreen_exit_wakes_after_transition_and_cursor_are_published() {
    let fullscreen = AtomicBool::new(true);
    let transition = AtomicBool::new(true);
    let dirty = AtomicBool::new(false);
    let wakes = Cell::new(0);
    finish_fullscreen_exit(&fullscreen, &transition, || {
        assert!(!fullscreen.load(Ordering::SeqCst));
        assert!(!transition.load(Ordering::Acquire));
        dirty.store(true, Ordering::Release);
    }, || {
        assert!(dirty.load(Ordering::Acquire));
        assert!(!fullscreen.load(Ordering::SeqCst));
        assert!(!transition.load(Ordering::Acquire));
        wakes.set(wakes.get() + 1);
    });
    assert_eq!(wakes.get(), 1);
}

/// Each device owns its accessory, even when another device is the selected tab.
fn update_display_tabs(win: &NSWindow, target: &Target, native_tab: bool) {
    if window::detached() { return; }
    let (current, list) = window::monitors_list();
    let can_switch = window::other_displays_selectable(&list);
    let detached_ids = crate::view::detached_displays();
    let chips = viewer_menu::monitor_tab_labels(&list, current, false, &detached_ids, |_, active| !active && !can_switch);
    let can_popout = crate::view::can_detach_display() && window::pending_privacy() != Some(false) && chips.len() > 1;
    let set_state = |control: &NSSegmentedControl, chip: &viewer_menu::MonitorChip| {
        control.setSelected_forSegment(chip.active, 0);
        control.setEnabled_forSegment(!chip.locked_by_privacy, 0);
    };
    {
        let old = target.ivars().display_tabs.borrow();
        if old.native_tab == native_tab && old.can_popout == can_popout {
            if old.chips == chips { return; }
            if old.chips.len() == chips.len() && old.chips.iter().zip(&chips)
                .all(|(a, b)| a.display_id == b.display_id && a.label == b.label)
                && let Some(stack) = old.control.clone()
            {
                // A switch confirmation must not replace the view that is tracking a drag.
                drop(old);
                for (view, chip) in stack.arrangedSubviews().iter().zip(&chips) {
                    let control = view.downcast_ref::<NSSegmentedControl>().expect("screen tab control");
                    set_state(control, chip);
                }
                target.ivars().display_tabs.borrow_mut().chips = chips;
                return;
            }
        }
    }
    let control = (!chips.is_empty()).then(|| {
        let stack = NSStackView::new(target.mtm());
        stack.setSpacing(0.0);
        for (i, chip) in chips.iter().enumerate() {
            // Give AppKit an actual hit target per screen, independent of title widths or tab selection.
            let control = unsafe { NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
                &NSArray::from_retained_slice(&[NSString::from_str(&chip.label)]), NSSegmentSwitchTracking::SelectOne,
                Some(target), Some(sel!(selectDisplayTab:)), target.mtm(),
            ) };
            control.setTag(i as isize);
            control.setControlSize(NSControlSize::Small);
            control.setRefusesFirstResponder(true);
            set_state(&control, chip);
            if can_popout && !chip.display_id.is_empty() {
                let pan = unsafe { NSPanGestureRecognizer::initWithTarget_action(
                    NSPanGestureRecognizer::alloc(target.mtm()), Some(target), Some(sel!(dragDisplayTab:)),
                ) };
                control.addGestureRecognizer(&pan);
            }
            stack.addArrangedSubview(&control);
        }
        stack.setFrameSize(stack.fittingSize());
        stack
    });
    target.ivars().display_tabs.replace(DisplayTabs { chips, control: control.clone(), native_tab, can_popout });
    win.tab().setAccessoryView(if native_tab { control.as_deref().map(|c| c as &NSView) } else { None });
    // A standalone window (or a manually hidden tab bar) uses the same control
    // before the centered tools, with the existing Displays menu in overflow.
    let Some(bar) = win.toolbar() else { return };
    let items = bar.items();
    let index = toolbar_item_index(&items, "rc.screenTabs");
    match (index, control.filter(|_| !native_tab)) {
        (Some(i), Some(control)) => items.objectAtIndex(i).setView(Some(&control)),
        (None, Some(_)) => {
            let i = toolbar_item_index(&items, "rc.status").map_or(0, |i| i + 1);
            bar.insertItemWithItemIdentifier_atIndex(&NSString::from_str("rc.screenTabs"), i as isize);
        }
        (Some(i), None) => bar.removeItemAtIndex(i as isize),
        (None, None) => {}
    }
}

fn update_chrome(win: &NSWindow, view: &PictureView, hud: &HudView, target: &Target) {
    let info = crate::toolbar::info();
    let mut title = window::name();
    let detached = window::detached();
    if detached {
        let (current, list) = window::monitors_list();
        let label = crate::viewer_menu::monitor_label(&list, current);
        if !label.is_empty() && !title.contains(&label) {
            title = if title.is_empty() { label } else { format!("{title} · {label}") };
        }
    }
    win.setTitle(&NSString::from_str(&title));
    let native_tab = !detached && win.tabGroup().is_some_and(|g| g.isTabBarVisible());
    update_display_tabs(win, target, native_tab);

    let notice: Option<String> = if let Some(why) = &info.closed {
        Some(why.clone())
    } else if window::no_display() {
        Some(tr("对方没有可用显示器", "No display available").into())
    } else if window::game_mouse::active() {
        Some(tr("游戏鼠标已开启 · 长按 Esc 退出", "Game Mouse on · Hold Esc to leave").into())
    } else if window::current_instance().viewer.input_released.load(Ordering::Acquire) {
        Some(tr("键鼠已释放，点击画面恢复", "Input released; click the picture to resume").into())
    } else if let Some((_, feedback)) = window::unlock_feedback() {
        Some(feedback)
    } else {
        None
    };
    hud.set_notice(view.bounds().size.width, notice.as_deref());

    let status_item = target.ivars().status_item.borrow().clone();
    let status_wrap = target.ivars().status_wrap.borrow().clone();
    let title_lbl = target.ivars().title_label.borrow().clone();
    let status_btn = target.ivars().status_button.borrow().clone();
    if let (Some(item), Some(wrap), Some(lbl), Some(btn)) = (status_item, status_wrap, title_lbl, status_btn) {
        let min_rtt_w = target.ivars().status_rtt_min_w.get();
        let status_title = if native_tab { "" } else { &title };
        update_status_chrome(&item, &wrap, &lbl, &btn, status_title, &info, min_rtt_w);
    }
    if let Some(item) = target.ivars().sound_item.borrow().clone() {
        update_sound_chrome(&item);
    }
    let file_jobs = crate::toolbar::file_jobs();
    let files_item = target.ivars().files_item.borrow().clone();
    let files_btn = target.ivars().files_button.borrow().clone();
    if let (Some(item), Some(btn)) = (files_item, files_btn.as_ref()) {
        update_files_chrome(&item, btn, &file_jobs);
    }
    if let Some(pop) = target.ivars().files_popover.get() {
        pop.refresh_if_shown(&file_jobs);
    }
    if let Some(item) = target.ivars().fullscreen_item.borrow().clone() {
        update_fullscreen_chrome(&item);
    }
    if let Some(item) = target.ivars().session_item.borrow().clone() {
        update_session_chrome(&item);
    }
}

fn reset_and_mark_local_cursor() {
    NSCursor::arrowCursor().set();
    window::current_instance().viewer.cursor_dirty.store(true, Ordering::Release);
}

fn reset_local_cursor() {
    reset_and_mark_local_cursor();
    wake_ui();
}

/// Snapshot the image before calling AppKit. A missing shape is not a hide request.
fn build_cursor(view: &PictureView) -> Option<Retained<NSCursor>> {
    use window::CursorChoice;
    if window::current_instance().viewer.input_released.load(Ordering::Acquire) {
        return Some(NSCursor::arrowCursor());
    }
    let choice = window::current_instance().cursors.lock().unwrap().as_ref().map(window::Cursors::choice);
    let img = match choice {
        None | Some(CursorChoice::Arrow) => return Some(NSCursor::arrowCursor()),
        Some(CursorChoice::Hidden) => {
            let clear = cg_image_bgra(&[0; 4], 1, 1)?;
            let empty = NSImage::initWithCGImage_size(NSImage::alloc(), &clear, NSSize::new(1.0, 1.0));
            return Some(NSCursor::initWithImage_hotSpot(NSCursor::alloc(), &empty, NSPoint::new(0.0, 0.0)));
        }
        Some(CursorChoice::Image(img)) => img,
    };
    let pic = picture_rect(view.bounds().size);
    let (current, list) = window::monitors_list();
    let host_w = list.get(current).map(|m| m.width).filter(|&w| w > 0).unwrap_or(window::stream_size().0).max(1) as f64;
    let scale = pic.size.width / host_w;
    let (dw, dh) = img.display_size();
    let size = NSSize::new((dw as f64 * scale).max(4.0), (dh as f64 * scale).max(4.0));
    let bgra = crate::cursor::to_bgra(&img);
    let (w, h) = (img.width as usize, img.height as usize);
    let cg = cg_image_bgra(&bgra, w, h)?;
    let ns = NSImage::initWithCGImage_size(NSImage::alloc(), &cg, size);
    let hot = NSPoint::new(img.hot_x as f64 * size.width / w as f64, img.hot_y as f64 * size.height / h as f64);
    Some(NSCursor::initWithImage_hotSpot(NSCursor::alloc(), &ns, hot))
}

/// CFData owns its copy; the provider and image keep it alive for exactly as
/// long as needed. Retained references are released on every early return.
fn cg_image_bgra(px: &[u8], w: usize, h: usize) -> Option<objc2_core_foundation::CFRetained<objc2_core_graphics::CGImage>> {
    use objc2_core_foundation::CFData;
    use objc2_core_graphics::{
        CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
    };
    let stride = w.checked_mul(4)?;
    if px.is_empty() || stride.checked_mul(h)? != px.len() { return None; }
    let data = CFData::from_bytes(px);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let space = CGColorSpace::new_device_rgb()?;
    let info = CGBitmapInfo(CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0);
    // SAFETY: the owned data covers every row, and no decode array is supplied.
    unsafe {
        CGImage::new(w, h, 8, 32, stride, Some(&space), info, Some(&provider),
                     std::ptr::null(), false, CGColorRenderingIntent::RenderingIntentDefault)
    }
}

#[test]
fn cursor_pixels_are_owned_and_validated() {
    assert!(cg_image_bgra(&[0; 3], 1, 1).is_none());
    use objc2_core_graphics::{CGDataProvider, CGImage};
    let image = {
        let mut pixels = vec![1, 2, 3, 255];
        let cg = cg_image_bgra(&pixels, 1, 1).unwrap();
        pixels.fill(0);
        cg
    };
    let provider = CGImage::data_provider(Some(&image)).unwrap();
    let data = CGDataProvider::data(Some(&provider)).unwrap();
    assert_eq!(data.to_vec(), [1, 2, 3, 255]);
}

/// Only restore windows hidden by the user's boss-key shortcut. Native
/// fullscreen must finish exiting before AppKit can order out the window.
#[derive(Default)]
struct GroupWindows {
    requested: bool,
    hidden: bool,
    was_full: bool,
}

impl GroupWindows {
    fn update(&mut self, win: &NSWindow, target: &Target, request: Option<bool>) {
        if window::current_instance().viewer.restored.swap(false, Ordering::AcqRel) {
            BOSS_HIDDEN.store(false, Ordering::Release);
            win.setAlphaValue(1.0);
            if self.requested && request.is_none() && let Some(&profile) = PROFILE.get() {
                ViewerSocket::restored(profile);
            }
            self.requested = false;
            self.hidden = false;
            crate::audio::config::set_boss_muted(false);
        }
        if let Some(on) = request {
            self.requested = on;
        }
        if window::current_instance().viewer.transition.load(Ordering::Acquire) { return; }
        if self.requested && !self.hidden {
            if let Some(sheet) = win.attachedSheet() {
                // End only our own sheet, once. AppKit detaches it asynchronously;
                // keep requested set and resume after the sheet is gone.
                let end_if_match = |slot: &Cell<Option<Retained<NSWindow>>>, code: Option<NSModalResponse>| -> bool {
                    if let Some(owned) = slot.take() {
                        if std::ptr::eq(&*owned, &*sheet) {
                            if let Some(code) = code {
                                win.endSheet_returnCode(&sheet, code);
                            } else {
                                win.endSheet(&sheet);
                            }
                            return true;
                        }
                        slot.set(Some(owned));
                    }
                    false
                };
                if !end_if_match(&target.ivars().guide, None)
                    && !end_if_match(&target.ivars().file_panel_sheet, Some(NSModalResponseCancel))
                    && end_if_match(&target.ivars().unlock_sheet, None)
                {
                    window::set_unlock_dialog_active(false);
                }
                return;
            }
            leave_game_mouse(false);
            release_all();
            reset_local_cursor();
            crate::audio::config::set_boss_muted(true);
            if fullscreen() {
                if self.was_full {
                    // AppKit declined the previous full screen exit.
                    *self = Self::default();
                    crate::audio::config::set_boss_muted(false);
                    return;
                }
                self.was_full = true;
                win.toggleFullScreen(None);
            } else {
                self.hidden = true;
                window::current_instance().viewer.miniaturized.store(true, Ordering::Release);
                win.orderOut(None);
            }
        } else if !self.requested {
            crate::audio::config::set_boss_muted(false);
            if std::mem::take(&mut self.hidden) {
                window::current_instance().viewer.miniaturized.store(false, Ordering::Release);
                window::current_instance().viewer.reset_gap.store(true, Ordering::Release);
                win.setAlphaValue(1.0);
                show_viewer_window(win);
                if let Some(mtm) = MainThreadMarker::new() {
                    let app = NSApplication::sharedApplication(mtm);
                    app.unhide(None);
                    #[allow(deprecated)]
                    app.activateIgnoringOtherApps(true);
                }
            } else if request == Some(false) && win.isMiniaturized() {
                win.deminiaturize(None);
            }
            if self.was_full && win.isVisible() && !win.isMiniaturized() && !fullscreen() {
                self.was_full = false;
                win.toggleFullScreen(None);
            }
        }
    }
}

fn maybe_prompt_no_display(win: &NSWindow, target: &Target) {
    if !window::no_display() {
        ui_ctx().no_display_prompted.set(None);
        return;
    }
    if window::is_closed()
        || !window::input()
        || !win.isVisible()
        || win.isMiniaturized()
        || win.attachedSheet().is_some()
    {
        return;
    }
    let (driver, driver_err) = window::vdriver_status();
    let card = viewer_menu::no_display_card(
        HostOs::current(), window::detached(), window::input(), driver, &window::monitors_list().1, &driver_err,
    );
    let Some(button) = card.button else { return };
    if ui_ctx().no_display_prompted.get() == Some(driver) {
        return;
    }
    ui_ctx().no_display_prompted.set(Some(driver));
    let mtm = target.mtm();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(card.title));
    alert.setInformativeText(&NSString::from_str(card.detail));
    alert.addButtonWithTitle(&NSString::from_str(button.label()));
    alert.addButtonWithTitle(&NSString::from_str(tr("取消", "Cancel")));
    target.ivars().guide.set(Some(alert.window()));
    let owner = Owner::default();
    let block = block2::RcBlock::new(move |resp: NSModalResponse| {
        let _scope = owner.bind();
        if resp == NSAlertFirstButtonReturn && !window::is_closed() {
            if button == NoDisplayButton::Create {
                viewer_actions::create_vdisplay(None);
            } else {
                viewer_actions::install_vdisplay_driver();
            }
        }
    });
    alert.beginSheetModalForWindow_completionHandler(win, Some(&*block));
    wake_ui();
}

#[derive(Default)]
struct Notices {
    reload: bool,
    minimize: Option<bool>,
}

impl Notices {
    fn merge(&mut self, (reload, minimize): (bool, Option<bool>)) {
        self.reload |= reload;
        if minimize.is_some() { self.minimize = minimize; }
    }
}

#[test]
fn macviewer_notices_keep_reload_and_latest_minimize_state() {
    let mut inbox = Notices::default();
    for msg in [(false, Some(false)), (true, None), (false, Some(true)), (false, None)] {
        inbox.merge(msg);
    }
    let first = std::mem::take(&mut inbox);
    assert_eq!((first.reload, first.minimize), (true, Some(true)));
    assert_eq!((inbox.reload, inbox.minimize), (false, None));
}

thread_local! {
    static SOCKET_PUMP_CTX: RefCell<Option<(Arc<ViewerSocket>, Arc<Mutex<Notices>>)>> = const { RefCell::new(None) };
}

extern "C" fn on_socket_readable(_ctx: *mut std::ffi::c_void) {
    SOCKET_PUMP_CTX.with_borrow(|slot| {
        if let Some((socket, inbox)) = slot {
            let notices = socket.poll();
            if notices != (false, None) {
                inbox.lock().unwrap().merge(notices);
                wake_ui();
            }
        }
    });
}

extern "C" fn on_socket_cancel(ctx: *mut std::ffi::c_void) {
    if !ctx.is_null() {
        // Released only after libdispatch guarantees no more event callbacks will run.
        unsafe { drop(Arc::from_raw(ctx.cast::<ViewerSocket>())); }
    }
}

extern "C" fn on_sigterm_dispatch(_ctx: *mut std::ffi::c_void) {
    window::current_instance().viewer.close_req.store(true, Ordering::SeqCst);
    wake_ui();
}

struct SigtermGuard(Option<dispatch2::DispatchRetained<dispatch2::DispatchSource>>);

impl SigtermGuard {
    fn start() -> Self {
        use dispatch2::{DispatchObject, DispatchQueue, DispatchSource, _dispatch_source_type_signal};
        let main_q = DispatchQueue::main();
        let src = unsafe {
            DispatchSource::new(&_dispatch_source_type_signal as *const _ as *mut _, libc::SIGTERM as usize, 0, Some(main_q))
        };
        src.set_event_handler_f(on_sigterm_dispatch);
        src.activate();
        Self(Some(src))
    }
}

impl Drop for SigtermGuard {
    fn drop(&mut self) {
        if let Some(src) = self.0.take() {
            src.cancel();
        }
    }
}

// Event-driven GCD read/signal sources on the main queue (zero polling threads).
struct SocketPump {
    inbox: Arc<Mutex<Notices>>,
    read_source: Option<dispatch2::DispatchRetained<dispatch2::DispatchSource>>,
    _sigterm_source: Option<SigtermGuard>,
}

impl SocketPump {
    fn start(socket: Option<ViewerSocket>, sigterm_source: Option<SigtermGuard>) -> Self {
        use std::os::unix::io::AsRawFd;
        use dispatch2::{
            DispatchObject, DispatchQueue, DispatchSource,
            _dispatch_source_type_read,
        };
        let inbox = Arc::new(Mutex::new(Notices::default()));
        let mut pump = Self { inbox: inbox.clone(), read_source: None, _sigterm_source: sigterm_source };
        let main_q = DispatchQueue::main();
        if let Some(socket) = socket.map(Arc::new) {
            let fd = socket.as_raw_fd() as usize;
            SOCKET_PUMP_CTX.with_borrow_mut(|slot| *slot = Some((socket.clone(), inbox)));
            let src = unsafe {
                DispatchSource::new(&_dispatch_source_type_read as *const _ as *mut _, fd, 0, Some(main_q))
            };
            unsafe {
                src.set_context(Arc::into_raw(socket).cast_mut().cast());
            }
            src.set_event_handler_f(on_socket_readable);
            src.set_cancel_handler_f(on_socket_cancel);
            src.activate();
            pump.read_source = Some(src);
        }
        pump
    }

    fn take(&self) -> (bool, Option<bool>) {
        let notices = std::mem::take(&mut *self.inbox.lock().unwrap());
        (notices.reload, notices.minimize)
    }
}

impl Drop for SocketPump {
    fn drop(&mut self) {
        if let Some(src) = self.read_source.take() {
            src.cancel();
        }
        SOCKET_PUMP_CTX.with_borrow_mut(|slot| {
            if let Some((socket, _)) = slot.take() {
                socket.remove_path();
            }
        });
    }
}


static HOST_EXIT: AtomicBool = AtomicBool::new(false);
static BOSS_HIDDEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn reveal() {
    window::current_instance().viewer.reveal.store(true, Ordering::Release);
    wake_ui();
}

fn in_title_chrome(x: f64, y: f64, width: f64, height: f64, content_top: f64) -> bool {
    (0.0..width).contains(&x) && (content_top..height).contains(&y)
}

#[cfg(test)]
#[test]
fn dock_drop_hits_only_the_live_chrome_not_video_or_frame_edges() {
    let hit = |x, y| in_title_chrome(x, y, 300.0, 210.0, 169.0);
    assert!(hit(50.0, 169.0) && hit(299.0, 209.0));
    assert!(!hit(50.0, 168.9) && !hit(300.0, 190.0) && !hit(0.0, 210.0));
    assert!(!hit(-0.1, 180.0) && !hit(f64::NAN, 180.0));
    assert!(!in_title_chrome(0.0, 180.0, 300.0, 210.0, 210.0));
}

pub(crate) fn reveal_dock_owner(child_pid: u32, point: Option<(f64, f64)>) -> bool {
    let Some(win) = with_ui(|ui| ui.as_ref().map(|ui| ui.window.clone())) else { return false };
    let shown = win.tabGroup().and_then(|g| g.selectedWindow()).unwrap_or_else(|| win.clone());
    if win.attachedSheet().is_some() || shown.attachedSheet().is_some() { return false; }
    if let Some((x, y)) = point {
        if !shown.isVisible() || shown.isMiniaturized() { return false; }
        let p = NSPoint::new(x, y);
        let local = shown.convertPointFromScreen(p);
        let frame = shown.frame().size;
        let content = shown.contentLayoutRect();
        if !in_title_chrome(local.x, local.y, frame.width, frame.height, content.origin.y + content.size.height) { return false; }
        // Skip only the dragged child's own front window. An unrelated occluder is never transparent.
        let at = |below| NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(p, below, shown.mtm());
        let top = at(0);
        if top != shown.windowNumber() && !(top > 0
            && crate::winlist::window_by_id(top as u64).is_some_and(|w| w.pid as u32 == child_pid)
            && at(top) == shown.windowNumber())
        { return false; }
    }
    reveal_window(&win);
    selected_tab(&win)
}

fn reveal_window(win: &NSWindow) {
    if win.isMiniaturized() { win.deminiaturize(None); }
    if let Some(group) = win.tabGroup() { group.setSelectedWindow(Some(win)); }
    show_viewer_window(win);
    #[allow(deprecated)]
    NSApplication::sharedApplication(win.mtm()).activateIgnoringOtherApps(true);
}

fn selected_tab(win: &NSWindow) -> bool {
    win.tabGroup().and_then(|group| group.selectedWindow())
        .is_none_or(|selected| std::ptr::eq(&*selected, win))
}

fn anchor_window() -> Option<Retained<NSWindow>> {
    let tabs = TABS.with_borrow(Clone::clone);
    let mut fallback = None;
    for tab in tabs {
        if tab.handle.0.is_closed() { continue; }
        let Some((window, id)) = tab.context.ui.borrow().as_ref()
            .map(|ui| (ui.window.clone(), ui.generation)) else { continue };
        if !selected_tab(&window) { continue; }
        if window.isKeyWindow() || LAST_KEY.get() == id { return Some(window); }
        fallback = Some(window);
    }
    fallback
}

// Only the session worker waits here. The AppKit thread owns every NSWindow.
pub(crate) fn open_window(
    handle: window::ViewerWindowHandle,
    state: Arc<WindowState>,
    title: String,
    client: (u32, u32),
    target: crate::tabs::OpenTarget,
) -> Result<()> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    dispatch2::DispatchQueue::main().exec_async(move || autoreleasepool(|_| {
        let mtm = MainThreadMarker::new().expect("main queue");
        let hidden = BOSS_HIDDEN.load(Ordering::Acquire);
        let anchor = if target == crate::tabs::OpenTarget::ActiveTabWindow { anchor_window() } else { None };
        let app = NSApplication::sharedApplication(mtm);
        if app.activationPolicy() != NSApplicationActivationPolicy::Regular {
            app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        }
        let tab = HostedTab {
            handle: handle.clone(),
            context: std::rc::Rc::new(UiContext {
                group: RefCell::new(GroupWindows { hidden, requested: hidden, was_full: false }),
                ..UiContext::default()
            }),
        };
        TABS.with_borrow_mut(|tabs| tabs.push(tab));
        let result = handle.with(|| make_window(state, &title, client, anchor, None, None, hidden, mtm));
        if result.is_err() {
            TABS.with_borrow_mut(|tabs| tabs.retain(|t| !Arc::ptr_eq(&t.handle.0, &handle.0)));
        }
        let _ = tx.send(result.map(|_| ()));
        wake_ui();
    }));
    rx.recv()?
}

pub(crate) fn run_viewer_host(key: std::path::PathBuf) -> Result<()> {
    let Some(mtm) = MainThreadMarker::new() else { bail!("viewer-host requires the main thread") };
    let profile = profile_id(&key);
    let viewer = ViewerSocket::open(profile)?;
    let hidden = ViewerSocket::initial_minimized(profile)?;
    BOSS_HIDDEN.store(hidden, Ordering::Release);
    // Use explicit groups so the lobby's New Window request always wins over
    // the system-wide automatic tab preference, including in full screen.
    NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
    launch_app(mtm, hidden)?;
    let socket = SocketPump::start(Some(viewer), None);
    crate::viewer_host_ipc::start(&key, || {
        HOST_EXIT.store(true, Ordering::Release);
        wake_ui();
    })?;
    pump(mtm, socket, None);
    Ok(())
}

/// Runs the standalone viewer or a detached display.
pub fn run_loop() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let (viewer, sigterm, hidden) = with_ui_mut(|slot| {
        let ui = slot.as_mut().expect("run_loop after create");
        (ui.viewer.take(), ui.sigterm.take(), ui.started_minimized)
    });
    let socket = SocketPump::start(viewer, sigterm);
    BOSS_HIDDEN.store(hidden, Ordering::Release);
    reload_hotkeys();
    pump(mtm, socket, Some(GroupWindows { requested: hidden, hidden, was_full: false }));
}

fn pump(mtm: MainThreadMarker, socket: SocketPump, mut standalone: Option<GroupWindows>) {
    let app = NSApplication::sharedApplication(mtm);
    let mut first = true;
    loop {
        let finished = autoreleasepool(|_| {
            if !std::mem::take(&mut first) {
                let until = NSDate::distantFuture();
                let mode = unsafe { NSDefaultRunLoopMode };
                if let Some(ev) = app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&until), mode, true) {
                    // AppKit swallows some Command-key releases before the responder chain.
                    if ev.r#type() == NSEventType::KeyUp && ev.modifierFlags().contains(NSEventModifierFlags::Command)
                        && let Some(win) = app.keyWindow()
                        && (ev.windowNumber() == 0 || ev.windowNumber() == win.windowNumber())
                        && let Some(view) = win.contentView().and_then(|v| v.downcast::<PictureView>().ok())
                        && view.has_keyboard_focus(&win)
                    {
                        view.keyUp(&ev);
                    } else {
                        app.sendEvent(&ev);
                    }
                }
            }
            // Disarm before draining flags so a concurrent producer can wake the next pass.
            WAKE_PENDING.swap(false, Ordering::AcqRel);
            let (reload, mut minimize) = socket.take();
            if reload { reload_hotkeys(); }
            if MINIMIZE_LOCAL.swap(false, Ordering::AcqRel) {
                minimize = Some(!BOSS_HIDDEN.load(Ordering::Acquire));
            }
            if let Some(hidden) = minimize { BOSS_HIDDEN.store(hidden, Ordering::Release); }
            if let Some(group) = standalone.as_mut() {
                poll_window(group, minimize);
                if !window::is_closed() { return false; }
                dispose_window();
                return true;
            }
            let exiting = HOST_EXIT.load(Ordering::Acquire);
            let tabs = TABS.with_borrow(Clone::clone);
            let had_windows = !tabs.is_empty();
            for tab in tabs {
                tab.handle.with(|| {
                    if exiting { close(); }
                    poll_window(&mut tab.context.group.borrow_mut(), minimize);
                    if tab.handle.0.is_closed() {
                        dispose_window();
                        TABS.with_borrow_mut(|tabs| tabs.retain(|t| !Arc::ptr_eq(&t.handle.0, &tab.handle.0)));
                    }
                });
            }
            let empty = TABS.with_borrow(|tabs| tabs.is_empty());
            if had_windows && empty {
                app.setWindowsMenu(None);
                app.setMainMenu(None);
                app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            }
            exiting && empty
        });
        if finished { break; }
    }
}

fn poll_window(group: &mut GroupWindows, minimize: Option<bool>) {
    let instance = window::current_instance();
    let Some((win, target)) = with_ui(|slot| slot.as_ref().map(|ui| (ui.window.clone(), ui.target.clone()))) else { return };
    // All AppKit calls below may synchronously invoke delegates. No UI borrow
    // may span them, including while disposing of an old retained object.
    if instance.is_closed() {
        return;
    }
    if instance.viewer.close_req.swap(false, Ordering::SeqCst) {
        win.close();
        return;
    }
    if instance.viewer.reveal.swap(false, Ordering::AcqRel) { reveal_window(&win); }
    if let Some(tab) = &instance.tab {
        let selected = selected_tab(&win);
        let changed = instance.set_visible(selected);
        if !selected {
            if changed { clear_current_picture(); }
            if instance.viewer.chrome_dirty.swap(false, Ordering::AcqRel) || changed {
                update_display_tabs(&win, &target, true);
            }
            if let Some(on) = minimize { group.requested = on; }
            tab.release();
            return;
        }
        if changed { refresh_chrome(); }
        if win.isKeyWindow() { tab.activate(); } else { tab.activate_if_unowned(); }
        // A tab can join a full-screen group after AppKit sent the transition.
        let full = win.styleMask().contains(NSWindowStyleMask::FullScreen);
        if !instance.viewer.transition.load(Ordering::Acquire)
            && instance.viewer.fullscreen.swap(full, Ordering::AcqRel) != full
        {
            refresh_chrome();
        }
    }
    let q = crate::quality::current();
    let mac = q.host_mac_state();
    let generation = instance.cursors.lock().unwrap().as_ref().map_or(0, |c| c.generation);
    let work = with_ui_mut(|slot| {
        let ui = slot.as_mut()?;
        let changed = ui.menus_mac != mac;
        ui.menus_mac = mac;
        let cursor = instance.viewer.cursor_dirty.swap(false, Ordering::AcqRel) || generation != ui.cursor_gen;
        ui.cursor_gen = generation;
        Some((ui.view.clone(), ui.hud.clone(), changed, cursor))
    });
    let Some((view, hud, menus_changed, cursor_changed)) = work else { return };
    group.update(&win, &target, minimize);
    if instance.viewer.game_mouse_stop_req.swap(false, Ordering::AcqRel) {
        leave_game_mouse(false);
    }
    if instance.viewer.game_mouse_dirty.swap(false, Ordering::AcqRel) {
        while let Some(want) = window::game_mouse::take_remote_hint() {
            handle_game_mouse_hint(want);
        }
    }
    if instance.viewer.lock_keys_dirty.swap(false, Ordering::AcqRel) && win.isKeyWindow() && input_active() {
        window::sync_lock_keys_mask(local_caps_lock());
    }
    maybe_prompt_no_display(&win, &target);
    if let Some(cmd) = window::take_unlock_dialog_cmd() {
        match cmd {
            window::UnlockDialogCmd::Open { error } if !group.requested => {
                open_unlock_sheet(&win, &target, error);
            }
            window::UnlockDialogCmd::Open { .. } => {}
            window::UnlockDialogCmd::Close => {
                if let Some(sheet) = target.ivars().unlock_sheet.take() {
                    win.endSheet(&sheet);
                }
                window::set_unlock_dialog_active(false);
            }
        }
    }
    if !instance.viewer.transition.load(Ordering::Acquire) && instance.viewer.fullscreen_req.swap(false, Ordering::SeqCst)
        && !win.isMiniaturized() && !group.requested
    {
        win.toggleFullScreen(None);
    }
    if instance.viewer.chrome_dirty.swap(false, Ordering::AcqRel) {
        update_chrome(&win, &view, &hud, &target);
    }
    if menus_changed {
        let menus = target.ivars().sessions.borrow().clone();
        for menu in menus {
            menu.show(mac, window::input() && q.show_swap_ctrl_cmd());
        }
    }
    if instance.viewer.host_cursor_dirty.swap(false, Ordering::AcqRel) || cursor_changed {
        view.update_host_cursor();
    }
    if cursor_changed {
        let next = if win.isKeyWindow() && !instance.viewer.transition.load(Ordering::Acquire) {
            build_cursor(&view).or_else(|| Some(NSCursor::arrowCursor()))
        } else {
            None
        };
        let old = with_ui_mut(|slot| slot.as_mut().and_then(|ui| std::mem::replace(&mut ui.cursor, next)));
        drop(old);
        win.invalidateCursorRectsForView(&view);
    }
}

fn dispose_window() {
    leave_game_mouse(false);
    crate::audio::config::set_boss_muted(false);
    // Invalidate the generation and abandon queued receipts before AppKit
    // releases its objects. A late dispatch block sees an empty generation.
    let mut old = std::mem::take(&mut *window::current_instance().viewer.frames.lock().unwrap());
    ui_ctx().committed_size.set(None);
    drop(old.pending.take());
    let released = with_ui_mut(Option::take);
    drop(released);
    drop(old);
}
