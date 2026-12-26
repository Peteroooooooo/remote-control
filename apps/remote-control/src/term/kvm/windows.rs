use super::*;
use std::cell::Cell;
use windows::Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount, Threading::GetCurrentThreadId},
    UI::WindowsAndMessaging::*,
};

thread_local! { static STATE: Cell<*mut Capture> = const { Cell::new(std::ptr::null_mut()) }; }

pub(super) fn bounds() -> RECT {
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
    crate::inject::Injector::new(bounds())
}

#[derive(Default)]
pub(super) struct Wake(std::sync::Mutex<Option<u32>>);

impl Wake {
    pub(super) fn stop(&self) {
        if let Some(id) = *self.0.lock().unwrap() {
            let _ = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

// PARKED and the warp both live on the hook's thread. A motion captured
// before SetCursorPos completed must not be measured against the new origin.
#[derive(Clone, Copy)]
struct Parked { at: POINT, since: u32 }

impl Parked {
    fn motion(self, pt: POINT, time: u32) -> Option<(i32, i32)> {
        if (time.wrapping_sub(self.since) as i32) <= 0 { return None; }
        Some((pt.x.saturating_sub(self.at.x), pt.y.saturating_sub(self.at.y)))
    }
}

thread_local! { static PARKED: Cell<Option<Parked>> = const { Cell::new(None) }; }
const ENTER: u32 = WM_APP + 1;
const LEAVE: u32 = WM_APP + 2;
const RETURN_AT: u32 = WM_APP + 3;
const RECHECK_DRAG: u32 = WM_APP + 4;
thread_local! { static RECHECK_POSTED: Cell<bool> = const { Cell::new(false) }; }

// A button-up on a different desktop (e.g. UAC) can bypass the hook.
// Reconcile on the message thread. Never turn a blocked drag into a warp.
pub(super) fn recheck_after_drag() {
    if on_hook_thread() && !RECHECK_POSTED.get() {
        let posted = unsafe { PostThreadMessageW(GetCurrentThreadId(), RECHECK_DRAG, WPARAM(0), LPARAM(0)) };
        RECHECK_POSTED.set(posted.is_ok());
    }
}

fn reconcile_drag(c: &mut Capture, held: bool) {
    if !c.remote && !held { c.local_buttons = 0; }
}

pub(super) fn on_hook_thread() -> bool {
    !STATE.get().is_null()
}

// The hook may have been installed in the middle of a drag. Check the
// actual buttons on the message thread, outside the low-level callback.
fn button_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
    };
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 })
}

pub(super) fn post_cursor(request: &Handoff) -> Result<()> {
    if STATE.get().is_null() { return Ok(()); }
    let (msg, x, y) = match *request {
        Handoff::Enter => (ENTER, 0, 0),
        Handoff::Leave(None) => (LEAVE, 0, 0),
        Handoff::Leave(Some((x, y))) => (RETURN_AT, x, y),
    };
    PARKED.set(None);
    unsafe { PostThreadMessageW(GetCurrentThreadId(), msg, WPARAM(x as usize), LPARAM(y as isize))?; }
    Ok(())
}

unsafe extern "system" fn park_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_SETCURSOR {
        unsafe { SetCursor(None); }
        return LRESULT(1);
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

// A one-pixel non-activating window owns the cursor while input is remote.
// Alpha 1 keeps it hit-testable. No system cursor or clip rectangle is changed.
struct CursorGuard {
    hwnd: HWND,
    restore: POINT,
}

impl CursorGuard {
    fn enter() -> Result<Self> {
        use windows::core::{PCWSTR, w};
        unsafe {
            let mut clip = RECT::default();
            GetClipCursor(&mut clip)?;
            let desktop = bounds();
            ensure!(
                clip.left <= desktop.left && clip.top <= desktop.top
                    && clip.right >= desktop.right && clip.bottom >= desktop.bottom,
                "{}", crate::i18n::tr("其他应用正在限制光标", "Another application is confining the cursor")
            );
            let mut restore = POINT::default();
            GetCursorPos(&mut restore)?;
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            GetMonitorInfoW(MonitorFromPoint(restore, MONITOR_DEFAULTTONEAREST), &mut info).ok()?;
            let r = info.rcMonitor;
            let at = POINT { x: r.left.midpoint(r.right), y: r.top.midpoint(r.bottom) };
            let instance = GetModuleHandleW(None)?.into();
            let class = w!("rcY.Kvm.Cursor");
            static REGISTER: std::sync::Once = std::sync::Once::new();
            REGISTER.call_once(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(park_proc), hInstance: instance, lpszClassName: class, ..Default::default()
                });
            });
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                class, PCWSTR::null(), WS_POPUP, at.x, at.y, 1, 1, None, None, Some(instance), None,
            )?;
            let guard = Self { hwnd, restore };
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA)?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetCursorPos(at.x, at.y)?;
            let mut actual = POINT::default();
            GetCursorPos(&mut actual)?;
            ensure!(actual == at, "{}", crate::i18n::tr(
                "光标暂时无法移动到屏幕中央", "Cursor cannot currently move to the display center",
            ));
            SetCursor(None);
            PARKED.set(Some(Parked { at, since: GetTickCount() }));
            Ok(guard)
        }
    }
}

// Games, VMs and RDP may take ClipCursor at any time, including during
// SetCursorPos. Refuse only this crossing and keep the installed hooks.
fn finish_entry(c: &mut Capture, result: Result<CursorGuard>) -> Option<CursorGuard> {
    let (x, y) = c.pending_entry.take()?;
    match result {
        Ok(guard) if c.enabled.load(Ordering::Acquire) && c.commit_entry(x, y) => Some(guard),
        Ok(_) => None,
        Err(e) => {
            c.returned_at = Some(Instant::now());
            crate::log!("KVM: {} ({e:#})", crate::i18n::tr(
                "光标暂时被占用，已跳过本次跨屏", "Cursor temporarily unavailable, skipping this crossing",
            ));
            None
        }
    }
}

impl Drop for CursorGuard {
    fn drop(&mut self) {
        PARKED.set(None);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = SetCursorPos(self.restore.x, self.restore.y);
        }
    }
}

unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let state = STATE.get();
    if code >= 0 && !state.is_null() {
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        if !k.flags.contains(LLKHF_INJECTED) {
            let scan = crate::keys::event_scan_code(k.vkCode, k.scanCode, k.flags.contains(LLKHF_EXTENDED));
            let c = unsafe { &mut *state };
            if scan == 0 && c.remote { return LRESULT(1); }
            if scan != 0 && c.event(Msg::Key {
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
                WM_MOUSEMOVE if c.remote => {
                    if let Some((dx, dy)) = PARKED.get().and_then(|park| park.motion(m.pt, m.time)) {
                        c.motion(m.pt.x, m.pt.y, dx, dy);
                    }
                    // Consume the seam event as well. CursorGuard returns the pointer.
                    true
                }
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

pub(super) fn capture(c: &mut Capture, wake: &Wake, _keys: KeyMode) -> Result<()> {
    let display = bounds();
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
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        *wake.0.lock().unwrap() = Some(GetCurrentThreadId());
        let mut cursor = None;
        while enabled.load(Ordering::Acquire) && GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.hwnd.0.is_null() {
                match msg.message {
                    RECHECK_DRAG => {
                        RECHECK_POSTED.set(false);
                        let held = button_held();
                        reconcile_drag(&mut *STATE.get(), held);
                    }
                    ENTER => {
                        if button_held() || (*STATE.get()).pending_entry.is_none() {
                            (*STATE.get()).pending_entry = None;
                            continue;
                        }
                        let result = CursorGuard::enter();
                        cursor = finish_entry(&mut *STATE.get(), result);
                    }
                    LEAVE | RETURN_AT => {
                        if let Some(mut guard) = cursor.take() && msg.message == RETURN_AT {
                            guard.restore = POINT { x: msg.wParam.0 as i32, y: msg.lParam.0 as i32 };
                        }
                    }
                    _ => {}
                }
            }
            DispatchMessageW(&msg);
        }
        *wake.0.lock().unwrap() = None;
        STATE.set(std::ptr::null_mut());
        RECHECK_POSTED.set(false);
        drop(cursor);
        let _ = UnhookWindowsHookEx(pointer);
        let _ = UnhookWindowsHookEx(kb);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missed_local_release_only_allows_the_next_crossing() {
        let (tx, rx) = input_channel();
        let (handoff, requests) = mpsc::channel(2);
        let mut c = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Right);
        assert!(!c.event(Msg::MouseButton { button: 0, down: true }));
        reconcile_drag(&mut c, true);
        assert!(!c.motion(1, 0, 1, 0));
        reconcile_drag(&mut c, false);
        assert!(!c.remote && c.pending_entry.is_none() && requests.is_empty() && rx.rx.is_empty());
        assert!(c.motion(1, 0, 1, 0));
    }

    #[test]
    fn local_press_cancels_a_queued_cursor_warp() {
        let (tx, rx) = input_channel();
        let (handoff, requests) = mpsc::channel(2);
        let mut c = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Right);
        c.pending_entry = Some((1, 1));
        assert!(!c.event(Msg::MouseButton { button: 0, down: true }));
        assert!(c.pending_entry.is_none());
        assert!(!c.event(Msg::MouseButton { button: 0, down: false }));
        assert!(!c.remote && requests.is_empty() && rx.rx.is_empty());
    }

    #[test]
    fn cursor_confinement_refuses_only_one_crossing_without_disabling_capture() {
        let (tx, rx) = input_channel();
        let (handoff, requests) = mpsc::channel(2);
        let mut c = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Right);
        c.pending_entry = Some((1, 1));
        assert!(finish_entry(&mut c, Err(anyhow::anyhow!("ClipCursor"))).is_none());
        assert!(c.enabled.load(Ordering::Acquire));
        assert!(!c.remote && c.pending_entry.is_none());
        assert!(rx.rx.is_empty() && requests.is_empty());
        assert!(!c.motion(1, 1, 1, 0));
        c.returned_at = None;
        assert!(c.motion(1, 1, 1, 0));
    }

    #[test]
    fn warp_discards_stale_points_even_when_tick_count_wraps() {
        let park = Parked { at: POINT { x: 900, y: 500 }, since: u32::MAX - 1 };
        assert_eq!(park.motion(POINT { x: 0, y: 500 }, u32::MAX - 2), None);
        assert_eq!(park.motion(POINT { x: 899, y: 502 }, 0), Some((-1, 2)));
    }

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
