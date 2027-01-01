//! The viewer's session window: a title bar drawn by toolbar.rs (the window
//! has no system caption; it gives the picture's area to a child window) and
//! below it the picture, a child window the render thread draws into (see
//! present.rs). Mouse events on the picture and keyboard events in the
//! window go to the host.
//! While the window has focus and input is captured, a low-level keyboard
//! hook sends system keys (Win, Alt+Tab, Ctrl+Esc) to the host too.
//! Ctrl+Alt+Shift+Q closes the window (Alt+F4 goes to the host);
//! Ctrl+Alt+Shift+Z releases keyboard and mouse until the picture is clicked;
//! Ctrl+Alt+Shift+Left / Right / 1..9 switch the host's display;
//! Ctrl+Alt+End sends Ctrl+Alt+Del (needs the host's service).

#[allow(unused_imports)]
use std::{
    cell::Cell,
    sync::{
        Arc, LazyLock, Mutex, OnceLock, RwLock, Weak,
        atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
#[allow(unused_imports)]
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem},
            Input::KeyboardAndMouse::{GetFocus, SetCapture, SetFocus},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

#[allow(unused_imports)]
use crate::log;
use crate::{proto::Msg, theme, view::CtrlTx};

mod cursor_state;
mod detached;
mod displays;
pub(crate) mod game_mouse;
mod input;
mod keymap_dialog;
mod notice;
mod unlock_dialog;
mod placement;
mod proc;
mod tab_host;
mod tsf;

#[allow(unused_imports)]
pub(crate) use tab_host::{
    can_detach_tab_monitor, clipboard_bound, close_session, current_host_window_id, current_tab_group,
    current_tab_strip, detach_tab, detach_tab_monitor, find_merge_target, merge_tab, render_host,
    reorder_tab, select_tab, select_tab_monitor,
};

#[allow(unused_imports)]
pub use cursor_state::{
    HostCursorOverlay, host_cursor_overlay, remote_cursor, set_cursor_dump, set_cursor_wake, set_host_cursor,
    take_host_cursor_dirty, viewer_cursor_target_size, wake_present,
};
pub(crate) use detached::{
    START_GRACE, cancel_child_dock, clear_display_dock_preview, detached_display_ids,
    owned_display_window, preview_display_dock, propose_display_dock, track_detached_with_token,
};
#[cfg(test)]
pub use detached::track_detached;
pub use detached::{
    cancel_starting_child, close_all_detached, detached, failed_ids, focus_tracked_child, mark_failed,
    opening_ids, pinned_display, preparing_display, session_group_token, set_detached, set_parent,
    set_session_group_token, show_popout_error, starting_child_shown, this_window,
    tracked_child,
};
pub(crate) use displays::{active_monitor_dpi, can_switch_private, invalidate_dock_roster, supports_dpi};
pub use displays::{
    clear_privacy_error, clear_vdisplay_error, monitors, monitors_list, move_window_to_monitor, no_display,
    on_vdisplay_memory, pending_privacy, pick_monitor, privacy_allowed, privacy_error, privacy_physical, privacy_screen,
    remote_windows, request_privacy_screen, request_remote_windows, reset_session_monitor_dpi,
    reset_vdisplay_memory, select_monitor_index, set_monitor_dpi, set_monitors, set_no_display,
    set_privacy_screen, set_remote_windows, set_stream, set_vdisplay_error, set_vdriver_status,
    toggle_remember_monitor_dpi, toggle_remember_vdisplays, vdisplay_error, vdisplay_memory_supported,
    vdriver_status,
};
#[allow(unused_imports)]
pub use input::{
    HOOK_TEST_MARK, captured, disconnect, enable_lock_keys, gamepad_focus_state, lock_keys_enabled,
    release_mouse_capture, release_remote_keys, remote_can_unlock, remote_locked, request_game_mouse, request_manual_unlock,
    send_chord, send_sas, set_inject_loop_guard, set_remote_lock_state,
};
pub use keymap_dialog::open as open_keymap_dialog;
pub use unlock_dialog::{
    close as close_unlock_dialog, on_result as on_unlock_result, open as open_unlock_dialog,
};
pub use placement::{fullscreen, initial_client_size, toggle_fullscreen};
pub(crate) use placement::{minimize, pinned, toggle_pin, video_dest, video_top_px};

use cursor_state::{clear_built_cursors, handle_app_cursor, refresh_cursor, set_cursor};
use detached::{
    SESSION_CLASS, clear_window_props, hand_off, hand_pointer_in, hands_off_to, init_window_props,
    parent_hwnd, sibling_foreground_state,
};
use displays::{active_display_label, current_monitor_wh};
#[allow(unused_imports)]
use input::{
    active, bump_gamepad_resync, button, capture, clear_router, deactivate, install_hook, key,
    lock_keys_pending, mouse_down_outside_picture, mouse_move, outside, release, release_on_focus_loss,
    releasing_capture, remove_hook, set_focused, should_release_mouse_capture, skip_button_up, sync_lock_keys,
    to_stream,
};
use placement::{
    bring_to_foreground, caption_px, place_picture, resolve_initial_placement, save_current_window_pref,
    show_quietly, toggle_fullscreen_on_ui,
};
pub(crate) use proc::{handle_drop_files, invalidate_caption};
use proc::{picture_proc, wndproc};

#[derive(Clone, Copy, PartialEq, Eq)]
enum LastPos {
    Stream(u16, u16),
    Away,
}

pub struct WindowState {
    pub ctrl: CtrlTx,
    /// Size of the streamed picture, for mapping the pointer.
    stream: Mutex<Option<(u32, u32)>>,
    pub closed: AtomicBool,
    /// Whether the viewer window currently has input focus (gates gamepad polling).
    pub focused: Arc<AtomicBool>,
    input: bool,
    /// Keyboard and mouse go to the host (until Ctrl+Alt+Shift+Z).
    captured: AtomicBool,
    /// The keyboard hook also takes injected events marked `HOOK_TEST_MARK`, and logs (for tests).
    hook_test: bool,
    title: Mutex<String>,
    last_pos: Mutex<Option<LastPos>>,
}

fn valid_stream_size(size: (u32, u32)) -> Option<(u32, u32)> {
    (size.0 > 0 && size.1 > 0).then_some(size)
}

impl WindowState {
    pub fn stream_size(&self) -> Option<(u32, u32)> {
        *self.stream.lock().unwrap()
    }

    pub fn new(ctrl: CtrlTx, stream: (u32, u32), input: bool, hook_test: bool) -> Arc<WindowState> {
        Arc::new(WindowState {
            ctrl,
            stream: Mutex::new(valid_stream_size(stream)),
            closed: AtomicBool::new(false),
            focused: Arc::new(AtomicBool::new(input)),
            input,
            captured: AtomicBool::new(input),
            hook_test,
            title: Mutex::default(),
            last_pos: Mutex::new(None),
        })
    }

    // A reconnect must never drain a move while leaving its coordinate-less button behind.
    fn queue_pointer(&self, pos: LastPos, button: Option<Msg>) -> bool {
        let mut last = self.last_pos.lock().unwrap();
        let changed = *last != Some(pos);
        if changed && let LastPos::Stream(x, y) = pos
            && self.ctrl.send(Msg::MouseMove { x, y }).is_err()
        {
            *last = None;
            return false;
        }
        *last = Some(pos);
        if let Some(msg) = button {
            game_mouse::record_sent(&msg);
            if self.ctrl.send(msg).is_err() {
                *last = None;
                return false;
            }
        }
        drop(last);
        if changed {
            set_host_cursor(None);
        }
        changed
    }

    fn invalidate_absolute_position(&self) {
        self.last_pos.lock().unwrap().take();
    }
}

pub(crate) fn invalidate_absolute_position() {
    let win = current_instance();
    if let Some(s) = win.state.get() {
        s.invalidate_absolute_position();
    }
}

pub fn show_host_notice(msg: String) {
    let win = current_instance();
    *win.pending_host_notice.lock().unwrap() = Some(msg);
    let h = win.window.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_APP_HOST_NOTICE, WPARAM(0), LPARAM(0));
        }
    }
}

pub(crate) fn reset_pointer_and_drain(drain: impl FnOnce()) {
    let win = current_instance();
    let mut position = win.state.get().map(|s| s.last_pos.lock().unwrap());
    if let Some(last) = &mut position {
        **last = None;
    }
    drain();
}

#[cfg(feature = "preview")]
pub fn set_preview_mode() {
    let win = current_instance();
    win.preview_mode.store(true, Ordering::Relaxed);
}

/// The host's cursor changed.
const WM_APP_CURSOR: u32 = WM_APP + 2;
/// Posted by `toggle_fullscreen()` when called off the UI thread.
const WM_APP_FULLSCREEN: u32 = WM_APP + 3;
/// A drag that left another window's picture is over the window this lands on:
/// wparam and lparam hold the screen point.
const WM_APP_POINT: u32 = WM_APP + 4;
const WM_APP_GAME_MOUSE: u32 = WM_APP + 5;
const WM_APP_LOCK_KEYS: u32 = WM_APP + 6;
const WM_APP_PICK_MONITOR: u32 = WM_APP + 7;
const WM_APP_SESSION_SHORTCUT: u32 = WM_APP + 8;
const WM_APP_REVEAL: u32 = WM_APP + 9;
const WM_APP_UNLOCK_DIALOG: u32 = WM_APP + 10;
const WM_APP_CAPTION_MODE: u32 = WM_APP + 11;
const WM_APP_REFRESH_TITLE: u32 = WM_APP + 12;
const WM_APP_PICTURE_READY: u32 = WM_APP + 13;
const WM_APP_GAME_MOUSE_ON: u32 = WM_APP + 14;
const WM_APP_GAME_MOUSE_OFF: u32 = WM_APP + 15;
const WM_APP_DOCK_CLOSE: u32 = WM_APP + 16;
const WM_APP_HOST_NOTICE: u32 = WM_APP + 17;
const WM_APP_KEYMAP_DIALOG: u32 = WM_APP + 18;

// Shared registered-message and profile contract with the lobby tray.
use crate::hotkeys::win as hotkey_win;
const BOSS_HIDDEN_PROP: PCWSTR = w!("remote-control.boss-hidden");
#[derive(Default)]
struct ViewerProfile {
    identity: OnceLock<(usize, std::path::PathBuf)>,
    keyboard_prefs: RwLock<crate::hotkeys::KeyboardPrefs>,
    passthrough_paused: AtomicBool,
    boss_available: AtomicBool,
}
pub(crate) struct WindowUi {
    pub(crate) boss_show: Cell<Option<(SHOW_WINDOW_CMD, bool)>>,
    pending_reveal: Cell<Option<(bool, bool)>>,
    pinned: Cell<bool>,
    pub(crate) start_fullscreen_after_boss: Cell<bool>,
    pub(crate) suppress_initial_dpi_resize: Cell<bool>,
}

impl WindowUi {
    pub(crate) fn new() -> Self {
        Self {
            boss_show: Cell::new(None),
            pending_reveal: Cell::new(None),
            pinned: Cell::new(false),
            start_fullscreen_after_boss: Cell::new(false),
            suppress_initial_dpi_resize: Cell::new(false),
        }
    }
}

pub(crate) fn init_hotkeys(key: &std::path::Path) {
    let win = current_instance();
    let _ = win.profile.identity.set((hotkey_win::profile_hash(key), crate::store::settings_path(key)));
    refresh_boss_available();
    reload_hotkeys();
}

pub(super) fn refresh_boss_available() {
    let win = current_instance();
    let available = win.profile.identity.get().is_some_and(|(hash, _)| hotkey_win::find_tray_window(*hash).is_some());
    win.profile.boss_available.store(available, Ordering::Relaxed);
}

pub(crate) fn boss_available() -> bool {
    current_instance().profile.boss_available.load(Ordering::Relaxed)
}

fn reload_hotkeys() {
    refresh_boss_available();
    let win = current_instance();
    if let Some((_, path)) = win.profile.identity.get() {
        let next = match crate::store::Settings::load_read_only(path) {
            Ok(settings) => settings.keyboard_prefs(),
            Err(e) => { crate::log!("viewer hotkeys: {e:#}"); return; }
        };
        *win.profile.keyboard_prefs.write().unwrap() = next;
        if game_mouse::active() { show_title(hwnd()); } else { crate::toolbar::refresh(); }
    }
}

pub(crate) fn viewer_keyboard_prefs() -> crate::hotkeys::KeyboardPrefs {
    let win = current_instance();
    let mut prefs = *win.profile.keyboard_prefs.read().unwrap();
    if win.profile.passthrough_paused.load(Ordering::Relaxed) {
        prefs.local_passthrough = crate::hotkeys::LocalPassthrough::EMPTY;
    }
    prefs
}

pub(crate) fn viewer_hotkeys() -> crate::hotkeys::Hotkeys {
    current_instance().profile.keyboard_prefs.read().unwrap().actions
}

pub(crate) fn viewer_configured_passthrough() -> crate::hotkeys::LocalPassthrough {
    current_instance().profile.keyboard_prefs.read().unwrap().local_passthrough
}

pub(crate) fn local_passthrough_paused() -> bool {
    current_instance().profile.passthrough_paused.load(Ordering::Relaxed)
}

pub(crate) fn toggle_local_passthrough_enabled() -> bool {
    let win = current_instance();
    if win.profile.keyboard_prefs.read().unwrap().local_passthrough.is_empty() {
        return false;
    }
    win.profile.passthrough_paused.fetch_xor(true, Ordering::Relaxed);
    true
}

pub(crate) fn boss_hidden() -> bool {
    let win = current_instance();
    win.boss_hidden.load(Ordering::Acquire)
}

pub(crate) fn boss_hide_epoch() -> u64 {
    current_instance().boss_hidden.epoch()
}

fn starting_boss_hidden() -> bool {
    let hash = current_instance().profile.identity.get().map_or(0, |p| p.0);
    let hidden = |hwnd| unsafe { !GetPropW(hwnd, BOSS_HIDDEN_PROP).is_invalid() };
    if let Some(tray) = hotkey_win::find_tray_window(hash) {
        return hidden(tray);
    }
    let parent = HWND(parent_hwnd() as *mut _);
    hotkey_win::window_matches_profile(parent, hash) && hidden(parent)
}

fn ask_tray_to_toggle_boss() {
    let hash = current_instance().profile.identity.get().map_or(0, |p| p.0);
    let msg = hotkey_win::wm_boss_toggle();
    if msg != 0 && let Some(tray) = hotkey_win::find_tray_window(hash)
        && let Err(err) = unsafe { PostMessageW(Some(tray), msg, WPARAM(0), LPARAM(hash as isize)) }
    {
        log!("boss shortcut: could not notify the lobby tray: {err}");
    }
}

fn set_boss_window_prop(hwnd: HWND, hidden: bool) {
    unsafe {
        if hidden {
            if let Err(err) = SetPropW(hwnd, BOSS_HIDDEN_PROP, Some(windows::Win32::Foundation::HANDLE(1 as *mut _))) {
                log!("boss window state: {err}");
            }
        } else {
            let _ = RemovePropW(hwnd, BOSS_HIDDEN_PROP);
        }
    }
}

fn sync_boss_window(hwnd: HWND, hidden: bool) {
    let win = current_instance();
    let native_ctx = ui_ctx();
    if win.boss_hidden.swap(hidden, Ordering::AcqRel) == hidden {
        return;
    }
    tab_host::sync_boss_hidden(hwnd, hidden);
    invalidate_absolute_position();
    set_boss_window_prop(hwnd, hidden);
    if hidden {
        if unsafe { IsWindowVisible(hwnd).as_bool() } {
            let command = if unsafe { IsIconic(hwnd).as_bool() } { SW_SHOWMINNOACTIVE } else { SW_SHOWNA };
            native_ctx.local.boss_show.set(Some((command, unsafe { GetForegroundWindow() == hwnd })));
            release_on_focus_loss();
            remove_hook();
            release_mouse_capture();
            game_mouse::manual_release(false);
            crate::toolbar::dismiss();
            unlock_dialog::hide_for_boss();
            keymap_dialog::hide();
            crate::audio::config::set_boss_muted(true);
            unsafe { let _ = ShowWindow(hwnd, SW_HIDE); }
        } else {
            unlock_dialog::hide_for_boss();
            keymap_dialog::hide();
            crate::audio::config::set_boss_muted(true);
        }
    } else {
        crate::audio::config::set_boss_muted(false);
        if let Some((command, focus)) = native_ctx.local.boss_show.take() {
            unsafe {
                let _ = ShowWindow(hwnd, command);
                if native_ctx.local.start_fullscreen_after_boss.take() {
                    toggle_fullscreen_on_ui(hwnd);
                }
                if focus && command != SW_SHOWMINNOACTIVE {
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
    }
    crate::toolbar::refresh();
}

pub fn mark_frame_shown() {
    let win = current_instance();
    win.has_frame.store(true, Ordering::Release);
    game_mouse::replay_hint();
}

/// Registers a callback invoked on `WM_SIZE` to wake the render thread immediately.
pub fn set_resize_wake(cb: Arc<dyn Fn() + Send + Sync>) {
    let win = current_instance();
    *win.resize_wake.lock().unwrap() = Some(cb);
}

pub fn try_send_ctrl(msg: Msg) -> bool {
    let win = current_instance();
    win.state.get().is_some_and(|s| s.ctrl.send(msg).is_ok())
}

pub fn send_ctrl(msg: Msg) {
    let _ = try_send_ctrl(msg);
}

pub fn is_closed() -> bool {
    let win = current_instance();
    win.state.get().is_some_and(|s| s.closed.load(Ordering::Acquire))
}

/// The picture's window (null before and after).
pub fn picture() -> HWND {
    let win = current_instance();
    HWND(win.picture.load(Ordering::Relaxed) as *mut _)
}

fn hwnd() -> HWND {
    let win = current_instance();
    HWND(win.window.load(Ordering::Relaxed) as *mut _)
}

/// The host's name, as the title bar shows it. In a detached display window,
/// appends the currently streamed display name so it tracks display switches.
pub fn name() -> String {
    let win = current_instance();
    let base = win.state.get().map(|s| s.title.lock().unwrap().clone()).unwrap_or_default();
    if game_mouse::active() {
        return format!("{base} · {}", game_mouse::how_to_leave());
    }
    if detached()
        && let Some(disp) = active_display_label()
    {
        return if base.is_empty() { disp } else { format!("{base} · {disp}") };
    }
    base
}

/// Detached child window caption parts `(base_title, is_virtual, short_number)` when not in game-mouse mode.
pub(crate) fn detached_caption_badge() -> Option<(String, bool, String)> {
    if !detached() || game_mouse::active() {
        return None;
    }
    let (is_virtual, num) = displays::active_display_badge()?;
    let base = current_instance()
        .state
        .get()
        .map(|s| s.title.lock().unwrap().clone())
        .unwrap_or_default();
    Some((base, is_virtual, num))
}

/// Sets the title, with the capture state in front.
fn set_title(hwnd: HWND, title: &str) {
    let win = current_instance();
    if let Some(s) = win.state.get() {
        *s.title.lock().unwrap() = title.to_string();
    }
    show_title(hwnd);
}

/// The title (for the taskbar), and the title bar drawn again.
fn show_title(hwnd: HWND) {
    unsafe {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(name()));
    }
    crate::toolbar::refresh();
}

/// Keyboard and mouse may go to the host (not watching only).
pub fn input() -> bool {
    let win = current_instance();
    win.state.get().is_some_and(|s| s.input)
}

/// Closes the active session (or standalone session window) from any thread.
pub fn close() {
    let win = current_instance();
    let sid = win.session_id.load(Ordering::Acquire);
    if sid != 0 {
        tab_host::close_session(crate::tabs::SessionId(sid));
        return;
    }
    unsafe {
        let hwnd = hwnd();
        if !hwnd.is_invalid() { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
    }
}

fn send(m: Msg) {
    let win = current_instance();
    // A low-level keyboard callback can preempt the posted connection-ready message.
    if matches!(m, Msg::Key { .. }) && lock_keys_pending() {
        sync_lock_keys();
    }
    if game_mouse::active() {
        game_mouse::flush();
    }
    if let Some(s) = win.state.get()
        && s.input
    {
        game_mouse::record_sent(&m);
        let _ = s.ctrl.send(m);
    }
}

/// Opens the window with a picture of `client` pixels under the title bar;
/// returns the picture's window, which the render thread draws into.
pub fn create(state: Arc<WindowState>, title: &str, client: (u32, u32)) -> Result<HWND> {
    let win = PRIMARY.clone();
    win.bind_sessions(crate::quality::current(), crate::audio::config::current())?;
    BOUND.set(Some(win));
    open_on_ui(state, title, client, true)
}

fn open_on_ui(state: Arc<WindowState>, title: &str, client: (u32, u32), show: bool) -> Result<HWND> {
    let win = current_instance();
    if win.state.set(state).is_err() {
        bail!("this viewer instance already owns a window");
    }
    open_existing_session_window(title, client, show, None)
}

fn open_existing_session_window(
    title: &str,
    client: (u32, u32),
    show: bool,
    pos: Option<RECT>,
) -> Result<HWND> {
    let win = current_instance();
    let native_ctx = ui_ctx();
    if !tab_host::is_shared_ui_thread() && native_ctx.owner.set(win.clone()).is_err() {
        bail!("UI thread already owns a viewer");
    }
    win.has_frame.store(false, Ordering::Release);
    win.embedded_caption.store(false, Ordering::Release);
    *win.caption_snapshot.lock().unwrap() = None;
    win.caption_dirty.store(false, Ordering::Release);
    unsafe {
        let inst = GetModuleHandleW(None)?;
        // One copy of the name: `is_session_window` tells this program's windows
        // apart by it, and a window registered under another name would silently
        // stop taking a drag from its siblings.
        let class = HSTRING::from(SESSION_CLASS);
        let class_ptr = PCWSTR(class.as_ptr());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            lpszClassName: class_ptr,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: theme::icon(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let pic_class = w!("remote-control-picture");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(picture_proc),
            hInstance: inst.into(),
            lpszClassName: pic_class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let dpi = match pos {
            Some(rc) => placement::dpi_for_rect(rc),
            None => match GetDpiForSystem() { 0 => 96, d => d },
        };
        let (w, h) = (client.0 as i32, client.1 as i32);
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
        AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE::default(), dpi)?;
        // The title bar is client area: no frame above it, only below.
        let caption = crate::gdi::scale_dpi(dpi)(crate::toolbar::CAPTION);
        let default_w = r.right - r.left;
        let default_h = caption + h + (r.bottom - h);
        let (mut win_x, mut win_y, mut win_w, mut win_h, mut start_maximized, mut start_fullscreen) =
            resolve_initial_placement(default_w, default_h);
        if let Some(rc) = pos {
            win_x = rc.left;
            win_y = rc.top;
            win_w = rc.right - rc.left;
            win_h = rc.bottom - rc.top;
            start_maximized = false;
            start_fullscreen = false;
        }
        struct SuppressDpiResize<'a>(&'a Cell<bool>);
        impl Drop for SuppressDpiResize<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }
        let dpi_guard = (win_x != windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT).then(|| {
            native_ctx.local.suppress_initial_dpi_resize.set(true);
            SuppressDpiResize(&native_ctx.local.suppress_initial_dpi_resize)
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_ptr,
            &HSTRING::from(title),
            style,
            win_x,
            win_y,
            win_w,
            win_h,
            None,
            None,
            Some(inst.into()),
            None,
        )?;
        struct Opening(HWND);
        impl Drop for Opening {
            fn drop(&mut self) {
                if !self.0.is_invalid() {
                    unsafe { let _ = DestroyWindow(self.0); }
                }
            }
        }
        let mut opening = Opening(hwnd);
        win.window.store(hwnd.0 as isize, Ordering::Release);
        init_window_props(hwnd);
        if let Some(&(hash, _)) = win.profile.identity.get() {
            hotkey_win::set_window_profile(hwnd, hash);
            reload_hotkeys();
        }
        let pic = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            pic_class,
            None,
            WS_CHILD | WS_VISIBLE,
            0,
            caption,
            w,
            h,
            Some(hwnd),
            None,
            Some(inst.into()),
            None,
        )?;
        win.picture.store(pic.0 as isize, Ordering::Relaxed);
        *native_ctx.tsf.borrow_mut() = tsf::TsfHost::new(
            pic,
            Box::new(move |text| {
                if tab_host::is_shared_ui_thread() {
                    let owner = GetWindowLongPtrW(pic, GWLP_USERDATA);
                    if let Some((ui, session)) = tab_host::lookup_by_ctx_ptr(owner) {
                        with_ui_and_session(ui, session, || input::send_tsf_text(text));
                    }
                } else {
                    input::send_tsf_text(text);
                }
            }),
        );
        // File drops are enabled by the toolbar after it has the current transfer capabilities.
        // Coloured while still hidden, so the wrong frame tone never flashes.
        theme::viewer_frame(hwnd, crate::toolbar::caption_bg());
        theme::system_corners(hwnd);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        drop(dpi_guard);
        crate::toolbar::try_create(hwnd)?;
        crate::toolbar::refresh();
        place_picture(hwnd);
        set_title(hwnd, title);
        // A window popped out of another one opens only once it is connected,
        // long after the user asked for it: take the front only while that
        // window still has it, and otherwise appear without taking it away from
        // whatever the user is doing by then.
        let starts_hidden = starting_boss_hidden();
        if starts_hidden {
            win.boss_hidden.store(true, Ordering::Relaxed);
            set_boss_window_prop(hwnd, true);
            if show {
                native_ctx.local.start_fullscreen_after_boss.set(start_fullscreen);
                native_ctx.local.boss_show.set(Some((if start_maximized { SW_SHOWMAXIMIZED } else { SW_SHOWNA }, false)));
            }
            crate::audio::config::set_boss_muted(true);
        }
        if !show { native_ctx.local.pending_reveal.set(Some((start_maximized, start_fullscreen))); }
        let parent = parent_hwnd();
        if show && !starts_hidden {
            if parent != 0 && GetForegroundWindow() != HWND(parent as *mut _) {
                show_quietly(hwnd, start_maximized);
            } else {
                bring_to_foreground(hwnd, start_maximized);
            }
        }
        if show && start_fullscreen && !starts_hidden {
            toggle_fullscreen_on_ui(hwnd);
        }
        let _ = PostMessageW(Some(hwnd), WM_APP_UNLOCK_DIALOG, WPARAM(0), LPARAM(0));
        let _ = PostMessageW(Some(hwnd), WM_APP_KEYMAP_DIALOG, WPARAM(0), LPARAM(0));
        opening.0 = HWND::default();
        Ok(pic)
    }
}

fn reveal_on_ui(hwnd: HWND) {
    let ctx = ui_ctx();
    if let Some((maximized, full)) = ctx.local.pending_reveal.take() {
        if boss_hidden() {
            ctx.local.boss_show.set(Some((if maximized { SW_SHOWMAXIMIZED } else { SW_SHOWNA }, false)));
            ctx.local.start_fullscreen_after_boss.set(full);
        } else {
            bring_to_foreground(hwnd, maximized);
            if full { toggle_fullscreen_on_ui(hwnd); }
        }
    }
}

/// Runs the message loop until the window is closed.
pub fn run_loop() {
    unsafe {
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                0 => break,
                -1 => { log!("viewer message loop: {}", std::io::Error::last_os_error()); break; }
                _ => {
                    if crate::toolbar::wants_keyboard() || unlock_dialog::wants_msg(&msg) {
                        let _ = TranslateMessage(&msg);
                    }
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

// Native handles, GDI resources and mutable UI objects never leave their owning UI thread.
pub(crate) struct ViewerUiCtx {
    owner: std::cell::OnceCell<Arc<WindowInstance>>,
    pub(crate) local: WindowUi,
    pub(crate) input: input::InputUi,
    pub(crate) notice: notice::NoticeState,
    pub(crate) unlock: unlock_dialog::UnlockDialogState,
    pub(crate) keymap: keymap_dialog::KeymapDialogState,
    pub(crate) game: game_mouse::GameMouseUi,
    pub(crate) cursor: cursor_state::CursorUi,
    pub(crate) toolbar: crate::toolbar::ToolbarUi,
    pub(crate) tsf: std::cell::RefCell<Option<tsf::TsfHost>>,
}

impl ViewerUiCtx {
    fn new() -> Self {
        Self {
            owner: Default::default(),
            local: WindowUi::new(),
            input: input::InputUi::new(),
            notice: notice::NoticeState::new(),
            unlock: unlock_dialog::UnlockDialogState::new(),
            keymap: keymap_dialog::KeymapDialogState::new(),
            game: game_mouse::GameMouseUi::new(),
            cursor: cursor_state::CursorUi::new(),
            toolbar: crate::toolbar::ToolbarUi::new(),
            tsf: std::cell::RefCell::new(None),
        }
    }
}

pub(crate) fn set_clipboard_fence(clip: crate::clipsync::ViewerClipboard) {
    *current_instance().clipboard_fence.lock().unwrap() = Some(clip);
}

pub(super) fn wait_clipboard_paste_fence() {
    let clip = current_instance().clipboard_fence.lock().unwrap().clone();
    if let Some(clip) = clip {
        clip.wait_clip_seq(Duration::from_millis(50));
    }
}

pub(super) fn sync_tsf_active() {
    let should_be_active = input::active()
        && unsafe { GetFocus() } == picture()
        && !crate::toolbar::wants_keyboard()
        && !crate::toolbar::has_popup()
        && !crate::toolbar::has_modal_popup()
        && !unlock_dialog::is_active()
        && !keymap_dialog::is_active();
    if let Some(tsf) = ui_ctx().tsf.borrow().as_ref() {
        tsf.set_active(should_be_active);
    }
}

type Sessions = (Arc<crate::quality::QualitySession>, Arc<crate::audio::config::AudioSession>);

pub(crate) struct CaptionPixels {
    pub(crate) version: u64,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) bgra: Vec<u8>,
}

pub(crate) struct BossHiddenState {
    hidden: AtomicBool,
    hide_epoch: AtomicU64,
    local: Weak<crate::view::ViewLocal>,
}

impl BossHiddenState {
    fn new(local: &Arc<crate::view::ViewLocal>) -> Self {
        Self { hidden: AtomicBool::new(false), hide_epoch: AtomicU64::new(0), local: Arc::downgrade(local) }
    }

    pub(crate) fn load(&self, _ordering: Ordering) -> bool {
        self.hidden.load(Ordering::Acquire)
    }

    pub(crate) fn store(&self, hidden: bool, ordering: Ordering) {
        let _ = self.swap(hidden, ordering);
    }

    pub(crate) fn swap(&self, hidden: bool, _ordering: Ordering) -> bool {
        let old = self.hidden.swap(hidden, Ordering::AcqRel);
        if old != hidden && hidden {
            let epoch = self.hide_epoch.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
            if let Some(local) = self.local.upgrade() { local.invalidate_warm_frame(epoch); }
        }
        old
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.hide_epoch.load(Ordering::Acquire)
    }
}

pub struct WindowInstance {
    pub(crate) local: Arc<crate::view::ViewLocal>,
    pub(crate) session_id: AtomicU64,
    pub(crate) host_window_id: AtomicU64,
    pub(crate) tab_visible: Arc<AtomicBool>,
    pub(crate) tab_clipboard: OnceLock<crate::clipsync::TabClipboard>,
    clipboard_fence: Mutex<Option<crate::clipsync::ViewerClipboard>>,
    pub(crate) unlock: unlock_dialog::UnlockState,
    pub(crate) keymap: keymap_dialog::KeymapState,
    pub(crate) render_target: Mutex<Option<crate::view::decode::RenderTarget>>,
    lifecycle: Mutex<(Option<Result<(), String>>, bool)>,
    lifecycle_changed: std::sync::Condvar,
    closing: tokio::sync::watch::Sender<bool>,
    profile: ViewerProfile,
    sessions: OnceLock<Sessions>, // The legacy primary can receive connection events before start().
    state: OnceLock<Arc<WindowState>>,
    window: AtomicIsize,
    embedded_caption: AtomicBool,
    pub(crate) caption_snapshot: Mutex<Option<Arc<CaptionPixels>>>,
    pub(crate) caption_dirty: AtomicBool,
    /// The picture child, including the caption when hardware composition is active.
    picture: AtomicIsize,
    #[cfg(feature = "preview")]
    preview_mode: AtomicBool,
    /// True once DXGI `Presenter` has presented at least one video frame into `PICTURE`.
    /// Until then, `picture_proc` paints a clean dark canvas in `WM_PAINT` so the
    /// uninitialized child window never shows solid white or lets background windows bleed through.
    has_frame: AtomicBool,
    /// Callback invoked on `WM_SIZE` to wake the render thread immediately.
    resize_wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pending_host_notice: Mutex<Option<String>>,
    boss_hidden: BossHiddenState,
    pub(crate) input: input::InputState,
    pub(crate) game: game_mouse::GameMouseState,
    pub(crate) displays: displays::DisplaysState,
    detached: detached::DetachedManager,
    placement: placement::PlacementState,
    pub(crate) cursor: cursor_state::CursorState,
    pub(crate) toolbar: Arc<crate::toolbar::ToolbarInstance>,
}

impl WindowInstance {
    fn empty() -> Self {
        let local = Arc::new(crate::view::ViewLocal::default());
        Self {
            profile: ViewerProfile::default(),
            local: local.clone(),
            session_id: AtomicU64::new(0),
            host_window_id: AtomicU64::new(0),
            tab_visible: Arc::new(AtomicBool::new(true)),
            tab_clipboard: OnceLock::new(),
            clipboard_fence: Mutex::new(None),
            unlock: unlock_dialog::UnlockState::new(),
            keymap: keymap_dialog::KeymapState::new(),
            render_target: Mutex::new(None),
            lifecycle: Default::default(),
            lifecycle_changed: Default::default(),
            closing: tokio::sync::watch::channel(false).0,
            sessions: OnceLock::new(),
            state: OnceLock::new(),
            window: AtomicIsize::new(0),
            picture: AtomicIsize::new(0),
            embedded_caption: AtomicBool::new(false),
            caption_snapshot: Mutex::new(None),
            caption_dirty: AtomicBool::new(false),
            #[cfg(feature = "preview")]
            preview_mode: AtomicBool::new(false),
            has_frame: AtomicBool::new(false),
            resize_wake: Mutex::new(None),
            pending_host_notice: Mutex::new(None),
            boss_hidden: BossHiddenState::new(&local),
            input: input::InputState::new(),
            game: game_mouse::GameMouseState::new(),
            displays: displays::DisplaysState::new(),
            detached: detached::DetachedManager::new(),
            placement: placement::PlacementState::new(),
            cursor: cursor_state::CursorState::new(),
            toolbar: Arc::new(crate::toolbar::ToolbarInstance::new()),
        }
    }

    fn bind_sessions(&self, quality: Arc<crate::quality::QualitySession>, audio: Arc<crate::audio::config::AudioSession>) -> Result<()> {
        let mut q = quality.toolbar.lock().unwrap();
        let mut a = audio.toolbar.lock().unwrap();
        if q.upgrade().is_some() || a.upgrade().is_some() { bail!("session already attached to a viewer"); }
        if self.sessions.set((quality.clone(), audio.clone())).is_err() { bail!("viewer already bound"); }
        *q = Arc::downgrade(&self.toolbar);
        *a = Arc::downgrade(&self.toolbar);
        Ok(())
    }

    pub(crate) fn quality(&self) -> Arc<crate::quality::QualitySession> {
        self.sessions.get().expect("unbound window").0.clone()
    }

    pub(crate) fn audio(&self) -> Arc<crate::audio::config::AudioSession> {
        self.sessions.get().expect("unbound window").1.clone()
    }

    pub(crate) fn is_tab_visible(&self) -> bool {
        self.tab_visible.load(Ordering::Acquire)
    }

    fn accepts_input(&self) -> bool {
        self.session_id.load(Ordering::Acquire) == 0
            || (self.is_tab_visible() && self.has_frame.load(Ordering::Acquire))
    }
}

// Only the old view/lobby entry points use the primary. Explicit windows never replace it.
static PRIMARY: LazyLock<Arc<WindowInstance>> = LazyLock::new(|| Arc::new(WindowInstance::empty()));
thread_local! {
    static BOUND: std::cell::RefCell<Option<Arc<WindowInstance>>> = const { std::cell::RefCell::new(None) };
    static DEFAULT_UI: std::rc::Rc<ViewerUiCtx> = std::rc::Rc::new(ViewerUiCtx::new());
    static UI: std::cell::RefCell<Option<std::rc::Rc<ViewerUiCtx>>> = const { std::cell::RefCell::new(None) };
}

tokio::task_local! { static TASK_WINDOW: Option<Arc<WindowInstance>>; }

pub(crate) fn bound_instance() -> Option<Arc<WindowInstance>> {
    BOUND.with_borrow(Clone::clone).or_else(|| TASK_WINDOW.try_with(Clone::clone).ok().flatten())
}

pub(crate) fn bound_handle() -> Option<ViewerWindowHandle> { bound_instance().map(ViewerWindowHandle) }

pub(crate) fn task<F: std::future::Future>(f: F) -> impl std::future::Future<Output = F::Output> {
    TASK_WINDOW.scope(bound_instance(), f)
}
pub(crate) fn current_instance() -> Arc<WindowInstance> { bound_instance().unwrap_or_else(|| PRIMARY.clone()) }
pub(crate) fn ui_ctx() -> std::rc::Rc<ViewerUiCtx> {
    UI.with_borrow(Clone::clone).unwrap_or_else(|| DEFAULT_UI.with(Clone::clone))
}

pub(super) fn with_ui_and_session<R>(
    ui: std::rc::Rc<ViewerUiCtx>,
    session: Arc<WindowInstance>,
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<std::rc::Rc<ViewerUiCtx>>, Option<Arc<WindowInstance>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            UI.set(self.0.take());
            BOUND.set(self.1.take());
        }
    }
    let _restore = Restore(UI.replace(Some(ui)), BOUND.replace(Some(session)));
    f()
}

// All HWNDs of a TabWindow share one ViewerUiCtx; on the shared viewer-ui thread,
// GWLP_USERDATA identifies that TabWindow's Rc<ViewerUiCtx> and routes to its active TabSession.
pub(crate) fn dispatch_ui(
    hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM,
    proc: unsafe fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
) -> LRESULT {
    if tab_host::is_shared_ui_thread() {
        let owner_ptr = unsafe {
            if msg == WM_NCCREATE {
                let current_ptr = std::rc::Rc::as_ptr(&ui_ctx()) as isize;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, current_ptr);
                current_ptr
            } else {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                if msg == WM_NCDESTROY && ptr != 0 {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                }
                ptr
            }
        };
        if let Some((ui, session)) = tab_host::lookup_by_ctx_ptr(owner_ptr) {
            return with_ui_and_session(ui, session, || unsafe { proc(hwnd, msg, wp, lp) });
        }
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    let ctx = ui_ctx();
    if let Some(instance) = ctx.owner.get()
        && ui_message(hwnd, msg)
    {
        if BOUND.with_borrow(|bound| bound.as_ref().is_some_and(|w| Arc::ptr_eq(w, instance))) {
            return unsafe { proc(hwnd, msg, wp, lp) };
        }
        return ViewerWindowHandle(instance.clone()).with(|| unsafe { proc(hwnd, msg, wp, lp) });
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub(super) fn ui_message(hwnd: HWND, msg: u32) -> bool {
    let ctx = ui_ctx();
    unsafe {
        let owner = std::rc::Rc::as_ptr(&ctx) as isize;
        if msg == WM_NCCREATE { SetWindowLongPtrW(hwnd, GWLP_USERDATA, owner); }
        let matches = GetWindowLongPtrW(hwnd, GWLP_USERDATA) == owner;
        if matches && msg == WM_NCDESTROY { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0); }
        matches
    }
}

#[derive(Clone)]
pub struct ViewerWindowHandle(Arc<WindowInstance>);

impl ViewerWindowHandle {
    /// Scope synchronous session callbacks on worker threads; UI-only functions still belong on the UI thread.
    pub fn with<R>(&self, f: impl FnOnce() -> R) -> R {
        struct Restore(Option<Arc<WindowInstance>>);
        impl Drop for Restore { fn drop(&mut self) { BOUND.set(self.0.take()); } }
        let _restore = Restore(BOUND.replace(Some(self.0.clone())));
        f()
    }

    pub fn picture(&self) -> HWND { HWND(self.0.picture.load(Ordering::Acquire) as *mut _) }
    pub(crate) fn notify_caption_mode(&self) {
        let owner = HWND(self.0.window.load(Ordering::Acquire) as *mut _);
        if !owner.is_invalid() {
            unsafe { let _ = PostMessageW(Some(owner), WM_APP_CAPTION_MODE, WPARAM(0), LPARAM(0)); }
        }
    }

    pub fn close(&self) {
        self.0.closing.send_replace(true);
        let sid = self.0.session_id.load(Ordering::Acquire);
        if sid != 0 {
            tab_host::close_session(crate::tabs::SessionId(sid));
        } else {
            self.with(close);
        }
    }

    pub(crate) async fn cancelled(&self) {
        let mut closed = self.0.closing.subscribe();
        let _ = closed.wait_for(|v| *v).await;
    }

    pub(crate) fn failed(&self) -> bool {
        self.0.lifecycle.lock().unwrap().0.as_ref().is_some_and(|result| result.is_err())
    }

    pub fn ready(&self) -> Result<()> {
        let state = self.0.lifecycle_changed.wait_while(self.0.lifecycle.lock().unwrap(), |s| s.0.is_none()).unwrap();
        state.0.as_ref().unwrap().clone().map_err(anyhow::Error::msg)
    }

    pub fn reveal(&self) {
        let sid = self.0.session_id.load(Ordering::Acquire);
        if sid != 0 {
            tab_host::reveal_session(crate::tabs::SessionId(sid));
            return;
        }
        self.with(|| unsafe { let _ = PostMessageW(Some(hwnd()), WM_APP_REVEAL, WPARAM(0), LPARAM(0)); });
    }

    pub fn wait_closed(&self) {
        drop(self.0.lifecycle_changed.wait_while(self.0.lifecycle.lock().unwrap(), |s| !s.1).unwrap());
    }

    pub fn present_pacing(&self) -> (bool, u32) {
        let fs = self.with(fullscreen);
        let own = self.0.quality().own_refresh(fs);
        let latency = if own && !fs { 1 } else { 2 };
        (own, latency)
    }

    pub(crate) fn session_id(&self) -> Option<crate::tabs::SessionId> {
        let id = self.0.session_id.load(Ordering::Acquire);
        (id != 0).then_some(crate::tabs::SessionId(id))
    }

    #[cfg(test)]
    pub(crate) fn host_window_id(&self) -> Option<crate::tabs::HostWindowId> {
        let id = self.0.host_window_id.load(Ordering::Acquire);
        (id != 0).then_some(crate::tabs::HostWindowId(id))
    }

    pub(crate) fn tab_visible_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.0.tab_visible)
    }

    pub(crate) fn tab_clipboard(&self) -> Option<crate::clipsync::TabClipboard> {
        self.0.tab_clipboard.get().cloned()
    }

    pub(crate) fn connected(&self) {
        if let Some(sid) = self.session_id() {
            tab_host::connected(sid);
        }
    }

    pub(crate) fn reset_picture(&self) {
        self.0.has_frame.store(false, Ordering::Release);
    }

    pub(crate) fn picture_ready(&self) {
        if !self.0.has_frame.swap(true, Ordering::AcqRel) {
            let hwnd = HWND(self.0.window.load(Ordering::Acquire) as *mut _);
            if !hwnd.is_invalid() {
                unsafe { let _ = PostMessageW(Some(hwnd), WM_APP_PICTURE_READY, WPARAM(0), LPARAM(0)); }
            }
        }
    }

    pub(crate) fn attach_render_target(&self, target: crate::view::decode::RenderTarget) {
        {
            let mut slot = self.0.render_target.lock().unwrap();
            if *self.0.closing.borrow() {
                target.frames.close();
                return;
            }
            *slot = Some(target);
        }
        if let Some(sid) = self.session_id() {
            tab_host::attach_render(sid);
        }
    }

    pub(crate) fn detach_render_target(&self) {
        let prev = self.0.render_target.lock().unwrap().take();
        if let Some(rt) = prev {
            rt.frames.close();
        }
        if let Some(sid) = self.session_id() {
            tab_host::attach_render(sid);
        }
    }
}

#[cfg(test)]
fn launch_instance(
    state: Arc<WindowState>, quality: Arc<crate::quality::QualitySession>,
    audio: Arc<crate::audio::config::AudioSession>, title: &str, client: (u32, u32), show: bool,
) -> Result<ViewerWindowHandle> {
    let viewer = create_instance(state, quality, audio, title, client, show, || {})?;
    viewer.ready()?;
    Ok(viewer)
}

#[cfg(test)]
pub(crate) fn create_instance(
    state: Arc<WindowState>, quality: Arc<crate::quality::QualitySession>,
    audio: Arc<crate::audio::config::AudioSession>, title: &str, client: (u32, u32), show: bool, setup: impl FnOnce(),
) -> Result<ViewerWindowHandle> {
    create_instance_with_target(state, quality, audio, title, client, show, crate::tabs::OpenTarget::NewWindow, setup)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_instance_with_target(
    state: Arc<WindowState>, quality: Arc<crate::quality::QualitySession>,
    audio: Arc<crate::audio::config::AudioSession>, title: &str, client: (u32, u32), show: bool,
    target: crate::tabs::OpenTarget, setup: impl FnOnce(),
) -> Result<ViewerWindowHandle> {
    let win = Arc::new(WindowInstance::empty());
    win.bind_sessions(quality, audio)?;
    let handle = ViewerWindowHandle(win.clone());
    handle.with(setup);
    tab_host::launch_session(win, state, title.to_owned(), client, show, target)?;
    Ok(handle)
}

#[cfg(test)]
pub(crate) fn test_ui_host_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod instance_tests {
    use super::*;
    use crate::{audio::config::AudioSession, proto::{MonitorDesc, Streaming}, quality::QualitySession};
    use std::{path::Path, sync::atomic::Ordering::Acquire, time::Instant};

    fn open(dir: &Path, device: &str) -> (ViewerWindowHandle, Arc<WindowState>) {
        let quality = QualitySession::at(dir.join("quality.txt"), device, None, None);
        let audio = AudioSession::at(dir.join("audio.txt"), device);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let state = WindowState::new(CtrlTx::new(tx, Instant::now()), (320, 240), false, false);
        let handle = launch_instance(state.clone(), quality, audio, device, (320, 240), false).unwrap();
        (handle, state)
    }

    #[test]
    fn two_native_viewers_own_their_ui_sessions_and_preference_rows() {
        let _ui_guard = super::test_ui_host_lock();
        let dir = std::env::temp_dir().join(format!("rc-multiwindow-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        let (win, a) = open(&dir, "windows-peer");
        let (mac, b) = open(&dir, "mac-peer");
        let hwnd = |handle: &ViewerWindowHandle| handle.with(super::hwnd);
        let tid = |h| unsafe { GetWindowThreadProcessId(h, None) };
        assert_eq!(tid(hwnd(&win)), tid(hwnd(&mac)));
        assert_ne!(hwnd(&win), hwnd(&mac));
        for view in [&win, &mac] {
            let owner = unsafe { GetWindowLongPtrW(hwnd(view), GWLP_USERDATA) };
            assert_ne!(owner, 0);
            assert_eq!(unsafe { GetWindowLongPtrW(view.picture(), GWLP_USERDATA) }, owner);
            let bar = HWND(view.0.toolbar.hwnd.load(Acquire) as *mut _);
            assert!(!bar.is_invalid());
            assert_eq!(unsafe { GetWindowLongPtrW(bar, GWLP_USERDATA) }, owner);
            assert!(!unsafe { IsWindowVisible(hwnd(view)) }.as_bool());
        }
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for (h, id, is_mac, vol) in [(&win, "windows-peer", false, 32), (&mac, "mac-peer", true, 76)] {
                let barrier = &barrier;
                scope.spawn(move || h.with(|| {
                    barrier.wait();
                    h.0.quality().set_streaming((320, 240), Streaming { host_mac: is_mac, ..Default::default() });
                    assert_eq!(crate::quality::current_device_id().as_deref(), Some(id));
                    assert_eq!(h.0.audio().device_id().as_deref(), Some(id));
                    crate::quality::choose(|c| c.fps = vol);
                    crate::audio::config::set_volume_live(vol);
                    crate::audio::config::commit_volume();
                    crate::audio::config::set_boss_muted(!is_mac);
                    crate::audio::config::on_host_audio_state(vol, is_mac);
                    let monitor = MonitorDesc { id: id.into(), ..Default::default() };
                    set_monitors(0, &[monitor]);
                    set_privacy_screen(true, String::new(), true, !is_mac);
                    remote_cursor(Msg::CursorShape { id: u32::from(vol), image: crate::proto::CursorImage {
                        width: 1, height: 1, hot_x: 0, hot_y: 0, disp_w: 1, disp_h: 1,
                        color: vec![vol, 0, 0, 255], mask: vec![0; 2],
                    } });
                    set_host_cursor(Some((u16::from(vol), 0)));
                    crate::toolbar::update(crate::toolbar::Tone::Good, id.into(), vec![], !is_mac);
                }));
            }
        });
        for (h, id, is_mac, vol) in [(&win, "windows-peer", false, 32), (&mac, "mac-peer", true, 76)] {
            h.with(|| {
                assert_eq!(crate::quality::host_mac(), is_mac);
                assert_eq!(crate::audio::config::host_muted(), is_mac);
                assert_eq!(crate::audio::config::viewer_volume(), vol);
                assert_eq!(crate::audio::config::display_host_volume(), if is_mac { 0 } else { vol });
                assert_eq!(h.0.toolbar.badge(), id);
                let cursor = host_cursor_overlay().unwrap();
                assert_eq!((cursor.shape_id, cursor.x_norm), (u32::from(vol), u16::from(vol)));
                assert!(take_host_cursor_dirty());
                assert!(!take_host_cursor_dirty());
                let (_, roster) = monitors_list();
                assert_eq!(roster.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
                    if is_mac { vec![id] } else { vec![] });
            });
            assert_eq!(QualitySession::at(dir.join("quality.txt"), id, None, None).choice().fps, vol);
            assert_eq!(AudioSession::at(dir.join("audio.txt"), id).viewer_volume(), vol);
        }
        for (h, state) in [(&win, &a), (&mac, &b)] {
            if Arc::ptr_eq(state, &b) {
                assert!(!b.closed.load(Acquire));
                assert!(unsafe { IsWindow(Some(hwnd(&mac))) }.as_bool());
                assert_eq!(mac.0.toolbar.badge(), "mac-peer");
            }
            h.close();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !state.closed.load(Acquire) {
                assert!(Instant::now() < deadline, "window did not close its own message loop");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tabbed_sessions_share_window_switch_state_and_close_independently() {
        let _ui_guard = super::test_ui_host_lock();
        let dir = std::env::temp_dir().join(format!("rc-tabbed-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        let make = |device: &str, target: crate::tabs::OpenTarget| {
            let quality = QualitySession::at(dir.join("quality.txt"), device, None, None);
            let audio = AudioSession::at(dir.join("audio.txt"), device);
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let state = WindowState::new(CtrlTx::new(tx, Instant::now()), (320, 240), false, false);
            let handle = create_instance_with_target(state.clone(), quality, audio, device, (320, 240), false, target, || {}).unwrap();
            handle.ready().unwrap();
            (handle, state)
        };

        let (a, sa) = make("peer-a", crate::tabs::OpenTarget::NewWindow);
        let (b, sb) = make("peer-b", crate::tabs::OpenTarget::ActiveTabWindow);

        let hwnd_a = a.with(super::hwnd);
        let hwnd_b = b.with(super::hwnd);
        assert_eq!(hwnd_a, hwnd_b);
        assert_eq!(a.picture(), b.picture());
        assert_eq!(a.host_window_id(), b.host_window_id());
        assert_ne!(a.session_id(), b.session_id());

        // Two dialing threads must get the same renderer even when both
        // request it before either has attached a stream.
        let barrier = std::sync::Barrier::new(2);
        let get_renderer = |viewer: &ViewerWindowHandle| {
            barrier.wait();
            render_host(viewer.session_id().unwrap(), Some(0), None).unwrap()
        };
        let renderer = std::thread::scope(|scope| {
            let first = scope.spawn(|| get_renderer(&a));
            let second = get_renderer(&b);
            let first = first.join().unwrap();
            assert!(Arc::ptr_eq(&first, &second));
            first
        });
        assert!(!b.0.accepts_input());

        // Opening B in the active window deactivates A and activates B.
        assert!(!a.tab_visible_flag().load(Acquire));
        assert!(a.0.audio().is_tab_muted());
        assert!(b.tab_visible_flag().load(Acquire));
        assert!(!b.0.audio().is_tab_muted());

        // Per-session unlock state is isolated.
        a.with(|| set_remote_lock_state(true, true));
        b.with(|| set_remote_lock_state(false, false));
        assert!(a.with(|| input::remote_can_unlock()));
        assert!(!b.with(|| input::remote_can_unlock()));

        // Switching back to A flips visibility, audio tab mute, and clipboard ownership.
        let sid_a = a.session_id().unwrap();
        let sid_b = b.session_id().unwrap();
        let original_host = b.host_window_id().unwrap();
        let original_picture = b.picture();
        select_tab(sid_a);
        // Synchronous renderer lookups also wait for preceding UI commands to finish.
        assert!(Arc::ptr_eq(&renderer, &render_host(sid_a, Some(0), None).unwrap()));
        assert!(a.tab_visible_flag().load(Acquire));
        assert!(!a.0.audio().is_tab_muted());
        assert!(!b.tab_visible_flag().load(Acquire));
        assert!(b.0.audio().is_tab_muted());

        // Detaching the active tab gives A a new window and reactivates B in place.
        detach_tab(sid_a, None);
        let detached_renderer = render_host(sid_a, Some(0), None).unwrap();
        let detached_hwnd = a.with(super::hwnd);
        let detached_picture = a.picture();
        assert_ne!(a.host_window_id().unwrap(), original_host);
        assert_ne!(detached_hwnd, hwnd_b);
        assert_ne!(detached_picture, original_picture);
        assert!(unsafe { IsWindow(Some(detached_hwnd)) }.as_bool());
        assert!(unsafe { IsWindow(Some(detached_picture)) }.as_bool());
        assert_eq!(b.host_window_id(), Some(original_host));
        assert_eq!(b.with(super::hwnd), hwnd_b);
        assert_eq!(b.picture(), original_picture);
        assert!(Arc::ptr_eq(&renderer, &render_host(sid_b, Some(0), None).unwrap()));
        assert!(!Arc::ptr_eq(&renderer, &detached_renderer));
        assert!(!renderer.stopped() && !detached_renderer.stopped());
        assert!(!sa.closed.load(Acquire) && !sb.closed.load(Acquire));
        assert!(a.tab_visible_flag().load(Acquire) && b.tab_visible_flag().load(Acquire));
        assert!(!a.0.audio().is_tab_muted() && !b.0.audio().is_tab_muted());

        // Merging A back retires only its detached window and renderer.
        merge_tab(sid_a, original_host, Some(0));
        let merged_renderer = render_host(sid_a, Some(0), None).unwrap();
        assert!(Arc::ptr_eq(&renderer, &merged_renderer));
        assert!(!merged_renderer.stopped());
        assert!(detached_renderer.stopped());
        assert!(!unsafe { IsWindow(Some(detached_hwnd)) }.as_bool());
        assert!(!unsafe { IsWindow(Some(detached_picture)) }.as_bool());
        assert_eq!(a.host_window_id(), Some(original_host));
        assert_eq!(a.with(super::hwnd), hwnd_b);
        assert_eq!(a.picture(), original_picture);
        assert!(!sa.closed.load(Acquire) && !sb.closed.load(Acquire));
        assert!(a.tab_visible_flag().load(Acquire));
        assert!(!a.0.audio().is_tab_muted());
        assert!(!b.tab_visible_flag().load(Acquire));
        assert!(b.0.audio().is_tab_muted());

        // Closing A keeps the OS window alive and re-activates B.
        a.close();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !sa.closed.load(Acquire) {
            assert!(Instant::now() < deadline, "tab A did not close");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!sb.closed.load(Acquire));
        assert!(unsafe { IsWindow(Some(hwnd_b)) }.as_bool());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !b.tab_visible_flag().load(Acquire) {
            assert!(Instant::now() < deadline, "tab B did not re-activate after A closed");
            std::thread::sleep(Duration::from_millis(5));
        }

        // Closing the last tab B retires the OS window.
        b.close();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !sb.closed.load(Acquire) {
            assert!(Instant::now() < deadline, "tab B did not close");
            std::thread::sleep(Duration::from_millis(5));
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while unsafe { IsWindow(Some(hwnd_b)) }.as_bool() {
            assert!(Instant::now() < deadline, "OS window was not destroyed after last tab closed");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(renderer.stopped());
        assert!(render_host(b.session_id().unwrap(), Some(0), None).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
