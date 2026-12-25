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
    fn CFRunLoopRunInMode(mode: CFStringRef, seconds: f64, once: bool) -> i32;
}
fn bounds() -> crate::macsys::Rect {
    crate::macsys::display_bounds(unsafe { crate::macsys::CGMainDisplayID() })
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

fn wheel(c: &mut Capture, vertical: i64, horizontal: i64) -> bool {
    if !c.remote {
        return false;
    }
    // Quartz axis 2 is positive left. The wire uses positive right.
    for (value, horizontal) in [(vertical, false), (horizontal, true)] {
        if value != 0 {
            let delta = value.saturating_mul(if horizontal { -120 } else { 120 });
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

fn command_shortcut(scan: u16) -> bool {
    matches!(
        scan,
        0x1e | 0x2e | 0x2f | 0x2d | 0x2c | 0x15 // A C V X Z Y
        | 0x1f | 0x21 | 0x31 | 0x18 | 0x19     // S F N O P
        | 0x14 | 0x11 | 0x26 | 0x13 // T W L R
    )
}

#[derive(Default)]
struct SmartKeys {
    // Delay Command until we know the chord. Never press Win before Ctrl+C.
    command: Option<u16>,
    sent_command: Option<u16>,
}

impl SmartKeys {
    fn resolve_command(&mut self, c: &mut Capture, shortcut: bool) {
        let Some(command) = self.command else { return };
        let held = c.hotkeys.held & !c.hotkeys.released;
        let scan = if shortcut && held & (CTRL | ALT) == 0 {
            0xe01d // right Ctrl, distinct from physical Control
        } else {
            command
        };
        if self.sent_command != Some(scan) {
            if let Some(previous) = self.sent_command.replace(scan) {
                c.forward(Msg::Key {
                    scan: previous,
                    down: false,
                });
            }
            c.forward(Msg::Key { scan, down: true });
        }
    }

    fn key(&mut self, c: &mut Capture, scan: u16, down: bool) {
        let held = c.hotkeys.held & !c.hotkeys.released;
        match scan {
            0xe05b | 0xe05c => {
                if down {
                    self.command.get_or_insert(scan);
                } else if held & META == 0
                    && let Some(command) = self.command.take()
                {
                    let sent = self.sent_command.take().unwrap_or_else(|| {
                        // A tap of Command alone is a Windows key tap.
                        c.forward(Msg::Key {
                            scan: command,
                            down: true,
                        });
                        command
                    });
                    c.forward(Msg::Key {
                        scan: sent,
                        down: false,
                    });
                }
            }
            0x1d | 0xe01d => {
                // Both physical Control keys share the left Ctrl slot.
                if (down && held & CTRL != CTRL) || (!down && held & CTRL == 0) {
                    c.forward(Msg::Key { scan: 0x1d, down });
                }
            }
            _ => {
                if down && !MODIFIERS.contains(&scan) {
                    self.resolve_command(c, command_shortcut(scan));
                }
                c.forward(Msg::Key { scan, down });
            }
        }
    }
}

struct TapState<'a> {
    capture: &'a mut Capture,
    tap: Ref,
    timeouts: u8,
    smart: Option<SmartKeys>,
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
            keys.key(c, physical, down);
        } else {
            c.forward(Msg::Key { scan, down });
        }
        true
    }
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
            return ev;
        }
        TapAction::Stop => {
            c.enabled.store(false, Ordering::Release);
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
            *keys = SmartKeys::default();
        } else if matches!(kind, 1 | 3 | 22 | 25) {
            keys.resolve_command(c, false);
        }
    }
    let handled = match kind {
        5..=7 | 27 => {
            let p = unsafe { CGEventGetLocation(ev) };
            c.motion(p.x as i32, p.y as i32, field(4) as i32, field(5) as i32)
        }
        1..=4 | 25 | 26 => c.event(Msg::MouseButton {
            button: field(3) as u8,
            down: kind % 2 == 1,
        }),
        22 => wheel(c, field(11), field(12)),
        10..=12 => {
            let key = field(9) as u16;
            let Some(scan) = crate::macviewer::mac_to_scan(key) else {
                return ev;
            };
            let down = if kind == 12 {
                let Some(bit) = crate::macviewer::modifier_bit(key) else {
                    return ev;
                };
                unsafe { CGEventGetFlags(ev) & bit != 0 }
            } else {
                kind == 10
            };
            state.key(scan, down)
        }
        _ => false,
    };
    if handled { std::ptr::null_mut() } else { ev }
}

pub(super) fn capture(c: &mut Capture, smart_mac_keys: bool) -> Result<()> {
    // Initialize the key lookup table before the event tap can call us.
    let _ = crate::macviewer::mac_to_scan(0);
    let display = bounds();
    c.width = display.width().max(2);
    c.height = display.height().max(2);
    let enabled = c.enabled.clone();
    let mut state = TapState {
        capture: c,
        tap: std::ptr::null_mut(),
        timeouts: 0,
        smart: smart_mac_keys.then(SmartKeys::default),
    };
    let mask = [1, 2, 3, 4, 5, 6, 7, 10, 11, 12, 22, 25, 26, 27]
        .into_iter()
        .fold(0u64, |m, n| m | (1u64 << n));
    unsafe {
        // Only this thread runs the source, and it is removed before state drops.
        let tap = CGEventTapCreate(1, 0, 0, mask, event, (&raw mut state).cast());
        ensure!(!tap.is_null(), "grant Accessibility and Input Monitoring permissions");
        state.tap = tap;
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
        if source.is_null() {
            CFRelease(tap);
            bail!("cannot attach event tap");
        }
        let run = CFRunLoopGetCurrent();
        CFRunLoopAddSource(run, source, kCFRunLoopDefaultMode);
        CGEventTapEnable(tap, true);
        while enabled.load(Ordering::Acquire) {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, false);
        }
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
            smart: smart.then(SmartKeys::default),
        });
        std::iter::from_fn(|| rx.rx.try_recv().ok().map(|control| control.msg)).collect()
    }

    #[test]
    fn diagonal_scroll_sends_both_axes_and_reverses_only_horizontal() {
        let messages = remote_input(false, |state| {
            assert!(wheel(state.capture, 0, 0));
            assert!(wheel(state.capture, 2, -1));
            assert!(wheel(state.capture, 0, i64::MAX));
        });
        assert_eq!(
            messages,
            [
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
    fn smart_command_uses_right_ctrl_only_for_whitelisted_shortcuts() {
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
                key(0xe01d, true),
                key(0x2e, true),
                key(0x2e, false),
                key(0x2f, true),
                key(0x2f, false),
                key(0xe01d, false),
                key(0xe05b, true),
                key(0x10, true),
                key(0x10, false),
                key(0xe05b, false),
            ]
        );
    }

    #[test]
    fn physical_control_and_unmapped_command_keep_their_own_key_pairs() {
        for (smart, input, expected) in [(true, 0xe05c, 0x1d), (true, 0xe01d, 0xe05c), (false, 0x1d, 0x1d)] {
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
