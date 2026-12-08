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
        atomic::{AtomicBool, AtomicIsize, Ordering},
    },
};

use anyhow::{Result, bail};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            BLACK_BRUSH, BeginPaint, ClientToScreen, EndPaint, FillRect, GetMonitorInfoW, GetStockObject, HBRUSH,
            InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, MonitorFromWindow, PAINTSTRUCT,
            ScreenToClient,
        },
        System::{LibraryLoader::GetModuleHandleW, Threading::{AttachThreadInput, GetCurrentThreadId}},
        UI::{
            HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi},
            Input::{
                GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS,
                RAWINPUTHEADER, RID_INPUT, RIDEV_REMOVE, RIM_TYPEMOUSE, RegisterRawInputDevices,
                KeyboardAndMouse::{
                    GetAsyncKeyState, GetCapture, GetFocus, GetKeyState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
                    ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_END, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN,
                    VK_SHIFT,
                },
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, w},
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
    last_pos: Mutex<(u16, u16)>,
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
            last_pos: Mutex::new((0, 0)),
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
/// Posted by `toggle_mouse_lock()` or the keyboard hook (`Ctrl+Alt+Shift+M`).
const WM_APP_MOUSE_LOCK: u32 = WM_APP + 4;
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
/// User manually toggled relative mouse lock (game look mode) on.
static MOUSE_LOCK_MANUAL: AtomicBool = AtomicBool::new(false);
/// True while Raw Input (`WM_INPUT`) + `ClipCursor` relative mouse lock is currently engaged.
static MOUSE_LOCK_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Suppresses automatic mouse lock after an explicit user unlock until the host cursor reappears.
static AUTO_LOCK_SUPPRESSED: AtomicBool = AtomicBool::new(false);

pub fn mark_frame_shown() {
    HAS_FRAME.store(true, Ordering::Release);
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

pub fn set_no_display(on: bool) {
    if NO_DISPLAY.swap(on, Ordering::SeqCst) != on {
        crate::toolbar::on_no_display_changed(on);
    }
}

pub fn no_display() -> bool {
    NO_DISPLAY.load(Ordering::SeqCst)
}

pub fn set_privacy_screen(on: bool, error: String, allowed: bool) {
    *PRIVACY_REQUEST.lock().unwrap() = None;
    PRIVACY_SCREEN.store(on, Ordering::SeqCst);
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

pub fn send_ctrl(msg: Msg) {
    if let Some(s) = STATE.get() {
        let _ = s.ctrl.send(msg);
    }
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

pub fn select_monitor_index(index: usize) {
    let id_to_save = {
        let g = MONITORS.lock().unwrap();
        g.1.get(index).map(|m| m.id.clone())
    };
    if let (Some(dev), Some(id)) = (crate::quality::current_device_id(), id_to_save) {
        crate::quality::save_vdisp_pref(&dev, |p| p.last_display_id = id);
    }
    if let Some(s) = STATE.get() {
        let _ = s.ctrl.send(Msg::SelectMonitor { index: index.min(255) as u8 });
    }
}

/// The host sent its display list (any thread, also before the window exists).
pub fn set_monitors(current: usize, list: &[MonitorDesc]) {
    *MONITORS.lock().unwrap() = (current, list.to_vec());
    if !list.is_empty() {
        NO_DISPLAY.store(false, Ordering::SeqCst);
        if let (Some(dev), Some(m)) = (crate::quality::current_device_id(), list.get(current)) {
            let id = m.id.clone();
            crate::quality::save_vdisp_pref(&dev, |p| p.last_display_id = id);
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
                AUTO_LOCK_SUPPRESSED.store(false, Ordering::Relaxed);
            }
            Msg::CursorUse { id } => {
                c.set_cursor_use(id);
                AUTO_LOCK_SUPPRESSED.store(false, Ordering::Relaxed);
            }
            Msg::CursorHidden => {
                if !matches!(c.shown, Shown::Hidden) {
                    log!("cursor hidden");
                }
                c.shown = Shown::Hidden;
            }
            _ => return,
        }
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
        let class = w!("remote-control-session");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            lpszClassName: class,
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
        let (win_x, win_y, win_w, win_h, start_maximized) = if let Some(pref) = saved_pref {
            let clamped = clamp_pref_to_nearest_monitor(pref);
            (clamped.left, clamped.top, clamped.right - clamped.left, clamped.bottom - clamped.top, pref.maximized)
        } else {
            (CW_USEDEFAULT, CW_USEDEFAULT, default_w, default_h, false)
        };
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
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
        bring_to_foreground(hwnd, start_maximized);
        Ok(pic)
    }
}

/// Per-device viewer window placement kept in `%APPDATA%\remote-control\window.txt`:
/// `<device_id>\t<left>\t<top>\t<right>\t<bottom>\t<maximized 0|1>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowPref {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    maximized: bool,
}

const MIN_SAVED_WIN_W: i32 = 320;
const MIN_SAVED_WIN_H: i32 = 240;

static PREF_DEVICE: Mutex<Option<String>> = Mutex::new(None);

fn window_pref_path() -> PathBuf {
    crate::net::default_key_path().with_file_name("window.txt")
}

fn active_window_pref_device() -> Option<String> {
    if cfg!(feature = "preview") {
        return None;
    }
    crate::quality::current_device_id().filter(|d| !d.is_empty() && d != "preview-device")
}

fn parse_window_pref_line(line: &str) -> Option<(&str, WindowPref)> {
    let f: Vec<&str> = line.trim_end().split('\t').collect();
    if f.len() != 6 || f[0].is_empty() {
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
    if right - left < MIN_SAVED_WIN_W || bottom - top < MIN_SAVED_WIN_H {
        return None;
    }
    Some((f[0], WindowPref { left, top, right, bottom, maximized }))
}

fn format_window_pref_line(device: &str, p: WindowPref) -> String {
    format!("{device}\t{}\t{}\t{}\t{}\t{}", p.left, p.top, p.right, p.bottom, p.maximized as u8)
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
    let mut entries: Vec<(String, WindowPref)> = std::fs::read_to_string(path)
        .ok()
        .map(|text| {
            text.lines()
                .filter_map(parse_window_pref_line)
                .map(|(d, p)| (d.to_string(), p))
                .collect()
        })
        .unwrap_or_default();
    if let Some((_, existing)) = entries.iter_mut().find(|(d, _)| d == device) {
        if *existing == pref {
            return;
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
    if let Err(e) = crate::store::write_atomic(path, out.as_bytes()) {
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
    let pref = WindowPref { left: rc.left, top: rc.top, right: rc.right, bottom: rc.bottom, maximized };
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

/// The host's name, as the title bar shows it.
pub fn name() -> String {
    STATE.get().map(|s| s.title.lock().unwrap().clone()).unwrap_or_default()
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
    sync_mouse_lock();
    crate::toolbar::refresh();
}

/// Closes the session window (any thread).
pub fn close() {
    unsafe {
        let _ = PostMessageW(Some(hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

fn send(m: Msg) {
    if let Some(s) = STATE.get()
        && s.input
    {
        let _ = s.ctrl.send(m);
    }
}

fn down(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

/// Window position to stream position (0..=65535), clamped to the picture.
fn to_stream(hwnd: HWND, lparam: LPARAM) -> (u16, u16) {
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
    (norm(x, r.left, r.right), norm(y, r.top, r.bottom))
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

/// Decides whether relative mouse lock (`WM_INPUT` + `ClipCursor`) should be active.
/// Engages either on explicit manual toggle (windowed or fullscreen) or automatically
/// in fullscreen when the remote host hides the cursor (typical for FPS / 3D games),
/// unless the user explicitly unlocked until the remote cursor reappears.
fn should_lock_mouse(
    can_capture: bool,
    has_popup: bool,
    manual: bool,
    is_fullscreen: bool,
    cursor_hidden: bool,
    auto_suppressed: bool,
) -> bool {
    can_capture && !has_popup && (manual || (is_fullscreen && cursor_hidden && !auto_suppressed))
}

/// Splits an arbitrary `i32` raw mouse delta into `i16` chunks without dropping counts.
fn split_raw_delta(mut dx: i32, mut dy: i32) -> impl Iterator<Item = (i16, i16)> {
    std::iter::from_fn(move || {
        if dx == 0 && dy == 0 {
            return None;
        }
        let sx = dx.clamp(i16::MIN as i32, i16::MAX as i32);
        let sy = dy.clamp(i16::MIN as i32, i16::MAX as i32);
        dx -= sx;
        dy -= sy;
        Some((sx as i16, sy as i16))
    })
}

pub fn mouse_lock_active() -> bool {
    MOUSE_LOCK_ACTIVE.load(Ordering::Relaxed)
}

pub fn toggle_mouse_lock() {
    let hwnd = hwnd();
    if hwnd.is_invalid() {
        return;
    }
    // Always post asynchronously so callers inside `toolbar::with(...)` never re-enter
    // toolbar's RefCell borrow when `sync_mouse_lock` queries `has_popup()` / `refresh()`.
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APP_MOUSE_LOCK, WPARAM(0), LPARAM(0));
    }
}

pub fn request_sync_mouse_lock() {
    let h = PICTURE.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_APP_CURSOR, WPARAM(0), LPARAM(0));
        }
    }
}

fn host_cursor_hidden() -> bool {
    matches!(CURSORS.lock().unwrap().shown, Shown::Hidden)
}

fn clip_rect_for_picture(pic: HWND) -> Option<RECT> {
    if pic.is_invalid() {
        return None;
    }
    let mut c = RECT::default();
    unsafe {
        GetClientRect(pic, &mut c).ok()?;
        let w = c.right - c.left;
        let h = c.bottom - c.top;
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut center = windows::Win32::Foundation::POINT { x: w / 2, y: h / 2 };
        if !ClientToScreen(pic, &mut center).as_bool() {
            return None;
        }
        Some(RECT { left: center.x, top: center.y, right: center.x + 1, bottom: center.y + 1 })
    }
}

fn register_raw_mouse(pic: HWND, enable: bool) {
    let rid = RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x02,
        dwFlags: if enable { RAWINPUTDEVICE_FLAGS(0) } else { RIDEV_REMOVE },
        hwndTarget: if enable { pic } else { HWND::default() },
    };
    unsafe {
        if let Err(e) = RegisterRawInputDevices(&[rid], size_of::<RAWINPUTDEVICE>() as u32) {
            log!("raw mouse {} failed: {e}", if enable { "register" } else { "unregister" });
        }
    }
}

fn disengage_mouse_lock() {
    if MOUSE_LOCK_ACTIVE.swap(false, Ordering::Relaxed) {
        unsafe {
            let _ = ClipCursor(None);
        }
        register_raw_mouse(HWND::default(), false);
        log!("mouse lock off");
        refresh_cursor(picture());
        crate::toolbar::refresh();
    }
}

fn sync_mouse_lock() {
    let pic = picture();
    let can_capture = active() && !pic.is_invalid() && unsafe { GetFocus() } == pic;
    let want = should_lock_mouse(
        can_capture,
        crate::toolbar::has_popup() || crate::toolbar::has_modal_popup(),
        MOUSE_LOCK_MANUAL.load(Ordering::Relaxed),
        fullscreen(),
        host_cursor_hidden(),
        AUTO_LOCK_SUPPRESSED.load(Ordering::Relaxed),
    );
    if want {
        if let Some(r) = clip_rect_for_picture(pic) {
            let was_active = MOUSE_LOCK_ACTIVE.swap(true, Ordering::Relaxed);
            if !was_active {
                register_raw_mouse(pic, true);
                log!("mouse lock on");
            }
            unsafe {
                let _ = ClipCursor(Some(&r));
            }
            if !was_active {
                refresh_cursor(pic);
                crate::toolbar::refresh();
            }
        }
    } else {
        disengage_mouse_lock();
    }
}

fn toggle_mouse_lock_on_ui() {
    if !input() {
        return;
    }
    if MOUSE_LOCK_ACTIVE.load(Ordering::Relaxed) || MOUSE_LOCK_MANUAL.load(Ordering::Relaxed) {
        MOUSE_LOCK_MANUAL.store(false, Ordering::Relaxed);
        if host_cursor_hidden() {
            AUTO_LOCK_SUPPRESSED.store(true, Ordering::Relaxed);
        }
        send(Msg::ReleaseAll);
        ROUTER.with_borrow_mut(KeyRouter::clear);
        disengage_mouse_lock();
    } else {
        AUTO_LOCK_SUPPRESSED.store(false, Ordering::Relaxed);
        MOUSE_LOCK_MANUAL.store(true, Ordering::Relaxed);
        if !captured() {
            capture();
        }
        let pic = picture();
        if !pic.is_invalid() && unsafe { GetFocus() } != pic {
            unsafe {
                let _ = SetFocus(Some(pic));
            }
        }
        sync_mouse_lock();
    }
}

fn handle_raw_input(lparam: LPARAM) {
    if !MOUSE_LOCK_ACTIVE.load(Ordering::Relaxed) || !active() || crate::toolbar::has_popup() {
        return;
    }
    let mut raw: RAWINPUT = unsafe { std::mem::zeroed() };
    let mut size = size_of::<RAWINPUT>() as u32;
    let res = unsafe {
        GetRawInputData(
            HRAWINPUT(lparam.0 as *mut _),
            RID_INPUT,
            Some(&mut raw as *mut RAWINPUT as *mut std::ffi::c_void),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if res == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE.0 {
        return;
    }
    let mouse = unsafe { raw.data.mouse };
    if (mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0) != 0 {
        return;
    }
    if mouse.lLastX == 0 && mouse.lLastY == 0 {
        return;
    }
    set_host_cursor(None);
    for (dx, dy) in split_raw_delta(mouse.lLastX, mouse.lLastY) {
        send(Msg::MouseDelta { dx, dy });
    }
}

/// In windowed mode (hook off), keep `Win` and `Win+<key>` chords local so
/// pressing `Win`, `Win+D`, or `Win+Shift+S` never leaks a Start Menu tap to the host.
#[allow(dead_code)]
fn is_local_win_chord(vk: u32, pressed: bool, win_down: bool) -> bool {
    vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32 || (pressed && win_down)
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
    log!("input captured");
    show_title(hwnd());
    sync_mouse_lock();
    refresh_cursor(pic);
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
    if let Some(s) = STATE.get() {
        s.captured.store(false, Ordering::Relaxed);
    }
    MOUSE_LOCK_MANUAL.store(false, Ordering::Relaxed);
    if host_cursor_hidden() {
        AUTO_LOCK_SUPPRESSED.store(true, Ordering::Relaxed);
    }
    disengage_mouse_lock();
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
    send(Msg::ReleaseAll);
    ROUTER.with_borrow_mut(KeyRouter::clear);
}

fn set_focused(on: bool) {
    if let Some(s) = STATE.get() {
        s.focused.store(on && s.input, Ordering::Release);
    }
}

/// The session window lost foreground/activation: release held input, clear
/// local hook/capture, and restore captured state so switching back resumes control.
/// Toolbar popups stay open (they are owned non-topmost windows, so other apps
/// cover them naturally while local screenshot tools can capture them cleanly).
fn deactivate() {
    MOUSE_LOCK_MANUAL.store(false, Ordering::Relaxed);
    disengage_mouse_lock();
    set_focused(false);
    send(Msg::ReleaseAll);
    ROUTER.with_borrow_mut(KeyRouter::clear);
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
    if MOUSE_LOCK_ACTIVE.load(Ordering::Relaxed) {
        unsafe { SetCursor(None) };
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
    let scan = match kb.scanCode {
        // Some keys (media keys) come without a scan code.
        0 => unsafe { MapVirtualKeyW(kb.vkCode, MAPVK_VK_TO_VSC_EX) as u16 },
        raw => keys::scan_code(raw, kb.flags.0 & LLKHF_EXTENDED.0 != 0),
    };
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
            true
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
        Route::ToggleMouseLock => {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_MOUSE_LOCK, WPARAM(0), LPARAM(0));
            }
            true
        }
    }
}

fn mouse_move(hwnd: HWND, lparam: LPARAM) {
    if !active() || crate::toolbar::has_popup() || MOUSE_LOCK_ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    let (x, y) = to_stream(hwnd, lparam);
    if let Some(s) = STATE.get() {
        let mut last = s.last_pos.lock().unwrap();
        if *last == (x, y) {
            return;
        }
        *last = (x, y);
    }
    set_host_cursor(None);
    send(Msg::MouseMove { x, y });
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
    if !pressed && SKIP_UP.get() & bit != 0 {
        SKIP_UP.set(SKIP_UP.get() & !bit);
        return;
    }
    if unsafe { GetForegroundWindow() } != hwnd() {
        return;
    }
    if !captured() {
        if pressed && STATE.get().is_some_and(|s| s.input) {
            SKIP_UP.set(SKIP_UP.get() | bit);
            capture();
        }
        return;
    }
    if !MOUSE_LOCK_ACTIVE.load(Ordering::Relaxed) {
        mouse_move(pic, lparam);
    }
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
    if hotkey && vk == 'M' as u32 {
        toggle_mouse_lock_on_ui();
        return true;
    }
    if pressed && vk == VK_END.0 as u32 && down(VK_CONTROL) && down(VK_MENU) {
        // Ctrl+Alt+Del itself never reaches a window; Ctrl+Alt+End stands in for it.
        send(Msg::ReleaseAll);
        send(Msg::SendSas);
        return true;
    }
    let mut scan = ((lparam.0 >> 16) & 0xff) as u16;
    let extended = (lparam.0 >> 24) & 1 == 1;
    if scan == 0 {
        // Some keys (media keys) come without a scan code.
        let s = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) } as u16;
        if s == 0 {
            return true;
        }
        scan = s;
    } else if extended {
        scan |= 0xE000;
    }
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
            handle_raw_input(lparam);
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_MOUSEMOVE => {
            if should_release_mouse_capture(unsafe { GetCapture() } == hwnd, wparam.0) {
                release_mouse_capture();
            }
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
            sync_mouse_lock();
            set_focused(true);
        }
        WM_KILLFOCUS => {
            disengage_mouse_lock();
            set_focused(false);
            send(Msg::ReleaseAll);
            ROUTER.with_borrow_mut(KeyRouter::clear);
            SKIP_UP.set(0);
            remove_hook();
            release_mouse_capture();
            refresh_cursor(hwnd);
        }
        WM_CAPTURECHANGED => {
            if !RELEASING_CAPTURE.get() && STATE.get().is_some_and(|s| s.input) {
                send(Msg::ReleaseAll);
                ROUTER.with_borrow_mut(KeyRouter::clear);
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
            sync_mouse_lock();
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
        WM_APP_RELEASE => release(),
        WM_APP_FULLSCREEN => toggle_fullscreen_on_ui(hwnd),
        WM_APP_MOUSE_LOCK => toggle_mouse_lock_on_ui(),
        WM_SIZE => {
            if wparam.0 == SIZE_MINIMIZED as usize {
                crate::toolbar::dismiss();
            }
            place_picture(hwnd);
            sync_mouse_lock();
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
            sync_mouse_lock();
            crate::toolbar::follow();
            crate::quality::follow_window(hwnd);
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_DISPLAYCHANGE => {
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
            MOUSE_LOCK_MANUAL.store(false, Ordering::Relaxed);
            disengage_mouse_lock();
            save_current_window_pref(hwnd);
            remove_hook();
            *RESIZE_WAKE.lock().unwrap() = None;
            WINDOW.store(0, Ordering::Relaxed);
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
        is_local_win_chord, should_hide_cursor, should_hide_cursor_at, should_install_hook, should_lock_mouse,
        should_release_mouse_capture, split_raw_delta, viewer_cursor_target_size,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LWIN, VK_RWIN};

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

        let p1 = super::WindowPref { left: 100, top: 80, right: 1380, bottom: 800, maximized: false };
        let p2 = super::WindowPref { left: 2000, top: 40, right: 3280, bottom: 900, maximized: true };
        super::save_window_pref_to(&path, "host-a", p1);
        super::save_window_pref_to(&path, "host-b", p2);

        assert_eq!(super::load_window_pref_from(&path, "host-a"), Some(p1));
        assert_eq!(super::load_window_pref_from(&path, "host-b"), Some(p2));
        assert_eq!(super::load_window_pref_from(&path, "host-c"), None);

        // Updating host-a keeps host-b untouched.
        let p1_new = super::WindowPref { left: 200, top: 120, right: 1400, bottom: 840, maximized: true };
        super::save_window_pref_to(&path, "host-a", p1_new);
        assert_eq!(super::load_window_pref_from(&path, "host-a"), Some(p1_new));
        assert_eq!(super::load_window_pref_from(&path, "host-b"), Some(p2));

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
    fn mouse_lock_policy_and_delta_splitting() {
        // Fullscreen + hidden remote cursor automatically engages lock unless suppressed.
        assert!(should_lock_mouse(true, false, false, true, true, false));
        assert!(!should_lock_mouse(true, false, false, true, true, true));
        assert!(!should_lock_mouse(true, false, false, false, true, false));
        // Manual lock works even in windowed mode when cursor is visible.
        assert!(should_lock_mouse(true, false, true, false, false, false));
        // Toolbar popup or unfocused window always disengages lock.
        assert!(!should_lock_mouse(false, false, true, true, true, false));
        assert!(!should_lock_mouse(true, true, true, true, true, false));

        assert_eq!(split_raw_delta(0, 0).collect::<Vec<_>>(), vec![]);
        assert_eq!(split_raw_delta(15, -22).collect::<Vec<_>>(), vec![(15, -22)]);
        assert_eq!(
            split_raw_delta(40_000, -40_000).collect::<Vec<_>>(),
            vec![(i16::MAX, i16::MIN), ((40_000 - i16::MAX as i32) as i16, (-40_000 - i16::MIN as i32) as i16)]
        );
    }
}
