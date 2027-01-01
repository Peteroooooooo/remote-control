use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering},
};

use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::PtInRect,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetCapture, GetFocus, GetKeyState, INPUT, INPUT_0, INPUT_KEYBOARD,
            KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, MAPVK_VK_TO_VSC_EX,
            MapVirtualKeyW, ReleaseCapture, SendInput, SetCapture, VIRTUAL_KEY, VK_CONTROL,
            VK_ESCAPE, VK_LBUTTON, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MBUTTON,
            VK_MENU, VK_NUMLOCK, VK_PACKET, VK_RBUTTON, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
            VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::*,
    },
};

use crate::{
    hotkeys::Action,
    keys::{self, KeyRouter, Mods, Route},
    log,
    proto::Msg,
};

use super::{
    LastPos, WM_APP_GAME_MOUSE, WM_APP_LOCK_KEYS, close, fullscreen, game_mouse, hand_off,
    hands_off_to, hwnd, invalidate_caption, pick_monitor, picture, refresh_cursor, send,
    show_title, sibling_foreground_state,
};

/// `dwExtraInfo` of injected key events that `--hook-test` treats as real ones.
pub const HOOK_TEST_MARK: usize = 0x5243_4B54;

/// `dwExtraInfo` of local passthrough modifier+key chords replayed to the local OS.
const PASSTHROUGH_INJECT_MARK: usize = 0x5243_5054;

/// Win32 `wParam` bitmask for all mouse buttons (`MK_LBUTTON | MK_RBUTTON |
/// MK_MBUTTON | MK_XBUTTON1 | MK_XBUTTON2`).
const MOUSE_BUTTONS_MASK: usize = 0x73;

pub fn set_inject_loop_guard(tag: usize) {
    let win = crate::window::current_instance();
    win.input.inject_loop_guard.store(tag, Ordering::Relaxed);
}

#[derive(Default)]
struct UiInputState {
    hook: Option<HHOOK>,
    router: KeyRouter,
    remap: crate::keymap::KeyRemapLatch,
    ordinary_remote: HashSet<u16>,
    ordinary_passthrough: HashSet<u16>,
    pending_surrogate: Option<u16>,
    ordinary_shortcuts: HashSet<u32>,
    deferred_win: Option<u16>,
    held_ctrl: u8,
    held_shift: u8,
    /// Suppresses WM_CAPTURECHANGED when we call ReleaseCapture ourselves.
    releasing_capture: bool,
}

// The hook runs on the window's thread, inside its message loop.
pub(crate) struct InputUi {
    events: RefCell<UiInputState>,
    /// Buttons whose press recaptured input; their release is not sent either.
    pub(crate) skip_up: Cell<u8>,
}

impl InputUi {
    pub(crate) fn new() -> Self {
        Self {
            events: RefCell::default(),
            skip_up: Cell::new(0),
        }
    }
}

pub fn lock_keys_enabled() -> bool {
    let win = crate::window::current_instance();
    win.input.lock_keys.load(Ordering::Acquire) != 0
}

pub(super) fn lock_keys_pending() -> bool {
    let win = crate::window::current_instance();
    win.input.lock_keys.load(Ordering::Acquire) == 1
}

/// Only the selected control writer enables this after draining its old input queue.
pub fn enable_lock_keys(enabled: bool) {
    let win = crate::window::current_instance();
    win.input.lock_keys.store(u8::from(enabled), Ordering::Release);
    if enabled && !hwnd().is_invalid() {
        unsafe {
            let _ = PostMessageW(Some(hwnd()), WM_APP_LOCK_KEYS, WPARAM(0), LPARAM(0));
        }
    }
}

/// On the picture UI thread: GetKeyState belongs to the thread's input queue.
pub(super) fn sync_lock_keys() {
    let win = crate::window::current_instance();
    if lock_keys_enabled()
        && active()
        && unsafe { GetFocus() } == picture()
        && !crate::toolbar::has_popup()
        && !crate::toolbar::has_modal_popup()
    {
        let _ = win.input.lock_keys.compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire);
        let mut masked_out = crate::keymap::remapped_lock_mask(&crate::quality::current().keymap());
        if super::viewer_keyboard_prefs().local_passthrough.is_capslock_local_passthrough() {
            masked_out |= 1;
        }
        let valid = 0x07u8 & !masked_out;
        if valid != 0 {
            if let Some(s) = win.state.get() {
                let _ = s.ctrl.send(Msg::LockKeys { valid, mask: keys::lock_keys() & valid });
            }
        }
    }
}

// Tabs share an HWND. The recipient checks the originating session again at dispatch.
pub(super) fn post_session_input(msg: u32, value: usize) {
    let win = crate::window::current_instance();
    let owner = HWND(win.window.load(Ordering::Acquire) as *mut _);
    if owner.is_invalid() || !win.is_tab_visible() { return; }
    let session = win.session_id.load(Ordering::Acquire);
    if let Err(err) = unsafe { PostMessageW(Some(owner), msg, WPARAM(value), LPARAM(session as isize)) } {
        log!("session input dispatch {msg}: {err}");
    }
}

pub fn request_game_mouse() {
    post_session_input(WM_APP_GAME_MOUSE, 1);
}

pub(super) fn clear_router() {
    let native_ctx = crate::window::ui_ctx();
    {
        let mut ui = native_ctx.input.events.borrow_mut();
        ui.router.clear();
        ui.ordinary_remote.clear();
        ui.ordinary_passthrough.clear();
        ui.remap.clear();
        ui.pending_surrogate = None;
        ui.deferred_win = None;
        ui.held_ctrl = 0;
        ui.held_shift = 0;
    };
}

pub fn set_remote_lock_state(locked: bool, can_unlock: bool) {
    let can = locked && can_unlock;
    let input = &crate::window::current_instance().input;
    input.remote_locked.store(locked, Ordering::Release);
    input.remote_can_unlock.store(can, Ordering::Release);
    if !can {
        super::close_unlock_dialog();
    }
}

pub fn remote_locked() -> bool {
    crate::window::current_instance().input.remote_locked.load(Ordering::Acquire)
}

pub fn remote_can_unlock() -> bool {
    crate::window::current_instance().input.remote_can_unlock.load(Ordering::Acquire)
}

/// Sends the locally saved DPAPI unlock credential for the current host (manual trigger).
pub fn request_manual_unlock() -> bool {
    #[cfg(windows)]
    {
        let Some(dev_id) = crate::quality::current_device_id() else { return false };
        let Some((mut secret, meta)) = crate::unlock_vault::decrypt(&dev_id) else { return false };
        send(Msg::Unlock {
            secret: std::mem::take(&mut secret),
            is_pin: meta.is_pin,
            auto: false,
        });
        crate::unlock_vault::wipe_string(&mut secret);
        true
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Ctrl+Alt+Del on the host (needs its service).
pub fn send_sas() {
    send(Msg::ReleaseAll);
    clear_router();
    send(Msg::SendSas);
}

/// A shortcut from a menu (a Mac host's ⌘Tab…): `scans` pressed in order,
/// then let go in reverse, after letting go of whatever is held.
pub fn send_chord(scans: &[u16]) {
    send(Msg::ReleaseAll);
    clear_router();
    for &scan in scans {
        send(Msg::Key { scan, down: true });
    }
    for &scan in scans.iter().rev() {
        send(Msg::Key { scan, down: false });
    }
}

/// Ends the session.
pub fn disconnect() {
    send(Msg::ReleaseAll);
    clear_router();
    close();
}

pub fn captured() -> bool {
    let win = crate::window::current_instance();
    win.state.get().is_some_and(|s| s.input && s.captured.load(Ordering::Relaxed))
}

pub(super) fn active() -> bool {
    captured() && crate::window::current_instance().accepts_input() && unsafe { GetForegroundWindow() } == hwnd()
}

fn hook_on() -> bool {
    let native_ctx = crate::window::ui_ctx();
    native_ctx.input.events.borrow().hook.is_some()
}

/// Low-level keyboard hook is active whenever input is captured and the viewer
/// window has focus (both windowed and full screen), so Win / Alt+Tab / remote
/// shortcuts work seamlessly until focus leaves the window or Ctrl+Alt+Shift+Z.
fn should_install_hook(captured: bool, _is_fullscreen: bool) -> bool {
    captured
}

pub(super) fn should_release_mouse_capture(has_capture: bool, buttons_mask: usize) -> bool {
    has_capture && (buttons_mask & MOUSE_BUTTONS_MASK) == 0
}

pub(super) fn install_hook() {
    let native_ctx = crate::window::ui_ctx();
    #[cfg(feature = "preview")]
    if crate::window::current_instance().preview_mode.load(Ordering::Relaxed) {
        return;
    }
    if hook_on() || !active() || unsafe { GetFocus() } != picture() || !should_install_hook(captured(), fullscreen()) {
        return;
    }
    let r = unsafe {
        GetModuleHandleW(None)
            .and_then(|m| SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(m.into()), 0))
    };
    match r {
        Ok(h) => native_ctx.input.events.borrow_mut().hook = Some(h),
        Err(e) => log!("keyboard hook not installed, system keys stay local: {e}"),
    }
}

pub(super) fn remove_hook() {
    let native_ctx = crate::window::ui_ctx();
    if let Some(h) = {
        let mut ui = native_ctx.input.events.borrow_mut();
        ui.router.reset_shortcuts();
        ui.pending_surrogate = None;
        ui.deferred_win = None;
        ui.hook.take()
    } {
        unsafe {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

pub(super) fn send_tsf_text(text: String) {
    if text.is_empty()
        || !active()
        || crate::toolbar::wants_keyboard()
        || crate::toolbar::has_popup()
        || crate::toolbar::has_modal_popup()
        || super::unlock_dialog::is_active()
        || super::keymap_dialog::is_active()
    {
        return;
    }
    send(Msg::TextInput { text });
}

/// Input goes to the host again (a click on the picture).
pub(super) fn capture() {
    let win = crate::window::current_instance();
    let pic = picture();
    if let Some(s) = win.state.get() {
        s.invalidate_absolute_position();
        s.captured.store(true, Ordering::Relaxed);
    }
    if unsafe { GetFocus() } == pic {
        install_hook();
    }
    sync_lock_keys();
    super::sync_tsf_active();
    log!("input captured");
    show_title(hwnd());
    refresh_cursor(pic);
    if !crate::toolbar::has_popup() && !crate::toolbar::has_modal_popup() {
        game_mouse::sync_auto();
    }
}

pub fn release_mouse_capture() {
    let captured = unsafe { GetCapture() };
    if captured.is_invalid() || unsafe { GetAncestor(captured, GA_ROOTOWNER) } != hwnd() { return; }
    let native_ctx = crate::window::ui_ctx();
    native_ctx.input.events.borrow_mut().releasing_capture = true;
    unsafe {
        let _ = ReleaseCapture();
    }
    native_ctx.input.events.borrow_mut().releasing_capture = false;
}

pub(super) fn releasing_capture() -> bool {
    let native_ctx = crate::window::ui_ctx();
    native_ctx.input.events.borrow().releasing_capture
}

/// Ctrl+Alt+Shift+Z: the host lets go of everything, the local system gets keys and mouse back.
pub(super) fn release() {
    let win = crate::window::current_instance();
    let native_ctx = crate::window::ui_ctx();
    if let Some(tsf) = native_ctx.tsf.borrow().as_ref() {
        tsf.set_active(false);
    }
    game_mouse::manual_release(true);
    if let Some(s) = win.state.get() {
        s.captured.store(false, Ordering::Relaxed);
    }
    send(Msg::ReleaseAll);
    clear_router();
    native_ctx.input.skip_up.set(0);
    remove_hook();
    release_mouse_capture();
    log!("input released");
    show_title(hwnd());
    refresh_cursor(picture());
}

/// Releases any keys currently held on the host (called when a local toolbar
/// popup takes over keyboard routing so modifiers never stick remotely).
pub fn release_remote_keys() {
    if let Some(tsf) = crate::window::ui_ctx().tsf.borrow().as_ref() {
        tsf.set_active(false);
    }
    game_mouse::stop("toolbar popup");
    send(Msg::ReleaseAll);
    clear_router();
    bump_gamepad_resync();
}

pub(super) fn bump_gamepad_resync() {
    let win = crate::window::current_instance();
    win.input.gamepad_resync_epoch.fetch_add(1, Ordering::AcqRel);
}

/// Live gamepad focus query for the primary window's `GamepadViewer`:
/// `(group_focused, has_detached_windows, resync_epoch)`.
///
/// Combines this window's own focus flag with a live `GetForegroundWindow()`
/// check against this session group's popped-out display windows so switching
/// between displays keeps the shared gamepad active without ever getting stuck
/// if a child window crashes or is terminated.
pub fn gamepad_focus_state(self_focused: &AtomicBool) -> (bool, bool, u64) {
    let win = crate::window::current_instance();
    let epoch = win.input.gamepad_resync_epoch.load(Ordering::Acquire);
    let input_ok = win.state.get().is_none_or(|s| s.input);
    let self_on = input_ok && self_focused.load(Ordering::Acquire) && win.accepts_input();
    let (sibling_on, has_siblings) = sibling_foreground_state(input_ok);
    (self_on || sibling_on, has_siblings, epoch)
}

pub(super) fn set_focused(on: bool) {
    let win = crate::window::current_instance();
    if let Some(s) = win.state.get() {
        s.focused.store(on && s.input, Ordering::Release);
    }
}

fn send_physical_key(scan: u16, down: bool) -> u8 {
    let (dst, lock_mask, wait_paste) = {
        let ctx = crate::window::ui_ctx();
        let mut ui = ctx.input.events.borrow_mut();
        let (dst, lock_mask) = ui.remap.key_event(scan, down, || {
            let q = crate::quality::current();
            // The Mac host already maps the wire Ctrl scan to Command by default.
            (q.keymap(), q.show_swap_ctrl_cmd() && !q.effective_swap_ctrl_cmd())
        });
        let wait_paste = dst.is_some_and(|s| {
            match s {
                0x1D => {
                    if down { ui.held_ctrl |= 1; } else { ui.held_ctrl &= !1; }
                }
                0xE01D => {
                    if down { ui.held_ctrl |= 2; } else { ui.held_ctrl &= !2; }
                }
                0x2A => {
                    if down { ui.held_shift |= 1; } else { ui.held_shift &= !1; }
                }
                0x36 => {
                    if down { ui.held_shift |= 2; } else { ui.held_shift &= !2; }
                }
                _ => {}
            }
            down && ((s == 0x2F && ui.held_ctrl != 0) || (s == 0xE052 && ui.held_shift != 0))
        });
        (dst, lock_mask, wait_paste)
    };
    if wait_paste {
        super::wait_clipboard_paste_fence();
    }
    if let Some(scan) = dst {
        send(Msg::Key { scan, down });
    }
    lock_mask
}

fn send_ordinary_key(scan: u16, down: bool) {
    let ctx = crate::window::ui_ctx();
    if down { ctx.input.events.borrow_mut().ordinary_remote.insert(scan); }
    else { ctx.input.events.borrow_mut().ordinary_remote.remove(&scan); }
    send_physical_key(scan, down);
}

fn release_sibling_keys() {
    let ctx = crate::window::ui_ctx();
    let held_dsts = {
        let mut ui = ctx.input.events.borrow_mut();
        ui.ordinary_remote.clear();
        ui.ordinary_passthrough.clear();
        ui.router.clear();
        ui.deferred_win = None;
        ui.held_ctrl = 0;
        ui.held_shift = 0;
        ui.remap.drain_unique_dsts()
    };
    for scan in held_dsts { send(Msg::Key { scan, down: false }); }
}

/// Releases held keys/buttons when this window loses focus. When focus moved to
/// one of our own detached display windows on the same host, release only
/// tracked keyboard keys instead of sending `Msg::ReleaseAll`, which would
/// unplug the shared virtual gamepad on the host.
pub(super) fn release_on_focus_loss() {
    game_mouse::stop("focus lost");
    if sibling_foreground_state(true).0 {
        release_sibling_keys();
    } else {
        send(Msg::ReleaseAll);
        clear_router();
        bump_gamepad_resync();
    }
}

/// The session window lost foreground/activation: release held input, clear
/// local hook/capture, and restore captured state so switching back resumes control.
/// Toolbar popups stay open (they are owned non-topmost windows, so other apps
/// cover them naturally while local screenshot tools can capture them cleanly).
pub(super) fn deactivate() {
    let win = crate::window::current_instance();
    let native_ctx = crate::window::ui_ctx();
    if let Some(tsf) = native_ctx.tsf.borrow().as_ref() {
        tsf.set_active(false);
    }
    set_focused(false);
    release_on_focus_loss();
    game_mouse::hide_lock_notice();
    native_ctx.input.skip_up.set(0);
    remove_hook();
    release_mouse_capture();
    if let Some(s) = win.state.get()
        && s.input
    {
        s.captured.store(true, Ordering::Relaxed);
    }
    invalidate_caption(hwnd());
    crate::toolbar::refresh();
    refresh_cursor(picture());
}

fn down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

fn async_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}

pub(super) fn mouse_down_outside_picture(pic: HWND) -> bool {
    if !async_down(VK_LBUTTON) && !async_down(VK_RBUTTON) && !async_down(VK_MBUTTON) {
        return false;
    }
    let mut r = RECT::default();
    let mut p = POINT::default();
    unsafe {
        if GetWindowRect(pic, &mut r).is_err() || GetCursorPos(&mut p).is_err() {
            return false;
        }
        r.top += super::video_top_px(pic);
        !PtInRect(&r, p).as_bool()
    }
}

/// Whether the point is outside the client area: the pointer has left the
/// picture (as it does while the drag it started is captured).
pub(super) fn outside(x: i32, y: i32, c: RECT) -> bool {
    x < c.left || y < c.top || x >= c.right || y >= c.bottom
}

/// Window position to stream position (0..=65535), clamped to the picture, and
/// whether the pointer has left the window altogether (as it does while the
/// drag it started is captured).
pub(super) fn to_stream(hwnd: HWND, lparam: LPARAM) -> Option<(u16, u16, bool)> {
    let win = crate::window::current_instance();
    let stream = win.state.get()?.stream_size()?;
    let x = (lparam.0 & 0xffff) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
    let mut c = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut c);
    }
    c.top = super::video_top_px(hwnd);
    let r = super::video_dest(stream, (c.right.max(1) as u32, c.bottom.max(1) as u32), c.top);
    let norm = |v: i32, a: i32, b: i32| -> u16 {
        let span = (b - a - 1).max(1) as i64;
        ((v - a).clamp(0, span as i32) as i64 * 65535 / span) as u16
    };
    Some((norm(x, r.left, r.right), norm(y, r.top, r.bottom), outside(x, y, c)))
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // A low-level callback runs outside DispatchMessage. Only the focused
        // picture on this UI thread can supply a session for it.
        let route = || hook_on() && hook_key(unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) });
        let handled = if super::tab_host::is_shared_ui_thread() {
            let focused = unsafe { GetFocus() };
            let owner = unsafe { GetWindowLongPtrW(focused, GWLP_USERDATA) };
            super::tab_host::lookup_by_ctx_ptr(owner).is_some_and(|(ui, session)| {
                super::with_ui_and_session(ui, session, || focused == picture() && route())
            })
        } else {
            route()
        };
        if handled {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn should_skip_hook_event(flags: u32, extra_info: usize, guard_tag: usize, hook_test: bool) -> bool {
    if flags & (LLKHF_INJECTED.0 | LLKHF_LOWER_IL_INJECTED.0) == 0 {
        return false;
    }
    if hook_test && extra_info == HOOK_TEST_MARK {
        return false;
    }
    keys::is_self_loop_inject(extra_info, guard_tag)
}

// KEYEVENTF_UNICODE emits one down/up pair per UTF-16 code unit, not a scan code.
fn decode_vk_packet(pending_surrogate: &mut Option<u16>, scan_code: u32, down: bool) -> Option<String> {
    if !down {
        return None;
    }
    let Ok(unit) = u16::try_from(scan_code) else {
        *pending_surrogate = None;
        return None;
    };
    match unit {
        0xD800..=0xDBFF => {
            *pending_surrogate = Some(unit);
            None
        }
        0xDC00..=0xDFFF => {
            let hi = pending_surrogate.take()?;
            char::decode_utf16([hi, unit]).next()?.ok().map(|c| c.to_string())
        }
        _ => {
            *pending_surrogate = None;
            char::from_u32(u32::from(unit)).map(|c| c.to_string())
        }
    }
}

fn modifier_vk_for_scan(scan: u16) -> Option<VIRTUAL_KEY> {
    match scan {
        0x1D => Some(VK_LCONTROL),
        0xE01D => Some(VK_RCONTROL),
        0x38 => Some(VK_LMENU),
        0xE038 => Some(VK_RMENU),
        0x2A => Some(VK_LSHIFT),
        0x36 => Some(VK_RSHIFT),
        0xE05B => Some(VK_LWIN),
        0xE05C => Some(VK_RWIN),
        _ => None,
    }
}

/// Replays a passthrough modifier+key down chord to the local OS after the
/// modifiers were initially swallowed for the remote host.
fn replay_local_passthrough(mod_scans: &[u16], vk: u32, scan: u16) {
    let key_input = |w_vk: VIRTUAL_KEY, sc: u16| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: w_vk,
                wScan: sc & 0xFF,
                dwFlags: if sc > 0xFF { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: PASSTHROUGH_INJECT_MARK,
            },
        },
    };
    let mut inputs = Vec::with_capacity(mod_scans.len() + 1);
    for &mod_scan in mod_scans {
        if let Some(mod_vk) = modifier_vk_for_scan(mod_scan) {
            inputs.push(key_input(mod_vk, mod_scan));
        }
    }
    inputs.push(key_input(VIRTUAL_KEY(vk as u16), scan));
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// True to keep the event from the local system.
fn hook_key(kb: &KBDLLHOOKSTRUCT) -> bool {
    let win = crate::window::current_instance();
    let native_ctx = crate::window::ui_ctx();
    if crate::toolbar::wants_keyboard()
        || crate::toolbar::has_popup()
        || super::unlock_dialog::is_active()
        || super::keymap_dialog::is_active()
    {
        return false;
    }
    if kb.flags.0 & (LLKHF_INJECTED.0 | LLKHF_LOWER_IL_INJECTED.0) != 0
        && kb.dwExtraInfo == PASSTHROUGH_INJECT_MARK
    {
        return false;
    }
    let hook_test = win.state.get().is_some_and(|s| s.hook_test);
    if should_skip_hook_event(kb.flags.0, kb.dwExtraInfo, win.input.inject_loop_guard.load(Ordering::Relaxed), hook_test)
        || !active()
    {
        return false;
    }
    let down = kb.flags.0 & LLKHF_UP.0 == 0;
    if kb.vkCode == u32::from(VK_PACKET.0) {
        let text = decode_vk_packet(&mut native_ctx.input.events.borrow_mut().pending_surrogate, kb.scanCode, down);
        if let Some(text) = text {
            send(Msg::TextInput { text });
        }
        return true;
    }
    native_ctx.input.events.borrow_mut().pending_surrogate = None;
    // Esc still goes to the host; held long enough, it also ends game mouse.
    if kb.vkCode == u32::from(VK_ESCAPE.0) && game_mouse::esc_held(down, kb.time) {
        post_session_input(WM_APP_GAME_MOUSE, 4);
    }
    let scan = event_scan(kb.vkCode, kb.scanCode, kb.flags.0 & LLKHF_EXTENDED.0 != 0);
    // Keys the hook swallows never reach this state, so it holds only what
    // the local system saw.
    let local = Mods {
        ctrl: async_down(VK_CONTROL), alt: async_down(VK_MENU), shift: async_down(VK_SHIFT),
        win: async_down(VK_LWIN) || async_down(VK_RWIN),
    };
    let mut prefs = super::viewer_keyboard_prefs();
    if !super::boss_available() {
        prefs.actions = prefs.actions.with(Action::Boss, None).unwrap_or(prefs.actions);
    }
    let (route, release_mods) = {
        let mut ui = native_ctx.input.events.borrow_mut();
        let route = ui.router.route(kb.vkCode, scan, down, local, prefs);
        let release_mods = ui.router.take_passthrough_release();
        (route, release_mods)
    };
    if hook_test {
        log!(
            "hook: vk {:#04x} scan {scan:#06x} {} -> {route:?}",
            kb.vkCode,
            if down { "down" } else { "up" }
        );
    }
    // A fallback-window press may predate successful installation of this hook.
    let ordinary_up = !down && native_ctx.input.events.borrow_mut().ordinary_remote.remove(&scan);
    match route {
        Route::Local => {
            if ordinary_up { send_physical_key(scan, false); }
            if !release_mods.is_empty() {
                let skipped_win = native_ctx.input.events.borrow_mut().deferred_win.take();
                for &mod_scan in &release_mods {
                    if Some(mod_scan) != skipped_win {
                        send_physical_key(mod_scan, false);
                    }
                }
                replay_local_passthrough(&release_mods, kb.vkCode, scan);
                return true;
            }
            false
        }
        Route::Remote { scan, down } => {
            if down && keys::is_win_vk(kb.vkCode) && prefs.local_passthrough.has_win_passthrough() {
                let mut ui = native_ctx.input.events.borrow_mut();
                if ui.deferred_win == Some(scan) {
                    return true;
                }
                if ui.deferred_win.is_none() {
                    ui.deferred_win = Some(scan);
                    return true;
                }
            }
            if let Some(win_scan) = native_ctx.input.events.borrow_mut().deferred_win.take() {
                send_physical_key(win_scan, true);
            }
            let mut masked_out = send_physical_key(scan, down);
            if prefs.local_passthrough.is_capslock_local_passthrough() {
                masked_out |= 1;
            }
            // Our own keyboard must see the lock toggle too, or refocusing would undo it.
            // The hook still forwards it here, in order before the next keypad key.
            let supported = win.local.lock_keys_supported.load(Ordering::Acquire) & !masked_out;
            !keys::LOCK_KEYS.iter().any(|&(bit, vk, _)| supported & bit != 0 && u32::from(vk.0) == kb.vkCode)
        }
        Route::Drop => true,
        Route::Monitor(_) => {
            native_ctx.input.events.borrow_mut().deferred_win = None;
            // The UI may write the selected display to disk; keep it out of the low-level hook.
            post_session_input(super::WM_APP_PICK_MONITOR, kb.vkCode as usize);
            true
        }
        Route::Shortcut(action) => {
            native_ctx.input.events.borrow_mut().deferred_win = None;
            // Do not close a window, switch fullscreen or contact the tray inside the hook.
            if action == Action::Release && let Some(s) = win.state.get() {
                s.captured.store(false, Ordering::Relaxed);
            }
            post_session_input(super::WM_APP_SESSION_SHORTCUT, action as usize);
            true
        }
    }
}

pub(super) fn mouse_move(hwnd: HWND, lparam: LPARAM) -> Option<LastPos> {
    let (x, y, outside) = to_stream(hwnd, lparam)?;
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    // A drag is captured by this window, so every move comes here even while
    // another window is over the pointer. If that window can carry the drag it
    // takes the pointer, as `hand_pointer_in` decides on the way in; if it
    // cannot, this one keeps the pointer and clamps it to its picture instead
    // of freezing it wherever another application happens to lie.
    let mine = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let (sx, sy) = (p.x, p.y);
    if outside || hands_off_to(sx, sy, mine) {
        // The receiver is chosen asynchronously. The same point may have a
        // different window under it now, or no window may have accepted it.
        hand_off(sx, sy);
        Some(LastPos::Away)
    } else {
        Some(LastPos::Stream(x, y))
    }
}

// A Down whose matching Up was delivered outside the window must not consume
// the Up of the next gesture (e.g. after dismissing a popup or recapturing).
pub(super) fn skip_button_up(mask: &Cell<u8>, bit: u8, down: bool) -> bool {
    let was = mask.get();
    mask.set(was & !bit);
    !down && was & bit != 0
}

pub(super) fn flush_deferred_win() {
    let native_ctx = crate::window::ui_ctx();
    if let Some(win_scan) = native_ctx.input.events.borrow_mut().deferred_win.take() {
        send_physical_key(win_scan, true);
    }
}

pub(super) fn button(pic: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    let win = crate::window::current_instance();
    if !win.accepts_input() { return; }
    let native_ctx = crate::window::ui_ctx();
    let x = ((wparam.0 >> 16) & 0xffff) as u16;
    let (b, pressed) = match msg {
        WM_LBUTTONDOWN => (0, true),
        WM_LBUTTONUP => (0, false),
        WM_RBUTTONDOWN => (1, true),
        WM_RBUTTONUP => (1, false),
        WM_MBUTTONDOWN => (2, true),
        WM_MBUTTONUP => (2, false),
        WM_XBUTTONDOWN => (if x == XBUTTON1 { 3 } else { 4 }, true),
        WM_XBUTTONUP => (if x == XBUTTON1 { 3 } else { 4 }, false),
        _ => return,
    };
    let bit = 1u8 << b;
    if game_mouse::stale_button_up(bit, pressed) {
        return;
    }
    if skip_button_up(&native_ctx.input.skip_up, bit, pressed) {
        return;
    }
    if unsafe { GetForegroundWindow() } != hwnd() {
        return;
    }
    if game_mouse::active() {
        if captured() {
            flush_deferred_win();
            game_mouse::button(b, pressed);
        }
        return;
    }
    let was_captured = captured();
    if pressed && win.state.get().is_some_and(|s| s.input) {
        // Deactivation restores ordinary capture on Alt+Tab, not the game capture.
        if !was_captured { capture(); }
        let restarted = game_mouse::rearm_on_click();
        if !was_captured || restarted {
            native_ctx.input.skip_up.set(native_ctx.input.skip_up.get() | bit);
            return;
        }
    }
    if !was_captured { return; }
    let Some(pos) = mouse_move(pic, lparam) else {
        if pressed {
            native_ctx.input.skip_up.set(native_ctx.input.skip_up.get() | bit);
        }
        return;
    };
    unsafe {
        if pressed {
            SetCapture(pic);
        } else if wparam.0 & MOUSE_BUTTONS_MASK == 0 {
            // No button left down (MK_LBUTTON | MK_RBUTTON | MK_MBUTTON | MK_XBUTTON1 | MK_XBUTTON2).
            release_mouse_capture();
        }
    }
    if let Some(s) = win.state.get() {
        flush_deferred_win();
        s.queue_pointer(pos, Some(Msg::MouseButton { button: b, down: pressed }));
    }
}

pub(super) fn event_scan(vk: u32, raw: u32, extended: bool) -> u16 {
    if raw == 0 {
        // Preserve full legacy mappings (including E1) when Windows omitted the scan.
        let mapped = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) } as u16;
        if vk == u32::from(VK_NUMLOCK.0) {
            return keys::event_scan_code(vk, u32::from(mapped & 0xff), true);
        }
        return mapped;
    }
    keys::event_scan_code(vk, raw, extended)
}

/// Keys that reach the window: all of them when the hook is not installed;
/// while it is, only keys the hook let through to Windows. False to let Windows handle the key.
pub(super) fn key(wparam: WPARAM, lparam: LPARAM, pressed: bool) -> bool {
    let win = crate::window::current_instance();
    if !win.accepts_input() { return false; }
    let native_ctx = crate::window::ui_ctx();
    let vk = wparam.0 as u32;
    let repeated = pressed && (lparam.0 & (1 << 30)) != 0;
    let was_shortcut = {
        let mut ui = native_ctx.input.events.borrow_mut();
        if repeated {
            ui.ordinary_shortcuts.contains(&vk)
        } else {
            let consumed = ui.ordinary_shortcuts.remove(&vk);
            !pressed && consumed
        }
    };
    if was_shortcut {
        return true;
    }
    if hook_on() {
        return true;
    }
    if vk == u32::from(VK_PACKET.0) {
        return false;
    }
    let extra = unsafe { GetMessageExtraInfo().0 as usize };
    if keys::is_self_loop_inject(extra, win.input.inject_loop_guard.load(Ordering::Relaxed)) {
        return false;
    }
    let scan = event_scan(vk, ((lparam.0 >> 16) & 0xff) as u32, (lparam.0 >> 24) & 1 == 1);
    let was_passthrough = {
        let mut ui = native_ctx.input.events.borrow_mut();
        if repeated {
            ui.ordinary_passthrough.contains(&scan)
        } else {
            let owned = ui.ordinary_passthrough.remove(&scan);
            !pressed && owned
        }
    };
    if was_passthrough {
        return true;
    }
    let mods = Mods {
        ctrl: down(VK_CONTROL), alt: down(VK_MENU), shift: down(VK_SHIFT),
        win: down(VK_LWIN) || down(VK_RWIN),
    };
    let prefs = super::viewer_keyboard_prefs();
    if pressed && let Some(action) = keys::shortcut(prefs.actions, vk, mods, false) {
        if !repeated {
            native_ctx.input.events.borrow_mut().ordinary_shortcuts.insert(vk);
            run_shortcut(action);
        }
        return true;
    }
    if pressed && mods.ctrl && mods.alt && mods.shift && !mods.win && let Some(m) = keys::monitor_key(vk) {
        pick_monitor(m);
        return true;
    }
    if !active() {
        return false;
    }
    if scan == 0 {
        return true;
    }
    let start_passthrough = {
        let mut ui = native_ctx.input.events.borrow_mut();
        if pressed && !ui.ordinary_remote.contains(&scan)
            && prefs.local_passthrough.contains(vk, mods.bits())
        {
            ui.ordinary_passthrough.insert(scan);
            true
        } else {
            !pressed && !ui.ordinary_remote.contains(&scan)
                && prefs.local_passthrough.contains(vk, mods.bits())
        }
    };
    if start_passthrough {
        return true;
    }
    send_ordinary_key(scan, pressed);
    true
}

pub(super) fn run_shortcut(action: Action) {
    if super::boss_hidden() {
        return;
    }
    match action {
        Action::Boss => super::ask_tray_to_toggle_boss(),
        Action::Fullscreen => {
            send(Msg::ReleaseAll);
            clear_router();
            super::toggle_fullscreen();
        }
        Action::Release => release(),
        Action::GameMouse => {
            if game_mouse::active() {
                game_mouse::manual_release(false);
            } else {
                game_mouse::start_manual(false);
            }
        }
        Action::PrevTab | Action::NextTab => {
            let Some(strip) = super::tab_host::current_tab_strip() else { return };
            if strip.tabs.len() < 2 { return; }
            let Some(index) = strip.tabs.iter().position(|tab| tab.id == strip.active) else { return };
            let next = if action == Action::PrevTab {
                (index + strip.tabs.len() - 1) % strip.tabs.len()
            } else {
                (index + 1) % strip.tabs.len()
            };
            send(Msg::ReleaseAll);
            clear_router();
            super::tab_host::select_tab(strip.tabs[next].id);
        }
        Action::Sas => send_sas(),
        Action::Quit => disconnect(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HOOK_TEST_MARK, LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED, LLKHF_UP, decode_vk_packet, outside,
        set_inject_loop_guard, should_install_hook, should_release_mouse_capture, should_skip_hook_event,
    };
    use crate::keys::inject_tag;
    use crate::window::cursor_state::should_hide_cursor;
    use windows::Win32::Foundation::RECT;

    #[cfg(not(feature = "preview"))]
    #[test]
    fn physical_modifiers_release_on_the_same_wire_side_and_menu_chords_stay_raw() {
        use crate::{audio::config::AudioSession, proto::{Msg, Streaming}, quality::QualitySession, window};
        use std::{sync::Arc, time::Instant};
        let dir = std::env::temp_dir().join(format!("rc-modswap-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let quality = QualitySession::at(dir.join("quality.txt"), "mac", None, None);
        let win = Arc::new(window::WindowInstance::empty());
        win.bind_sessions(quality.clone(), AudioSession::at(dir.join("audio.txt"), "mac")).unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        assert!(win.state.set(window::WindowState::new(crate::view::CtrlTx::new(tx, Instant::now()), (320, 240), true, false)).is_ok());
        window::ViewerWindowHandle(win).with(|| {
            assert!(quality.set_swap_ctrl_cmd(false));
            let next = || Msg::Key { scan: 0x1D, down: true };
            for mac in [None, Some(false), Some(true)] {
                if let Some(host_mac) = mac { quality.set_streaming((320, 240), Streaming { host_mac, ..Default::default() }); }
                super::send_ordinary_key(0x1D, true);
                if mac == Some(true) { break; }
                assert_eq!(rx.try_recv().unwrap().msg, next());
                super::clear_router();
            }
            assert_eq!(rx.try_recv().unwrap().msg, Msg::Key { scan: 0xE05B, down: true });
            // Window-message and hook sources retain raw scans for a sibling-window handoff.
            let ctx = window::ui_ctx();
            ctx.input.events.borrow_mut().router.route(0x5C, 0xE05C, true, Default::default(), window::viewer_keyboard_prefs());
            super::send_physical_key(0xE05C, true);
            assert_eq!(rx.try_recv().unwrap().msg, Msg::Key { scan: 0xE01D, down: true });
            assert!(quality.set_swap_ctrl_cmd(true));
            super::release_sibling_keys();
            let releases = [rx.try_recv().unwrap().msg, rx.try_recv().unwrap().msg];
            for scan in [0xE05B, 0xE01D] { assert!(releases.contains(&Msg::Key { scan, down: false })); }
            super::send_physical_key(0x1D, true);
            assert_eq!(rx.try_recv().unwrap().msg, next());
            assert!(quality.set_swap_ctrl_cmd(false));
            super::send_chord(crate::mac_keys::SHORTCUTS[0].scans);
            for msg in [Msg::ReleaseAll, next(), Msg::Key { scan: 0x0F, down: true },
                Msg::Key { scan: 0x0F, down: false }, Msg::Key { scan: 0x1D, down: false }] {
                assert_eq!(rx.try_recv().unwrap().msg, msg);
            }
            super::send_physical_key(0x1D, true);
            assert_eq!(rx.try_recv().unwrap().msg, Msg::Key { scan: 0xE05B, down: true });
            super::clear_router();
            assert!(rx.is_empty());

            // Custom keymap overrides base swap, supports multi-to-one refcount, and drains cleanly.
            assert!(quality.set_keymap_entry(0x3A, 0x1D)); // Caps -> Cmd (wire Ctrl)
            assert!(quality.set_keymap_entry(0x38, 0x1D)); // Left Alt -> Cmd (wire Ctrl)
            super::send_physical_key(0x3A, true);
            assert_eq!(rx.try_recv().unwrap().msg, Msg::Key { scan: 0x1D, down: true });
            super::send_physical_key(0x38, true);
            assert!(rx.try_recv().is_err(), "second source sharing dst must not duplicate down");
            super::send_physical_key(0x3A, false);
            assert!(rx.try_recv().is_err(), "releasing first source must keep shared dst held");
            super::send_physical_key(0x38, false);
            assert_eq!(rx.try_recv().unwrap().msg, Msg::Key { scan: 0x1D, down: false });
            assert!(quality.update_display_pref(|p| p.keymap.clear()));
            super::clear_router();
            assert!(rx.is_empty());
        });
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn should_skip_hook_event_matrix() {
        let guard = inject_tag("C", &[2; 32]);
        assert!(!should_skip_hook_event(0, guard, guard, false));
        assert!(!should_skip_hook_event(LLKHF_UP.0, guard, guard, false));
        for flags in [LLKHF_INJECTED.0, LLKHF_LOWER_IL_INJECTED.0, LLKHF_INJECTED.0 | LLKHF_UP.0] {
            assert!(!should_skip_hook_event(flags, 0, guard, false));
            assert!(!should_skip_hook_event(flags, HOOK_TEST_MARK, guard, true));
            assert!(!should_skip_hook_event(flags, inject_tag("A", &[1; 32]), guard, false));
            assert!(should_skip_hook_event(flags, inject_tag("C", &[1; 32]), guard, false));
            assert!(should_skip_hook_event(flags, inject_tag("B", &[2; 32]), guard, false));
            assert!(should_skip_hook_event(flags, guard, guard, true));
            assert!(!should_skip_hook_event(flags, guard, 0, false));
        }
    }

    #[test]
    fn decode_vk_packet_handles_bmp_surrogates_and_ups() {
        let mut pending = None;
        assert_eq!(decode_vk_packet(&mut pending, 0x41, true).as_deref(), Some("A"));
        assert_eq!(decode_vk_packet(&mut pending, 0x41, false), None);
        assert_eq!(decode_vk_packet(&mut pending, 0xDC4B, true), None);
        assert_eq!(decode_vk_packet(&mut pending, 0xD800, true), None);
        assert_eq!(decode_vk_packet(&mut pending, 0xD83D, true), None);
        assert_eq!(decode_vk_packet(&mut pending, 0xD83D, false), None);
        assert_eq!(pending, Some(0xD83D));
        assert_eq!(decode_vk_packet(&mut pending, 0xDC4B, true).as_deref(), Some("👋"));
        assert_eq!(decode_vk_packet(&mut pending, 0xDC4B, false), None);
        assert_eq!(pending, None);
        assert_eq!(decode_vk_packet(&mut pending, 0xD83D, true), None);
        assert_eq!(decode_vk_packet(&mut pending, 0x4E2D, true).as_deref(), Some("中"));
        assert_eq!(pending, None);
        assert_eq!(decode_vk_packet(&mut pending, 0xD83D, true), None);
        assert_eq!(decode_vk_packet(&mut pending, 0x1DC4B, true), None);
        assert_eq!(pending, None);
    }

    #[test]
    fn relative_exit_invalidates_absolute_position_even_at_the_same_point() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let ctrl = crate::view::CtrlTx::new(tx, std::time::Instant::now());
        let state = super::super::WindowState::new(ctrl, (800, 600), true, false);
        let anchor = super::LastPos::Stream(0, 0);
        assert!(state.queue_pointer(anchor, None));
        assert!(!state.queue_pointer(anchor, None));
        state.invalidate_absolute_position();
        assert!(state.last_pos.lock().unwrap().is_none());
        assert!(state.queue_pointer(anchor, None));
        assert!(!state.queue_pointer(anchor, None));
    }

    #[test]
    fn stationary_and_fast_clicks_keep_button_order_across_handoffs() {
        use super::LastPos::{Away, Stream};
        use crate::proto::Msg::{MouseButton, MouseMove};
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let ctrl = crate::view::CtrlTx::new(tx, std::time::Instant::now());
        let s = super::super::WindowState::new(ctrl, (800, 600), true, false);
        let button = |down| MouseButton { button: 0, down };
        let point = Stream(0, u16::MAX);
        s.queue_pointer(point, None);
        s.queue_pointer(point, Some(button(true)));
        s.queue_pointer(point, Some(button(false)));
        s.queue_pointer(Stream(1, 2), Some(button(true)));
        s.queue_pointer(Away, None);
        s.queue_pointer(Away, None);
        s.queue_pointer(Stream(1, 2), Some(button(false)));
        for expected in [
            MouseMove { x: 0, y: u16::MAX }, button(true), button(false),
            MouseMove { x: 1, y: 2 }, button(true), MouseMove { x: 1, y: 2 }, button(false),
        ] {
            assert_eq!(rx.try_recv().unwrap().msg, expected);
        }
        assert!(rx.is_empty());
    }


    #[test]
    fn ordinary_pointer_boundaries_restore_the_next_click() {
        let win = crate::window::current_instance();
        use crate::{proto::MonitorDesc, window};
        // A viewer owns one process-wide WindowState. Isolate it from the other tests.
        const CHILD: &str = "RC_TEST_POINTER_BOUNDARIES";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("ordinary_pointer_boundaries_restore_the_next_click").env(CHILD, "1")
                .output().unwrap();
            assert!(result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "child test: {result:?}");
            return;
        }
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let ctrl = crate::view::CtrlTx::new(tx, std::time::Instant::now());
        let s = window::WindowState::new(ctrl, (800, 600), true, false);
        assert!(win.state.set(s.clone()).is_ok());
        let point = super::LastPos::Stream(27, 43);
        let reanchor = || {
            assert!(s.queue_pointer(point, None));
            assert!(!s.queue_pointer(point, None));
        };
        reanchor();
        window::game_mouse::reset("session/display reset");
        reanchor();
        window::release_on_focus_loss();
        reanchor();
        window::release_remote_keys();
        reanchor();
        window::set_no_display(true);
        reanchor();
        window::set_no_display(false);
        reanchor();
        window::set_privacy_screen(true, String::new(), true, true);
        reanchor();
        window::set_privacy_screen(false, String::new(), true, false);
        reanchor();
        let mut display = MonitorDesc { id: "a".into(), width: 800, height: 600, ..Default::default() };
        window::set_monitors(0, std::slice::from_ref(&display));
        reanchor();
        window::set_monitors(0, std::slice::from_ref(&display));
        assert!(!s.queue_pointer(point, None));
        display.x = -800;
        window::set_monitors(0, std::slice::from_ref(&display));
        reanchor();
        display.id = "b".into();
        window::set_monitors(0, &[display]);
        reanchor();
        window::set_stream((1600, 900));
        reanchor();
        // Hidden, private test HWND. No system cursor movement or real button events.
        unsafe {
            use windows::{core::w, Win32::{Foundation::{LPARAM, WPARAM}, UI::WindowsAndMessaging::*}};
            use std::sync::atomic::Ordering;
            let pic = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), None, WS_POPUP,
                0, 0, 800, 600, None, None, None, None).unwrap();
            win.window.store(pic.0 as isize, Ordering::Relaxed);
            assert!(window::ui_ctx().owner.set(win.clone()).is_ok());
            assert!(window::ui_message(pic, WM_NCCREATE));
            window::picture_proc(pic, WM_CAPTURECHANGED, WPARAM(0), LPARAM(0));
            reanchor();
            let inside = LPARAM(300 << 16 | 400);
            assert!(s.queue_pointer(super::mouse_move(pic, inside).unwrap(), None));
            assert!(!s.queue_pointer(super::mouse_move(pic, inside).unwrap(), None));
            for _ in 0..2 {
                s.queue_pointer(super::mouse_move(pic, LPARAM(800)).unwrap(), None);
                let mut msg = MSG::default();
                assert!(PeekMessageW(&mut msg, Some(pic), window::WM_APP_POINT, window::WM_APP_POINT, PM_REMOVE).as_bool());
            }
            assert!(s.queue_pointer(super::mouse_move(pic, inside).unwrap(), None));
            win.window.store(0, Ordering::Relaxed);
            DestroyWindow(pic).unwrap();
        }
        window::reset_pointer_and_drain(|| {
            assert!(s.last_pos.try_lock().is_err());
            while rx.try_recv().is_ok() {}
        });
        let down = crate::proto::Msg::MouseButton { button: 0, down: true };
        s.queue_pointer(point, Some(down.clone()));
        assert_eq!(rx.try_recv().unwrap().msg, crate::proto::Msg::MouseMove { x: 27, y: 43 });
        assert_eq!(rx.try_recv().unwrap().msg, down);
        assert!(rx.is_empty());
    }

    #[test]
    fn a_pointer_outside_the_client_area_has_left_the_picture() {
        let c = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        assert!(!outside(0, 0, c));
        assert!(!outside(799, 599, c));
        assert!(outside(800, 300, c), "the client area ends before its width");
        assert!(outside(300, 600, c));
        assert!(outside(-1, 300, c));
        let embedded = RECT { top: 43, ..c };
        assert!(outside(400, 42, embedded));
        assert!(!outside(400, 43, embedded));
        assert_eq!(super::super::video_dest((800, 557), (800, 600), 43), embedded);
    }

    #[test]
    fn hook_installs_whenever_captured_and_windowed_keeps_cursor_visible() {
        assert!(should_install_hook(true, false));
        assert!(!should_install_hook(false, true));
        assert!(should_install_hook(true, true));

        assert!(!should_hide_cursor(false));
        assert!(should_hide_cursor(true));
    }

    #[test]
    fn mouse_capture_releases_whenever_no_buttons_are_held() {
        assert!(!should_release_mouse_capture(false, 0));
        assert!(!should_release_mouse_capture(false, 0x01));
        assert!(should_release_mouse_capture(true, 0));
        assert!(should_release_mouse_capture(true, 0x04 | 0x08));
        for bit in [0x01usize, 0x02, 0x10, 0x20, 0x40] {
            assert!(!should_release_mouse_capture(true, bit), "button bit {bit:#x} must keep capture");
            assert!(!should_release_mouse_capture(true, bit | 0x0C));
        }
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop (sends real SendInput to a focused viewer window)"]
    fn nested_send_input_reaches_viewer_without_self_loop() {
        let win = crate::window::current_instance();
        use crate::{inject::Injector, proto::Msg};
        use std::time::{Duration, Instant};
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let ctrl = crate::view::CtrlTx::new(tx, Instant::now());
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);

        // B's viewer connects to C using endpoint 2.
        set_inject_loop_guard(inject_tag("C", &[2; 32]));
        let ui = std::thread::spawn(move || {
            let state = super::super::WindowState::new(ctrl, (320, 240), true, false);
            match super::super::create(state, "issue-70-repro", (320, 240)) {
                Ok(_) => {
                    let _ = ready_tx.send(Ok(()));
                    super::super::run_loop();
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("{e:#}")));
                }
            }
        });

        ready_rx.recv().expect("ui thread exited").expect("window::create failed");

        let viewer = super::super::hwnd();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            unsafe {
                let _ = SetForegroundWindow(viewer);
            }
            let focused = win.state
                .get()
                .is_some_and(|s| s.focused.load(std::sync::atomic::Ordering::Acquire));
            if unsafe { GetForegroundWindow() } == viewer && focused {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            unsafe { GetForegroundWindow() },
            viewer,
            "viewer window failed to become foreground on interactive desktop"
        );
        assert!(
            win.state
                .get()
                .is_some_and(|s| s.focused.load(std::sync::atomic::Ordering::Acquire)),
            "viewer picture window did not process WM_SETFOCUS and install hook"
        );

        // Drain any startup messages (e.g. LockKeys)
        while rx.try_recv().is_ok() {}

        let display = RECT { left: 0, top: 0, right: 320, bottom: 240 };
        let tap = |inj: &mut Injector, scan| {
            assert!(super::active(), "viewer lost foreground or capture before key {scan:#x}");
            inj.key(scan, true);
            std::thread::sleep(Duration::from_millis(15));
            inj.key(scan, false);
            std::thread::sleep(Duration::from_millis(15));
        };
        let mut untagged = Injector::new(display);
        for scan in [0x1Eu16, 0x3B, 0x3C] {
            tap(&mut untagged, scan);
        }
        let mut nested = Injector::new(display).with_extra_info(inject_tag("A", &[1; 32]));
        tap(&mut nested, 0x30); // A -> B -> C
        let mut reciprocal = Injector::new(display).with_extra_info(inject_tag("C", &[3; 32]));
        tap(&mut reciprocal, 0x2E); // C -> B -> C: same device
        let mut local = Injector::new(display).with_extra_info(inject_tag("B", &[2; 32]));
        tap(&mut local, 0x20); // local replay: different device, same endpoint
        assert!(super::active(), "viewer lost foreground or capture before text");
        nested.text("A中👋");

        let mut received = Vec::new();
        let mut text = String::new();
        let drain = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::view::StampedMsg>,
                     received: &mut Vec<(u16, bool)>,
                     text: &mut String| {
            while let Ok(stamped) = rx.try_recv() {
                match stamped.msg {
                    Msg::Key { scan, down } => received.push((scan, down)),
                    Msg::TextInput { text: part } => text.push_str(&part),
                    _ => {}
                }
            }
        };
        let wait_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < wait_deadline {
            drain(&mut rx, &mut received, &mut text);
            if received.len() >= 8 && text == "A中👋" {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // Brief settle to catch any unexpected extra events before closing.
        std::thread::sleep(Duration::from_millis(50));

        super::super::close();
        ui.join().expect("viewer thread failed");
        set_inject_loop_guard(0);
        drain(&mut rx, &mut received, &mut text);
        eprintln!("received Msg::Key events: {received:?}, Msg::TextInput: {text:?}");
        assert_eq!(
            received,
            vec![
                (0x1E, true),
                (0x1E, false),
                (0x3B, true),
                (0x3B, false),
                (0x3C, true),
                (0x3C, false),
                (0x30, true),
                (0x30, false),
            ],
            "only A, F1, F2 and nested B should reach CtrlTx as keys, never C, D or VK_PACKET"
        );
        assert_eq!(text, "A中👋");
    }
}

pub(crate) struct InputState {
    // 0: old/disconnected host; 1: needs initial snapshot; 2: snapshot queued.
    pub(crate) lock_keys: AtomicU8,
    pub(crate) gamepad_resync_epoch: AtomicU64,
    pub(crate) inject_loop_guard: AtomicUsize,
    pub(crate) remote_locked: AtomicBool,
    pub(crate) remote_can_unlock: AtomicBool,
}

impl InputState {
    pub(crate) fn new() -> Self {
        Self {
            lock_keys: AtomicU8::new(0),
            gamepad_resync_epoch: AtomicU64::new(0),
            inject_loop_guard: AtomicUsize::new(0),
            remote_locked: AtomicBool::new(false),
            remote_can_unlock: AtomicBool::new(false),
        }
    }
}
