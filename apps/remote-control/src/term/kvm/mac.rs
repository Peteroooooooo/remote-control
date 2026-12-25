use super::*;
use crate::macsys::{CFRelease, CFStringRef, CGPoint};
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
pub(super) fn warp(x: i32, y: i32) {
    unsafe {
        CGWarpMouseCursorPosition(CGPoint {
            x: x.into(),
            y: y.into(),
        });
    }
}

unsafe extern "C" fn event(_: Ref, kind: u32, ev: Ref, info: Ref) -> Ref {
    let c = unsafe { &mut *(info as *mut Capture) };
    if kind >= 0xffff_fffe {
        c.enabled.store(false, Ordering::Release);
        return ev;
    }
    let field = |n| unsafe { CGEventGetIntegerValueField(ev, n) };
    if !c.enabled.load(Ordering::Acquire) || field(41) == i64::from(std::process::id()) {
        return ev;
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
        22 => c.event(Msg::Wheel {
            delta: (field(11) as i16).saturating_mul(120),
            horizontal: false,
        }),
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
            c.event(Msg::Key { scan, down })
        }
        _ => false,
    };
    if handled { std::ptr::null_mut() } else { ev }
}

pub(super) fn capture(c: &mut Capture) -> Result<()> {
    // Initialize the key lookup table before the event tap can call us.
    let _ = crate::macviewer::mac_to_scan(0);
    let display = bounds();
    c.width = display.width().max(2);
    c.height = display.height().max(2);
    let enabled = c.enabled.clone();
    let mask = [1, 2, 3, 4, 5, 6, 7, 10, 11, 12, 22, 25, 26, 27]
        .into_iter()
        .fold(0u64, |m, n| m | (1u64 << n));
    unsafe {
        let tap = CGEventTapCreate(1, 0, 0, mask, event, (c as *mut Capture).cast());
        ensure!(!tap.is_null(), "grant Accessibility and Input Monitoring permissions");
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
    }
    Ok(())
}
