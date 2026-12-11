//! macOS: the session window's state, shared with `view.rs` (same API as the
//! Windows `window.rs`). The AppKit window itself is in `mac/viewer.rs`.

#![allow(dead_code)]

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::Result;

use crate::{
    keys, log,
    proto::{MonitorDesc, Msg, WIN_WATCH_LIST, WIN_WATCH_OFF, WindowDesc},
    view::CtrlTx,
};

#[allow(unused_imports)]
pub use crate::macviewer::{Handle, close, create, fullscreen, initial_client_size, picture, refresh_chrome, run_loop, toggle_fullscreen};

pub struct WindowState {
    pub ctrl: CtrlTx,
    /// Size of the streamed picture, for mapping the pointer.
    pub stream: Mutex<(u32, u32)>,
    pub closed: AtomicBool,
    /// Whether the viewer window currently has input focus (gates gamepad polling).
    pub focused: Arc<AtomicBool>,
    pub input: bool,
    pub hook_test: bool,
    pub title: Mutex<String>,
}

impl WindowState {
    pub fn new(ctrl: CtrlTx, stream: (u32, u32), input: bool, hook_test: bool) -> Arc<WindowState> {
        Arc::new(WindowState {
            ctrl,
            stream: Mutex::new(stream),
            closed: AtomicBool::new(false),
            focused: Arc::new(AtomicBool::new(input)),
            input,
            hook_test,
            title: Mutex::default(),
        })
    }
}

pub(crate) static STATE: OnceLock<Arc<WindowState>> = OnceLock::new();

static HAS_FRAME: AtomicBool = AtomicBool::new(false);
static HOST_CURSOR: Mutex<Option<(u16, u16)>> = Mutex::new(None);
static HOST_CURSOR_DIRTY: AtomicBool = AtomicBool::new(false);
static CURSOR_WAKE: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);
static RESIZE_WAKE: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);
static CURSOR_DUMP: OnceLock<PathBuf> = OnceLock::new();
static VDRIVER: Mutex<(u8, String)> = Mutex::new((0, String::new()));
static VDISP_ERR: Mutex<Option<String>> = Mutex::new(None);
static NO_DISPLAY: AtomicBool = AtomicBool::new(false);
static PRIVACY_SCREEN: AtomicBool = AtomicBool::new(false);
static PRIVACY_ALLOWED: AtomicBool = AtomicBool::new(true);
static PRIVACY_ERR: Mutex<Option<String>> = Mutex::new(None);
static PRIVACY_REQUEST: Mutex<Option<(bool, Instant)>> = Mutex::new(None);
static MONITORS: Mutex<(usize, Vec<MonitorDesc>)> = Mutex::new((0, Vec::new()));
static REMOTE_WINDOWS: Mutex<Vec<WindowDesc>> = Mutex::new(Vec::new());

/// The host's cursor shapes by id, and the one in use (`None`: hidden).
#[derive(Default)]
pub(crate) struct Cursors {
    pub shapes: std::collections::HashMap<u32, crate::cursor::CursorImage>,
    pub current: Option<u32>,
    pub hidden: bool,
    /// Bumped on every change, so the window updates its cursor once.
    pub generation: u64,
}

pub(crate) static CURSORS: Mutex<Option<Cursors>> = Mutex::new(None);

pub fn set_preview_mode() {}

pub fn mark_frame_shown() {
    HAS_FRAME.store(true, Ordering::Release);
}

pub fn has_frame() -> bool {
    HAS_FRAME.load(Ordering::Acquire)
}

pub fn set_cursor_dump(dir: PathBuf) {
    let _ = CURSOR_DUMP.set(dir);
}

pub fn set_resize_wake(cb: Arc<dyn Fn() + Send + Sync>) {
    *RESIZE_WAKE.lock().unwrap() = Some(cb);
}

pub(crate) fn wake_render() {
    if let Some(cb) = RESIZE_WAKE.lock().unwrap().clone() {
        cb();
    }
}

pub fn set_cursor_wake(cb: Arc<dyn Fn() + Send + Sync>) {
    *CURSOR_WAKE.lock().unwrap() = Some(cb);
}

/// The host's own pointer, while someone moves it there (stream position).
pub fn set_host_cursor(pos: Option<(u16, u16)>) {
    let changed = {
        let mut g = HOST_CURSOR.lock().unwrap();
        let changed = *g != pos;
        *g = pos;
        changed
    };
    if changed {
        HOST_CURSOR_DIRTY.store(true, Ordering::Relaxed);
        if let Some(cb) = CURSOR_WAKE.lock().unwrap().clone() {
            cb();
        }
    }
}

pub fn host_cursor() -> Option<(u16, u16)> {
    *HOST_CURSOR.lock().unwrap()
}

pub fn take_host_cursor_dirty() -> bool {
    HOST_CURSOR_DIRTY.swap(false, Ordering::Relaxed)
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
        crate::toolbar::refresh();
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
    crate::toolbar::refresh();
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

/// A privacy screen request the host has not answered yet (dropped after 15 s).
pub fn pending_privacy() -> Option<bool> {
    let mut request = PRIVACY_REQUEST.lock().unwrap();
    if request.is_some_and(|(_, when)| when.elapsed().as_secs() >= 15) {
        *request = None;
        *PRIVACY_ERR.lock().unwrap() = Some(crate::i18n::tr("主机尚未确认，请重试", "No confirmation from host. Try again.").into());
    }
    request.map(|(on, _)| on)
}

pub fn request_privacy_screen(on: bool) {
    if pending_privacy().is_some() {
        return;
    }
    *PRIVACY_ERR.lock().unwrap() = None;
    if STATE.get().is_some_and(|s| s.ctrl.send(Msg::SetPrivacyScreen { on }).is_ok()) {
        *PRIVACY_REQUEST.lock().unwrap() = Some((on, Instant::now()));
    }
}

pub fn send_ctrl(msg: Msg) {
    if let Some(s) = STATE.get() {
        let _ = s.ctrl.send(msg);
    }
}

/// Input for the host's desktop (not sent when watching only).
pub(crate) fn send_input(msg: Msg) {
    if let Some(s) = STATE.get()
        && s.input
    {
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

pub fn select_monitor_index(index: usize) {
    let id_to_save = MONITORS.lock().unwrap().1.get(index).map(|m| m.id.clone());
    if let (Some(dev), Some(id)) = (crate::quality::current_device_id(), id_to_save) {
        crate::quality::save_vdisp_pref(&dev, |p| p.last_display_id = id);
    }
    send_ctrl(Msg::SelectMonitor { index: index.min(255) as u8 });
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
    crate::toolbar::refresh();
}

/// Asks the host for another display (hotkeys and `--script`).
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

/// The stream changed size: map the pointer for the new size.
pub fn set_stream(size: (u32, u32)) {
    if let Some(s) = STATE.get() {
        *s.stream.lock().unwrap() = size;
    }
}

pub fn stream_size() -> (u32, u32) {
    STATE.get().map_or((1, 1), |s| *s.stream.lock().unwrap())
}

/// A cursor message from the host (any thread).
pub fn remote_cursor(m: Msg) {
    let mut g = CURSORS.lock().unwrap();
    let c = g.get_or_insert_with(Cursors::default);
    match m {
        Msg::CursorShape { id, image } => {
            if !image.valid() {
                return;
            }
            if let Some(dir) = CURSOR_DUMP.get() {
                let _ = crate::cursor::dump(&image, &dir.join(format!("cursor-{id}.png")));
            }
            if c.shapes.len() >= 512 {
                c.shapes.clear();
            }
            c.shapes.insert(id, image);
            c.current = Some(id);
            c.hidden = false;
        }
        Msg::CursorUse { id } => {
            c.current = Some(id);
            c.hidden = false;
        }
        Msg::CursorHidden => c.hidden = true,
        _ => return,
    }
    c.generation += 1;
    drop(g);
    crate::macviewer::cursor_changed();
}

/// The host's name, as the title shows it.
pub fn name() -> String {
    STATE.get().map(|s| s.title.lock().unwrap().clone()).unwrap_or_default()
}

pub fn monitors() -> (usize, usize) {
    let m = MONITORS.lock().unwrap();
    (m.0, m.1.len())
}

pub fn input() -> bool {
    STATE.get().is_some_and(|s| s.input)
}

/// Ctrl+Alt+Del on the host.
pub fn send_sas() {
    send_input(Msg::ReleaseAll);
    send_ctrl(Msg::SendSas);
}

pub fn disconnect() {
    send_input(Msg::ReleaseAll);
    close();
}

pub fn release_remote_keys() {
    send_input(Msg::ReleaseAll);
}

pub fn release_mouse_capture() {}

pub fn captured() -> bool {
    input()
}

pub(crate) fn init_state(state: Arc<WindowState>) -> Result<()> {
    STATE.set(state).map_err(|_| anyhow::anyhow!("the session window was already made"))
}

pub fn is_closed() -> bool {
    STATE.get().is_some_and(|s| s.closed.load(Ordering::Acquire))
}

/// The Windows viewer's remembered-DPI check, for a Windows host's displays.
pub(crate) fn supports_dpi(m: &MonitorDesc, dpi: u16) -> bool {
    m.dpi_min_percent != 0 && (m.dpi_min_percent..=m.dpi_max_percent).contains(&dpi)
        && crate::proto::DPI_SCALE_STEPS.contains(&dpi)
}

pub fn reset_session_monitor_dpi() {}

// Things the Mac viewer does not do, so it never asks for them in its hello
// (`view.rs`): virtual display memory, lock-key sync, pop-out windows.

pub fn on_vdisplay_memory(_event: crate::proto::VdisplayMemoryEvent) {}

pub fn reset_vdisplay_memory() {}

pub fn lock_keys_enabled() -> bool {
    false
}

pub fn enable_lock_keys(_enabled: bool) {}

/// How long a pop-out window may take to show itself (Windows).
pub(crate) const START_GRACE: Duration = Duration::from_secs(120);

pub fn set_parent(_parent: isize) {}

pub fn set_detached(_display: &str) {}

pub fn detached() -> bool {
    false
}

pub fn pinned_display() -> Option<String> {
    None
}

pub fn this_window() -> isize {
    0
}

pub fn track_detached(_display: String, mut child: std::process::Child, _pipe: crate::popout_link::Pipe) {
    let _ = child.kill();
}

pub fn tracked_child(_display: &str) -> Option<u32> {
    None
}

pub fn focus_tracked_child(_pid: u32, _display: &str) {}

pub fn preparing_display(_label: &str, open: impl FnOnce(&dyn Fn() -> bool) -> Result<()>) -> Result<()> {
    open(&is_closed)
}

pub fn show_popout_error(_label: &str, message: String) {
    set_vdisplay_error(message);
}

pub fn starting_child_shown(_pid: u32) -> Option<bool> {
    None
}

pub fn cancel_starting_child(_pid: u32) {}

pub fn mark_failed(_display: &str) {}

pub fn close_all_detached(_timeout: Duration) {}

/// No game (relative) mouse on the Mac viewer: only absolute motion is sent,
/// as a Windows viewer does while its capture is off.
pub(crate) mod game_mouse {
    pub(crate) fn accepts_motion(relative: bool, tick: Option<u32>, now: u64) -> bool {
        !relative && tick.is_none_or(|t| u64::from((now as u32).wrapping_sub(t)) <= now)
    }

    pub(crate) fn connected(_on: bool) {}

    pub(crate) fn begin_hint_stream() -> u32 {
        0
    }

    pub(crate) fn remote_hint(_stream: u32, _want: bool) {}
}
