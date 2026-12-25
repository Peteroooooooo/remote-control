use super::*;
use std::cell::Cell;
use windows::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::*,
};

thread_local! { static STATE: Cell<*mut Capture> = const { Cell::new(std::ptr::null_mut()) }; }

fn virtual_bounds() -> RECT {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        RECT {
            left,
            top,
            right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
            bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
        }
    }
}

pub(super) fn injector() -> crate::inject::Injector {
    crate::inject::Injector::new(virtual_bounds())
}

// Owned by the handoff thread, which balances its own ShowCursor count.
pub(super) struct CursorGuard {
    restore: Option<POINT>,
}

impl CursorGuard {
    pub(super) fn enter() -> Self {
        unsafe {
            let mut point = POINT::default();
            let restore = GetCursorPos(&mut point).ok().map(|_| point);
            let guard = Self { restore };
            ShowCursor(false);
            if let Some(point) = restore {
                // Keep room for relative motion in every direction. The center
                // of the virtual rectangle can fall in a gap between monitors.
                let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(monitor, &mut info).as_bool() {
                    let r = info.rcMonitor;
                    let _ = SetCursorPos(r.left.midpoint(r.right), r.top.midpoint(r.bottom));
                }
            }
            guard
        }
    }

    pub(super) fn restore(mut self, position: Option<(i32, i32)>) {
        if let Some((x, y)) = position {
            self.restore = Some(POINT { x, y });
        }
    }
}

impl Drop for CursorGuard {
    fn drop(&mut self) {
        unsafe {
            if let Some(p) = self.restore {
                let _ = SetCursorPos(p.x, p.y);
            }
            ShowCursor(true);
        }
    }
}

unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let state = STATE.get();
    if code >= 0 && !state.is_null() {
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        if !k.flags.contains(LLKHF_INJECTED) {
            let scan = k.scanCode as u16 | if k.flags.contains(LLKHF_EXTENDED) { 0xe000 } else { 0 };
            if unsafe { &mut *state }.event(Msg::Key {
                scan,
                down: !k.flags.contains(LLKHF_UP),
            }) {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

fn side_button(data: u32, down: bool) -> Option<Msg> {
    let button = match (data >> 16) as u16 {
        XBUTTON1 => 3,
        XBUTTON2 => 4,
        _ => return None,
    };
    Some(Msg::MouseButton { button, down })
}

unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let state = STATE.get();
    if code >= 0 && !state.is_null() {
        let m = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) };
        if m.flags & LLMHF_INJECTED == 0 {
            let c = unsafe { &mut *state };
            let handled = match w.0 as u32 {
                WM_MOUSEMOVE => {
                    let mut p = POINT::default();
                    unsafe { GetCursorPos(&mut p) }.is_ok()
                        && c.motion(m.pt.x, m.pt.y, m.pt.x.saturating_sub(p.x), m.pt.y.saturating_sub(p.y))
                }
                WM_LBUTTONDOWN | WM_LBUTTONUP => c.event(Msg::MouseButton {
                    button: 0,
                    down: w.0 as u32 == WM_LBUTTONDOWN,
                }),
                WM_RBUTTONDOWN | WM_RBUTTONUP => c.event(Msg::MouseButton {
                    button: 1,
                    down: w.0 as u32 == WM_RBUTTONDOWN,
                }),
                WM_MBUTTONDOWN | WM_MBUTTONUP => c.event(Msg::MouseButton {
                    button: 2,
                    down: w.0 as u32 == WM_MBUTTONDOWN,
                }),
                WM_XBUTTONDOWN | WM_XBUTTONUP => {
                    side_button(m.mouseData, w.0 as u32 == WM_XBUTTONDOWN).is_some_and(|msg| c.event(msg))
                }
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL => c.event(Msg::Wheel {
                    delta: (m.mouseData >> 16) as i16,
                    horizontal: w.0 as u32 == WM_MOUSEHWHEEL,
                }),
                _ => false,
            };
            if handled {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

pub(super) fn capture(c: &mut Capture, _smart_mac_keys: bool) -> Result<()> {
    let display = virtual_bounds();
    c.origin = (display.left, display.top);
    c.width = display.right - display.left;
    c.height = display.bottom - display.top;
    unsafe {
        let module = GetModuleHandleW(None)?;
        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), Some(module.into()), 0)?;
        let pointer = match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), Some(module.into()), 0) {
            Ok(h) => h,
            Err(e) => {
                let _ = UnhookWindowsHookEx(kb);
                return Err(e.into());
            }
        };
        let enabled = c.enabled.clone();
        STATE.set(c);
        let timer = SetTimer(None, 0, 50, None);
        let mut msg = MSG::default();
        while timer != 0 && enabled.load(Ordering::Acquire) && GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            DispatchMessageW(&msg);
        }
        STATE.set(std::ptr::null_mut());
        let _ = KillTimer(None, timer);
        let _ = UnhookWindowsHookEx(pointer);
        let _ = UnhookWindowsHookEx(kb);
        ensure!(timer != 0, "KVM guard timer unavailable");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_buttons_use_the_high_word_for_both_press_and_release() {
        for (id, button) in [(XBUTTON1, 3), (XBUTTON2, 4)] {
            for down in [true, false] {
                let data = (u32::from(id) << 16) | 0xff;
                assert_eq!(side_button(data, down), Some(Msg::MouseButton { button, down }));
            }
        }
        assert_eq!(side_button(0, true), None);
        assert_eq!(side_button(3 << 16, false), None);
    }
}
