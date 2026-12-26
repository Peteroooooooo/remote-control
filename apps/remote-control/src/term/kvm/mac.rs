use super::*;
use crate::macsys::{CFRelease, CFStringRef, CGPoint};
use objc2_core_graphics::{CGAssociateMouseAndMouseCursorPosition, CGDisplayHideCursor, CGDisplayShowCursor, CGError};
use std::ffi::c_void;
type Ref = *mut c_void;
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
    fn CGEventGetLocation(event: Ref) -> CGPoint;
    fn CGWarpMouseCursorPosition(point: CGPoint) -> i32;
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventGetFlags(event: Ref) -> u64;
    fn CGEventTapEnable(tap: Ref, enable: bool);
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: CFStringRef;
    fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: Ref, order: isize) -> Ref;
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(loop_ref: Ref, source: Ref, mode: CFStringRef);
    fn CFRunLoopRemoveSource(loop_ref: Ref, source: Ref, mode: CFStringRef);
    fn CFRunLoopRun();
    fn CFRunLoopStop(run: Ref);
    fn CFRunLoopWakeUp(run: Ref);
    fn CFRunLoopPerformBlock(run: Ref, mode: CFStringRef, block: &block2::DynBlock<dyn Fn()>);
}
#[derive(Default)]
pub(super) struct Wake(std::sync::Mutex<Option<usize>>);

impl Wake {
    pub(super) fn stop(&self) {
        // The lock keeps the tap thread and its run loop alive. Queue the
        // stop so a request just before CFRunLoopRun is not lost.
        let slot = self.0.lock().unwrap();
        if let Some(run) = *slot {
            unsafe {
                let stop = block2::RcBlock::new(|| CFRunLoopStop(CFRunLoopGetCurrent()));
                CFRunLoopPerformBlock(run as Ref, kCFRunLoopDefaultMode, &stop);
                CFRunLoopWakeUp(run as Ref);
            }
        }
    }
}

pub(super) fn bounds() -> crate::macsys::Rect {
    let mut rect = crate::macsys::display_bounds(unsafe { crate::macsys::CGMainDisplayID() });
    for id in crate::macsys::active_displays() {
        let display = crate::macsys::display_bounds(id);
        rect.left = rect.left.min(display.left);
        rect.top = rect.top.min(display.top);
        rect.right = rect.right.max(display.right);
        rect.bottom = rect.bottom.max(display.bottom);
    }
    rect
}
pub(super) fn injector() -> crate::inject::Injector {
    crate::inject::Injector::new(bounds())
}

pub(super) struct CursorGuard {
    display: u32,
    detached: bool,
    hidden: bool,
}

impl CursorGuard {
    pub(super) fn enter() -> Self {
        crate::inject::allow_background_cursor();
        let display = unsafe { crate::macsys::CGMainDisplayID() };
        Self {
            display,
            detached: CGAssociateMouseAndMouseCursorPosition(false) == CGError::Success,
            hidden: CGDisplayHideCursor(display) == CGError::Success,
        }
    }

    pub(super) fn restore(self, position: Option<(i32, i32)>) {
        // With the mouse detached the pointer is still at its original position.
        if let Some((x, y)) = position {
            unsafe {
                CGWarpMouseCursorPosition(CGPoint {
                    x: x.into(),
                    y: y.into(),
                })
            };
        }
    }
}

impl Drop for CursorGuard {
    fn drop(&mut self) {
        if self.detached {
            CGAssociateMouseAndMouseCursorPosition(true);
        }
        if self.hidden {
            CGDisplayShowCursor(self.display);
        }
    }
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

pub(super) fn secure_input() -> bool {
    unsafe { IsSecureEventInputEnabled() != 0 }
}

const TAP_DISABLED_BY_TIMEOUT: u32 = 0xffff_fffe;
const TAP_DISABLED_BY_USER: u32 = 0xffff_ffff;
const MAX_TAP_RETRIES: u8 = 5;

#[derive(Debug, PartialEq, Eq)]
enum TapAction {
    Input,
    Reenable,
    Stop,
}

fn tap_action(kind: u32, timeouts: &mut u8) -> TapAction {
    match kind {
        TAP_DISABLED_BY_TIMEOUT => {
            *timeouts = timeouts.saturating_add(1);
            if *timeouts <= MAX_TAP_RETRIES {
                TapAction::Reenable
            } else {
                TapAction::Stop
            }
        }
        TAP_DISABLED_BY_USER => TapAction::Stop,
        _ => {
            *timeouts = 0;
            TapAction::Input
        }
    }
}

fn wheel(c: &mut Capture, vertical: i64, horizontal: i64, pixels: bool) -> bool {
    if !c.remote {
        return false;
    }
    // Quartz axis 2 is positive left. The wire uses positive right.
    for (value, horizontal) in [(vertical, false), (horizontal, true)] {
        if value != 0 {
            // Preserve sub-line trackpad movement (roughly ten points per line).
            let unit = if pixels { 12 } else { 120 };
            let delta = value.saturating_mul(if horizontal { -unit } else { unit });
            c.forward(Msg::Wheel {
                delta: delta.clamp(i16::MIN.into(), i16::MAX.into()) as i16,
                horizontal,
            });
        }
    }
    // Consume trackpad phase events even when there is no whole-line delta.
    true
}

// mac_to_scan inverts the Mac injector (PC Ctrl -> Command, Win -> Control).
// Hotkeys always use the physical modifiers, regardless of the wire mapping.
fn physical_scan(scan: u16) -> u16 {
    match scan {
        0x1d => 0xe05b,
        0xe01d => 0xe05c,
        0xe05b => 0x1d,
        0xe05c => 0xe01d,
        other => other,
    }
}

struct TapState<'a> {
    capture: &'a mut Capture,
    tap: Ref,
    timeouts: u8,
    smart: Option<crate::rcy::SmartMacMapper>,
    physical: bool,
}

impl TapState<'_> {
    fn key(&mut self, scan: u16, down: bool) -> bool {
        let c = &mut self.capture;
        let physical = physical_scan(scan);
        if c.shortcut(physical, down) {
            return true;
        }
        if !c.remote {
            return false;
        }
        if let Some(keys) = &mut self.smart {
            keys.key(physical, down, |scan, down| { c.forward(Msg::Key { scan, down }); });
        } else {
            c.forward(Msg::Key { scan: if self.physical { physical } else { scan }, down });
        }
        true
    }
}

// Some virtual keyboards publish only the device-independent flags.
// Prefer side-specific flags whenever either key of this pair supplies one.
fn modifier_down(key: u16, flags: u64, held: u8) -> Option<bool> {
    let bit = crate::macviewer::modifier_bit(key)?;
    let (pair, generic, mask) = match key {
        0x3b | 0x3e => (0x2001, 1 << 18, CTRL),
        0x38 | 0x3c => (0x0006, 1 << 17, SHIFT),
        0x37 | 0x36 => (0x0018, 1 << 20, META),
        0x3a | 0x3d => (0x0060, 1 << 19, ALT),
        _ => return None,
    };
    if flags & pair != 0 {
        return Some(flags & bit != 0);
    }
    if flags & generic == 0 {
        return Some(false);
    }
    // Both sides down, generic flag still set: this side is being released.
    Some(held & mask != mask)
}

fn global_position(p: CGPoint) -> (i32, i32) {
    (p.x.floor() as i32, p.y.floor() as i32)
}

fn unmapped(remote: bool, ev: Ref) -> Ref {
    if remote { std::ptr::null_mut() } else { ev }
}

fn local_buttons() -> u32 {
    use objc2_core_graphics::{CGEventSource, CGEventSourceStateID, CGMouseButton};
    let mut buttons = 0;
    for button in 0..5 {
        if CGEventSource::button_state(CGEventSourceStateID::CombinedSessionState, CGMouseButton(button)) {
            buttons |= 1 << button;
        }
    }
    buttons
}

unsafe extern "C" fn event(_: Ref, kind: u32, ev: Ref, info: Ref) -> Ref {
    let state = unsafe { &mut *info.cast::<TapState<'_>>() };
    let c = &mut state.capture;
    if !c.enabled.load(Ordering::Acquire) {
        return ev;
    }
    // Disabled notifications need not carry a valid CGEvent.
    match tap_action(kind, &mut state.timeouts) {
        TapAction::Reenable => {
            unsafe { CGEventTapEnable(state.tap, true) };
            if !c.remote { c.local_buttons = local_buttons(); }
            return ev;
        }
        TapAction::Stop => {
            c.enabled.store(false, Ordering::Release);
            unsafe { CFRunLoopStop(CFRunLoopGetCurrent()) };
            return ev;
        }
        TapAction::Input => {}
    }
    let field = |n| unsafe { CGEventGetIntegerValueField(ev, n) };
    if field(41) == i64::from(std::process::id()) {
        return ev;
    }
    if let Some(keys) = &mut state.smart {
        if !c.remote {
            *keys = Default::default();
        } else if matches!(kind, 1 | 3 | 22 | 25) {
            keys.command_as_win(|scan, down| { c.forward(Msg::Key { scan, down }); });
        }
    }
    let handled = match kind {
        // The tap may have started after the button-down, or missed it
        // during a timeout. Never divert an in-progress local drag.
        6 | 7 | 27 if !c.remote => false,
        5..=7 | 27 => {
            let (x, y) = global_position(unsafe { CGEventGetLocation(ev) });
            c.motion(x, y, field(4) as i32, field(5) as i32)
        }
        1..=4 | 25 | 26 => c.event(Msg::MouseButton {
            button: field(3) as u8,
            down: kind % 2 == 1,
        }),
        22 if field(88) != 0 => wheel(c, field(96), field(97), true),
        22 => wheel(c, field(11), field(12), false),
        10..=12 => {
            let key = field(9) as u16;
            let Some(scan) = crate::macviewer::mac_to_scan(key) else {
                return unmapped(c.remote, ev);
            };
            if kind == 12 && key == 0x39 {
                // Caps Lock reports one flags-changed event per toggle.
                if state.key(scan, true) {
                    state.key(scan, false);
                    return std::ptr::null_mut();
                }
                return ev;
            }
            let down = if kind == 12 {
                let Some(down) = modifier_down(key, unsafe { CGEventGetFlags(ev) }, c.hotkeys.held) else {
                    return unmapped(c.remote, ev);
                };
                down
            } else {
                kind == 10
            };
            state.key(scan, down)
        }
        _ => false,
    };
    if handled { std::ptr::null_mut() } else { ev }
}

pub(super) fn capture(c: &mut Capture, wake: &Wake, keys: KeyMode) -> Result<()> {
    // Initialize the key lookup table before the event tap can call us.
    let _ = crate::macviewer::mac_to_scan(0);
    let display = bounds();
    c.origin = (display.left, display.top);
    c.width = display.width().max(2);
    c.height = display.height().max(2);
    let enabled = c.enabled.clone();
    let mut state = TapState {
        capture: c,
        tap: std::ptr::null_mut(),
        timeouts: 0,
        smart: (keys == KeyMode::Smart).then(Default::default),
        physical: keys == KeyMode::Physical,
    };
    let mask = [1, 2, 3, 4, 5, 6, 7, 10, 11, 12, 22, 25, 26, 27]
        .into_iter()
        .fold(0u64, |m, n| m | (1u64 << n));
    unsafe {
        // Only this thread runs the source, and it is removed before state drops.
        let tap = CGEventTapCreate(1, 0, 0, mask, event, (&raw mut state).cast());
        ensure!(!tap.is_null(), "{}", crate::i18n::tr(
            "请授予辅助功能和输入监控权限", "Grant Accessibility and Input Monitoring permissions",
        ));
        state.tap = tap;
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
        if source.is_null() {
            CFRelease(tap);
            bail!("cannot attach event tap");
        }
        let run = CFRunLoopGetCurrent();
        CFRunLoopAddSource(run, source, kCFRunLoopDefaultMode);
        CGEventTapEnable(tap, true);
        state.capture.local_buttons = local_buttons();
        *wake.0.lock().unwrap() = Some(run as usize);
        if enabled.load(Ordering::Acquire) {
            CFRunLoopRun();
        }
        *wake.0.lock().unwrap() = None;
        CGEventTapEnable(tap, false);
        CFRunLoopRemoveSource(run, source, kCFRunLoopDefaultMode);
        CFRelease(source);
        CFRelease(tap);
        ensure!(state.timeouts <= MAX_TAP_RETRIES, "KVM event tap repeatedly timed out");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_negative_coordinates_can_reach_left_and_top_edges() {
        assert_eq!(global_position(CGPoint { x: -1919.9, y: -1079.1 }), (-1920, -1080));
        assert_eq!(global_position(CGPoint { x: -0.2, y: 10.8 }), (-1, 10));
    }

    #[test]
    fn generic_keyboard_flags_and_unmapped_keys_respect_handoff() {
        for (key, flag) in [(0x3b, 18), (0x3c, 17), (0x36, 20), (0x3d, 19)] {
            assert_eq!(modifier_down(key, 1 << flag, 0), Some(true));
            assert_eq!(modifier_down(key, 0, 0), Some(false));
        }
        assert_eq!(modifier_down(0x38, 0x0004 | (1 << 17), SHIFT), Some(false));
        assert_eq!(modifier_down(0x3c, 1 << 17, SHIFT), Some(false));
        let ev = std::ptr::dangling_mut::<c_void>();
        assert!(unmapped(true, ev).is_null());
        assert_eq!(unmapped(false, ev), ev);
    }

    #[test]
    fn event_tap_only_stops_after_six_consecutive_timeouts() {
        let mut count = 0;
        for _ in 0..5 {
            assert_eq!(tap_action(TAP_DISABLED_BY_TIMEOUT, &mut count), TapAction::Reenable);
        }
        assert_eq!(tap_action(5, &mut count), TapAction::Input);
        for _ in 0..5 {
            assert_eq!(tap_action(TAP_DISABLED_BY_TIMEOUT, &mut count), TapAction::Reenable);
        }
        assert_eq!(tap_action(TAP_DISABLED_BY_TIMEOUT, &mut count), TapAction::Stop);
        assert_eq!(tap_action(TAP_DISABLED_BY_USER, &mut 0), TapAction::Stop);
    }

    fn remote_input(smart: bool, send: impl FnOnce(&mut TapState<'_>)) -> Vec<Msg> {
        let (tx, mut rx) = input_channel();
        let (handoff, _requests) = mpsc::channel(2);
        let mut capture = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Right);
        capture.remote = true;
        send(&mut TapState {
            capture: &mut capture,
            tap: std::ptr::null_mut(),
            timeouts: 0,
            smart: smart.then(Default::default),
            physical: false,
        });
        std::iter::from_fn(|| rx.rx.try_recv().ok().map(|control| control.msg)).collect()
    }

    #[test]
    fn diagonal_scroll_sends_both_axes_and_reverses_only_horizontal() {
        let messages = remote_input(false, |state| {
            assert!(wheel(state.capture, 0, 0, false));
            assert!(wheel(state.capture, 1, 0, true));
            assert!(wheel(state.capture, 2, -1, false));
            assert!(wheel(state.capture, 0, i64::MAX, false));
        });
        assert_eq!(
            messages,
            [
                Msg::Wheel { delta: 12, horizontal: false },
                Msg::Wheel {
                    delta: 240,
                    horizontal: false
                },
                Msg::Wheel {
                    delta: 120,
                    horizontal: true
                },
                Msg::Wheel {
                    delta: i16::MIN,
                    horizontal: true
                },
            ]
        );
    }

    fn key(scan: u16, down: bool) -> Msg {
        Msg::Key { scan, down }
    }

    #[test]
    fn smart_command_matches_the_viewer_for_shortcuts_and_unlisted_keys() {
        let messages = remote_input(true, |state| {
            assert!(state.key(0x1d, true)); // Command
            for scan in [0x2e, 0x2f, 0x10] {
                // C, V, Q
                assert!(state.key(scan, true));
                assert!(state.key(scan, false));
            }
            assert!(state.key(0x1d, false));
        });
        assert_eq!(
            messages,
            [
                key(0x1d, true),
                key(0x2e, true),
                key(0x2e, false),
                key(0x1d, false),
                key(0x1d, true),
                key(0x2f, true),
                key(0x2f, false),
                key(0x1d, false),
                key(0xe05b, true),
                key(0x10, true),
                key(0x10, false),
                key(0xe05b, false),
            ]
        );
    }

    #[test]
    fn physical_control_and_unmapped_command_keep_their_own_key_pairs() {
        for (smart, input, expected) in [(true, 0xe05c, 0x1d), (true, 0xe01d, 0xe05b), (false, 0x1d, 0x1d)] {
            let messages = remote_input(smart, |state| {
                assert!(state.key(input, true));
                assert!(state.key(input, false));
            });
            assert_eq!(messages, [key(expected, true), key(expected, false)]);
        }
    }

    #[test]
    fn command_release_without_a_press_never_opens_the_start_menu() {
        let messages = remote_input(true, |state| {
            assert!(state.key(0x1d, false));
        });
        assert!(messages.is_empty());
    }

    #[test]
    fn mac_toggle_requires_physical_control_even_with_smart_keys() {
        for smart in [false, true] {
            for (modifier, exits) in [(0x1d, false), (0xe05b, true)] {
                let messages = remote_input(smart, |state| {
                    for scan in [modifier, 0x38, 0x2a, 0x25] {
                        assert!(state.key(scan, true));
                    }
                    assert_eq!(state.capture.remote, !exits);
                });
                assert_eq!(messages.contains(&Msg::ReleaseAll), exits);
                assert_eq!(messages.contains(&key(0x25, true)), !exits);
            }
        }
    }
}
