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

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BLACK_BRUSH, BeginPaint, EndPaint, FillRect, GetMonitorInfoW, GetStockObject, HBRUSH, InvalidateRect,
            MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, MonitorFromWindow, PAINTSTRUCT, ScreenToClient,
        },
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
            },
            LibraryLoader::GetModuleHandleW,
            Threading::{AttachThreadInput, GetCurrentThreadId},
        },
        UI::{
            HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, GetFocus, GetKeyState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
                ReleaseCapture, SetCapture, SetFocus, VK_CAPITAL, VK_CONTROL, VK_END, VK_ESCAPE, VK_MENU, VK_NUMLOCK, VK_SCROLL, VK_SHIFT,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, PCWSTR, w},
};

use crate::{
    cursor::{self, CursorImage},
    keys::{self, KeyRouter, Mods, Route},
    log,
    proto::{MonitorDesc, Msg, VDRIVER_NOT_INSTALLED, WIN_WATCH_LIST, WIN_WATCH_OFF, WindowDesc},
    theme,
    view::CtrlTx,
    vp::letterbox,
};

pub(crate) mod game_mouse;
mod notice;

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

/// `dwExtraInfo` of injected key events that `--hook-test` treats as real ones.
pub const HOOK_TEST_MARK: usize = 0x5243_4B54;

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
/// Where `--cursor-dump` saves a picture of each cursor built (for tests).
static CURSOR_DUMP: OnceLock<PathBuf> = OnceLock::new();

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
// 0: old/disconnected host; 1: needs initial snapshot; 2: snapshot queued.
static LOCK_KEYS: AtomicU8 = AtomicU8::new(0);

pub fn lock_keys_enabled() -> bool { LOCK_KEYS.load(Ordering::Acquire) != 0 }

/// Only the selected control writer enables this after draining its old input queue.
pub fn enable_lock_keys(enabled: bool) {
    LOCK_KEYS.store(u8::from(enabled), Ordering::Release);
    if enabled && !hwnd().is_invalid() {
        unsafe { let _ = PostMessageW(Some(hwnd()), WM_APP_LOCK_KEYS, WPARAM(0), LPARAM(0)); }
    }
}

/// On the picture UI thread: GetKeyState belongs to the thread's input queue.
fn sync_lock_keys() {
    if lock_keys_enabled() && active() && unsafe { GetFocus() } == picture()
        && !crate::toolbar::has_popup() && !crate::toolbar::has_modal_popup()
    {
        let _ = LOCK_KEYS.compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire);
        if let Some(s) = STATE.get() {
            let _ = s.ctrl.send(Msg::LockKeys { mask: keys::lock_keys() });
        }
    }
}

pub fn request_game_mouse() {
    let h = hwnd();
    if !h.is_invalid() {
        unsafe { let _ = PostMessageW(Some(h), WM_APP_GAME_MOUSE, WPARAM(1), LPARAM(0)); }
    }
}

/// Maximum cached cursor images kept on the viewer (LRU).
const MAX_CURSORS: usize = 512;

enum Shown {
    /// Nothing heard from the host yet: the local arrow.
    Local,
    Hidden,
    Remote(u32),
}

struct CursorStore {
    images: HashMap<u32, (CursorImage, u64)>,
    tick: u64,
    shown: Shown,
    evicted: Vec<u32>,
}

impl CursorStore {
    fn new() -> Self {
        Self {
            images: HashMap::new(),
            tick: 0,
            shown: Shown::Local,
            evicted: Vec::new(),
        }
    }

    fn set_cursor_shape(&mut self, id: u32, image: CursorImage) {
        self.tick += 1;
        let t = self.tick;
        if self.images.contains_key(&id) {
            self.evicted.push(id);
        } else if self.images.len() >= MAX_CURSORS
            && let Some(old_id) = self.images.iter().min_by_key(|(_, (_, tk))| *tk).map(|(k, _)| *k)
        {
            self.images.remove(&old_id);
            self.evicted.push(old_id);
        }
        self.images.insert(id, (image, t));
        self.shown = Shown::Remote(id);
    }

    fn set_cursor_use(&mut self, id: u32) {
        self.tick += 1;
        let t = self.tick;
        if let Some((_, tk)) = self.images.get_mut(&id) {
            *tk = t;
        }
        self.shown = Shown::Remote(id);
    }
}

/// The host's cursor images by id, filled from the network thread.
static CURSORS: LazyLock<Mutex<CursorStore>> = LazyLock::new(|| Mutex::new(CursorStore::new()));
/// Callback invoked on `WM_SIZE` to wake the render thread immediately.
static RESIZE_WAKE: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

// The hook runs on the window's thread, inside its message loop.
thread_local! {
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    static ROUTER: RefCell<KeyRouter> = RefCell::default();
    /// Buttons whose press recaptured input; their release is not sent either.
    static SKIP_UP: Cell<u8> = const { Cell::new(0) };
    /// Suppresses WM_CAPTURECHANGED when we call ReleaseCapture ourselves.
    static RELEASING_CAPTURE: Cell<bool> = const { Cell::new(false) };
    /// Cursors built from the host's images, by id (`(scaled_w, scaled_h, HCURSOR)`).
    static BUILT: RefCell<HashMap<u32, (u16, u16, HCURSOR)>> = RefCell::default();
}

/// The host's displays: (streamed index, full list), from its latest list.
static MONITORS: Mutex<(usize, Vec<MonitorDesc>)> = Mutex::new((0, Vec::new()));
/// Host virtual display driver status (`VDRIVER_*`, error message).
static VDRIVER: Mutex<(u8, String)> = Mutex::new((VDRIVER_NOT_INSTALLED, String::new()));
/// Last virtual display error sent by host (`Msg::VirtualDisplayError`).
static VDISP_ERR: Mutex<Option<String>> = Mutex::new(None);
/// Active monitor DPI scaling chosen in the current session (monitor_id -> dpi_percent).
static SESSION_MONITOR_DPI: LazyLock<Mutex<HashMap<String, u16>>> = LazyLock::new(Mutex::default);
static REQUESTED_MONITOR_DPI: LazyLock<Mutex<HashMap<String, u16>>> = LazyLock::new(Mutex::default);
/// Host-confirmed temporary displays owned by this controller in the active session.
static VDISP_MEMORY: Mutex<VdisplayMemoryState> = Mutex::new(VdisplayMemoryState {
    supported: false,
    owned: Vec::new(),
});

struct VdisplayMemoryState {
    supported: bool,
    owned: Vec<crate::proto::VdisplayMemoryEntry>,
}
/// True when host privacy screen is active (`Msg::PrivacyScreenState`).
static PRIVACY_SCREEN: AtomicBool = AtomicBool::new(false);
static PRIVACY_ALLOWED: AtomicBool = AtomicBool::new(true);
static PRIVACY_REQUEST: Mutex<Option<(bool, std::time::Instant)>> = Mutex::new(None);
/// Last privacy screen error sent by host (`Msg::PrivacyScreenState`).
static PRIVACY_ERR: Mutex<Option<String>> = Mutex::new(None);
/// Visible top-level windows reported by the host (on-demand when the display menu opens).
static REMOTE_WINDOWS: Mutex<Vec<WindowDesc>> = Mutex::new(Vec::new());
/// True when host has no display (`HINT_NO_DISPLAY`).
static NO_DISPLAY: AtomicBool = AtomicBool::new(false);
/// True once DXGI `Presenter` has presented at least one video frame into `PICTURE`.
/// Until then, `picture_proc` paints a clean dark canvas in `WM_PAINT` so the
/// uninitialized child window never shows solid white or lets background windows bleed through.
static HAS_FRAME: AtomicBool = AtomicBool::new(false);

pub fn mark_frame_shown() {
    HAS_FRAME.store(true, Ordering::Release);
    game_mouse::replay_hint();
}
/// Host-local cursor position in normalized stream coordinates (0..=65535), when not driven by controller.
static HOST_CURSOR: Mutex<Option<(u16, u16)>> = Mutex::new(None);
static HOST_CURSOR_DIRTY: AtomicBool = AtomicBool::new(false);
static CURSOR_WAKE: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);
/// Cached BGRA pixels for the currently active remote cursor shape `(shape_id, w, h, dw, dh, hx, hy, bgra)`.
static CURSOR_BGRA_CACHE: Mutex<Option<(u32, u16, u16, u16, u16, u16, u16, Arc<Vec<u8>>)>> = Mutex::new(None);

pub struct HostCursorOverlay {
    pub x_norm: u16,
    pub y_norm: u16,
    pub shape_id: u32,
    pub width: u16,
    pub height: u16,
    pub disp_w: u16,
    pub disp_h: u16,
    pub hot_x: u16,
    pub hot_y: u16,
    pub monitor_wh: Option<(u32, u32)>,
    pub bgra: Arc<Vec<u8>>,
}

pub fn set_cursor_dump(dir: PathBuf) {
    let _ = CURSOR_DUMP.set(dir);
}

/// Registers a callback invoked on `WM_SIZE` to wake the render thread immediately.
pub fn set_resize_wake(cb: Arc<dyn Fn() + Send + Sync>) {
    *RESIZE_WAKE.lock().unwrap() = Some(cb);
}

/// Registers a callback invoked when the host-local cursor moves.
pub fn set_cursor_wake(cb: Arc<dyn Fn() + Send + Sync>) {
    *CURSOR_WAKE.lock().unwrap() = Some(cb);
}

pub fn set_host_cursor(pos: Option<(u16, u16)>) {
    let changed = {
        let mut g = HOST_CURSOR.lock().unwrap();
        if *g == pos {
            false
        } else {
            *g = pos;
            true
        }
    };
    if changed {
        HOST_CURSOR_DIRTY.store(true, Ordering::Relaxed);
        if let Some(cb) = CURSOR_WAKE.lock().unwrap().clone() {
            cb();
        }
    }
}

pub fn take_host_cursor_dirty() -> bool {
    HOST_CURSOR_DIRTY.swap(false, Ordering::Relaxed)
}

pub fn host_cursor_overlay() -> Option<HostCursorOverlay> {
    if game_mouse::active() {
        return None;
    }
    let (x_norm, y_norm) = (*HOST_CURSOR.lock().unwrap())?;
    let (shown_id, img_opt) = {
        let c = CURSORS.lock().unwrap();
        match c.shown {
            Shown::Hidden => return None,
            Shown::Local => (0u32, None),
            Shown::Remote(id) => (id, c.images.get(&id).map(|(img, _)| img.clone())),
        }
    };
    if let Some(img) = img_opt {
        let monitor_wh = current_monitor_wh();
        let mut cache = CURSOR_BGRA_CACHE.lock().unwrap();
        if let Some((cid, w, h, dw, dh, hx, hy, ref px)) = *cache
            && cid == shown_id
        {
            return Some(HostCursorOverlay {
                x_norm,
                y_norm,
                shape_id: cid,
                width: w,
                height: h,
                disp_w: dw,
                disp_h: dh,
                hot_x: hx,
                hot_y: hy,
                monitor_wh,
                bgra: px.clone(),
            });
        }
        let (disp_w, disp_h) = img.display_size();
        let px = Arc::new(cursor::to_bgra(&img));
        *cache = Some((shown_id, img.width, img.height, disp_w, disp_h, img.hot_x, img.hot_y, px.clone()));
        return Some(HostCursorOverlay {
            x_norm,
            y_norm,
            shape_id: shown_id,
            width: img.width,
            height: img.height,
            disp_w,
            disp_h,
            hot_x: img.hot_x,
            hot_y: img.hot_y,
            monitor_wh,
            bgra: px,
        });
    }
    None
}

pub fn set_vdriver_status(status: u8, error: String) {
    *VDRIVER.lock().unwrap() = (status, error);
    crate::toolbar::refresh();
}

pub fn vdriver_status() -> (u8, String) {
    VDRIVER.lock().unwrap().clone()
}

pub fn set_vdisplay_error(msg: String) {
    *VDISP_ERR.lock().unwrap() = Some(msg);
    crate::toolbar::refresh();
}

pub fn vdisplay_error() -> Option<String> {
    VDISP_ERR.lock().unwrap().clone()
}

pub fn clear_vdisplay_error() {
    *VDISP_ERR.lock().unwrap() = None;
}

pub fn reset_vdisplay_memory() {
    let mut g = VDISP_MEMORY.lock().unwrap();
    g.supported = false;
    g.owned.clear();
}

pub fn vdisplay_memory_supported() -> bool {
    VDISP_MEMORY.lock().unwrap().supported
}

fn apply_vdisplay_memory_event(
    owned: &mut Vec<crate::proto::VdisplayMemoryEntry>,
    remembered: &mut Vec<crate::proto::VdisplaySpec>,
    remember_on: bool,
    event: crate::proto::VdisplayMemoryEvent,
) -> bool {
    match event {
        crate::proto::VdisplayMemoryEvent::Snapshot(entries) => {
            *owned = entries;
            false
        }
        crate::proto::VdisplayMemoryEvent::Created { id, spec } => {
            if let Some(existing) = owned.iter_mut().find(|e| e.id.eq_ignore_ascii_case(&id)) {
                existing.spec = spec;
                return false;
            }
            // A manual retry may fill a missing remembered slot, even at the four-slot limit.
            let before = remembered.len();
            let mut saved_index = None;
            if remember_on {
                saved_index = remembered.iter().enumerate()
                    .filter(|(i, s)| (s.width, s.height, s.hz) == (spec.width, spec.height, spec.hz)
                        && !owned.iter().any(|e| e.saved_index == Some(*i as u8)))
                    .min_by_key(|(_, s)| s.dpi_percent != spec.dpi_percent)
                    .map(|(i, _)| i as u8);
                if saved_index.is_none() && before < crate::proto::MAX_REMEMBERED_VDISPLAYS {
                    saved_index = Some(before as u8);
                    remembered.push(spec);
                }
            }
            owned.push(crate::proto::VdisplayMemoryEntry { id, spec, saved_index });
            remembered.len() != before
        }
        crate::proto::VdisplayMemoryEvent::Closed { id } => {
            let Some(pos) = owned.iter().position(|e| e.id.eq_ignore_ascii_case(&id)) else {
                return false;
            };
            let removed = owned.remove(pos);
            if !remember_on {
                return false;
            }
            let Some(rm_idx) = removed.saved_index.map(usize::from).filter(|&i| i < remembered.len()) else {
                return false;
            };
            remembered.remove(rm_idx);
            for e in owned.iter_mut() {
                if let Some(si) = &mut e.saved_index
                    && usize::from(*si) > rm_idx
                {
                    *si -= 1;
                }
            }
            true
        }
    }
}

fn apply_toggle_remember_vdisplays(
    owned: &mut [crate::proto::VdisplayMemoryEntry],
    remembered: &mut Vec<crate::proto::VdisplaySpec>,
    next_on: bool,
) {
    if next_on {
        *remembered = owned
            .iter()
            .take(crate::proto::MAX_REMEMBERED_VDISPLAYS)
            .map(|e| e.spec)
            .collect();
        for (i, e) in owned.iter_mut().enumerate() {
            e.saved_index = (i < crate::proto::MAX_REMEMBERED_VDISPLAYS).then_some(i as u8);
        }
    }
}

pub fn on_vdisplay_memory(event: crate::proto::VdisplayMemoryEvent) {
    let mut g = VDISP_MEMORY.lock().unwrap();
    if matches!(event, crate::proto::VdisplayMemoryEvent::Snapshot(_)) {
        g.supported = true;
    }
    let remember_on = crate::quality::remember_vdisplays();
    let mut remembered = crate::quality::remembered_vdisplays();
    if apply_vdisplay_memory_event(&mut g.owned, &mut remembered, remember_on, event) {
        crate::quality::set_remembered_vdisplays(remembered);
    }
    drop(g);
    crate::toolbar::refresh();
}

pub fn toggle_remember_vdisplays() -> bool {
    let mut g = VDISP_MEMORY.lock().unwrap();
    let next_on = !crate::quality::remember_vdisplays();
    if next_on && !g.supported {
        return false;
    }
    let mut remembered = Vec::new();
    apply_toggle_remember_vdisplays(&mut g.owned, &mut remembered, next_on);
    crate::quality::set_remember_vdisplays(next_on, next_on.then_some(remembered));
    drop(g);
    crate::toolbar::refresh();
    next_on
}

pub fn set_no_display(on: bool) {
    if NO_DISPLAY.swap(on, Ordering::SeqCst) != on {
        if on { game_mouse::request_stop(); }
        crate::toolbar::on_no_display_changed(on);
    }
}

pub fn no_display() -> bool {
    NO_DISPLAY.load(Ordering::SeqCst)
}

pub fn set_privacy_screen(on: bool, error: String, allowed: bool) {
    *PRIVACY_REQUEST.lock().unwrap() = None;
    {
        let mut monitors = MONITORS.lock().unwrap();
        PRIVACY_SCREEN.store(on, Ordering::SeqCst);
        if !crate::monitors::roster_allowed(on && !crate::quality::host_mac(), &monitors.1) {
            *monitors = (0, Vec::new());
        }
    }
    PRIVACY_ALLOWED.store(allowed, Ordering::SeqCst);
    *PRIVACY_ERR.lock().unwrap() = (!error.is_empty()).then_some(error);
    crate::toolbar::on_privacy_changed();
}

pub fn privacy_screen() -> bool {
    PRIVACY_SCREEN.load(Ordering::SeqCst)
}

pub fn privacy_allowed() -> bool {
    PRIVACY_ALLOWED.load(Ordering::SeqCst)
}

pub fn privacy_error() -> Option<String> {
    PRIVACY_ERR.lock().unwrap().clone()
}

pub fn clear_privacy_error() {
    *PRIVACY_ERR.lock().unwrap() = None;
}

pub fn pending_privacy() -> Option<bool> {
    let mut request = PRIVACY_REQUEST.lock().unwrap();
    if request.is_some_and(|(_, when)| when.elapsed().as_secs() >= 15) {
        *request = None;
        *PRIVACY_ERR.lock().unwrap() = Some(crate::i18n::tr("主机尚未确认，请重试", "No confirmation from host. Try again.").into());
    }
    request.map(|(on, _)| on)
}

pub fn request_privacy_screen(on: bool) {
    if pending_privacy().is_some() { return; }
    clear_privacy_error();
    let mut request = PRIVACY_REQUEST.lock().unwrap();
    if STATE.get().is_some_and(|s| s.ctrl.send(Msg::SetPrivacyScreen { on }).is_ok()) {
        *request = Some((on, std::time::Instant::now()));
    }

}

pub fn try_send_ctrl(msg: Msg) -> bool {
    STATE.get().is_some_and(|s| s.ctrl.send(msg).is_ok())
}

pub fn send_ctrl(msg: Msg) {
    let _ = try_send_ctrl(msg);
}

pub fn monitors_list() -> (usize, Vec<MonitorDesc>) {
    MONITORS.lock().unwrap().clone()
}

pub fn set_remote_windows(list: Vec<WindowDesc>) {
    *REMOTE_WINDOWS.lock().unwrap() = list;
    crate::toolbar::refresh();
}

pub fn remote_windows() -> Vec<WindowDesc> {
    REMOTE_WINDOWS.lock().unwrap().clone()
}

pub fn request_remote_windows(on: bool) {
    send_ctrl(Msg::WatchWindows { mode: if on { WIN_WATCH_LIST } else { WIN_WATCH_OFF } });
}

pub fn move_window_to_monitor(hwnd: u64, monitor: usize) {
    send_ctrl(Msg::MoveWindowToMonitor { hwnd, monitor: monitor.min(255) as u8 });
}

pub(crate) fn can_switch_private() -> bool {
    !detached() && input() && privacy_allowed() && pending_privacy().is_none()
        && crate::view::HOST_PRIVATE_SWITCH.load(Ordering::Acquire)
}

pub fn select_monitor_index(index: usize) {
    game_mouse::request_stop(); // also invalidate a queued auto-start for the old screen
    game_mouse::reset("select display");
    let id_to_save = {
        let g = MONITORS.lock().unwrap();
        if privacy_screen() && index != g.0 &&
            (!can_switch_private() || !g.1.iter().all(|m| m.is_virtual)) { return; }
        g.1.get(index).map(|m| m.id.clone())
    };
    if id_to_save.is_none() || !try_send_ctrl(Msg::SelectMonitor { index: index.min(255) as u8 }) {
        return;
    }
    if detached() {
        if let Some(id) = id_to_save.as_deref() {
            set_detached(id);
        }
    } else if !privacy_screen() && let (Some(dev), Some(id)) = (crate::quality::current_device_id(), id_to_save) {
        crate::quality::save_vdisp_pref(&dev, |p| p.last_display_id = id);
    }
}

/// A physical desktop reported while privacy starts is not a new user choice.
fn remember_reported_monitor(pref: &mut crate::quality::VdisplayPref, id: &str, is_virtual: bool) {
    if !pref.auto_privacy || is_virtual || pref.last_display_id.is_empty() {
        id.clone_into(&mut pref.last_display_id);
    }
}

// An initial monitor announcement isn't a switch. It can arrive after the cursor
// reader's first (edge-triggered) hint, which must survive until first present.
fn game_mouse_display_changed(old: Option<&str>, new: Option<&str>) -> bool {
    old.is_some() && old != new
}

/// The host sent its display list (any thread, also before the window exists).
pub fn set_monitors(current: usize, list: &[MonitorDesc]) {
    let changed = {
        let mut previous = MONITORS.lock().unwrap();
        let changed = game_mouse_display_changed(previous.1.get(previous.0).map(|m| m.id.as_str()), list.get(current).map(|m| m.id.as_str()));
        *previous = (current, list.to_vec());
        changed
    };
    if changed { game_mouse::request_stop(); }
    let mut pending = REQUESTED_MONITOR_DPI.lock().unwrap();
    for m in list {
        if pending.get(&m.id) == Some(&m.dpi_percent) {
            pending.remove(&m.id);
            remember_confirmed_dpi(&m.id, m.dpi_percent);
        }
    }
    drop(pending);
    if !list.is_empty() {
        NO_DISPLAY.store(false, Ordering::SeqCst);
        if detached() {
            if let Some(m) = list.get(current) {
                set_detached(&m.id);
            }
        } else if let (Some(dev), Some(m)) = (crate::quality::current_device_id(), list.get(current)) {
            crate::quality::save_vdisp_pref(&dev, |p| remember_reported_monitor(p, &m.id, m.is_virtual));
        }
    }
    let h = WINDOW.load(Ordering::Relaxed);
    if h != 0 {
        show_title(HWND(h as *mut _));
    }
    let pic = PICTURE.load(Ordering::Relaxed);
    if pic != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(pic as *mut _)), WM_APP_CURSOR, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn reset_session_monitor_dpi() {
    REQUESTED_MONITOR_DPI.lock().unwrap().clear();
    SESSION_MONITOR_DPI.lock().unwrap().clear();
}

pub(crate) fn active_monitor_dpi(monitor_id: &str, pref: &crate::quality::VdisplayPref) -> u16 {
    if let Some(&dpi) = SESSION_MONITOR_DPI.lock().unwrap().get(monitor_id) {
        return dpi;
    }
    if pref.remember_monitor_dpi {
        pref.monitor_dpi.get(monitor_id).copied().unwrap_or(0)
    } else {
        0
    }
}

fn apply_set_monitor_dpi(
    sess: &mut HashMap<String, u16>,
    pref: &mut crate::quality::VdisplayPref,
    monitor_id: &str,
    dpi_percent: u16,
) {
    if dpi_percent == 0 {
        sess.remove(monitor_id);
        pref.monitor_dpi.remove(monitor_id);
    } else {
        sess.insert(monitor_id.to_string(), dpi_percent);
        if pref.remember_monitor_dpi {
            pref.monitor_dpi.insert(monitor_id.to_string(), dpi_percent);
        }
    }
}

fn apply_toggle_remember_monitor_dpi(
    sess: &mut HashMap<String, u16>,
    pref: &mut crate::quality::VdisplayPref,
    next_on: bool,
) {
    pref.remember_monitor_dpi = next_on;
    if next_on {
        for (id, &dpi) in sess.iter() {
            if dpi != 0 {
                pref.monitor_dpi.insert(id.clone(), dpi);
            }
        }
    } else {
        for (id, &dpi) in &pref.monitor_dpi {
            if dpi != 0 {
                sess.entry(id.clone()).or_insert(dpi);
            }
        }
        pref.monitor_dpi.clear();
    }
}

pub fn toggle_remember_monitor_dpi() -> bool {
    let Some(dev) = crate::quality::current_device_id() else {
        return false;
    };
    let mut next_on = false;
    let mut sess = SESSION_MONITOR_DPI.lock().unwrap();
    crate::quality::save_vdisp_pref(&dev, |p| {
        next_on = !p.remember_monitor_dpi;
        apply_toggle_remember_monitor_dpi(&mut sess, p, next_on);
    });
    drop(sess);
    crate::toolbar::refresh();
    next_on
}

pub fn set_monitor_dpi(monitor_id: String, dpi_percent: u16) {
    if !input() { return; }
    let (current, mirrored) = {
        let (idx, list) = &*MONITORS.lock().unwrap();
        let Some(m) = list.get(*idx).filter(|m| m.id == monitor_id) else { return };
        if dpi_percent != 0 && !supports_dpi(m, dpi_percent) { return; }
        (m.dpi_percent, m.dpi_min_percent == 0)
    };
    let mut pending = REQUESTED_MONITOR_DPI.lock().unwrap();
    pending.remove(&monitor_id);
    if dpi_percent == 0 || dpi_percent == current {
        remember_confirmed_dpi(&monitor_id, dpi_percent);
    } else {
        pending.insert(monitor_id.clone(), dpi_percent);
    }
    if !mirrored && !try_send_ctrl(Msg::SetMonitorDpi { monitor_id: monitor_id.clone(), dpi_percent }) {
        pending.remove(&monitor_id);
    }
}

fn remember_confirmed_dpi(id: &str, dpi: u16) {
    let Some(dev) = crate::quality::current_device_id() else { return };
    let mut sess = SESSION_MONITOR_DPI.lock().unwrap();
    crate::quality::save_vdisp_pref(&dev, |p| apply_set_monitor_dpi(&mut sess, p, id, dpi));
}

pub(crate) fn supports_dpi(m: &MonitorDesc, dpi: u16) -> bool {
    m.dpi_min_percent != 0 && (m.dpi_min_percent..=m.dpi_max_percent).contains(&dpi)
        && crate::proto::DPI_SCALE_STEPS.contains(&dpi)
}

fn current_monitor_wh() -> Option<(u32, u32)> {
    let m = MONITORS.lock().unwrap();
    m.1.get(m.0).map(|d| (d.width, d.height))
}

/// Target viewer cursor size in physical pixels so the cursor keeps the exact
/// proportion it has on the host's physical display inside the letterboxed picture.
pub fn viewer_cursor_target_size(
    disp_w: u16,
    disp_h: u16,
    stream: (u32, u32),
    client: (u32, u32),
    monitor_wh: Option<(u32, u32)>,
) -> (u16, u16) {
    let r = letterbox(stream, (client.0.max(1), client.1.max(1)));
    let pic_w = (r.right - r.left).max(1) as f64;
    let stream_w = stream.0.max(1) as f64;
    let stream_h = stream.1.max(1) as f64;
    let stream_aspect = stream_w / stream_h;
    let desktop_w = monitor_wh
        .filter(|&(mw, mh)| mw > 0 && mh > 0)
        .filter(|&(mw, mh)| {
            let ma = mw as f64 / mh as f64;
            (ma - stream_aspect).abs() <= stream_aspect * 0.03
        })
        .map_or(stream_w, |(mw, _)| mw as f64);
    let scale = (pic_w / desktop_w).max(0.01);
    let tw = ((disp_w.max(1) as f64) * scale).round().clamp(8.0, cursor::MAX_SIDE as f64) as u16;
    let th = ((disp_h.max(1) as f64) * scale).round().clamp(8.0, cursor::MAX_SIDE as f64) as u16;
    (tw, th)
}

/// Asks the host for another display (hotkeys and `--script`). Works in
/// watch-only mode too: it is not input for the host's desktop.
pub fn pick_monitor(key: keys::MonitorKey) {
    let (current, count) = {
        let g = MONITORS.lock().unwrap();
        (g.0, g.1.len())
    };
    let index = match key {
        keys::MonitorKey::Pick(i) => i as usize,
        keys::MonitorKey::Prev => crate::monitors::cycle(current, count, -1),
        keys::MonitorKey::Next => crate::monitors::cycle(current, count, 1),
    };
    log!("asking for display {} of {count} ({key:?})", index + 1);
    select_monitor_index(index);
}

/// The stream changed size (another display, or the host's resolution
/// changed): map the pointer for the new size.
pub fn set_stream(size: (u32, u32)) {
    let Some(s) = STATE.get() else { return };
    *s.stream.lock().unwrap() = size;
    let h = PICTURE.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_APP_CURSOR, WPARAM(0), LPARAM(0));
        }
    }
}

/// A cursor message from the host (any thread).
pub fn remote_cursor(m: Msg) {
    let hidden = matches!(m, Msg::CursorHidden);
    {
        let mut c = CURSORS.lock().unwrap();
        match m {
            Msg::CursorShape { id, image } => {
                let (dw, dh) = image.display_size();
                log!(
                    "cursor {id}: {}x{} (host {}x{}) {}, hotspot ({}, {})",
                    image.width,
                    image.height,
                    dw,
                    dh,
                    if image.is_color() { "colour" } else { "monochrome" },
                    image.hot_x,
                    image.hot_y
                );
                c.set_cursor_shape(id, image);
            }
            Msg::CursorUse { id } => c.set_cursor_use(id),
            Msg::CursorHidden => {
                if !matches!(c.shown, Shown::Hidden) {
                    log!("cursor hidden");
                }
                c.shown = Shown::Hidden;
            }
            _ => return,
        }
    }
    if hidden {
        set_host_cursor(None);
    }
    let h = PICTURE.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_APP_CURSOR, WPARAM(0), LPARAM(0));
        }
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
        let pref_device = active_window_pref_device();
        *PREF_DEVICE.lock().unwrap_or_else(|e| e.into_inner()) = pref_device.clone();
        let saved_pref = pref_device.as_deref().and_then(load_window_pref);
        let (win_x, win_y, win_w, win_h, start_maximized, start_fullscreen) = if let Some(pref) = saved_pref {
            let clamped = clamp_pref_to_nearest_monitor(pref);
            (
                clamped.left,
                clamped.top,
                clamped.right - clamped.left,
                clamped.bottom - clamped.top,
                pref.maximized,
                pref.fullscreen,
            )
        } else {
            (CW_USEDEFAULT, CW_USEDEFAULT, default_w, default_h, false, false)
        };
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
        {
            let pin = DETACHED.lock().unwrap_or_else(|e| e.into_inner());
            set_display_prop(hwnd, None, pin.as_deref());
            set_session_group(hwnd, session_group_root());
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
        let parent = PARENT.load(Ordering::Relaxed);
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

/// Per-device viewer window placement kept in `%APPDATA%\remote-control\window.txt`:
/// `<device_id>\t<left>\t<top>\t<right>\t<bottom>\t<maximized 0|1>\t<fullscreen 0|1>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowPref {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    maximized: bool,
    fullscreen: bool,
}

const MIN_SAVED_WIN_W: i32 = 320;
const MIN_SAVED_WIN_H: i32 = 240;

static PREF_DEVICE: Mutex<Option<String>> = Mutex::new(None);

fn window_pref_path() -> PathBuf {
    crate::net::default_key_path().with_file_name("window.txt")
}

/// Set in a window popped out for one host display: it shows that display
/// alone, offers no display menu of its own, and keeps its placement apart
/// from the window it came from.
static DETACHED: Mutex<Option<String>> = Mutex::new(None);

/// A viewer this process opened for another display, and when it opened it.
struct Detached {
    display: String,
    child: std::process::Child,
    _state_pipe: crate::popout_link::Pipe,
    since: Instant,
    /// Its window has been seen: no need to look again, or to expire it.
    shown: bool,
}

/// How long a viewer may take to show its window before its display counts as
/// free again: it connects before it opens one, and connecting is the slow part.
/// Relay-only with no relay answering spends `RELAY_TRY` (10s) on the relay,
/// closes the endpoint (1.5s) and dials again on the automatic route (15s); a
/// host handing off is retried for 45s before the first frame arrives. So this
/// is well past the worst of it: a window still without one afterwards is stuck.
pub(crate) const START_GRACE: Duration = Duration::from_secs(120);

/// How long the menu says a window could not be opened.
const FAILED_SHOW: Duration = Duration::from_secs(10);

/// Windows this process opened for other displays; the job below ends them
/// when this process exits, whether it closes or crashes.
static DETACHED_WINDOWS: Mutex<Vec<Detached>> = Mutex::new(Vec::new());

/// Displays whose viewer never showed a window, and when that was seen: the
/// menu says so for a moment instead of quietly offering another one.
static FAILED: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());
static JOB: OnceLock<isize> = OnceLock::new();

/// The window that opened this one, or 0; see `hand_off`.
static PARENT: AtomicIsize = AtomicIsize::new(0);

/// The class of this program's session windows, given in `create`: the main
/// window and every window popped out of it, in whichever process.
const SESSION_CLASS: &str = "remote-control-session";

/// Window property storing the root (main) session HWND shared by a main
/// window and every display window popped out of it, isolating drag handoff
/// and sibling focus checks when controlling multiple hosts simultaneously.
const SESSION_GROUP_PROP: PCWSTR = w!("remote-control.session-group");

/// Whether `w` is a session window of this program, whichever process runs it.
fn is_session_window(w: HWND) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(w, &mut buf) };
    n > 0 && String::from_utf16_lossy(&buf[..n as usize]) == SESSION_CLASS
}

fn session_group_root() -> isize {
    let parent = PARENT.load(Ordering::Relaxed);
    if parent != 0 { parent } else { WINDOW.load(Ordering::Relaxed) }
}

fn window_session_group(w: HWND) -> isize {
    unsafe { GetPropW(w, SESSION_GROUP_PROP).0 as isize }
}

fn set_session_group(hwnd: HWND, root: isize) {
    if root != 0 {
        unsafe {
            let _ = SetPropW(hwnd, SESSION_GROUP_PROP, Some(HANDLE(root as *mut _)));
        }
    }
}

fn clear_session_group(hwnd: HWND) {
    unsafe {
        let _ = RemovePropW(hwnd, SESSION_GROUP_PROP);
    }
}

/// Whether `w` belongs to the same host session group (same root main window)
/// as this window.
fn is_same_session_group(w: HWND) -> bool {
    let root = session_group_root();
    root != 0 && is_session_window(w) && window_session_group(w) == root
}

pub fn is_closed() -> bool {
    STATE.get().is_some_and(|s| s.closed.load(Ordering::Acquire))
}

fn display_prop(id: &str) -> Option<HSTRING> {
    // Keys are host-generated UUIDs or GDI names; don't let a malformed ID alias a property.
    (!id.is_empty() && !id.contains('\0') && id.encode_utf16().count() < 224)
        .then(|| HSTRING::from(format!("remote-control.display.{id}")))
}

fn set_display_prop(hwnd: HWND, old: Option<&str>, new: Option<&str>) {
    unsafe {
        if let Some(key) = old.and_then(display_prop) { let _ = RemovePropW(hwnd, &key); }
        if let Some(key) = new.and_then(display_prop) { let _ = SetPropW(hwnd, &key, Some(HANDLE(1usize as _))); }
    }
}

pub fn set_detached(display: &str) {
    let mut pin = DETACHED.lock().unwrap_or_else(|e| e.into_inner());
    if pin.as_deref() == Some(display) { return; }
    let h = WINDOW.load(Ordering::Relaxed);
    if h != 0 { set_display_prop(HWND(h as _), pin.as_deref(), Some(display)); }
    *pin = Some(display.to_owned());
}

pub fn detached() -> bool {
    DETACHED.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// The window that opened this one, or 0 for a window opened on its own.
pub fn set_parent(parent: isize) {
    PARENT.store(parent, Ordering::Relaxed);
}

/// This window's handle, for the windows it opens from here.
pub fn this_window() -> isize {
    WINDOW.load(Ordering::Relaxed)
}

/// The one display this window shows, if it was popped out for a display.
pub fn pinned_display() -> Option<String> {
    DETACHED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Keeps `child` (a viewer for another display) with this process.
pub fn track_detached(display: String, mut child: std::process::Child, pipe: crate::popout_link::Pipe) {
    if is_closed() {
        let _ = child.kill();
        return;
    }
    use std::os::windows::io::AsRawHandle;
    let job = job();
    if job == 0 {
        log!("window for {display}: no job to end it with this one");
    } else {
        let kept = unsafe {
            AssignProcessToJobObject(HANDLE(job as *mut _), HANDLE(child.as_raw_handle() as isize as *mut _))
        };
        if let Err(e) = kept {
            // Not fatal: the window works, it just outlives this process.
            log!("window for {display}: not ended with this one: {e}");
        }
    }
    let since = Instant::now();
    DETACHED_WINDOWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(Detached { display, child, _state_pipe: pipe, since, shown: false });
}

/// A native, nonmodal waiting window on the existing pop-out worker. The main
/// session keeps its normal input and message loop; nothing is polled when idle.
pub fn preparing_display(label: &str, open: impl FnOnce(&dyn Fn() -> bool) -> Result<()>) -> Result<()> {
    use windows::Win32::{System::Com::*, UI::Shell::*};
    use crate::i18n::tr;
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let dialog: Option<IProgressDialog> = if com {
            CoCreateInstance(&CLSID_ProgressDialog, None, CLSCTX_INPROC_SERVER).ok()
        } else { None };
        let parent = HWND(this_window() as *mut _);
        if let Some(d) = &dialog {
            let _ = d.SetTitle(&HSTRING::from(label));
            let _ = d.SetLine(1, &HSTRING::from(tr("正在准备虚拟屏…", "Preparing virtual display…")), false, None);
            let _ = d.StartProgressDialog(Some(parent), None, PROGDLG_NOTIME | PROGDLG_NOPROGRESSBAR, None);
        }
        let result = open(&|| is_closed() || dialog.as_ref().is_some_and(|d| d.HasUserCancelled().as_bool()));
        if let Some(d) = dialog {
            let _ = d.StopProgressDialog();
        }
        if com { CoUninitialize(); }
        result
    }
}

pub fn show_popout_error(label: &str, message: String) {
    set_vdisplay_error(message.clone());
    if !is_closed() {
        // No owner: acknowledging an error must not lock the parent viewer.
        let _ = unsafe { MessageBoxW(None, &HSTRING::from(message), &HSTRING::from(label), MB_OK | MB_ICONWARNING) };
    }
}

#[cfg(test)]
#[test]
#[ignore = "opens a disposable native window; needs an interactive Windows desktop"]
fn private_popout_native_wait_window_can_cancel() {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IDCANCEL, IsWindowVisible, PostMessageW, WM_COMMAND};
    let title = format!("Remote Control private pop-out test {}", std::process::id());
    preparing_display(&title, |cancelled| {
        let deadline = Instant::now() + Duration::from_secs(5);
        let hwnd = loop {
            if let Ok(w) = unsafe { FindWindowW(None, &HSTRING::from(&title)) } {
                if unsafe { IsWindowVisible(w) }.as_bool() { break w; }
            }
            assert!(Instant::now() < deadline, "native waiting window never appeared");
            std::thread::sleep(Duration::from_millis(25));
        };
        unsafe { PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(IDCANCEL.0 as usize), LPARAM(0))?; }
        while !cancelled() {
            assert!(Instant::now() < deadline, "cancel did not reach the worker");
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(())
    }).unwrap();
}

pub fn starting_child_shown(pid: u32) -> Option<bool> {
    let mut windows = DETACHED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    let d = windows.iter_mut().find(|d| d.child.id() == pid)?;
    if !matches!(d.child.try_wait(), Ok(None)) { return None; }
    drop(windows);
    Some(window_of(pid).is_some_and(is_same_session_group))
}

pub fn cancel_starting_child(pid: u32) {
    let mut windows = DETACHED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = windows.iter().position(|d| d.child.id() == pid) {
        let mut d = windows.swap_remove(i);
        drop(windows);
        if !matches!(d.child.try_wait(), Ok(None)) { return; }
        if let Some(w) = window_of(pid).filter(|w| is_same_session_group(*w)) {
            if unsafe { PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok() { return; }
        }
        let _ = d.child.kill();
    }
}

/// Ask every popped-out display window to close cleanly (`WM_CLOSE`) so each
/// saves its window placement and sends `bye` to the host, waiting up to
/// `timeout` before falling back to process termination (and the job object).
pub fn close_all_detached(timeout: Duration) {
    if detached() {
        return;
    }
    let children = std::mem::take(&mut *DETACHED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner()));
    if children.is_empty() {
        return;
    }
    let mut closing = Vec::new();
    for mut d in children {
        if !matches!(d.child.try_wait(), Ok(None)) {
            continue;
        }
        let pid = d.child.id();
        let close_sent = window_of(pid).filter(|w| is_session_window(*w)).is_some_and(|w| unsafe {
            PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok()
        });
        if close_sent {
            closing.push(d);
        } else {
            let _ = d.child.kill();
        }
    }
    let deadline = Instant::now() + timeout;
    while !closing.is_empty() && Instant::now() < deadline {
        closing.retain_mut(|d| matches!(d.child.try_wait(), Ok(None)));
        if !closing.is_empty() {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    for mut d in closing {
        if matches!(d.child.try_wait(), Ok(None)) {
            log!("window for {}: did not close in {}ms, ending it", d.display, timeout.as_millis());
            let _ = d.child.kill();
        }
    }
}

/// This parent's tracked process continues to own its target while paused or minimized.
pub fn tracked_child(display: &str) -> Option<u32> {
    let key = display_prop(display)?;
    live_children().into_iter().find_map(|(initial, pid, _)| {
        // Once a HWND exists it can switch screens; its launch ID is no longer authoritative.
        let matches = match window_of(pid) {
            Some(w) => !unsafe { GetPropW(w, &key) }.is_invalid(),
            None => initial == display,
        };
        matches.then_some(pid)
    })
}

pub fn focus_tracked_child(pid: u32, display: &str) {
    // Never activate a modal dialog, another display or another host.
    let Some(key) = display_prop(display) else { return };
    if let Some(w) = window_of(pid).filter(|w| !unsafe { GetPropW(*w, &key) }.is_invalid()) {
        unsafe {
            if IsIconic(w).as_bool() { let _ = ShowWindowAsync(w, SW_RESTORE); }
            let _ = SetForegroundWindow(w);
        }
    }
}

/// The displays whose window was opened but has not shown itself yet: for the
/// moment it takes to connect there is nothing to bring forward.
pub fn opening_ids() -> Vec<String> {
    let _ = live_children();
    let mut g = DETACHED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    for d in g.iter_mut() {
        if d.shown {
            continue;
        }
        if window_of(d.child.id()).is_some() {
            d.shown = true;
        } else {
            out.push(d.display.clone());
        }
    }
    out
}

/// Notes that no window could be opened for `display`: the menu says so for a
/// moment instead of quietly offering another one.
pub fn mark_failed(display: &str) {
    failed(display);
}

/// The same, for the places that already hold a display name.
fn failed(display: &str) {
    FAILED.lock().unwrap_or_else(|e| e.into_inner()).push((display.to_string(), Instant::now()));
}

/// The displays whose window could not be opened a moment ago.
pub fn failed_ids() -> Vec<String> {
    let mut g = FAILED.lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|(_, at)| at.elapsed() < FAILED_SHOW);
    g.iter().map(|(d, _)| d.clone()).collect()
}

/// The display windows still running, with their processes and how long they
/// have been running. Exited ones are forgotten here, once, for everything that
/// lists them — and so is one that never showed a window: a viewer connects
/// before it opens one, so past the grace it is stuck, its display is free
/// again, and this is the one place that decides it.
fn live_children() -> Vec<(String, u32, Instant)> {
    let mut g = DETACHED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    g.retain_mut(|d| {
        // A window closed by hand leaves the way it came: exit code 0. One that
        // never came up leaves a failure code behind, and that is the only case
        // the menu has something to say about — a window closed the moment it
        // appeared is gone for a good reason.
        match d.child.try_wait() {
            Ok(None) => {}
            Ok(Some(code)) => {
                if !code.success() && !d.shown {
                    failed(&d.display);
                }
                return false;
            }
            Err(_) => return false,
        }
        if d.shown || d.since.elapsed() < START_GRACE {
            return true;
        }
        if window_of(d.child.id()).is_some() {
            d.shown = true;
            return true;
        }
        log!("window for {}: no window after {}s, ending it", d.display, START_GRACE.as_secs());
        failed(&d.display);
        let _ = d.child.kill();
        // Ending a process is asynchronous, and waiting for it here would hold
        // this lock — taken by the menu and by every captured mouse move — until
        // it leaves whatever it is stuck in. The handle closes with the child.
        false
    });
    g.iter().map(|d| (d.display.clone(), d.child.id(), d.since)).collect()
}

/// A drag that leaves this window's picture goes to the window under the mouse:
/// its own when this window opened no others, the window that opened it
/// otherwise, which passes the point on to the display windows it owns.
fn hand_off(x: i32, y: i32) {
    let parent = PARENT.load(Ordering::Relaxed);
    let target = if parent == 0 {
        WINDOW.load(Ordering::Relaxed)
    } else if is_same_session_group(HWND(parent as *mut _)) {
        parent
    } else {
        return;
    };
    if target == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(Some(HWND(target as *mut _)), WM_APP_POINT, WPARAM(x as u32 as usize), LPARAM(y as isize));
    }
}

/// The screen point, offered to every display window this one opened: the one
/// whose picture holds it takes it.
fn relay_pointer(x: i32, y: i32) {
    let Some(top) = top_window_at(x, y) else { return };
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(top, Some(&mut pid));
    }
    if !live_children().iter().any(|(_, p, _)| *p == pid) {
        return;
    }
    unsafe {
        let _ = PostMessageW(Some(top), WM_APP_POINT, WPARAM(x as u32 as usize), LPARAM(y as isize));
    }
}

/// The top-level window under the screen point, if any: the pointer goes to the
/// window it is over, never to one it is merely inside the rectangle of (a
/// covered window must not take a drag it cannot show).
fn top_window_at(x: i32, y: i32) -> Option<HWND> {
    unsafe {
        let w = WindowFromPoint(POINT { x, y });
        if w.is_invalid() {
            return None;
        }
        let root = GetAncestor(w, GA_ROOT);
        (!root.is_invalid()).then_some(root)
    }
}

/// The mouse is over this window at the screen point (x, y): put the host's
/// pointer on the same point of the display this window shows, so the window
/// being dragged is under the mouse and not off by the gap it crossed.
fn hand_pointer_in(x: i32, y: i32) {
    if game_mouse::active() { return; }
    if !input() {
        // A window that may not move the pointer can still be the one the point
        // is over — a viewer whose control was switched off while its display
        // windows kept it. Pass the point on rather than swallow it.
        if PARENT.load(Ordering::Relaxed) == 0 {
            relay_pointer(x, y);
        }
        return;
    }
    let me = WINDOW.load(Ordering::Relaxed);
    if me == 0 {
        return;
    }
    // The window on top at that point takes it; a window covered by another
    // application's leaves the host pointer alone.
    let on_top = top_window_at(x, y) == Some(HWND(me as *mut _));
    let pic = picture();
    let mut p = POINT { x, y };
    let mut c = RECT::default();
    unsafe {
        let _ = ScreenToClient(pic, &mut p);
        let _ = GetClientRect(pic, &mut c);
    }
    if !on_top || outside(p.x, p.y, c) {
        if PARENT.load(Ordering::Relaxed) == 0 {
            relay_pointer(x, y);
        }
        return;
    }
    let lparam = LPARAM(((p.x as u32 & 0xffff) as isize) | (((p.y as u32 & 0xffff) as isize) << 16));
    let (sx, sy, _) = to_stream(pic, lparam);
    set_host_cursor(None);
    send(Msg::MouseMove { x: sx, y: sy });
}

/// Find this parent's session HWND, not a titled warning/toolbar in the same process.
fn window_of(pid: u32) -> Option<HWND> {
    let mut found = (pid, HWND::default());
    unsafe {
        let _ = EnumWindows(Some(own_window), LPARAM(&mut found as *mut (u32, HWND) as isize));
    }
    (!found.1.0.is_null()).then_some(found.1)
}

/// EnumWindows callback: only the tracked process's verified session window.
unsafe extern "system" fn own_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let found = unsafe { &mut *(lparam.0 as *mut (u32, HWND)) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid != found.0 || !unsafe { IsWindowVisible(hwnd) }.as_bool() || !is_same_session_group(hwnd) {
        return BOOL(1);
    }
    found.1 = hwnd;
    BOOL(0)
}

/// A job that ends its processes when this process exits: when this process
/// goes away its last handle closes, which kills them all.
fn job() -> isize {
    *JOB.get_or_init(|| unsafe {
        let Ok(h) = CreateJobObjectW(None, None) else { return 0 };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let r = SetInformationJobObject(
            h,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if r.is_err() {
            let _ = CloseHandle(h);
            return 0;
        }
        h.0 as isize
    })
}

fn active_window_pref_device() -> Option<String> {
    if cfg!(feature = "preview") {
        return None;
    }
    let device = crate::quality::current_device_id().filter(|d| !d.is_empty() && d != "preview-device")?;
    // A popped-out window remembers its own place, per display it shows.
    Some(match pinned_display() {
        Some(display) => format!("{device}#{display}"),
        None => device,
    })
}

fn parse_window_pref_line(line: &str) -> Option<(&str, WindowPref)> {
    let f: Vec<&str> = line.trim_end().split('\t').collect();
    if (f.len() != 6 && f.len() != 7) || f[0].is_empty() {
        return None;
    }
    let left: i32 = f[1].parse().ok()?;
    let top: i32 = f[2].parse().ok()?;
    let right: i32 = f[3].parse().ok()?;
    let bottom: i32 = f[4].parse().ok()?;
    let maximized = match f[5] {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let fullscreen = match f.get(6).copied() {
        None | Some("0") => false,
        Some("1") => true,
        _ => return None,
    };
    if right - left < MIN_SAVED_WIN_W || bottom - top < MIN_SAVED_WIN_H {
        return None;
    }
    Some((f[0], WindowPref { left, top, right, bottom, maximized, fullscreen }))
}

fn format_window_pref_line(device: &str, p: WindowPref) -> String {
    format!(
        "{device}\t{}\t{}\t{}\t{}\t{}\t{}",
        p.left, p.top, p.right, p.bottom, p.maximized as u8, p.fullscreen as u8
    )
}

fn load_window_pref_from(path: &std::path::Path, device: &str) -> Option<WindowPref> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines().filter_map(parse_window_pref_line).find(|(d, _)| *d == device).map(|(_, p)| p)
}

fn load_window_pref(device: &str) -> Option<WindowPref> {
    load_window_pref_from(&window_pref_path(), device)
}

fn save_window_pref_to(path: &std::path::Path, device: &str, pref: WindowPref) {
    if device.is_empty() || pref.right - pref.left < MIN_SAVED_WIN_W || pref.bottom - pref.top < MIN_SAVED_WIN_H {
        return;
    }
    let res = crate::store::update_locked(path, |current| {
        let mut entries: Vec<(String, WindowPref)> = current
            .map(|text| {
                text.lines()
                    .filter_map(parse_window_pref_line)
                    .map(|(d, p)| (d.to_string(), p))
                    .collect()
            })
            .unwrap_or_default();
        if let Some((_, existing)) = entries.iter_mut().find(|(d, _)| d == device) {
            if *existing == pref {
                return None;
            }
            *existing = pref;
        } else {
            entries.push((device.to_string(), pref));
        }
        let mut out = String::new();
        for (d, p) in entries {
            out.push_str(&format_window_pref_line(&d, p));
            out.push('\n');
        }
        Some(out.into_bytes())
    });
    if let Err(e) = res {
        log!("window pref save: {e:#}");
    }
}

/// Clamps a saved window rectangle into `work` (the active monitor's work area)
/// so unplugging an external monitor never spawns an off-screen window.
fn clamp_rect_to_work_area(rc: RECT, work: RECT) -> RECT {
    let work_w = (work.right - work.left).max(1);
    let work_h = (work.bottom - work.top).max(1);
    let min_w = MIN_SAVED_WIN_W.min(work_w);
    let min_h = MIN_SAVED_WIN_H.min(work_h);
    let w = (rc.right - rc.left).clamp(min_w, work_w);
    let h = (rc.bottom - rc.top).clamp(min_h, work_h);
    let max_left = (work.right - w).max(work.left);
    let max_top = (work.bottom - h).max(work.top);
    let left = rc.left.clamp(work.left, max_left);
    let top = rc.top.clamp(work.top, max_top);
    RECT { left, top, right: left + w, bottom: top + h }
}

fn clamp_pref_to_nearest_monitor(pref: WindowPref) -> RECT {
    let saved = RECT { left: pref.left, top: pref.top, right: pref.right, bottom: pref.bottom };
    unsafe {
        let mon = MonitorFromRect(&saved, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            return clamp_rect_to_work_area(saved, mi.rcWork);
        }
    }
    saved
}

fn save_current_window_pref(hwnd: HWND) {
    let full_wp = FULL.lock().unwrap_or_else(|e| e.into_inner()).take();
    let is_fullscreen = full_wp.is_some();
    let Some(device) = PREF_DEVICE.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    let wp = if let Some(saved_wp) = full_wp {
        saved_wp
    } else {
        let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if unsafe { GetWindowPlacement(hwnd, &mut wp) }.is_err() {
            return;
        }
        wp
    };
    // `rcNormalPosition` is in workspace coordinates; convert to screen coordinates
    // so top/left taskbars do not cause drift across sessions.
    let mut rc = wp.rcNormalPosition;
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let dx = mi.rcWork.left - mi.rcMonitor.left;
            let dy = mi.rcWork.top - mi.rcMonitor.top;
            rc.left += dx;
            rc.right += dx;
            rc.top += dy;
            rc.bottom += dy;
        }
    }
    let maximized = wp.showCmd == SW_SHOWMAXIMIZED.0 as u32
        || (wp.showCmd == SW_SHOWMINIMIZED.0 as u32 && (wp.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0);
    let pref = WindowPref { left: rc.left, top: rc.top, right: rc.right, bottom: rc.bottom, maximized, fullscreen: is_fullscreen };
    save_window_pref_to(&window_pref_path(), &device, pref);
}

/// Shows the newly created session window in front: passes through `STARTUPINFO`,
/// asks Windows for foreground focus, and if Windows' foreground lock blocks it
/// (e.g. user switched apps while waiting for remote consent), briefly attaches
/// to the foreground thread or bounces topmost Z-order so it never opens behind.
fn bring_to_foreground(hwnd: HWND, maximized: bool) {
    unsafe {
        let show_cmd = if maximized { SW_SHOWMAXIMIZED } else { SW_SHOW };
        let _ = ShowWindow(hwnd, show_cmd);
        let _ = ShowWindow(hwnd, show_cmd);
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() == hwnd {
            return;
        }
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.is_invalid() { GetWindowThreadProcessId(fg, None) } else { 0 };
        if fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool() {
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
        if GetForegroundWindow() != hwnd {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

/// Shows a window that must not take the front: it appears where it is and
/// flashes in the taskbar, so it is noticed without interrupting the user.
fn show_quietly(hwnd: HWND, maximized: bool) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if maximized {
            // Every show command that maximizes the window also activates it.
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() {
                let mon = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                if GetMonitorInfoW(mon, &mut mi).as_bool() {
                    let a = mi.rcWork;
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOP),
                        a.left,
                        a.top,
                        a.right - a.left,
                        a.bottom - a.top,
                        SWP_NOACTIVATE,
                    );
                }
            }
        }
        // A window shown this way is never activated, so it sees no WM_ACTIVATE
        // and would keep believing it has the front: the gamepad thread takes
        // that as a reason to poll the same pad from two windows at once.
        set_focused(false);
        // Flashing once is gone before the eye is on it; a few flashes in the
        // taskbar catch the eye, and stop on their own if nobody looks. The
        // count is only read when FLASHW_TIMER is set: without it the window is
        // reversed once and left that way.
        let fi = FLASHWINFO {
            cbSize: size_of::<FLASHWINFO>() as u32,
            hwnd,
            dwFlags: FLASHW_ALL | FLASHW_TIMER,
            uCount: 3,
            dwTimeout: 0,
        };
        let _ = FlashWindowEx(&fi);
    }
}

/// The picture fills the window below the title bar, or all of it in full screen.
fn place_picture(hwnd: HWND) {
    let pic = picture();
    if pic.is_invalid() {
        return;
    }
    let mut c = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut c);
        let top = if fullscreen() { 0 } else { caption_px(hwnd) };
        let _ = MoveWindow(pic, 0, top, c.right, (c.bottom - top).max(1), true);
    }
    refresh_cursor(pic);
}

fn caption_px(hwnd: HWND) -> i32 {
    crate::toolbar::CAPTION * unsafe { GetDpiForWindow(hwnd) }.max(96) as i32 / 96
}

/// The picture's window (null before and after).
pub fn picture() -> HWND {
    HWND(PICTURE.load(Ordering::Relaxed) as *mut _)
}

fn active_display_label() -> Option<String> {
    let m = MONITORS.lock().unwrap();
    let cur = m.1.get(m.0)?;
    if cur.is_virtual {
        let n = m.1[..=m.0].iter().filter(|d| d.is_virtual).count();
        Some(if crate::i18n::is_en() { format!("Virtual {n}") } else { format!("虚拟屏 {n}") })
    } else {
        let n = m.1[..=m.0].iter().filter(|d| !d.is_virtual).count();
        Some(if n == 1 {
            crate::i18n::tr("主屏 1", "Primary 1").into()
        } else if crate::i18n::is_en() {
            format!("Display {n}")
        } else {
            format!("屏幕 {n}")
        })
    }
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

/// A client size that fits 85% of the screen's work area with the stream's aspect.
pub fn initial_client_size(stream: (u32, u32)) -> (u32, u32) {
    let mut work = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as *mut _), Default::default());
    }
    let avail = (((work.right - work.left) as f64 * 0.85) as u32, ((work.bottom - work.top) as f64 * 0.85) as u32);
    let r = letterbox(stream, avail);
    ((r.right - r.left).max(320) as u32, (r.bottom - r.top).max(180) as u32)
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

/// The host's displays: (streamed one, how many).
pub fn monitors() -> (usize, usize) {
    let m = MONITORS.lock().unwrap();
    (m.0, m.1.len())
}

/// The keys that leave game mouse, in words.
pub fn game_mouse_how_to_leave() -> &'static str {
    game_mouse::how_to_leave()
}

/// Keyboard and mouse may go to the host (not watching only).
pub fn input() -> bool {
    STATE.get().is_some_and(|s| s.input)
}

fn hwnd() -> HWND {
    HWND(WINDOW.load(Ordering::Relaxed) as *mut _)
}

/// Ctrl+Alt+Del on the host (needs its service).
pub fn send_sas() {
    send(Msg::ReleaseAll);
    ROUTER.with_borrow_mut(KeyRouter::clear);
    send(Msg::SendSas);
}

/// A shortcut from a menu (a Mac host's ⌘Tab…): `scans` pressed in order,
/// then let go in reverse, after letting go of whatever is held.
pub fn send_chord(scans: &[u16]) {
    send(Msg::ReleaseAll);
    ROUTER.with_borrow_mut(KeyRouter::clear);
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
    ROUTER.with_borrow_mut(KeyRouter::clear);
    close();
}

/// Where the window was before it filled its display.
static FULL: Mutex<Option<WINDOWPLACEMENT>> = Mutex::new(None);

pub fn fullscreen() -> bool {
    FULL.lock().unwrap().is_some()
}

/// The window fills its display without a frame, or gets its frame back.
pub fn toggle_fullscreen() {
    let hwnd = hwnd();
    if hwnd.is_invalid() {
        return;
    }
    let ui_tid = unsafe { GetWindowThreadProcessId(hwnd, None) };
    if ui_tid != 0 && unsafe { GetCurrentThreadId() } != ui_tid {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_FULLSCREEN, WPARAM(0), LPARAM(0));
        }
        return;
    }
    toggle_fullscreen_on_ui(hwnd);
}

fn toggle_fullscreen_on_ui(hwnd: HWND) {
    let before = FULL.lock().unwrap().take();
    unsafe {
        match before {
            Some(wp) => {
                SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_VISIBLE).0 as isize);
                let _ = SetWindowPlacement(hwnd, &wp);
                let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
                log!("full screen off");
            }
            None => {
                let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let _ = GetWindowPlacement(hwnd, &mut wp);
                let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
                let r = mi.rcMonitor;
                *FULL.lock().unwrap() = Some(wp);
                SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_CLIPCHILDREN | WS_VISIBLE).0 as isize);
                let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
                if GetForegroundWindow() == hwnd {
                    let pic = picture();
                    if !pic.is_invalid() && GetFocus() != pic {
                        let _ = SetFocus(Some(pic));
                    }
                    install_hook();
                }
                log!("full screen on");
            }
        }
    }
    place_picture(hwnd);
    crate::toolbar::refresh();
}

/// Closes the session window (any thread).
pub fn close() {
    unsafe {
        let _ = PostMessageW(Some(hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

fn send(m: Msg) {
    // A low-level keyboard callback can preempt the posted connection-ready message.
    if matches!(m, Msg::Key { .. }) && LOCK_KEYS.load(Ordering::Acquire) == 1 { sync_lock_keys(); }
    if game_mouse::active() { game_mouse::flush(); }
    if let Some(s) = STATE.get()
        && s.input
    {
        game_mouse::record_sent(&m);
        let _ = s.ctrl.send(m);
    }
}

fn down(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

/// Whether the point is outside the client area: the pointer has left the
/// picture (as it does while the drag it started is captured).
fn outside(x: i32, y: i32, c: RECT) -> bool {
    x < 0 || y < 0 || x >= c.right || y >= c.bottom
}

/// Window position to stream position (0..=65535), clamped to the picture, and
/// whether the pointer has left the window altogether (as it does while the
/// drag it started is captured).
fn to_stream(hwnd: HWND, lparam: LPARAM) -> (u16, u16, bool) {
    let x = (lparam.0 & 0xffff) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
    let mut c = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut c);
    }
    let stream = STATE.get().map(|s| *s.stream.lock().unwrap()).unwrap_or((1, 1));
    let r = letterbox(stream, (c.right.max(1) as u32, c.bottom.max(1) as u32));
    let norm = |v: i32, a: i32, b: i32| -> u16 {
        let span = (b - a - 1).max(1) as i64;
        ((v - a).clamp(0, span as i32) as i64 * 65535 / span) as u16
    };
    (norm(x, r.left, r.right), norm(y, r.top, r.bottom), outside(x, y, c))
}

pub fn captured() -> bool {
    STATE.get().is_some_and(|s| s.input && s.captured.load(Ordering::Relaxed))
}

fn active() -> bool {
    captured() && unsafe { GetForegroundWindow() } == hwnd()
}

fn hook_on() -> bool {
    HOOK.get().is_some()
}

/// Low-level keyboard hook is active whenever input is captured and the viewer
/// window has focus (both windowed and full screen), so Win / Alt+Tab / remote
/// shortcuts work seamlessly until focus leaves the window or Ctrl+Alt+Shift+Z.
fn should_install_hook(captured: bool, _is_fullscreen: bool) -> bool {
    captured
}

/// Logical pixels from the top edge of the fullscreen picture where the local
/// arrow is always kept visible even when the host requests `Msg::CursorHidden`,
/// so the user can never fly blind while reaching the top fullscreen pill.
const FULLSCREEN_TOP_CURSOR_SAFE_PX: i32 = 20;

/// Win32 `wParam` bitmask for all mouse buttons (`MK_LBUTTON | MK_RBUTTON |
/// MK_MBUTTON | MK_XBUTTON1 | MK_XBUTTON2`).
const MOUSE_BUTTONS_MASK: usize = 0x73;

/// Only hide the local pointer on `Msg::CursorHidden` in full screen; windowed
/// mode falls back to the local arrow so the user never flies blind.
fn should_hide_cursor(is_fullscreen: bool) -> bool {
    is_fullscreen
}

fn should_hide_cursor_at(is_fullscreen: bool, cursor_y_in_pic: Option<i32>, top_safe_px: i32) -> bool {
    if !should_hide_cursor(is_fullscreen) {
        return false;
    }
    !matches!(cursor_y_in_pic, Some(y) if y <= top_safe_px)
}

fn should_release_mouse_capture(has_capture: bool, buttons_mask: usize) -> bool {
    has_capture && (buttons_mask & MOUSE_BUTTONS_MASK) == 0
}

fn install_hook() {
    #[cfg(feature = "preview")]
    if PREVIEW_MODE.load(Ordering::Relaxed) {
        return;
    }
    if hook_on() || !should_install_hook(captured(), fullscreen()) {
        return;
    }
    let r = unsafe {
        GetModuleHandleW(None).and_then(|m| SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(m.into()), 0))
    };
    match r {
        Ok(h) => HOOK.set(Some(h)),
        Err(e) => log!("keyboard hook not installed, system keys stay local: {e}"),
    }
}

fn remove_hook() {
    if let Some(h) = HOOK.take() {
        unsafe {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

/// Input goes to the host again (a click on the picture).
fn capture() {
    let pic = picture();
    if let Some(s) = STATE.get() {
        s.captured.store(true, Ordering::Relaxed);
    }
    if unsafe { GetFocus() } == pic {
        install_hook();
    }
    sync_lock_keys();
    log!("input captured");
    show_title(hwnd());
    refresh_cursor(pic);
    if !crate::toolbar::has_popup() && !crate::toolbar::has_modal_popup() {
        game_mouse::sync_auto();
    }
}

pub fn release_mouse_capture() {
    RELEASING_CAPTURE.set(true);
    unsafe {
        let _ = ReleaseCapture();
    }
    RELEASING_CAPTURE.set(false);
}

/// Ctrl+Alt+Shift+Z: the host lets go of everything, the local system gets keys and mouse back.
fn release() {
    game_mouse::manual_release();
    if let Some(s) = STATE.get() {
        s.captured.store(false, Ordering::Relaxed);
    }
    send(Msg::ReleaseAll);
    ROUTER.with_borrow_mut(KeyRouter::clear);
    SKIP_UP.set(0);
    remove_hook();
    release_mouse_capture();
    log!("input released");
    show_title(hwnd());
    refresh_cursor(picture());
}

/// Releases any keys currently held on the host (called when a local toolbar
/// popup takes over keyboard routing so modifiers never stick remotely).
pub fn release_remote_keys() {
    game_mouse::stop("toolbar popup");
    send(Msg::ReleaseAll);
    ROUTER.with_borrow_mut(KeyRouter::clear);
    bump_gamepad_resync();
}

static GAMEPAD_RESYNC_EPOCH: AtomicU64 = AtomicU64::new(0);

fn bump_gamepad_resync() {
    GAMEPAD_RESYNC_EPOCH.fetch_add(1, Ordering::AcqRel);
}

/// Checks whether the OS foreground window currently belongs to one of this
/// primary window's live popped-out display windows, returning
/// `(sibling_is_foreground, has_detached_windows)`.
fn sibling_foreground_state(input_ok: bool) -> (bool, bool) {
    if PARENT.load(Ordering::Relaxed) != 0 {
        return (false, false);
    }
    let my_hwnd = WINDOW.load(Ordering::Relaxed);
    let has_siblings = {
        let g = DETACHED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        !g.is_empty()
    };
    if !input_ok || !has_siblings || my_hwnd == 0 {
        return (false, has_siblings);
    }
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid() || fg.0 as isize == my_hwnd {
        return (false, true);
    }
    if unsafe { IsIconic(fg) }.as_bool() || !is_same_session_group(fg) {
        return (false, true);
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(fg, Some(&mut pid));
    }
    if pid == 0 {
        return (false, true);
    }
    let mut g = DETACHED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    let alive = g.iter_mut().any(|d| d.child.id() == pid && matches!(d.child.try_wait(), Ok(None)));
    (alive, !g.is_empty())
}

/// Live gamepad focus query for the primary window's `GamepadViewer`:
/// `(group_focused, has_detached_windows, resync_epoch)`.
///
/// Combines this window's own focus flag with a live `GetForegroundWindow()`
/// check against this session group's popped-out display windows so switching
/// between displays keeps the shared gamepad active without ever getting stuck
/// if a child window crashes or is terminated.
pub fn gamepad_focus_state(self_focused: &AtomicBool) -> (bool, bool, u64) {
    let epoch = GAMEPAD_RESYNC_EPOCH.load(Ordering::Acquire);
    let input_ok = STATE.get().is_none_or(|s| s.input);
    let self_on = input_ok && self_focused.load(Ordering::Acquire);
    let (sibling_on, has_siblings) = sibling_foreground_state(input_ok);
    (self_on || sibling_on, has_siblings, epoch)
}

fn set_focused(on: bool) {
    if let Some(s) = STATE.get() {
        s.focused.store(on && s.input, Ordering::Release);
    }
}

/// Releases held keys/buttons when this window loses focus. When focus moved to
/// one of our own detached display windows on the same host, release only
/// tracked keyboard keys instead of sending `Msg::ReleaseAll`, which would
/// unplug the shared virtual gamepad on the host.
fn release_on_focus_loss() {
    game_mouse::stop("focus lost");
    if sibling_foreground_state(true).0 {
        let held = ROUTER.with_borrow_mut(KeyRouter::drain_remote);
        for scan in held {
            send(Msg::Key { scan, down: false });
        }
    } else {
        send(Msg::ReleaseAll);
        ROUTER.with_borrow_mut(KeyRouter::clear);
        bump_gamepad_resync();
    }
}

/// The session window lost foreground/activation: release held input, clear
/// local hook/capture, and restore captured state so switching back resumes control.
/// Toolbar popups stay open (they are owned non-topmost windows, so other apps
/// cover them naturally while local screenshot tools can capture them cleanly).
fn deactivate() {
    set_focused(false);
    release_on_focus_loss();
    SKIP_UP.set(0);
    remove_hook();
    release_mouse_capture();
    if let Some(s) = STATE.get()
        && s.input
    {
        s.captured.store(true, Ordering::Relaxed);
    }
    invalidate_caption(hwnd());
    crate::toolbar::refresh();
    refresh_cursor(picture());
}

fn drain_evicted_built(evicted: &[u32]) -> Vec<HCURSOR> {
    if evicted.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    BUILT.with_borrow_mut(|built| {
        for id in evicted {
            if let Some((_, _, h)) = built.remove(id) {
                out.push(h);
            }
        }
    });
    out
}

fn destroy_cursors(list: Vec<HCURSOR>) {
    for h in list {
        unsafe {
            let _ = DestroyCursor(h);
        }
    }
}

/// The cursor to show over the picture: None for the local arrow, Some(None) for no cursor.
/// Scaled strictly to the host's physical screen proportion inside the displayed video frame.
fn remote_hcursor() -> (Option<Option<HCURSOR>>, Vec<HCURSOR>) {
    let mut c = CURSORS.lock().unwrap();
    let evicted = std::mem::take(&mut c.evicted);
    let mut to_destroy = drain_evicted_built(&evicted);
    let id = match c.shown {
        Shown::Local => return (None, to_destroy),
        Shown::Hidden => {
            let pic = picture();
            let (cursor_y, safe_px) = if !pic.is_invalid() {
                let mut pt = windows::Win32::Foundation::POINT::default();
                let y = unsafe {
                    if GetCursorPos(&mut pt).is_ok() && ScreenToClient(pic, &mut pt).as_bool() {
                        Some(pt.y)
                    } else {
                        None
                    }
                };
                let dpi = unsafe { GetDpiForWindow(pic) }.max(96) as i32;
                (y, FULLSCREEN_TOP_CURSOR_SAFE_PX * dpi / 96)
            } else {
                (None, FULLSCREEN_TOP_CURSOR_SAFE_PX)
            };
            return (
                if should_hide_cursor_at(fullscreen(), cursor_y, safe_px) { Some(None) } else { None },
                to_destroy,
            );
        }
        Shown::Remote(id) => id,
    };
    let stream = STATE.get().map(|s| *s.stream.lock().unwrap()).unwrap_or((1, 1));
    let mut pic_rect = RECT::default();
    let pic = picture();
    if !pic.is_invalid() {
        unsafe {
            let _ = GetClientRect(pic, &mut pic_rect);
        }
    }
    let client = (pic_rect.right.max(1) as u32, pic_rect.bottom.max(1) as u32);
    let mon_wh = current_monitor_wh();
    let res = BUILT.with_borrow_mut(|built| {
        let (img, _) = c.images.get(&id)?;
        let (disp_w, disp_h) = img.display_size();
        let (tw, th) = viewer_cursor_target_size(disp_w, disp_h, stream, client, mon_wh);
        if let Some(&(cw, ch, h)) = built.get(&id)
            && (cw, ch) == (tw, th)
        {
            return Some(Some(h));
        }
        match cursor::build_scaled(img, tw, th) {
            Ok(h) => {
                if let Some(dir) = CURSOR_DUMP.get() {
                    let scaled = cursor::scale_image(img, tw, th);
                    match cursor::dump(h, &scaled, &dir.join(format!("cursor-{id}.png"))) {
                        Ok(()) => log!("cursor {id} built at {}x{}, saved", scaled.width, scaled.height),
                        Err(e) => log!("cursor {id}: dump failed: {e:#}"),
                    }
                }
                if let Some((_, _, old)) = built.insert(id, (tw, th, h)) {
                    to_destroy.push(old);
                }
                Some(Some(h))
            }
            Err(e) => {
                log!("cursor {id}: {e:#}");
                None
            }
        }
    });
    (res, to_destroy)
}

/// Shows the current cursor now if the pointer is over the window, instead
/// of waiting for the next mouse move.
fn refresh_cursor(hwnd: HWND) {
    let mut p = Default::default();
    unsafe {
        if GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == hwnd {
            SendMessageW(hwnd, WM_SETCURSOR, Some(WPARAM(hwnd.0 as usize)), Some(LPARAM((WM_MOUSEMOVE << 16 | HTCLIENT) as isize)));
        }
    }
}

fn set_cursor(lparam: LPARAM) -> bool {
    // Inactive or released input means the pointer is the local one again; watching
    // only (no input) still shows the host's cursor.
    let local = STATE.get().is_some_and(|s| s.input) && !active();
    if (lparam.0 & 0xffff) as u32 != HTCLIENT || local || crate::toolbar::has_modal_popup() || crate::toolbar::has_popup() {
        return false;
    }
    if game_mouse::active() {
        unsafe { SetCursor(None); }
        return true;
    }
    let (res, to_destroy) = remote_hcursor();
    let handled = match res {
        Some(h) => {
            unsafe { SetCursor(h) };
            true
        }
        None => false,
    };
    destroy_cursors(to_destroy);
    handled
}

fn async_down(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}

fn mouse_down_outside_picture(pic: HWND) -> bool {
    use windows::Win32::Graphics::Gdi::PtInRect;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
    if !async_down(VK_LBUTTON) && !async_down(VK_RBUTTON) && !async_down(VK_MBUTTON) {
        return false;
    }
    let mut r = RECT::default();
    let mut p = POINT::default();
    unsafe {
        if GetWindowRect(pic, &mut r).is_err() || GetCursorPos(&mut p).is_err() {
            return false;
        }
        !PtInRect(&r, p).as_bool()
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && hook_key(unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) }) {
        return LRESULT(1);
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// True to keep the event from the local system.
fn hook_key(kb: &KBDLLHOOKSTRUCT) -> bool {
    let hwnd = hwnd();
    if crate::toolbar::wants_keyboard() || crate::toolbar::has_popup() {
        return false;
    }
    let test = STATE.get().is_some_and(|s| s.hook_test) && kb.dwExtraInfo == HOOK_TEST_MARK;
    // Injected events include a host on this same computer replaying our own
    // keys; sending them again would loop.
    if (kb.flags.0 & (LLKHF_INJECTED.0 | LLKHF_LOWER_IL_INJECTED.0) != 0 && !test) || !active() {
        return false;
    }
    let down = kb.flags.0 & LLKHF_UP.0 == 0;
    // Esc still goes to the host; held long enough, it also ends game mouse.
    if kb.vkCode == u32::from(VK_ESCAPE.0) && game_mouse::esc_held(down, kb.time) {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_GAME_MOUSE, WPARAM(4), LPARAM(0));
        }
    }
    let scan = event_scan(kb.vkCode, kb.scanCode, kb.flags.0 & LLKHF_EXTENDED.0 != 0);
    // Keys the hook swallows never reach this state, so it holds only what
    // the local system saw.
    let local = Mods { ctrl: async_down(VK_CONTROL), alt: async_down(VK_MENU), shift: async_down(VK_SHIFT) };
    let route = ROUTER.with_borrow_mut(|r| r.route(kb.vkCode, scan, down, local));
    if STATE.get().is_some_and(|s| s.hook_test) {
        log!("hook: vk {:#04x} scan {scan:#06x} {} -> {route:?}", kb.vkCode, if down { "down" } else { "up" });
    }
    match route {
        Route::Local => false,
        Route::Remote { scan, down } => {
            send(Msg::Key { scan, down });
            // Our own keyboard must see the lock toggle too, or refocusing would undo it.
            // The hook still forwards it here, in order before the next keypad key.
            !(lock_keys_enabled() && [VK_CAPITAL, VK_NUMLOCK, VK_SCROLL].iter().any(|k| u32::from(k.0) == kb.vkCode))
        }
        Route::Drop => true,
        Route::Monitor(m) => {
            pick_monitor(m);
            true
        }
        Route::Quit => {
            send(Msg::ReleaseAll);
            ROUTER.with_borrow_mut(KeyRouter::clear);
            close();
            true
        }
        Route::Sas => {
            // Ctrl+Alt+Del itself never reaches the hook; Ctrl+Alt+End stands in for it.
            send(Msg::ReleaseAll);
            ROUTER.with_borrow_mut(KeyRouter::clear);
            send(Msg::SendSas);
            true
        }
        Route::Release => {
            // Stop routing at once; the hook itself is removed outside its own callback.
            if let Some(s) = STATE.get() {
                s.captured.store(false, Ordering::Relaxed);
            }
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_RELEASE, WPARAM(0), LPARAM(0));
            }
            true
        }
    }
}

fn mouse_move(hwnd: HWND, lparam: LPARAM) {
    if game_mouse::active() || !active() || crate::toolbar::has_popup() {
        return;
    }
    let (x, y, outside) = to_stream(hwnd, lparam);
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
    let away = outside || hands_off_to(sx, sy, mine);
    if let Some(s) = STATE.get() {
        let mut last = s.last_pos.lock().unwrap();
        if *last == (x, y, sx, sy) {
            return;
        }
        *last = (x, y, sx, sy);
    }
    set_host_cursor(None);
    if away {
        // The windows on this desktop are not laid out the way the displays
        // are: the display under the mouse takes the pointer at the point the
        // mouse is over, so nothing is carried over from the gap between the
        // two windows.
        hand_off(sx, sy);
    } else {
        send(Msg::MouseMove { x, y });
    }
}

/// Whether the window on top at the screen point can take a drag from this one:
/// a session window — the one that opened this, or a display window beside it —
/// or a display window this process opened. Any other window cannot carry a drag
/// it did not start, so the point stays with the window that did.
fn hands_off_to(x: i32, y: i32, mine: HWND) -> bool {
    let Some(top) = top_window_at(x, y) else { return false };
    if top == mine {
        return false;
    }
    // A popped-out window runs in a process of its own, so neither its parent
    // nor its own list of children holds its siblings. Match by both session
    // window class and the shared root session group property so drags never
    // stall when crossing another remote host's session window.
    if PARENT.load(Ordering::Relaxed) != 0 && is_same_session_group(top) {
        return true;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(top, Some(&mut pid));
    }
    live_children().iter().any(|(_, p, _)| *p == pid)
}

// A Down whose matching Up was delivered outside the window must not consume
// the Up of the next gesture (e.g. after dismissing a popup or recapturing).
fn skip_button_up(mask: &'static std::thread::LocalKey<Cell<u8>>, bit: u8, down: bool) -> bool {
    let was = mask.get();
    mask.set(was & !bit);
    !down && was & bit != 0
}

fn button(pic: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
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
    if game_mouse::stale_button_up(bit, pressed) { return; }
    if skip_button_up(&SKIP_UP, bit, pressed) { return; }
    if unsafe { GetForegroundWindow() } != hwnd() {
        return;
    }
    if game_mouse::active() {
        if captured() { game_mouse::button(b, pressed); }
        return;
    }
    if !captured() {
        if pressed && STATE.get().is_some_and(|s| s.input) {
            SKIP_UP.set(SKIP_UP.get() | bit);
            capture();
        }
        return;
    }
    mouse_move(pic, lparam);
    unsafe {
        if pressed {
            SetCapture(pic);
        } else if wparam.0 & 0x73 == 0 {
            // No button left down (MK_LBUTTON | MK_RBUTTON | MK_MBUTTON | MK_XBUTTON1 | MK_XBUTTON2).
            release_mouse_capture();
        }
    }
    send(Msg::MouseButton { button: b, down: pressed });
}

fn event_scan(vk: u32, raw: u32, extended: bool) -> u16 {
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

/// Keys that reach the window: all of them when the hook is not installed,
/// none while it is (it swallows what it sends). False to let Windows handle the key.
fn key(wparam: WPARAM, lparam: LPARAM, pressed: bool) -> bool {
    let vk = wparam.0 as u32;
    let hotkey = pressed && down(VK_CONTROL) && down(VK_MENU) && down(VK_SHIFT);
    if hotkey && vk == 'Q' as u32 {
        send(Msg::ReleaseAll);
        unsafe {
            let _ = DestroyWindow(hwnd());
        }
        return true;
    }
    if hotkey && let Some(m) = keys::monitor_key(vk) {
        pick_monitor(m);
        return true;
    }
    if !active() {
        return false;
    }
    if hook_on() {
        return true;
    }
    if hotkey && vk == 'Z' as u32 {
        release();
        return true;
    }
    if pressed && vk == VK_END.0 as u32 && down(VK_CONTROL) && down(VK_MENU) {
        // Ctrl+Alt+Del itself never reaches a window; Ctrl+Alt+End stands in for it.
        send(Msg::ReleaseAll);
        send(Msg::SendSas);
        return true;
    }
    let scan = event_scan(vk, ((lparam.0 >> 16) & 0xff) as u32, (lparam.0 >> 24) & 1 == 1);
    if scan == 0 { return true; }
    send(Msg::Key { scan, down: pressed });
    true
}

#[cfg(feature = "preview")]
fn paint_preview_desktop(hwnd: HWND) {
    use crate::gdi::{Canvas, rect, rgb};
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    let (w, h) = (r.right.max(1), r.bottom.max(1));
    let px = crate::gdi::scale(hwnd);
    let mut c = Canvas::begin_top(hwnd, rgb(0x161b26), h);
    if no_display() {
        return;
    }
    // Soft dusk-blue multi-band wallpaper so dark-glass alpha shows clearly.
    let bands = 16;
    for i in 0..bands {
        let y0 = h * i / bands;
        let y1 = h * (i + 1) / bands;
        let t = i as f32 / (bands - 1) as f32;
        let mix = |a: u32, b: u32| (a as f32 + (b as f32 - a as f32) * t).round() as u32;
        let col = (mix(0x1e, 0x2b) << 16) | (mix(0x28, 0x3b) << 8) | mix(0x42, 0x5c);
        c.fill(&rect(0, y0, w, y1), rgb(col));
    }
    // Simulated desktop app window in the middle.
    let mw = (w * 3 / 5).clamp(px(360), px(760)).min(w - px(48));
    let mh = (h * 3 / 5).clamp(px(220), px(460)).min(h - px(96));
    let ml = (w - mw) / 2;
    let mt = (h - px(44) - mh) / 2;
    let win_r = rect(ml, mt, ml + mw, mt + mh);
    c.round(&win_r, px(12), Some(rgb(0xf4f5f8)), Some((rgb(0xd4d8e2), 1)));
    let bar_h = px(32);
    c.fill(&rect(ml + 1, mt + bar_h, ml + mw - 1, mt + bar_h + 1), rgb(0xe1e4ec));
    let f = c.font(px(12), false);
    let title = format!("{} — 模拟远程桌面（按 F11 可切换全屏预览）", name());
    c.text(&rect(ml + px(14), mt, ml + mw - px(14), mt + bar_h), &title, f, rgb(0x3a3d47), false);
    // Subtle mock document lines inside the remote window.
    for row in 0..6 {
        let ly = mt + bar_h + px(22) + row * px(22);
        if ly + px(10) >= win_r.bottom - px(16) {
            break;
        }
        let frac = [72, 58, 84, 46, 68, 52][row as usize];
        let lw = (mw - px(40)) * frac / 100;
        c.round(&rect(ml + px(20), ly, ml + px(20) + lw, ly + px(9)), px(4), Some(rgb(0xe2e5ee)), None);
    }
    // Bottom taskbar strip.
    let tb_h = px(42);
    c.fill(&rect(0, h - tb_h, w, h), rgb(0x14171f));
    c.fill(&rect(0, h - tb_h, w, h - tb_h + 1), rgb(0x2a2f3c));
    let pill_w = px(180);
    c.round(
        &rect((w - pill_w) / 2, h - tb_h + px(8), (w + pill_w) / 2, h - px(8)),
        px(6),
        Some(rgb(0x232836)),
        None,
    );
}

unsafe extern "system" fn picture_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    #[cfg(feature = "preview")]
    if PREVIEW_MODE.load(Ordering::Relaxed) {
        match msg {
            WM_PAINT => {
                paint_preview_desktop(hwnd);
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_SIZE => {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                if !crate::toolbar::wants_keyboard() && !crate::toolbar::has_popup() {
                    if wparam.0 == windows::Win32::UI::Input::KeyboardAndMouse::VK_F11.0 as usize
                        || (wparam.0 == VK_ESCAPE.0 as usize && fullscreen())
                    {
                        toggle_fullscreen();
                        return LRESULT(0);
                    }
                }
            }
            _ => {}
        }
    }
    match msg {
        WM_INPUT => {
            game_mouse::raw(lparam);
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_TIMER if wparam.0 == game_mouse::TIMER => game_mouse::flush(),
        WM_MOUSEMOVE => {
            if should_release_mouse_capture(unsafe { GetCapture() } == hwnd, wparam.0) {
                release_mouse_capture();
            }
            // A menu, window move or off-picture pointer may have deferred the host hint.
            game_mouse::sync_auto();
            mouse_move(hwnd, lparam);
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP
        | WM_XBUTTONDOWN | WM_XBUTTONUP => {
            if matches!(msg, WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP)
                && should_release_mouse_capture(unsafe { GetCapture() } == hwnd, wparam.0)
            {
                release_mouse_capture();
            }
            if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
                if crate::toolbar::dismiss() {
                    let bit = match msg {
                        WM_LBUTTONDOWN => 1u8 << 0,
                        WM_RBUTTONDOWN => 1u8 << 1,
                        _ => 1u8 << 2,
                    };
                    SKIP_UP.set(SKIP_UP.get() | bit);
                    refresh_cursor(hwnd);
                    return LRESULT(0);
                }
                if crate::toolbar::has_modal_popup() {
                    return LRESULT(0);
                }
            }
            if crate::toolbar::has_modal_popup() || crate::toolbar::has_popup() {
                return LRESULT(0);
            }
            button(hwnd, msg, wparam, lparam);
            if matches!(msg, WM_XBUTTONDOWN | WM_XBUTTONUP) {
                return LRESULT(1);
            }
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            if active() && !crate::toolbar::has_modal_popup() && !crate::toolbar::has_popup() {
                let delta = ((wparam.0 >> 16) & 0xffff) as u16 as i16;
                send(Msg::Wheel { delta, horizontal: msg == WM_MOUSEHWHEEL });
            }
        }
        WM_CHAR => {
            if crate::toolbar::wants_keyboard() {
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    crate::toolbar::on_char(ch);
                }
                return LRESULT(0);
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
            if crate::toolbar::wants_keyboard() {
                if matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) {
                    crate::toolbar::on_key(wparam.0 as u32);
                }
                return LRESULT(0);
            }
            if crate::toolbar::has_popup() {
                if msg == WM_KEYDOWN && wparam.0 == VK_ESCAPE.0 as usize {
                    crate::toolbar::dismiss();
                    refresh_cursor(hwnd);
                    return LRESULT(0);
                }
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            if !key(wparam, lparam, matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN)) {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
        }
        WM_MOUSEACTIVATE => {
            // Clicking the picture focuses it, so keys and the hook follow.
            unsafe {
                let _ = SetFocus(Some(hwnd));
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_SETFOCUS => {
            install_hook();
            set_focused(true);
            sync_lock_keys();
            if captured()
                && !crate::toolbar::has_popup()
                && !crate::toolbar::has_modal_popup()
                && !mouse_down_outside_picture(hwnd)
            {
                game_mouse::sync_auto();
            }
        }
        WM_KILLFOCUS => {
            set_focused(false);
            release_on_focus_loss();
            SKIP_UP.set(0);
            remove_hook();
            release_mouse_capture();
            refresh_cursor(hwnd);
        }
        WM_CANCELMODE => {
            game_mouse::stop("cancel mode");
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_CAPTURECHANGED => {
            if !RELEASING_CAPTURE.get() { game_mouse::stop("capture changed"); }
            if !RELEASING_CAPTURE.get() && STATE.get().is_some_and(|s| s.input) {
                send(Msg::ReleaseAll);
                ROUTER.with_borrow_mut(KeyRouter::clear);
                bump_gamepad_resync();
                SKIP_UP.set(0);
            }
        }
        WM_SETCURSOR => {
            if !set_cursor(lparam) {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            return LRESULT(1);
        }
        WM_APP_CURSOR => {
            if CURSOR_DUMP.get().is_some() {
                let (_, to_destroy) = remote_hcursor();
                destroy_cursors(to_destroy);
            }
            refresh_cursor(hwnd);
            let leftover = {
                let mut c = CURSORS.lock().unwrap();
                std::mem::take(&mut c.evicted)
            };
            destroy_cursors(drain_evicted_built(&leftover));
        }
        WM_PAINT => {
            if !HAS_FRAME.load(Ordering::Acquire) {
                unsafe {
                    let mut ps = PAINTSTRUCT::default();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    if !hdc.0.is_null() {
                        let brush = HBRUSH(GetStockObject(BLACK_BRUSH).0);
                        let _ = FillRect(hdc, &ps.rcPaint, brush);
                    }
                    let _ = EndPaint(hwnd, &ps);
                }
                return LRESULT(0);
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_ERASEBKGND => return LRESULT(1),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

/// The frame Windows keeps around the window (which a maximised window
/// pushes off the screen): none at the top, where the title bar is client area.
fn calc_size(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        let p = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
        let (top, left) = (p.rgrc[0].top, p.rgrc[0].left);
        let r = DefWindowProcW(hwnd, WM_NCCALCSIZE, wparam, lparam);
        p.rgrc[0].top = top;
        if IsZoomed(hwnd).as_bool() && !fullscreen() {
            p.rgrc[0].top += p.rgrc[0].left - left;
        }
        r
    }
}

fn hit_test(hwnd: HWND, lparam: LPARAM) -> LRESULT {
    let mut p = windows::Win32::Foundation::POINT { x: lparam.0 as i16 as i32, y: (lparam.0 >> 16) as i16 as i32 };
    unsafe {
        let def = DefWindowProcW(hwnd, WM_NCHITTEST, WPARAM(0), lparam);
        if def.0 as u32 != HTCLIENT || fullscreen() {
            return def;
        }
        let _ = ScreenToClient(hwnd, &mut p);
        let dpi = GetDpiForWindow(hwnd);
        let border = GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        let cap_hit = (p.y < caption_px(hwnd)).then(|| crate::toolbar::caption_hit(p.x, p.y));
        if p.y < border && !IsZoomed(hwnd).as_bool() {
            if let Some(ht) = cap_hit {
                if ht == HTCLIENT {
                    return LRESULT(HTCLIENT as isize);
                }
                if matches!(ht, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) {
                    let edge = (border / 3).clamp(2, 3);
                    if p.y >= edge {
                        return LRESULT(ht as isize);
                    }
                    let mut c = RECT::default();
                    let _ = GetClientRect(hwnd, &mut c);
                    let resize = if p.x >= c.right - border { HTTOPRIGHT } else { HTTOP };
                    return LRESULT(resize as isize);
                }
            }
            let mut c = RECT::default();
            let _ = GetClientRect(hwnd, &mut c);
            let ht = if p.x < border * 2 {
                HTTOPLEFT
            } else if p.x >= c.right - border * 2 {
                HTTOPRIGHT
            } else {
                HTTOP
            };
            return LRESULT(ht as isize);
        }
        if let Some(ht) = cap_hit {
            return LRESULT(ht as isize);
        }
        def
    }
}

fn invalidate_caption(hwnd: HWND) {
    let mut c = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut c);
        c.bottom = c.bottom.min(caption_px(hwnd));
        let _ = InvalidateRect(Some(hwnd), Some(&c), false);
    }
}

/// The window itself: its title bar, frame and size; the picture has the rest.
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(r) = crate::toolbar::caption_mouse(hwnd, msg, wparam, lparam) {
        return r;
    }
    match msg {
        WM_NCCALCSIZE if wparam.0 != 0 => return calc_size(hwnd, wparam, lparam),
        WM_NCHITTEST => return hit_test(hwnd, lparam),
        WM_PAINT => crate::toolbar::paint_caption(hwnd),
        WM_ERASEBKGND => return LRESULT(1),
        WM_CHAR => {
            if crate::toolbar::wants_keyboard() {
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    crate::toolbar::on_char(ch);
                }
                return LRESULT(0);
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if crate::toolbar::wants_keyboard() {
                crate::toolbar::on_key(wparam.0 as u32);
                return LRESULT(0);
            }
            if crate::toolbar::has_popup() {
                if msg == WM_KEYDOWN && wparam.0 == VK_ESCAPE.0 as usize {
                    crate::toolbar::dismiss();
                    refresh_cursor(picture());
                    return LRESULT(0);
                }
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xffff) as u32 == WA_INACTIVE {
                deactivate();
            } else {
                set_focused(true);
                refresh_cursor(picture());
            }
            invalidate_caption(hwnd);
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_ACTIVATEAPP => {
            if wparam.0 == 0 {
                deactivate();
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_SETFOCUS => unsafe {
            // Keys go to the picture.
            let _ = SetFocus(Some(picture()));
        },
        WM_APP_GAME_MOUSE => match wparam.0 {
            1 => game_mouse::start_manual(),
            2 | 3 => game_mouse::apply_hint(lparam.0 as u32, wparam.0 == 2),
            4 => game_mouse::manual_release(),
            _ => game_mouse::reset("session/display reset"),
        },
        WM_APP_LOCK_KEYS => {
            if LOCK_KEYS.load(Ordering::Acquire) == 1 { sync_lock_keys(); }
        }
        WM_APP_RELEASE => release(),
        WM_APP_POINT => {
            hand_pointer_in(wparam.0 as u32 as i32, lparam.0 as i32);
            return LRESULT(0);
        }
        WM_APP_FULLSCREEN => toggle_fullscreen_on_ui(hwnd),
        WM_SIZE => {
            game_mouse::stop("window size");
            if wparam.0 == SIZE_MINIMIZED as usize {
                crate::toolbar::dismiss();
            }
            place_picture(hwnd);
            invalidate_caption(hwnd);
            crate::toolbar::follow();
            crate::quality::follow_window(hwnd);
            let cb = RESIZE_WAKE.lock().unwrap().clone();
            if let Some(f) = cb {
                f();
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_MOVE => {
            game_mouse::stop("window move");
            crate::toolbar::follow();
            crate::quality::follow_window(hwnd);
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_DISPLAYCHANGE => {
            game_mouse::stop("display change");
            crate::quality::follow_window(hwnd);
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_SETTINGCHANGE => {
            let light_changed = theme::refresh_light();
            let trans_changed = theme::refresh_transparency();
            if light_changed || trans_changed {
                if light_changed {
                    theme::viewer_frame(hwnd, crate::toolbar::caption_bg());
                    invalidate_caption(hwnd);
                }
                crate::toolbar::refresh();
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_DPICHANGED => {
            game_mouse::stop("DPI change");
            unsafe {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            place_picture(hwnd);
            invalidate_caption(hwnd);
            crate::toolbar::refresh();
            crate::quality::follow_window(hwnd);
        }
        WM_DESTROY => {
            game_mouse::reset("window closed");
            set_focused(false);
            save_current_window_pref(hwnd);
            {
                let pin = DETACHED.lock().unwrap_or_else(|e| e.into_inner());
                WINDOW.store(0, Ordering::Relaxed);
                clear_session_group(hwnd);
                set_display_prop(hwnd, pin.as_deref(), None);
            }
            remove_hook();
            *RESIZE_WAKE.lock().unwrap() = None;
            PICTURE.store(0, Ordering::Relaxed);
            BUILT.with_borrow_mut(|built| {
                for (_, (_, _, h)) in built.drain() {
                    unsafe {
                        let _ = DestroyCursor(h);
                    }
                }
            });
            if let Some(s) = STATE.get() {
                s.closed.store(true, Ordering::SeqCst);
            }
            unsafe { PostQuitMessage(0) };
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::{
        FAILED, FAILED_SHOW, failed, failed_ids, outside, should_hide_cursor, should_hide_cursor_at,
        should_install_hook, should_release_mouse_capture, viewer_cursor_target_size,
    };
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::RECT;

    #[test]
    fn remember_monitor_dpi_session_and_persistence_rules() {
        let mut sess = std::collections::HashMap::new();
        let mut pref = crate::quality::VdisplayPref::default();
        assert!(!pref.remember_monitor_dpi);

        // OFF: updates session only, does not persist.
        super::apply_set_monitor_dpi(&mut sess, &mut pref, "m1", 150);
        assert_eq!(sess.get("m1"), Some(&150));
        assert!(pref.monitor_dpi.is_empty());

        // Turn ON: immediately saves non-zero session DPIs.
        super::apply_toggle_remember_monitor_dpi(&mut sess, &mut pref, true);
        assert!(pref.remember_monitor_dpi);
        assert_eq!(pref.monitor_dpi.get("m1"), Some(&150));

        // Future DPI selection while ON persists too.
        super::apply_set_monitor_dpi(&mut sess, &mut pref, "m2", 125);
        assert_eq!(pref.monitor_dpi.get("m2"), Some(&125));

        // Turn OFF: clears persisted DPIs while keeping active session DPIs.
        super::apply_toggle_remember_monitor_dpi(&mut sess, &mut pref, false);
        assert!(!pref.remember_monitor_dpi);
        assert!(pref.monitor_dpi.is_empty());
        assert_eq!(sess.get("m1"), Some(&150));
        assert_eq!(sess.get("m2"), Some(&125));

        // Restore (0) clears both session and persisted DPI.
        super::apply_toggle_remember_monitor_dpi(&mut sess, &mut pref, true);
        super::apply_set_monitor_dpi(&mut sess, &mut pref, "m1", 0);
        assert_eq!(sess.get("m1"), None);
        assert_eq!(pref.monitor_dpi.get("m1"), None);
    }

    #[test]
    fn passive_physical_fallback_preserves_remembered_privacy_display() {
        let mut p = crate::quality::VdisplayPref { auto_privacy: true, ..Default::default() };
        super::remember_reported_monitor(&mut p, "first-physical", false);
        assert_eq!(p.last_display_id, "first-physical");
        super::remember_reported_monitor(&mut p, "remembered-virtual", true);
        super::remember_reported_monitor(&mut p, "temporary-physical", false);
        assert_eq!(p.last_display_id, "remembered-virtual");
        p.auto_privacy = false;
        super::remember_reported_monitor(&mut p, "normal-physical", false);
        assert_eq!(p.last_display_id, "normal-physical");
    }

    #[test]
    fn vdisplay_memory_tracks_ownership_and_preserves_unrestored_slots() {
        use crate::proto::{VdisplayMemoryEntry, VdisplayMemoryEvent, VdisplaySpec};
        let s1 = VdisplaySpec { width: 2560, height: 1440, hz: 120, dpi_percent: 125 };
        let s2 = VdisplaySpec { width: 1920, height: 1080, hz: 60, dpi_percent: 100 };
        let s3 = VdisplaySpec { width: 1280, height: 720, hz: 60, dpi_percent: 100 };

        // Partial restore (slots 0 and 2 alive, slot 1 missing) must not shrink remembered list.
        let mut owned = Vec::new();
        let mut remembered = vec![s1, s2, s3];
        let changed = super::apply_vdisplay_memory_event(
            &mut owned,
            &mut remembered,
            true,
            VdisplayMemoryEvent::Snapshot(vec![
                VdisplayMemoryEntry { id: "id-1".into(), spec: s1, saved_index: Some(0) },
                VdisplayMemoryEntry { id: "id-3".into(), spec: s3, saved_index: Some(2) },
            ]),
        );
        assert!(!changed);
        assert_eq!(remembered, vec![s1, s2, s3]);

        // Three desired, two restored; an extra live output is not a third restored slot.
        owned.push(VdisplayMemoryEntry { id: "extra".into(), spec: s2, saved_index: None });
        assert_eq!((remembered.len(), owned.iter().filter(|e| e.saved_index.is_some()).count(), owned.len()), (3, 2, 3));
        assert!(!super::apply_vdisplay_memory_event(
            &mut owned, &mut remembered, true, VdisplayMemoryEvent::Closed { id: "extra".into() },
        ));
        assert_eq!(remembered, vec![s1, s2, s3]);

        // Manual close of slot 0 removes only slot 0 and shifts slot 2 -> 1, keeping unrestored s2.
        let changed = super::apply_vdisplay_memory_event(
            &mut owned,
            &mut remembered,
            true,
            VdisplayMemoryEvent::Closed { id: "id-1".into() },
        );
        assert!(changed);
        assert_eq!(remembered, vec![s2, s3]);
        assert_eq!(owned.len(), 1);
        assert_eq!(owned[0].saved_index, Some(1));

        // Created appends when remember is ON.
        let changed = super::apply_vdisplay_memory_event(
            &mut owned,
            &mut remembered,
            true,
            VdisplayMemoryEvent::Created { id: "id-4".into(), spec: s1 },
        );
        assert!(changed);
        assert_eq!(remembered, vec![s2, s3, s1]);
        assert_eq!(owned[1].saved_index, Some(2));

        // Manually recreating missing slot 0 binds the new ID without counting another display.
        assert!(!super::apply_vdisplay_memory_event(&mut owned, &mut remembered, true,
            VdisplayMemoryEvent::Created { id: "recreated".into(), spec: VdisplaySpec { dpi_percent: 125, ..s2 } }));
        assert_eq!(owned.last().unwrap().saved_index, Some(0));
        assert_eq!(remembered, vec![s2, s3, s1]);
        assert!(super::apply_vdisplay_memory_event(&mut owned, &mut remembered, true,
            VdisplayMemoryEvent::Closed { id: "recreated".into() }));
        assert_eq!(remembered, vec![s3, s1]);

        // Turning remember ON mid-session snapshots currently owned displays.
        let mut remembered2 = Vec::new();
        super::apply_toggle_remember_vdisplays(&mut owned, &mut remembered2, true);
        assert_eq!(remembered2, vec![s3, s1]);
        assert_eq!(owned[0].saved_index, Some(0));
        assert_eq!(owned[1].saved_index, Some(1));
    }

    #[test]
    fn a_window_that_could_not_be_opened_is_said_so_for_a_moment() {
        let just = "test-display-failed-now";
        let stale = "test-display-failed-long-ago";
        failed(just);
        FAILED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((stale.to_string(), Instant::now() - FAILED_SHOW - Duration::from_secs(1)));
        let ids = failed_ids();
        assert!(ids.contains(&just.to_string()), "{ids:?}");
        assert!(!ids.contains(&stale.to_string()), "{ids:?}");
    }

    #[test]
    fn a_pointer_outside_the_client_area_has_left_the_picture() {
        let c = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        assert!(!outside(0, 0, c));
        assert!(!outside(799, 599, c));
        assert!(outside(800, 300, c), "the client area ends before its width");
        assert!(outside(300, 600, c));
        assert!(outside(-1, 300, c));
    }

    #[test]
    fn cursor_target_size_matches_host_physical_screen_proportion() {
        // PETERBOOK (2880x1920, 175% DPI, CursorBaseSize=48 -> disp=72x72)
        // viewed fullscreen on 2560x1440 monitor -> letterboxed picture is 2160x1440 (0.75x) -> 54x54.
        assert_eq!(
            viewer_cursor_target_size(72, 72, (2880, 1920), (2560, 1440), Some((2880, 1920))),
            (54, 54)
        );
        // Same host streamed at 720p (1080x720) in 2560x1440 fullscreen still uses 2880 monitor width -> 54x54.
        assert_eq!(
            viewer_cursor_target_size(72, 72, (1080, 720), (2560, 1440), Some((2880, 1920))),
            (54, 54)
        );
        // Local PC (2560x1440, 100% DPI, CursorBaseSize=48 -> disp=48x48) viewed fullscreen on 2560x1440 -> 48x48.
        assert_eq!(
            viewer_cursor_target_size(48, 48, (2560, 1440), (2560, 1440), Some((2560, 1440))),
            (48, 48)
        );
        // Windowed 85% (2176x1180 -> letterbox 1770x1180) of 2880x1920 -> 72 * 1770 / 2880 = 44.25 -> 44x44.
        assert_eq!(
            viewer_cursor_target_size(72, 72, (2880, 1920), (2176, 1180), Some((2880, 1920))),
            (44, 44)
        );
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
    fn window_pref_round_trip_and_isolation() {
        let dir = std::env::temp_dir().join(format!("rc-winpref-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("window.txt");
        let _ = std::fs::remove_file(&path);

        let p1 = super::WindowPref { left: 100, top: 80, right: 1380, bottom: 800, maximized: false, fullscreen: false };
        let p2 = super::WindowPref { left: 2000, top: 40, right: 3280, bottom: 900, maximized: true, fullscreen: true };
        super::save_window_pref_to(&path, "host-a", p1);
        super::save_window_pref_to(&path, "host-b", p2);

        assert_eq!(super::load_window_pref_from(&path, "host-a"), Some(p1));
        assert_eq!(super::load_window_pref_from(&path, "host-b"), Some(p2));
        assert_eq!(super::load_window_pref_from(&path, "host-c"), None);

        // Updating host-a keeps host-b untouched.
        let p1_new = super::WindowPref { left: 200, top: 120, right: 1400, bottom: 840, maximized: true, fullscreen: false };
        super::save_window_pref_to(&path, "host-a", p1_new);
        assert_eq!(super::load_window_pref_from(&path, "host-a"), Some(p1_new));
        assert_eq!(super::load_window_pref_from(&path, "host-b"), Some(p2));

        // Legacy 6-column format (without fullscreen flag) still parses with fullscreen=false.
        assert_eq!(
            super::parse_window_pref_line("legacy-host\t10\t20\t1290\t740\t1"),
            Some(("legacy-host", super::WindowPref { left: 10, top: 20, right: 1290, bottom: 740, maximized: true, fullscreen: false }))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clamp_rect_keeps_disconnected_and_oversized_windows_visible() {
        let work = windows::Win32::Foundation::RECT { left: 0, top: 0, right: 1920, bottom: 1040 };

        // Window previously on an unplugged right-hand external monitor.
        let offscreen = windows::Win32::Foundation::RECT { left: 2560, top: 100, right: 3840, bottom: 900 };
        let clamped = super::clamp_rect_to_work_area(offscreen, work);
        assert_eq!(clamped.right - clamped.left, 1280);
        assert_eq!(clamped.bottom - clamped.top, 800);
        assert!(clamped.left >= work.left && clamped.right <= work.right);
        assert!(clamped.top >= work.top && clamped.bottom <= work.bottom);

        // Window larger than current laptop screen shrinks to fit work area.
        let huge = windows::Win32::Foundation::RECT { left: -500, top: -200, right: 3000, bottom: 2000 };
        let shrunk = super::clamp_rect_to_work_area(huge, work);
        assert_eq!(shrunk.left, 0);
        assert_eq!(shrunk.top, 0);
        assert_eq!(shrunk.right, 1920);
        assert_eq!(shrunk.bottom, 1040);
    }

    #[test]
    fn game_mouse_initial_monitor_does_not_cancel_early_hint() {
        assert!(!super::game_mouse_display_changed(None, Some("A")));
        assert!(!super::game_mouse_display_changed(Some("A"), Some("A")));
        assert!(super::game_mouse_display_changed(Some("A"), Some("B")));
        assert!(super::game_mouse_display_changed(Some("A"), None));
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
    fn fullscreen_hidden_cursor_stays_visible_in_top_safe_zone() {
        assert!(!should_hide_cursor_at(false, Some(0), 20));
        assert!(!should_hide_cursor_at(false, Some(500), 20));
        assert!(!should_hide_cursor_at(false, None, 20));
        assert!(!should_hide_cursor_at(true, Some(-2), 20));
        assert!(!should_hide_cursor_at(true, Some(0), 20));
        assert!(!should_hide_cursor_at(true, Some(20), 20));
        assert!(should_hide_cursor_at(true, Some(21), 20));
        assert!(should_hide_cursor_at(true, None, 20));
    }

    #[test]
    fn window_pref_concurrent_saves_preserve_all_displays() {
        let dir = std::env::temp_dir().join(format!("rc-winpref-conc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("window.txt");

        let handles: Vec<_> = (0..6)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let pref = super::WindowPref {
                        left: 100 + i * 50,
                        top: 80 + i * 30,
                        right: 1100 + i * 50,
                        bottom: 780 + i * 30,
                        maximized: i % 2 == 1,
                        fullscreen: i % 3 == 0,
                    };
                    super::save_window_pref_to(&path, &format!("host-a#disp-{i}"), pref);
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        for i in 0..6 {
            let expected = super::WindowPref {
                left: 100 + i * 50,
                top: 80 + i * 30,
                right: 1100 + i * 50,
                bottom: 780 + i * 30,
                maximized: i % 2 == 1,
                fullscreen: i % 3 == 0,
            };
            assert_eq!(super::load_window_pref_from(&path, &format!("host-a#disp-{i}")), Some(expected));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_group_property_isolates_different_hosts() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE};
        use windows::core::w;

        let make_msg_wnd = || unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                None,
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .unwrap()
        };
        let host1_main = make_msg_wnd();
        let host1_popout = make_msg_wnd();
        let host2_main = make_msg_wnd();

        super::set_session_group(host1_main, host1_main.0 as isize);
        super::set_session_group(host1_popout, host1_main.0 as isize);
        super::set_session_group(host2_main, host2_main.0 as isize);

        assert_eq!(super::window_session_group(host1_popout), host1_main.0 as isize);
        assert_eq!(super::window_session_group(host1_main), super::window_session_group(host1_popout));
        assert_ne!(super::window_session_group(host1_popout), super::window_session_group(host2_main));

        // The same HWND survives a monitor switch; match its current target, not the original ID.
        let key2 = super::display_prop("virtual-2").unwrap();
        let key3 = super::display_prop("virtual-3").unwrap();
        super::set_display_prop(host1_popout, None, Some("virtual-2"));
        assert!(!unsafe { super::GetPropW(host1_popout, &key2) }.is_invalid());
        super::set_display_prop(host1_popout, Some("virtual-2"), Some("virtual-3"));
        assert!(unsafe { super::GetPropW(host1_popout, &key2) }.is_invalid());
        assert!(!unsafe { super::GetPropW(host1_popout, &key3) }.is_invalid());
        super::set_display_prop(host1_popout, Some("virtual-3"), None);
        super::clear_session_group(host1_popout);
        assert_eq!(super::window_session_group(host1_popout), 0);

        unsafe {
            let _ = DestroyWindow(host1_main);
            let _ = DestroyWindow(host1_popout);
            let _ = DestroyWindow(host2_main);
        }
    }
}
