//! System shortcuts have to be intercepted before AppKit sees them. Keep
//! the tap on the picture's main run loop and leave all other events alone.
use super::*;
use crate::macsys::{CFRelease, CFStringRef};
use std::ptr::null_mut;

type Ref = *mut c_void;
const DOWN: u32 = 10;
const UP: u32 = 11;
const COMMAND: u64 = 0x10_0000;
const CONTROL: u64 = 0x4_0000;
const OPTION: u64 = 0x8_0000;
const KEYCODE: u32 = 9;
const SOURCE_USER_DATA: u32 = 42;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(
        location: u32,
        place: u32,
        options: u32,
        mask: u64,
        callback: unsafe extern "C" fn(Ref, u32, Ref, Ref) -> Ref,
        info: Ref,
    ) -> Ref;
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventGetFlags(event: Ref) -> u64;
    fn CGEventTapEnable(tap: Ref, enable: bool);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: CFStringRef;
    fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: Ref, order: isize) -> Ref;
    fn CFMachPortInvalidate(port: Ref);
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(run: Ref, source: Ref, mode: CFStringRef);
    fn CFRunLoopRemoveSource(run: Ref, source: Ref, mode: CFStringRef);
}

thread_local! {
    static HELD: Cell<u8> = const { Cell::new(0) };
    static COMMAND_SIDES: Cell<u64> = const { Cell::new(0) };
    static DISABLED: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn reset() {
    HELD.set(0);
    COMMAND_SIDES.set(0);
}

// Quartz may deliver a fast ⌘Tab before AppKit drains flagsChanged.
// Reconcile both sources so a captured Tab cannot arrive as a bare key.
fn command_sides(flags: u64, changed: Option<u16>, held: u64) -> u64 {
    let sides = flags & 0x18;
    if sides != 0 || flags & COMMAND == 0 {
        return sides;
    }
    // Virtual keyboards sometimes supply only the generic Command flag.
    match changed.and_then(modifier_bit) {
        Some(bit) if held == 0x18 => held & !bit,
        Some(bit) => held | bit,
        None if held == 0 => 0x08,
        None => held,
    }
}

pub(super) fn sync_command(flags: u64, changed: Option<u16>) {
    let before = COMMAND_SIDES.get();
    let after = command_sides(flags, changed, before);
    COMMAND_SIDES.set(after);
    for (bit, key) in [(0x08, 0x37), (0x10, 0x36)] {
        if (before ^ after) & bit != 0
            && let Some(scan) = key_scan(key)
        {
            send_scan(scan, after & bit != 0);
        }
    }
}

// Keep the release paired with the original press even if ⌘ was released first.
fn route(held: &mut u8, key: u16, flags: u64, down: bool) -> bool {
    let bit = match key {
        0x30 => 1, // Tab
        0x31 => 2, // Space
        _ => return false,
    };
    if down {
        if flags & (COMMAND | CONTROL | OPTION) != COMMAND && *held & bit == 0 {
            return false;
        }
        *held |= bit;
    } else {
        if *held & bit == 0 {
            return false;
        }
        *held &= !bit;
    }
    true
}

fn enabled() -> bool {
    CAPTURE_SYSTEM_KEYS.load(Ordering::Acquire)
        && input_active()
        && !TRANSITION.load(Ordering::Acquire)
        && !MINIATURIZED.load(Ordering::Acquire)
        && !CLOSED.load(Ordering::Acquire)
        && !window::is_closed()
}

pub(super) fn focused(win: &NSWindow, view: &PictureView) -> bool {
    let picture: &NSResponder = view;
    win.isKeyWindow()
        && NSApplication::sharedApplication(win.mtm()).isActive()
        && win.firstResponder().is_some_and(|r| std::ptr::eq(&*r, picture))
}

unsafe extern "C" fn event(_proxy: Ref, kind: u32, event: Ref, _info: Ref) -> Ref {
    if !matches!(kind, DOWN | UP) {
        // A disabled tap may have lost a key-up. Release on the UI loop
        // and wait for the next explicit toggle or focus change to retry.
        DISABLED.set(true);
        return event;
    }
    if event.is_null() || !enabled() {
        return event;
    }
    let key = unsafe { CGEventGetIntegerValueField(event, KEYCODE) } as u16;
    if !matches!(key, 0x30 | 0x31)
        || unsafe { CGEventGetIntegerValueField(event, SOURCE_USER_DATA) } == crate::privacy::INJECTED_MARK
    {
        return event;
    }
    let ui = UI.with(|u| u.try_borrow().ok().and_then(|s| s.as_ref().map(|u| (u.window.clone(), u.view.clone()))));
    let Some((win, view)) = ui else { return event };
    if !focused(&win, &view) {
        return event;
    }
    let down = kind == DOWN;
    let flags = unsafe { CGEventGetFlags(event) };
    let mut held = HELD.get();
    if !route(&mut held, key, flags, down) {
        return event;
    }
    let Some(scan) = key_scan(key) else { return event };
    HELD.set(held);
    if down && flags & COMMAND != 0 {
        sync_command(flags, None);
    }
    send_scan(scan, down);
    null_mut()
}

struct Tap {
    port: Ref,
    source: Ref,
}

impl Tap {
    fn open() -> Option<Self> {
        if !crate::macsys::can_post_events() || !unsafe { crate::macsys::CGPreflightListenEventAccess() } {
            return None;
        }
        unsafe {
            let port = CGEventTapCreate(1, 0, 0, (1 << DOWN) | (1 << UP), event, null_mut());
            if port.is_null() {
                return None;
            }
            let source = CFMachPortCreateRunLoopSource(null_mut(), port, 0);
            if source.is_null() {
                CFMachPortInvalidate(port);
                CFRelease(port);
                return None;
            }
            CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
            CGEventTapEnable(port, true);
            Some(Self { port, source })
        }
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        unsafe {
            CGEventTapEnable(self.port, false);
            CFRunLoopRemoveSource(CFRunLoopGetCurrent(), self.source, kCFRunLoopDefaultMode);
            CFMachPortInvalidate(self.port);
            CFRelease(self.source);
            CFRelease(self.port);
        }
        reset();
    }
}

#[derive(Default)]
pub(super) struct Capture {
    active: bool,
    warned: bool,
    tap: Option<Tap>,
}

impl Capture {
    pub(super) fn update(&mut self, win: &NSWindow, view: &PictureView) {
        let active = enabled() && focused(win, view);
        if DISABLED.replace(false) {
            self.tap = None;
            release_all();
            status_notice(
                tr("系统键捕获已暂停，请重新聚焦窗口", "System key capture paused. Refocus the window.").into(),
            );
        }
        if active == self.active {
            return;
        }
        self.active = active;
        if !active {
            // Focus may move to an AppKit control without resigning the window.
            if HELD.get() != 0 || COMMAND_SIDES.get() != 0 {
                release_all();
            }
            self.tap = None;
            if !CAPTURE_SYSTEM_KEYS.load(Ordering::Acquire) {
                self.warned = false;
            }
            return;
        }
        self.tap = Tap::open();
        if self.tap.is_none() && !self.warned {
            status_notice(
                tr(
                    "系统快捷键留在本机，请检查辅助功能与输入监控权限",
                    "System shortcuts stay local. Check Accessibility and Input Monitoring.",
                )
                .into(),
            );
        }
        self.warned = self.tap.is_none();
    }
}

#[test]
fn system_shortcuts_consume_only_matching_chords_and_their_releases() {
    let mut held = 0;
    assert!(!route(&mut held, 0x30, 0, true));
    assert!(!route(&mut held, 0x31, CONTROL | COMMAND, true));
    assert!(!route(&mut held, 0x35, CONTROL | COMMAND, true));
    assert!(!route(&mut held, 0x08, COMMAND, true));
    assert!(route(&mut held, 0x30, COMMAND, true));
    assert!(route(&mut held, 0x31, COMMAND, true));
    assert!(route(&mut held, 0x30, 0, false));
    assert!(!route(&mut held, 0x30, 0, false));
    assert!(route(&mut held, 0x31, 0, false));
    assert_eq!(held, 0);
}

#[test]
fn tap_and_appkit_share_a_single_command_press() {
    let held = command_sides(COMMAND | 0x10, None, 0);
    assert_eq!(held, 0x10);
    assert_eq!(command_sides(COMMAND | 0x10, Some(0x36), held), held);
    assert_eq!(command_sides(0, Some(0x36), held), 0);
    assert_eq!(command_sides(COMMAND, Some(0x37), 0), 0x08);
    assert_eq!(command_sides(COMMAND, None, 0x08), 0x08);
    assert_eq!(command_sides(COMMAND, Some(0x37), 0x18), 0x10);
}
