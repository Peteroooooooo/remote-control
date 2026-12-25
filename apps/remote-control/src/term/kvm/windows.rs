use super::*;
use std::cell::Cell;
use windows::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::*,
};

thread_local! { static STATE: Cell<*mut Capture> = const { Cell::new(std::ptr::null_mut()) }; }

pub(super) fn injector() -> crate::inject::Injector {
    let display = unsafe {
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        }
    };
    crate::inject::Injector::new(display)
}
pub(super) fn warp(x: i32, y: i32) {
    unsafe {
        let _ = SetCursorPos(x, y);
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

pub(super) fn capture(c: &mut Capture) -> Result<()> {
    unsafe {
        c.width = GetSystemMetrics(SM_CXSCREEN).max(2);
        c.height = GetSystemMetrics(SM_CYSCREEN).max(2);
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
