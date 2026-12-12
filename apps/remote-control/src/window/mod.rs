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
        Arc, Mutex, OnceLock,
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
            HiDpi::GetDpiForSystem,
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
mod notice;
mod placement;
mod proc;

#[allow(unused_imports)]
pub use cursor_state::{
    HostCursorOverlay, host_cursor_overlay, remote_cursor, set_cursor_dump, set_cursor_wake, set_host_cursor,
    take_host_cursor_dirty, viewer_cursor_target_size,
};
pub(crate) use detached::START_GRACE;
pub use detached::{
    cancel_starting_child, close_all_detached, detached, failed_ids, focus_tracked_child, mark_failed,
    opening_ids, pinned_display, preparing_display, set_detached, set_parent, show_popout_error,
    starting_child_shown, this_window, track_detached, tracked_child,
};
pub(crate) use displays::{active_monitor_dpi, can_switch_private, supports_dpi};
pub use displays::{
    clear_privacy_error, clear_vdisplay_error, monitors, monitors_list, move_window_to_monitor, no_display,
    on_vdisplay_memory, pending_privacy, pick_monitor, privacy_allowed, privacy_error, privacy_screen,
    remote_windows, request_privacy_screen, request_remote_windows, reset_session_monitor_dpi,
    reset_vdisplay_memory, select_monitor_index, set_monitor_dpi, set_monitors, set_no_display,
    set_privacy_screen, set_remote_windows, set_stream, set_vdisplay_error, set_vdriver_status,
    toggle_remember_monitor_dpi, toggle_remember_vdisplays, vdisplay_error, vdisplay_memory_supported,
    vdriver_status,
};
#[allow(unused_imports)]
pub use input::{
    HOOK_TEST_MARK, captured, disconnect, enable_lock_keys, gamepad_focus_state, lock_keys_enabled,
    release_mouse_capture, release_remote_keys, request_game_mouse, send_chord, send_sas,
};
pub use placement::{fullscreen, initial_client_size, toggle_fullscreen};

use cursor_state::{clear_built_cursors, handle_app_cursor, refresh_cursor, set_cursor};
use detached::{
    SESSION_CLASS, clear_window_props, hand_off, hand_pointer_in, hands_off_to, init_window_props,
    parent_hwnd, sibling_foreground_state,
};
use displays::{active_display_label, current_monitor_wh};
#[allow(unused_imports)]
use input::{
    SKIP_UP, active, bump_gamepad_resync, button, capture, clear_router, deactivate, install_hook, key,
    lock_keys_pending, mouse_down_outside_picture, mouse_move, outside, release, release_on_focus_loss,
    releasing_capture, remove_hook, set_focused, should_release_mouse_capture, skip_button_up, sync_lock_keys,
    to_stream,
};
use placement::{
    bring_to_foreground, caption_px, place_picture, resolve_initial_placement, save_current_window_pref,
    show_quietly, toggle_fullscreen_on_ui,
};
use proc::{invalidate_caption, picture_proc, wndproc};

pub struct WindowState {
    pub ctrl: CtrlTx,
    /// Size of the streamed picture, for mapping the pointer.
    pub stream: Mutex<(u32, u32)>,
    pub closed: AtomicBool,
    /// Whether the viewer window currently has input focus (gates gamepad polling).
    pub focused: Arc<AtomicBool>,
    input: bool,
    /// Keyboard and mouse go to the host (until Ctrl+Alt+Shift+Z).
    captured: AtomicBool,
    /// The keyboard hook also takes injected events marked `HOOK_TEST_MARK`, and logs (for tests).
    hook_test: bool,
    title: Mutex<String>,
    last_pos: Mutex<(u16, u16, i32, i32)>,
}

impl WindowState {
    pub fn new(ctrl: CtrlTx, stream: (u32, u32), input: bool, hook_test: bool) -> Arc<WindowState> {
        Arc::new(WindowState {
            ctrl,
            stream: Mutex::new(stream),
            closed: AtomicBool::new(false),
            focused: Arc::new(AtomicBool::new(input)),
            input,
            captured: AtomicBool::new(input),
            hook_test,
            title: Mutex::default(),
            last_pos: Mutex::new((0, 0, 0, 0)),
        })
    }
}

static STATE: OnceLock<Arc<WindowState>> = OnceLock::new();
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// The picture: a child window below the title bar (all of the window in full screen).
static PICTURE: AtomicIsize = AtomicIsize::new(0);
#[cfg(feature = "preview")]
static PREVIEW_MODE: AtomicBool = AtomicBool::new(false);
/// True once DXGI `Presenter` has presented at least one video frame into `PICTURE`.
/// Until then, `picture_proc` paints a clean dark canvas in `WM_PAINT` so the
/// uninitialized child window never shows solid white or lets background windows bleed through.
static HAS_FRAME: AtomicBool = AtomicBool::new(false);
/// Callback invoked on `WM_SIZE` to wake the render thread immediately.
static RESIZE_WAKE: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

#[cfg(feature = "preview")]
pub fn set_preview_mode() {
    PREVIEW_MODE.store(true, Ordering::Relaxed);
}

/// Posted by the keyboard hook after Ctrl+Alt+Shift+Z.
const WM_APP_RELEASE: u32 = WM_APP + 1;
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

pub fn mark_frame_shown() {
    HAS_FRAME.store(true, Ordering::Release);
    game_mouse::replay_hint();
}

/// Registers a callback invoked on `WM_SIZE` to wake the render thread immediately.
pub fn set_resize_wake(cb: Arc<dyn Fn() + Send + Sync>) {
    *RESIZE_WAKE.lock().unwrap() = Some(cb);
}

pub fn try_send_ctrl(msg: Msg) -> bool {
    STATE.get().is_some_and(|s| s.ctrl.send(msg).is_ok())
}

pub fn send_ctrl(msg: Msg) {
    let _ = try_send_ctrl(msg);
}

pub fn is_closed() -> bool {
    STATE.get().is_some_and(|s| s.closed.load(Ordering::Acquire))
}

/// The picture's window (null before and after).
pub fn picture() -> HWND {
    HWND(PICTURE.load(Ordering::Relaxed) as *mut _)
}

fn hwnd() -> HWND {
    HWND(WINDOW.load(Ordering::Relaxed) as *mut _)
}

/// The host's name, as the title bar shows it. In a detached display window,
/// appends the currently streamed display name so it tracks display switches.
pub fn name() -> String {
    let base = STATE.get().map(|s| s.title.lock().unwrap().clone()).unwrap_or_default();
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

/// Sets the title, with the capture state in front.
fn set_title(hwnd: HWND, title: &str) {
    if let Some(s) = STATE.get() {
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

/// The keys that leave game mouse, in words.
pub fn game_mouse_how_to_leave() -> &'static str {
    game_mouse::how_to_leave()
}

/// Keyboard and mouse may go to the host (not watching only).
pub fn input() -> bool {
    STATE.get().is_some_and(|s| s.input)
}

/// Closes the session window (any thread).
pub fn close() {
    unsafe {
        let _ = PostMessageW(Some(hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

fn send(m: Msg) {
    // A low-level keyboard callback can preempt the posted connection-ready message.
    if matches!(m, Msg::Key { .. }) && lock_keys_pending() {
        sync_lock_keys();
    }
    if game_mouse::active() {
        game_mouse::flush();
    }
    if let Some(s) = STATE.get()
        && s.input
    {
        game_mouse::record_sent(&m);
        let _ = s.ctrl.send(m);
    }
}

/// Opens the window with a picture of `client` pixels under the title bar;
/// returns the picture's window, which the render thread draws into.
pub fn create(state: Arc<WindowState>, title: &str, client: (u32, u32)) -> Result<HWND> {
    if STATE.set(state).is_err() {
        bail!("only one session window per process");
    }
    HAS_FRAME.store(false, Ordering::Release);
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
        let (w, h) = (client.0 as i32, client.1 as i32);
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
        AdjustWindowRectEx(&mut r, style, false, WINDOW_EX_STYLE::default())?;
        // The title bar is client area: no frame above it, only below.
        let caption = crate::toolbar::CAPTION * GetDpiForSystem().max(96) as i32 / 96;
        let default_w = r.right - r.left;
        let default_h = caption + h + (r.bottom - h);
        let (win_x, win_y, win_w, win_h, start_maximized, start_fullscreen) =
            resolve_initial_placement(default_w, default_h);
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
        WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
        init_window_props(hwnd);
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
        PICTURE.store(pic.0 as isize, Ordering::Relaxed);
        // Coloured while still hidden, so the wrong frame tone never flashes.
        theme::viewer_frame(hwnd, crate::toolbar::caption_bg());
        theme::system_corners(hwnd);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        crate::toolbar::create(hwnd);
        place_picture(hwnd);
        set_title(hwnd, title);
        // A window popped out of another one opens only once it is connected,
        // long after the user asked for it: take the front only while that
        // window still has it, and otherwise appear without taking it away from
        // whatever the user is doing by then.
        let parent = parent_hwnd();
        if parent != 0 && GetForegroundWindow() != HWND(parent as *mut _) {
            show_quietly(hwnd, start_maximized);
        } else {
            bring_to_foreground(hwnd, start_maximized);
        }
        if start_fullscreen {
            toggle_fullscreen_on_ui(hwnd);
        }
        Ok(pic)
    }
}

/// Runs the message loop until the window is closed.
pub fn run_loop() {
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if crate::toolbar::wants_keyboard() {
                let _ = TranslateMessage(&msg);
            }
            DispatchMessageW(&msg);
        }
    }
}
