//! macOS: the session window's state, shared with `view.rs` (same API as the
//! Windows `window.rs`). The AppKit window itself is in `mac/viewer.rs`.

#![allow(dead_code)]

use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::Result;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};

use crate::{
    log,
    proto::{MonitorDesc, Msg, WIN_WATCH_LIST, WIN_WATCH_OFF, WindowDesc},
    view::CtrlTx,
};

pub use crate::view::actions::pick_monitor;
pub(crate) use crate::quality::displays::{active_monitor_dpi, supports_dpi};
pub use crate::quality::displays::{
    on_vdisplay_memory, reset_session_monitor_dpi, reset_vdisplay_memory, set_monitor_dpi,
    toggle_remember_monitor_dpi, toggle_remember_vdisplays, vdisplay_memory_supported,
};

#[allow(unused_imports)]
pub use crate::macviewer::{Handle, close, create, fullscreen, initial_client_size, picture, refresh_chrome, release_all as release_remote_keys, run_loop, toggle_fullscreen};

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
            // Only windowDidBecomeKey enables gamepad input. A viewer may start minimized.
            focused: Arc::new(AtomicBool::new(false)),
            input,
            hook_test,
            title: Mutex::default(),
        })
    }
}

#[derive(Default)]
pub(crate) struct WindowInstance {
    pub(crate) local: Arc<crate::view::ViewLocal>,
    pub(crate) toolbar: crate::toolbar::ToolbarInstance,
    pub(crate) viewer: crate::macviewer::ViewerState,
    sessions: Option<(Arc<crate::quality::QualitySession>, Arc<crate::audio::config::AudioSession>)>,
    pub(crate) tab: Option<crate::clipsync::TabClipboard>,
    pub(crate) visible: Arc<AtomicBool>,
    pub(crate) frames: OnceLock<Arc<crate::video_rx::FrameQueue>>,
    pub(crate) visibility_revision: AtomicU64,
    render_wake: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    cancelled: tokio_util::sync::CancellationToken,
    close_lock: Mutex<()>,
    closed_cv: std::sync::Condvar,
    game_mode: AtomicU64,
    connected: AtomicBool,
    game_hint: Mutex<game_mouse::Hint>,
    pub(crate) state: OnceLock<Arc<WindowState>>,
    host_cursor: Mutex<Option<(u16, u16)>>,
    cursor_dump: OnceLock<PathBuf>,
    vdriver: Mutex<(u8, String)>,
    vdisp_err: Mutex<Option<String>>,
    no_display: AtomicBool,
    privacy_screen: AtomicBool,
    privacy_physical: AtomicBool,
    privacy_allowed: AtomicBool,
    privacy_err: Mutex<Option<String>>,
    privacy_request: Mutex<Option<(bool, Instant)>>,
    monitors: Mutex<(usize, Vec<MonitorDesc>)>,
    remote_windows: Mutex<(u64, Vec<WindowDesc>)>,
    closing_displays: Mutex<HashSet<String>>,
    pub(crate) cursors: Mutex<Option<Cursors>>,
    remote_can_unlock: AtomicBool,
    unlock_dialog_active: AtomicBool,
    unlock_dialog_cmd: Mutex<Option<UnlockDialogCmd>>,
    pending_save: Mutex<Option<(String, String)>>,
    unlock_feedback: Mutex<Option<(bool, String, Instant)>>,
    pinned: Mutex<Option<String>>,
    detached_children: Mutex<Vec<DetachedChild>>,
    dock: Mutex<DockState>,
    detached_failed: Mutex<Vec<(String, Instant)>>,
}

impl WindowInstance {
    fn new() -> Self {
        Self {
            visible: Arc::new(AtomicBool::new(true)),
            privacy_allowed: AtomicBool::new(true),
            ..Self::default()
        }
    }

    pub(crate) fn quality(&self) -> Arc<crate::quality::QualitySession> {
        self.sessions.as_ref().expect("hosted session").0.clone()
    }

    pub(crate) fn audio(&self) -> Arc<crate::audio::config::AudioSession> {
        self.sessions.as_ref().expect("hosted session").1.clone()
    }

    pub(crate) fn set_visible(&self, visible: bool) -> bool {
        if self.visible.swap(visible, Ordering::AcqRel) == visible { return false; }
        if let Some(frames) = self.frames.get() { frames.set_tab_visible(visible); }
        self.audio().set_tab_muted(!visible);
        self.visibility_revision.fetch_add(1, Ordering::Release);
        if let Some(wake) = self.render_wake.get() { wake(); }
        true
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.state.get().is_some_and(|s| s.closed.load(Ordering::Acquire))
    }

    pub(crate) fn finish(&self) {
        let _guard = self.close_lock.lock().unwrap();
        if let Some(state) = self.state.get() {
            state.focused.store(false, Ordering::Release);
            state.closed.store(true, Ordering::Release);
        }
        if let Some(tab) = &self.tab {
            tab.release();
            self.set_visible(false);
        }
        self.dock.lock().unwrap().pending.take();
        self.cancelled.cancel();
        self.closed_cv.notify_all();
    }
}

// A CLI viewer and detached displays still run in their own processes.
static PRIMARY: LazyLock<Arc<WindowInstance>> = LazyLock::new(|| Arc::new(WindowInstance::new()));
thread_local! {
    static BOUND: std::cell::RefCell<Option<Arc<WindowInstance>>> = const { std::cell::RefCell::new(None) };
}
tokio::task_local! { static TASK_WINDOW: Option<Arc<WindowInstance>>; }

pub(crate) fn bound_instance() -> Option<Arc<WindowInstance>> {
    BOUND.with_borrow(Clone::clone).or_else(|| TASK_WINDOW.try_with(Clone::clone).ok().flatten())
}

pub(crate) fn current_instance() -> Arc<WindowInstance> {
    bound_instance().unwrap_or_else(|| PRIMARY.clone())
}

pub(crate) fn bound_handle() -> Option<ViewerWindowHandle> { bound_instance().map(ViewerWindowHandle) }

pub(crate) fn task<F: std::future::Future>(f: F) -> impl std::future::Future<Output = F::Output> {
    TASK_WINDOW.scope(bound_instance(), f)
}

pub(crate) struct Binding(Option<Arc<WindowInstance>>);

impl Drop for Binding {
    fn drop(&mut self) { BOUND.set(self.0.take()); }
}

#[derive(Clone)]
pub(crate) struct ViewerWindowHandle(pub(crate) Arc<WindowInstance>);

impl ViewerWindowHandle {
    pub(crate) fn bind(&self) -> Binding { Binding(BOUND.replace(Some(self.0.clone()))) }

    pub(crate) fn with<R>(&self, f: impl FnOnce() -> R) -> R {
        let _scope = self.bind();
        f()
    }

    pub(crate) fn close(&self) {
        self.0.cancelled.cancel();
        self.with(close);
    }

    pub(crate) fn reveal(&self) { self.with(crate::macviewer::reveal); }

    pub(crate) fn ready(&self) -> Result<()> {
        anyhow::ensure!(!self.0.cancelled.is_cancelled(), "viewer closed");
        Ok(())
    }

    pub(crate) fn failed(&self) -> bool { false }
    pub(crate) async fn cancelled(&self) { self.0.cancelled.cancelled().await; }
    pub(crate) fn picture(&self) -> Handle { self.with(picture) }
    pub(crate) fn tab_visible_flag(&self) -> Arc<AtomicBool> { self.0.visible.clone() }
    pub(crate) fn tab_clipboard(&self) -> Option<crate::clipsync::TabClipboard> { self.0.tab.clone() }

    pub(crate) fn wait_closed(&self) {
        let mut guard = self.0.close_lock.lock().unwrap();
        while !self.0.is_closed() { guard = self.0.closed_cv.wait(guard).unwrap(); }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_instance_with_target(
    state: Arc<WindowState>,
    quality: Arc<crate::quality::QualitySession>,
    audio: Arc<crate::audio::config::AudioSession>,
    title: &str,
    client: (u32, u32),
    _preview: bool,
    target: crate::tabs::OpenTarget,
    init: impl FnOnce(),
) -> Result<ViewerWindowHandle> {
    static OWNER: LazyLock<Arc<AtomicU64>> = LazyLock::new(Arc::default);
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = crate::tabs::SessionId(NEXT.fetch_add(1, Ordering::Relaxed));
    let handle = ViewerWindowHandle(Arc::new(WindowInstance {
        sessions: Some((quality, audio)),
        tab: Some(crate::clipsync::TabClipboard::new(id, OWNER.clone())),
        ..WindowInstance::new()
    }));
    handle.with(init);
    crate::macviewer::open_window(handle.clone(), state, title.to_owned(), client, target)?;
    Ok(handle)
}

#[cfg(test)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mac_tabs_restore_nested_bindings_and_invalidate_fast_switches() {
    let make = || ViewerWindowHandle(Arc::new(WindowInstance {
        sessions: Some((
            Arc::new(crate::quality::QualitySession::empty()),
            Arc::new(crate::audio::config::AudioSession::empty()),
        )),
        ..WindowInstance::new()
    }));
    let a = make();
    let b = make();
    let task_a = a.with(|| {
        set_detached("A");
        b.with(|| {
            assert!(!detached());
            assert!(Arc::ptr_eq(&current_instance(), &b.0));
        });
        assert!(Arc::ptr_eq(&current_instance(), &a.0));
        tokio::spawn(task(async {
            tokio::task::yield_now().await;
            (pinned_display(), crate::audio::config::current())
        }))
    });
    let (display, audio) = task_a.await.unwrap();
    assert_eq!(display.as_deref(), Some("A"));
    assert!(Arc::ptr_eq(&audio, &a.0.audio()));
    assert!(bound_instance().is_none());
    a.0.set_visible(false);
    assert!(audio.is_tab_muted());
    assert!(!b.0.audio().is_tab_muted());
    a.0.set_visible(false);
    a.0.set_visible(true);
    assert!(!audio.is_tab_muted());
    assert_eq!(a.0.visibility_revision.load(Ordering::Acquire), 2);
    assert_eq!(b.0.visibility_revision.load(Ordering::Acquire), 0);
}

/// Host cursor IDs, ordered from least to most recently selected.
struct CursorCache<V, const CAP: usize>(VecDeque<(u32, V)>);

impl<V, const CAP: usize> Default for CursorCache<V, CAP> {
    fn default() -> Self { Self(VecDeque::new()) }
}

impl<V, const CAP: usize> CursorCache<V, CAP> {
    fn peek(&self, id: u32) -> Option<&V> {
        self.0.iter().rev().find(|(k, _)| *k == id).map(|(_, v)| v)
    }

    fn select(&mut self, id: u32) {
        if self.0.back().is_some_and(|(k, _)| *k == id) { return; }
        if let Some(i) = self.0.iter().rposition(|(k, _)| *k == id)
            && let Some(hit) = self.0.remove(i) {
            self.0.push_back(hit);
        }
    }

    fn insert(&mut self, id: u32, value: V) {
        if CAP == 0 { return; }
        if let Some(i) = self.0.iter().rposition(|(k, _)| *k == id) {
            self.0.remove(i);
        } else if self.0.len() == CAP {
            self.0.pop_front();
        }
        self.0.push_back((id, value));
    }
}

/// A missing shape uses the system arrow. Only CursorHidden makes it transparent.
#[derive(Default)]
pub(crate) struct Cursors {
    shapes: CursorCache<crate::cursor::CursorImage, 512>,
    pub current: Option<u32>,
    pub hidden: bool,
    /// Bumped on every change, so the window updates its cursor once.
    pub generation: u64,
}

pub(crate) enum CursorChoice {
    Arrow,
    Hidden,
    Image(crate::cursor::CursorImage),
}

impl Cursors {
    pub(crate) fn choice(&self) -> CursorChoice {
        if self.hidden {
            CursorChoice::Hidden
        } else if let Some(img) = self.current.and_then(|id| self.shapes.peek(id)) {
            CursorChoice::Image(img.clone())
        } else {
            CursorChoice::Arrow
        }
    }
}

#[test]
fn cursor_cache_promotes_hits_evicts_one_and_replaces_existing_ids() {
    let mut c = CursorCache::<_, 3>::default();
    for id in 1..=3 { c.insert(id, id); }
    c.select(1);
    c.select(1);
    c.select(99);
    c.insert(4, 4);
    assert_eq!((c.peek(1), c.peek(2), c.peek(3), c.peek(4)), (Some(&1), None, Some(&3), Some(&4)));
    c.insert(3, 30);
    c.insert(5, 5);
    assert_eq!((c.peek(1), c.peek(3), c.peek(4), c.peek(5)), (None, Some(&30), Some(&4), Some(&5)));
    assert_eq!(c.0.len(), 3);
}

#[test]
fn unknown_shape_does_not_hide_the_pointer() {
    let mut cursors = Cursors::default();
    assert!(matches!(cursors.choice(), CursorChoice::Arrow));
    cursors.current = Some(37);
    assert!(matches!(cursors.choice(), CursorChoice::Arrow));
    cursors.hidden = true;
    assert!(matches!(cursors.choice(), CursorChoice::Hidden));
}

pub fn set_preview_mode() {}

pub fn set_cursor_dump(dir: PathBuf) {
    let _ = current_instance().cursor_dump.set(dir);
}

// Shared setup offers the decode queue; the AppKit overlay wakes the UI instead.
pub fn set_cursor_wake(cb: Arc<dyn Fn() + Send + Sync>) {
    if let Some(instance) = bound_instance() { let _ = instance.render_wake.set(cb); }
}

/// The host's own pointer, while someone moves it there (stream position).
pub fn set_host_cursor(pos: Option<(u16, u16)>) {
    let instance = current_instance();
    let changed = {
        let mut g = instance.host_cursor.lock().unwrap();
        let changed = *g != pos;
        *g = pos;
        changed
    };
    if changed {
        crate::macviewer::host_cursor_changed();
    }
}

pub(crate) fn host_cursor() -> Option<(u16, u16)> {
    let instance = current_instance();
    if game_mouse::active() || no_display() { return None; }
    let pos = (*instance.host_cursor.lock().unwrap())?;
    (!instance.cursors.lock().unwrap().as_ref().is_some_and(|c| c.hidden)).then_some(pos)
}

pub fn set_vdriver_status(status: u8, error: String) {
    *current_instance().vdriver.lock().unwrap() = (status, error);
    crate::toolbar::refresh();
}

pub fn vdriver_status() -> (u8, String) {
    current_instance().vdriver.lock().unwrap().clone()
}

pub fn set_vdisplay_error(msg: String) {
    let instance = current_instance();
    // The protocol has no per-screen error ID; on an error allow an explicit retry.
    instance.closing_displays.lock().unwrap().clear();
    *instance.vdisp_err.lock().unwrap() = Some(msg);
    crate::toolbar::refresh();
}

pub fn vdisplay_error() -> Option<String> {
    current_instance().vdisp_err.lock().unwrap().clone()
}

pub fn clear_vdisplay_error() {
    if current_instance().vdisp_err.lock().unwrap().take().is_some() {
        crate::toolbar::refresh();
    }
}

pub fn show_host_notice(_msg: String) {}

pub fn set_no_display(on: bool) {
    let instance = current_instance();
    if instance.no_display.swap(on, Ordering::SeqCst) != on {
        if on {
            instance.dock.lock().unwrap().pending.take();
            set_host_cursor(None);
            crate::macviewer::stop_game_mouse();
        }
        crate::toolbar::refresh();
    }
}

pub fn no_display() -> bool {
    current_instance().no_display.load(Ordering::SeqCst)
}

pub fn set_privacy_screen(on: bool, error: String, allowed: bool, physical: bool) {
    let instance = current_instance();
    let mut dock = instance.dock.lock().unwrap();
    if (privacy_screen(), privacy_physical(), privacy_allowed()) != (on, on && physical, allowed) {
        dock.pending.take();
    }
    *instance.privacy_request.lock().unwrap() = None;
    instance.privacy_screen.store(on, Ordering::SeqCst);
    instance.privacy_physical.store(on && physical, Ordering::SeqCst);
    instance.privacy_allowed.store(allowed, Ordering::SeqCst);
    *instance.privacy_err.lock().unwrap() = (!error.is_empty()).then_some(error);
    drop(dock);
    crate::toolbar::refresh();
}

pub fn privacy_screen() -> bool {
    current_instance().privacy_screen.load(Ordering::SeqCst)
}

pub fn privacy_physical() -> bool {
    current_instance().privacy_physical.load(Ordering::SeqCst)
}

pub fn privacy_allowed() -> bool {
    current_instance().privacy_allowed.load(Ordering::SeqCst)
}

pub fn privacy_error() -> Option<String> {
    current_instance().privacy_err.lock().unwrap().clone()
}

/// A privacy screen request the host has not answered yet (dropped after 15 s).
pub fn pending_privacy() -> Option<bool> {
    let instance = current_instance();
    let mut request = instance.privacy_request.lock().unwrap();
    if request.is_some_and(|(_, when)| when.elapsed().as_secs() >= 15) {
        *request = None;
        *instance.privacy_err.lock().unwrap() = Some(crate::i18n::tr("主机尚未确认，请重试", "No confirmation from host. Try again.").into());
    }
    request.map(|(on, _)| on)
}

pub fn request_privacy_screen(on: bool) {
    let instance = current_instance();
    let mut dock = instance.dock.lock().unwrap();
    if pending_privacy().is_some() {
        return;
    }
    *instance.privacy_err.lock().unwrap() = None;
    let prefer_physical = !crate::quality::current().privacy_overlay();
    if instance.state.get().is_some_and(|s| s.ctrl.send(Msg::SetPrivacyScreen { on, prefer_physical }).is_ok()) {
        dock.pending.take();
        *instance.privacy_request.lock().unwrap() = Some((on, Instant::now()));
    }
}

pub fn clear_privacy_error() {
    if current_instance().privacy_err.lock().unwrap().take().is_some() {
        crate::toolbar::refresh();
    }
}

pub fn try_send_ctrl(msg: Msg) -> bool {
    current_instance().state.get().is_some_and(|s| !s.closed.load(Ordering::Acquire) && s.ctrl.send(msg).is_ok())
}

pub fn move_window_to_monitor(hwnd: u64, monitor: usize) {
    if input() && hwnd != 0 && monitor <= u8::MAX as usize {
        send_ctrl(Msg::MoveWindowToMonitor { hwnd, monitor: monitor as u8 });
    }
}

pub fn send_ctrl(msg: Msg) {
    if let Some(s) = current_instance().state.get() {
        let _ = s.ctrl.send(msg);
    }
}

/// Input for the host's desktop (not sent when watching only).
pub(crate) fn send_input(msg: Msg) {
    if let Some(s) = current_instance().state.get()
        && s.input
    {
        let _ = s.ctrl.send(msg);
    }
}

pub fn monitors_list() -> (usize, Vec<MonitorDesc>) {
    current_instance().monitors.lock().unwrap().clone()
}

pub fn set_remote_windows(list: Vec<WindowDesc>) {
    let instance = current_instance();
    {
        let mut snapshot = instance.remote_windows.lock().unwrap();
        snapshot.0 = snapshot.0.wrapping_add(1);
        snapshot.1 = list;
    }
    crate::toolbar::refresh();
}

pub fn remote_windows() -> Vec<WindowDesc> {
    current_instance().remote_windows.lock().unwrap().1.clone()
}

pub(crate) fn remote_windows_revision() -> u64 {
    current_instance().remote_windows.lock().unwrap().0
}

pub(crate) fn remote_windows_since(baseline: u64) -> Option<(u64, Vec<WindowDesc>)> {
    let instance = current_instance();
    let snapshot = instance.remote_windows.lock().unwrap();
    (snapshot.0 != baseline).then(|| (snapshot.0, snapshot.1.clone()))
}

pub(crate) fn closing_displays() -> HashSet<String> {
    current_instance().closing_displays.lock().unwrap().clone()
}

pub(crate) fn request_close_virtual(id: &str) {
    let instance = current_instance();
    if id.is_empty() || !input() || is_closed() {
        return;
    }
    let (current, monitors) = monitors_list();
    if !monitors.iter().any(|m| m.is_virtual && m.id == id)
        || pending_privacy().is_some()
        || (privacy_screen() && (!other_displays_selectable(&monitors) || monitors.get(current).is_none_or(|m| m.id == id)))
    {
        return;
    }
    if !instance.closing_displays.lock().unwrap().insert(id.to_owned()) {
        return;
    }
    clear_vdisplay_error();
    if !try_send_ctrl(Msg::VirtualDisplayClose { id: id.to_owned() }) {
        instance.closing_displays.lock().unwrap().remove(id);
        *instance.vdisp_err.lock().unwrap() = Some(crate::i18n::tr(
            "连接已断开，未发送关闭请求", "Disconnected; display closure was not sent",
        ).into());
    }
    crate::toolbar::refresh();
}

pub fn request_remote_windows(on: bool) {
    send_ctrl(Msg::WatchWindows { mode: if on { WIN_WATCH_LIST } else { WIN_WATCH_OFF } });
}

/// A Mac host covers all physical screens, so switching does not remove privacy.
/// Other hosts need private switching and a nonempty, all-virtual display list.
pub(crate) fn other_displays_selectable(list: &[MonitorDesc]) -> bool {
    !crate::popout_link::has_parent_pipe() && displays_selectable(
        list,
        pending_privacy().is_some(),
        privacy_screen(),
        crate::quality::host_mac(),
        input(),
        privacy_allowed(),
        crate::view::local().private_switch.load(Ordering::Acquire),
    )
}

fn displays_selectable(
    list: &[MonitorDesc],
    pending: bool,
    privacy_on: bool,
    host_mac: bool,
    input: bool,
    privacy_allowed: bool,
    host_private_switch: bool,
) -> bool {
    !pending && (!privacy_on || host_mac || (input && privacy_allowed && host_private_switch
        && !list.is_empty() && list.iter().all(|m| m.is_virtual)))
}

/// A locked parent may tear off another screen, but cannot leave its current or queued one.
pub(crate) fn can_leave_screen_for_popout(id: &str) -> bool {
    let (current, list) = monitors_list();
    let effective = crate::quality::displays::effective_monitor(current, &list);
    other_displays_selectable(&list) || [current, effective].into_iter().all(|i| list.get(i).is_none_or(|m| m.id != id))
}

pub fn select_monitor_index(index: usize) -> bool {
    select_monitor(|_| Some(index))
}

/// A click on the confirmed display can activate a different native tab even
/// when switching displays is locked. Recheck the live roster after activation.
pub(crate) fn tab_screen_available(index: usize, id: &str) -> bool {
    let instance = current_instance();
    let detached_ids = crate::view::detached_displays();
    let (current, list) = &*instance.monitors.lock().unwrap();
    if detached() || crate::viewer_menu::remaining_display_count(list, &detached_ids) <= 1 {
        return false;
    }
    crate::viewer_menu::resolve_monitor_row(list, index, id).is_some_and(|row| {
        !crate::viewer_menu::is_display_detached(&detached_ids, &list[row])
            && (row == *current || (row <= u8::MAX as usize && other_displays_selectable(list)))
    })
}

pub(crate) fn select_monitor_row(index: usize, id: &str) {
    select_monitor(|list| crate::viewer_menu::resolve_monitor_row(list, index, id));
}

fn select_monitor(resolve: impl FnOnce(&[MonitorDesc]) -> Option<usize>) -> bool {
    let detached_ids = crate::view::detached_displays();
    let instance = current_instance();
    let mut dock = instance.dock.lock().unwrap();
    let (current, list) = &*instance.monitors.lock().unwrap();
    if let Some(index) = resolve(list)
        && list.get(index).is_some_and(|m| !crate::viewer_menu::is_display_detached(&detached_ids, m))
        && request_monitor_row(*current, list, index)
    {
        dock.pending.take();
        return true;
    }
    false
}

// Both native controls and dock proposals must check the live roster through enqueue.
fn request_monitor_row(current: usize, list: &[MonitorDesc], index: usize) -> bool {
    let Some(target) = list.get(index) else { return false };
    let Ok(row) = u8::try_from(index) else { return false };
    other_displays_selectable(list) && (index == crate::quality::displays::effective_monitor(current, list)
        || crate::quality::displays::request_monitor(row, &target.id))
}

/// The host sent its display list (any thread, also before the window exists).
pub fn set_monitors(current: usize, list: &[MonitorDesc]) {
    let instance = current_instance();
    let mut state = instance.dock.lock().unwrap();
    let mut previous = instance.monitors.lock().unwrap();
    if previous.0 != current || previous.1.get(previous.0).map(|m| &m.id) != list.get(current).map(|m| &m.id) {
        set_host_cursor(None);
    }
    let roster_changed = previous.1 != list;
    *previous = (current, list.to_vec());
    drop(previous);
    crate::macviewer::cursor_changed();
    instance.closing_displays.lock().unwrap().retain(|id| list.iter().any(|m| m.is_virtual && &m.id == id));
    if !list.is_empty() {
        instance.no_display.store(false, Ordering::SeqCst);
    }
    let child = detached();
    crate::quality::current().observe_monitors(current, list, child, roster_changed);
    if child && let Some(m) = list.get(current) {
        set_detached(&m.id); // the next proposal names the host-confirmed screen, not its launch argument
    }
    state.observe(list.get(current).is_some());
    if let Some(dock) = state.pending.take() && let Some(row) = dock.row(state.since, current, list) {
        let requested = crate::quality::displays::has_pending_monitor_switch()
            .then(|| crate::quality::displays::effective_monitor(current, list));
        match dock_reply(child, row, current, requested, roster_changed) {
            DockReply::Keep => state.pending = Some(dock),
            DockReply::Close => { dock.with_child(&instance, |d| { d._pipe.request_dock_close(dock.ticket); }); }
            DockReply::Forget => {}
        }
    }
    drop(state);
    crate::toolbar::refresh();
}

/// Follow the committed layer even while minimized; only invalidate cursor
/// geometry when the stream dimensions actually change.
pub fn set_stream(size: (u32, u32)) {
    if let Some(s) = current_instance().state.get() {
        let mut stream = s.stream.lock().unwrap();
        if *stream == size { return; }
        *stream = size;
        drop(stream);
        log!("stream now {}x{}", size.0, size.1);
        crate::macviewer::cursor_changed();
    }
}

pub fn stream_size() -> (u32, u32) {
    current_instance().state.get().map_or((1, 1), |s| *s.stream.lock().unwrap())
}

/// A cursor message from the host (any thread).
pub fn remote_cursor(m: Msg) {
    let instance = current_instance();
    let mut g = instance.cursors.lock().unwrap();
    let c = g.get_or_insert_with(Cursors::default);
    match m {
        Msg::CursorShape { id, image } => {
            if !image.valid() {
                return;
            }
            if let Some(dir) = instance.cursor_dump.get() {
                let _ = crate::cursor::dump(&image, &dir.join(format!("cursor-{id}.png")));
            }
            c.shapes.insert(id, image);
            c.current = Some(id);
            c.hidden = false;
        }
        Msg::CursorUse { id } => {
            c.shapes.select(id);
            c.current = Some(id);
            c.hidden = false;
        }
        Msg::CursorHidden => {
            c.hidden = true;
            set_host_cursor(None);
        }
        _ => return,
    }
    c.generation += 1;
    drop(g);
    crate::macviewer::cursor_changed();
}

/// The host's name, as the title shows it.
pub fn name() -> String {
    current_instance().state.get().map(|s| s.title.lock().unwrap().clone()).unwrap_or_default()
}

pub fn monitors() -> (usize, usize) {
    let instance = current_instance();
    let m = instance.monitors.lock().unwrap();
    (m.0, m.1.len())
}

pub fn input() -> bool {
    current_instance().state.get().is_some_and(|s| s.input)
}

const UNLOCK_FEEDBACK_TTL: Duration = Duration::from_secs(6);

pub(crate) enum UnlockDialogCmd {
    Open { error: Option<String> },
    Close,
}

fn queue_unlock_cmd(slot: &mut Option<UnlockDialogCmd>, cmd: UnlockDialogCmd) {
    *slot = Some(cmd);
}

fn clear_pending_save_in(slot: &mut Option<(String, String)>) {
    if let Some((_dev_id, mut secret)) = slot.take() {
        crate::unlock_vault::wipe_string(&mut secret);
    }
}

pub(crate) fn clear_pending_save() {
    clear_pending_save_in(&mut current_instance().pending_save.lock().unwrap());
}

pub(crate) fn take_unlock_dialog_cmd() -> Option<UnlockDialogCmd> {
    current_instance().unlock_dialog_cmd.lock().unwrap().take()
}

pub(crate) fn set_unlock_dialog_active(active: bool) {
    current_instance().unlock_dialog_active.store(active, Ordering::Release);
}

pub fn unlock_dialog_active() -> bool {
    current_instance().unlock_dialog_active.load(Ordering::Acquire)
}

pub fn open_unlock_dialog() {
    open_unlock_dialog_with_error(None);
}

fn open_unlock_dialog_with_error(error: Option<String>) {
    let instance = current_instance();
    if !instance.unlock_dialog_active.load(Ordering::Acquire) {
        queue_unlock_cmd(&mut instance.unlock_dialog_cmd.lock().unwrap(), UnlockDialogCmd::Open { error });
        crate::macviewer::refresh_chrome();
    }
}

pub fn close_unlock_dialog() {
    queue_unlock_cmd(&mut current_instance().unlock_dialog_cmd.lock().unwrap(), UnlockDialogCmd::Close);
    crate::macviewer::refresh_chrome();
}

pub(crate) fn submit_unlock_password(mut secret: String, remember: bool) {
    let instance = current_instance();
    if remember && let Some(dev_id) = crate::quality::current_device_id() {
        let mut g = instance.pending_save.lock().unwrap();
        clear_pending_save_in(&mut g);
        *g = Some((dev_id, secret.clone()));
    } else {
        clear_pending_save();
    }
    send_ctrl(Msg::Unlock {
        secret: std::mem::take(&mut secret),
        is_pin: false,
        auto: false,
    });
    crate::unlock_vault::wipe_string(&mut secret);
    set_unlock_feedback(
        true,
        crate::i18n::tr("已发送解锁请求…", "Unlock request sent…").to_owned(),
    );
}

pub fn set_remote_lock_state(locked: bool, can_unlock: bool) {
    let instance = current_instance();
    let can = locked && can_unlock;
    instance.remote_can_unlock.store(can, Ordering::Release);
    if !can {
        close_unlock_dialog();
    }
    if !locked {
        let mut g = instance.unlock_feedback.lock().unwrap();
        if g.as_ref().is_some_and(|(ok, _, _)| !ok) {
            *g = None;
        }
    }
    crate::toolbar::refresh();
}

pub fn remote_can_unlock() -> bool {
    current_instance().remote_can_unlock.load(Ordering::Acquire)
}

pub fn unlock_feedback() -> Option<(bool, String)> {
    let instance = current_instance();
    let mut g = instance.unlock_feedback.lock().unwrap();
    if let Some((ok, msg, when)) = g.as_ref() {
        if when.elapsed() < UNLOCK_FEEDBACK_TTL {
            return Some((*ok, msg.clone()));
        }
        *g = None;
    }
    None
}

fn set_unlock_feedback(ok: bool, msg: String) {
    *current_instance().unlock_feedback.lock().unwrap() = Some((ok, msg, Instant::now()));
    crate::toolbar::refresh();
}

pub fn on_unlock_result(ok: bool, reason: u8) {
    use crate::i18n::tr;
    use crate::proto::{
        UNLOCK_CURTAIN_TIMEOUT, UNLOCK_DISABLED, UNLOCK_INVALID, UNLOCK_NOT_LOCKED, UNLOCK_OK,
        UNLOCK_RATE_LIMITED, UNLOCK_STILL_LOCKED,
    };
    let msg = match (ok, reason) {
        (true, UNLOCK_OK) => tr("远程解锁成功", "Remote unlock succeeded"),
        (true, UNLOCK_NOT_LOCKED) => tr("对方已处于解锁状态", "Remote device is already unlocked"),
        (false, UNLOCK_DISABLED) => tr("对方未开启远程自动解锁或缺少辅助功能权限", "Remote auto-unlock is disabled or missing permission"),
        (false, UNLOCK_RATE_LIMITED) => tr("解锁尝试过于频繁，请稍后重试", "Too many unlock attempts — try again later"),
        (false, UNLOCK_CURTAIN_TIMEOUT) => tr("对方锁屏界面未就绪，请重试", "Remote lock screen did not respond — try again"),
        (false, UNLOCK_STILL_LOCKED) => tr("解锁未成功，请检查已保存的凭据", "Unlock failed — check saved credential"),
        (false, UNLOCK_INVALID) => tr("解锁凭据格式无效（不能为空、过长或包含控制字符）", "Invalid unlock credential (empty, too long, or contains control characters)"),
        (true, _) => tr("远程解锁成功", "Remote unlock succeeded"),
        (false, _) => tr("远程解锁失败", "Remote unlock failed"),
    };
    if ok {
        if let Some((dev_id, mut secret)) = current_instance().pending_save.lock().unwrap().take() {
            let auto = crate::unlock_vault::list_meta().get(&dev_id).map_or(true, |m| m.auto);
            if let Err(e) = crate::unlock_vault::save(&dev_id, &secret, false, auto) {
                crate::log!("unlock vault save failed: {e:#}");
            }
            crate::unlock_vault::wipe_string(&mut secret);
        }
        close_unlock_dialog();
        set_unlock_feedback(true, msg.to_owned());
    } else {
        clear_pending_save();
        set_unlock_feedback(false, msg.to_owned());
        if remote_can_unlock() && !unlock_dialog_active() {
            open_unlock_dialog_with_error(Some(msg.to_owned()));
        }
    }
}

/// Sends the locally saved unlock credential for the current host (manual trigger).
pub fn request_manual_unlock() -> bool {
    let Some(dev_id) = crate::quality::current_device_id() else { return false };
    let Some((mut secret, meta)) = crate::unlock_vault::decrypt(&dev_id) else {
        return false;
    };
    clear_pending_save();
    send_ctrl(Msg::Unlock {
        secret: std::mem::take(&mut secret),
        is_pin: meta.is_pin,
        auto: false,
    });
    crate::unlock_vault::wipe_string(&mut secret);
    set_unlock_feedback(
        true,
        crate::i18n::tr("已发送解锁请求…", "Unlock request sent…").to_owned(),
    );
    true
}

#[cfg(test)]
mod unlock_dialog_tests {
    use super::*;

    #[test]
    fn pending_save_is_wiped_on_clear_and_failure() {
        let instance = current_instance();
        let mut slot = Some(("dev-1".to_owned(), "secret-pw".to_owned()));
        clear_pending_save_in(&mut slot);
        assert!(slot.is_none());

        *instance.pending_save.lock().unwrap() = Some(("dev-2".to_owned(), "wrong-pw".to_owned()));
        close_unlock_dialog();
        assert!(instance.pending_save.lock().unwrap().is_some());
        on_unlock_result(false, crate::proto::UNLOCK_STILL_LOCKED);
        assert!(instance.pending_save.lock().unwrap().is_none());
    }

    #[test]
    fn unlock_dialog_commands_merge_and_active_flag_toggles() {
        let mut cmd = None;
        queue_unlock_cmd(&mut cmd, UnlockDialogCmd::Open { error: None });
        assert!(matches!(cmd, Some(UnlockDialogCmd::Open { error: None })));

        queue_unlock_cmd(&mut cmd, UnlockDialogCmd::Open { error: Some("bad".into()) });
        assert!(matches!(cmd, Some(UnlockDialogCmd::Open { error: Some(ref e) }) if e == "bad"));

        queue_unlock_cmd(&mut cmd, UnlockDialogCmd::Close);
        assert!(matches!(cmd, Some(UnlockDialogCmd::Close)));

        set_unlock_dialog_active(false);
        assert!(!unlock_dialog_active());
        open_unlock_dialog();
        assert!(matches!(take_unlock_dialog_cmd(), Some(UnlockDialogCmd::Open { error: None })));
        assert!(take_unlock_dialog_cmd().is_none());

        set_unlock_dialog_active(true);
        assert!(unlock_dialog_active());
        open_unlock_dialog();
        assert!(take_unlock_dialog_cmd().is_none());

        close_unlock_dialog();
        assert!(matches!(take_unlock_dialog_cmd(), Some(UnlockDialogCmd::Close)));
        set_unlock_dialog_active(false);
        assert!(!unlock_dialog_active());

        set_remote_lock_state(true, true);
        assert!(take_unlock_dialog_cmd().is_none());
        set_remote_lock_state(false, false);
        assert!(matches!(take_unlock_dialog_cmd(), Some(UnlockDialogCmd::Close)));
        set_remote_lock_state(true, false);
        assert!(matches!(take_unlock_dialog_cmd(), Some(UnlockDialogCmd::Close)));
    }
}

/// Ctrl+Alt+Del on the host.
pub fn send_sas() {
    release_remote_keys();
    send_ctrl(Msg::SendSas);
}

pub fn disconnect() {
    release_remote_keys();
    close();
}

pub fn release_mouse_capture() {
    crate::macviewer::stop_game_mouse();
}

pub fn captured() -> bool {
    input()
}

pub(crate) fn init_state(state: Arc<WindowState>) -> Result<()> {
    current_instance().state.set(state).map_err(|_| anyhow::anyhow!("the session window was already made"))
}

pub fn is_closed() -> bool {
    current_instance().is_closed()
}

pub fn gamepad_focus_state(self_focused: &AtomicBool) -> (bool, bool, u64) {
    let instance = current_instance();
    let input_ok = instance.state.get().is_some_and(|s| s.input);
    let self_on = input_ok && self_focused.load(Ordering::Acquire);
    let child_pids: Vec<u32> = {
        let mut g = instance.detached_children.lock().unwrap_or_else(|e| e.into_inner());
        prune_detached(&mut g);
        g.iter().map(|d| d.child.id()).collect()
    };
    let has_siblings = !child_pids.is_empty();
    let sibling_on = !self_on && input_ok && has_siblings && {
        let front_pid = autoreleasepool(|_| {
            NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .map(|app| app.processIdentifier())
        });
        front_pid.is_some_and(|pid| pid > 0 && child_pids.contains(&(pid as u32)))
    };
    (self_on || sibling_on, has_siblings, 0)
}

#[cfg(test)]
mod dpi_tests {
    use super::*;

    #[test]
    fn privacy_switch_on_mac_allows_physical_screens_but_never_while_pending() {
        let physical = [MonitorDesc::default()];
        assert!(displays_selectable(&physical, false, true, true, false, false, false));
        let virtuals = [MonitorDesc { is_virtual: true, ..Default::default() }];
        for mac in [false, true] {
            assert!(displays_selectable(&physical, false, false, mac, false, false, false));
            for privacy_on in [false, true] {
                assert!(!displays_selectable(&virtuals, true, privacy_on, mac, true, true, true));
            }
        }
    }

    #[test]
    fn private_switch_on_other_hosts_requires_all_permissions_and_only_virtual_screens() {
        let mixed = [MonitorDesc { is_virtual: true, ..Default::default() }, MonitorDesc::default()];
        let virtuals = &mixed[..1];
        let selectable = |list: &[MonitorDesc], input, allowed, switch| {
            displays_selectable(list, false, true, false, input, allowed, switch)
        };
        assert!(selectable(virtuals, true, true, true));
        assert!(!selectable(virtuals, false, true, true));
        assert!(!selectable(virtuals, true, false, true));
        assert!(!selectable(virtuals, true, true, false));
        assert!(!selectable(&mixed, true, true, true));
        assert!(!selectable(&[], true, true, true));
    }
}

// ---- lock keys sync (Caps Lock)

pub fn lock_keys_enabled() -> bool {
    crate::view::local().lock_keys_supported.load(Ordering::Acquire) & 1 != 0
}

pub fn enable_lock_keys(enabled: bool) {
    if enabled {
        crate::macviewer::sync_lock_keys_soon();
    }
}

pub(crate) fn sync_lock_keys_mask(caps_on: bool) {
    if lock_keys_enabled() && input() {
        send_input(Msg::LockKeys { valid: 1, mask: u8::from(caps_on) });
    }
}

// ---- pop-out display windows (child viewer processes)

const DOCK_TTL: Duration = Duration::from_secs(10);

#[derive(PartialEq, Debug)]
enum DockReply { Keep, Close, Forget }

fn dock_reply(child: bool, target: usize, current: usize, requested: Option<usize>, roster_changed: bool) -> DockReply {
    if current == target && requested.is_none() {
        if child { DockReply::Keep } else { DockReply::Close }
    } else if !child && (requested == Some(target) || roster_changed) {
        DockReply::Keep
    } else {
        DockReply::Forget
    }
}

#[derive(Default)]
struct DockState {
    since: Option<Instant>, // first valid Monitors from this connection
    pending: Option<PendingDock>,
}

impl DockState {
    fn observe(&mut self, valid: bool) {
        if valid {
            self.since.get_or_insert_with(Instant::now);
        } else {
            *self = Self::default();
        }
    }

    fn take_reply(&mut self, ticket: u64) -> Option<PendingDock> {
        self.pending.take_if(|p| p.ticket == ticket)
    }
}

pub(crate) fn invalidate_dock_roster() {
    *current_instance().dock.lock().unwrap() = DockState::default();
}

struct PendingDock {
    ticket: u64,
    pid: u32,
    display: String,
    offered: Instant,
}

impl PendingDock {
    fn live_in(&self, since: Option<Instant>) -> bool {
        since.is_some_and(|since| since <= self.offered) && self.offered.elapsed() < DOCK_TTL
    }

    fn row(&self, since: Option<Instant>, current: usize, list: &[MonitorDesc]) -> Option<usize> {
        if !self.live_in(since) { return None; }
        dock_row(&self.display, current, list)
    }

    // The proposal arrived on this child's pipe. Its original display may since have changed.
    // Do not prune (which can kill a slow starter), or close a reused PID's new pipe.
    fn with_child(&self, instance: &WindowInstance, f: impl FnOnce(&DetachedChild)) -> bool {
        let mut children = instance.detached_children.lock().unwrap();
        let Some(child) = children.iter_mut().find(|d| d.child.id() == self.pid && d.since <= self.offered) else { return false };
        if !matches!(child.child.try_wait(), Ok(None)) { return false; }
        f(child);
        true
    }
}

fn dock_row(display: &str, current: usize, list: &[MonitorDesc]) -> Option<usize> {
    if !current_instance().connected.load(Ordering::Acquire) || is_closed() || no_display() || pending_privacy().is_some() { return None; }
    let row = crate::viewer_menu::resolve_monitor_bar_action(
        &crate::viewer_menu::MonitorBarAction::Select(display), list, current,
    )?;
    (list.get(current).is_some() && row <= u8::MAX as usize && (row == current || other_displays_selectable(list))).then_some(row)
}

#[cfg(test)]
mod dock_tests {
    use super::*;

    #[test]
    fn host_confirmation_not_queued_choice_controls_close() {
        use DockReply::*;
        assert_eq!(dock_reply(false, 1, 0, Some(1), false), Keep);
        assert_eq!(dock_reply(false, 1, 1, Some(1), false), Keep); // A → B → A is still in flight
        assert_eq!(dock_reply(false, 1, 0, None, true), Keep);
        assert_eq!(dock_reply(false, 1, 0, None, false), Forget);
        assert_eq!(dock_reply(false, 1, 1, Some(0), false), Forget);
        assert_eq!(dock_reply(false, 1, 1, None, false), Close);
        assert_eq!(dock_reply(true, 1, 1, None, false), Keep);
        assert_eq!(dock_reply(true, 1, 0, Some(1), true), Forget);
    }

    #[test]
    fn late_reply_does_not_consume_a_new_offer_or_close_an_expired_one() {
        let now = Instant::now();
        let offer = |ticket, offered| Some(PendingDock { ticket, pid: 1, display: "B".into(), offered });
        let mut state = DockState { since: Some(now - DOCK_TTL), pending: offer(2, now) };
        assert!(state.take_reply(1).is_none());
        assert_eq!(state.take_reply(2).unwrap().display, "B");
        assert!(state.take_reply(2).is_none());
        state.pending = offer(3, now - DOCK_TTL);
        assert!(!state.take_reply(3).unwrap().live_in(state.since));
        assert!(state.pending.is_none());
    }

    #[test]
    fn a_queued_proposal_cannot_cross_into_the_next_roster() {
        let offer = |offered| PendingDock { ticket: 1, pid: 7, display: "B".into(), offered };
        let old = offer(Instant::now() - Duration::from_millis(1));
        let mut state = DockState::default();
        assert!(!old.live_in(state.since));
        state.observe(true);
        assert!(!old.live_in(state.since));
        let fresh = offer(Instant::now());
        assert!(fresh.live_in(state.since));
        state.observe(true); // a second report from the same reader doesn't cancel the proposal
        assert!(fresh.live_in(state.since));
        state.pending = Some(fresh);
        state.observe(false);
        assert!(state.pending.is_none() && state.since.is_none());
    }
}

pub(crate) struct DockOwner(std::sync::Weak<WindowInstance>);

pub(crate) fn dock_owner() -> DockOwner { DockOwner(Arc::downgrade(&current_instance())) }

pub(crate) fn on_child_exit(owner: &DockOwner, child_pid: u32) {
    let Some(instance) = owner.0.upgrade() else { return };
    let child = {
        let mut children = instance.detached_children.lock().unwrap();
        // Parent teardown also closes the socket; keep its child handles for close_all_detached.
        if instance.is_closed() { return; }
        children.iter().position(|d| d.child.id() == child_pid).map(|i| children.swap_remove(i))
    };
    if let Some(mut d) = child && d.child.wait().is_ok_and(|status| !status.success()) && !d.shown {
        instance.detached_failed.lock().unwrap().push((d.display, Instant::now()));
    }
    // A concurrent prune may have reaped it first; its owning tab still needs a redraw.
    instance.viewer.chrome_dirty.store(true, Ordering::Release);
    crate::macviewer::wake_ui();
}

pub(crate) fn on_child_dock_msg(owner: &DockOwner, child_pid: u32, ticket: u64, msg: crate::popout_link::ChildMsg) {
    use crate::popout_link::ChildMsg;
    let (display, point) = match msg {
        ChildMsg::TryDock { display, x, y } => (display, Some((x, y))),
        ChildMsg::DockNow { display } => (display, None),
        ChildMsg::DockPreview { .. } | ChildMsg::DockPreviewClear => return,
    };
    if ticket == 0 { return; }
    let dock = PendingDock { ticket, pid: child_pid, display, offered: Instant::now() };
    let owner = owner.0.clone();
    dispatch2::DispatchQueue::main().exec_async(move || autoreleasepool(|_| {
        let Some(instance) = owner.upgrade() else { return };
        // A standalone owner's UI/quality context is unbound, not a hosted tab.
        let hosted = (!Arc::ptr_eq(&instance, &PRIMARY)).then(|| instance.clone());
        let _scope = Binding(BOUND.replace(hosted));
        if !dock.with_child(&instance, |_| {}) { return; }
        {
            let state = instance.dock.lock().unwrap();
            let (current, list) = &*instance.monitors.lock().unwrap();
            if dock.row(state.since, *current, list).is_none() { return; }
        }
        if !crate::macviewer::reveal_dock_owner(child_pid, point) { return; }
        // Selecting a native tab can synchronously reenter its delegates.
        let mut state = instance.dock.lock().unwrap();
        let (current, list) = &*instance.monitors.lock().unwrap();
        let Some(row) = dock.row(state.since, *current, list) else { return };
        if row == *current && !crate::quality::displays::has_pending_monitor_switch() {
            state.pending.take();
            dock.with_child(&instance, |d| { d._pipe.request_dock_close(dock.ticket); });
        } else if dock.with_child(&instance, |_| {}) && request_monitor_row(*current, list, row) {
            state.pending = Some(dock);
        }
    }));
}

pub(crate) fn propose_dock(point: Option<(f64, f64)>) {
    use crate::popout_link::ChildMsg;
    let instance = current_instance();
    let mut state = instance.dock.lock().unwrap();
    let Some(display) = pinned_display() else { return };
    let (current, list) = &*instance.monitors.lock().unwrap();
    if state.since.is_none() || dock_row(&display, *current, list) != Some(*current)
        || crate::quality::displays::has_pending_monitor_switch() { return; }
    let msg = match point {
        Some((x, y)) => ChildMsg::TryDock { display: display.clone(), x, y },
        None => ChildMsg::DockNow { display: display.clone() },
    };
    let offered = Instant::now();
    if let Some(ticket) = crate::popout_link::send_dock_request(&msg) {
        state.pending = Some(PendingDock { ticket, pid: std::process::id(), display, offered });
    }
}

pub(crate) fn take_dock_close(ticket: u64) -> bool {
    let instance = current_instance();
    let mut state = instance.dock.lock().unwrap();
    let Some(dock) = state.take_reply(ticket) else { return false };
    let (current, list) = &*instance.monitors.lock().unwrap();
    pinned_display().as_ref() == Some(&dock.display) && dock.row(state.since, *current, list) == Some(*current)
        && !crate::quality::displays::has_pending_monitor_switch()
}

struct DetachedChild {
    display: String,
    child: std::process::Child,
    _pipe: crate::popout_link::Pipe,
    since: Instant,
    shown: bool,
}

/// How long a pop-out window may take to show itself before its display counts as free again.
pub(crate) const START_GRACE: Duration = Duration::from_secs(120);

/// How long the menu says a window could not be opened.
const FAILED_SHOW: Duration = Duration::from_secs(10);

pub fn set_parent(_parent: isize) {}

pub fn set_detached(display: &str) {
    *current_instance().pinned.lock().unwrap_or_else(|e| e.into_inner()) = Some(display.to_owned());
}

pub fn detached() -> bool {
    current_instance().pinned.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub fn pinned_display() -> Option<String> {
    current_instance().pinned.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn this_window() -> isize {
    std::process::id() as isize
}

pub fn track_detached(display: String, mut child: std::process::Child, pipe: crate::popout_link::Pipe) {
    let instance = current_instance();
    let mut children = instance.detached_children.lock().unwrap_or_else(|e| e.into_inner());
    if is_closed() {
        drop(children);
        let _ = child.kill();
        let _ = child.wait();
        return;
    }
    if let Ok(Some(status)) = child.try_wait() {
        drop(children);
        if !status.success() { mark_failed(&display); }
        crate::toolbar::refresh();
        return;
    }
    children.push(DetachedChild {
        display,
        child,
        _pipe: pipe,
        since: Instant::now(),
        shown: false,
    });
    drop(children);
    crate::toolbar::refresh();
}

fn prune_detached(g: &mut Vec<DetachedChild>) {
    g.retain_mut(|d| {
        match d.child.try_wait() {
            Ok(None) => {}
            Ok(Some(code)) => {
                if !code.success() && !d.shown {
                    mark_failed(&d.display);
                }
                return false;
            }
            Err(_) => return false,
        }
        if d.shown || d.since.elapsed() < START_GRACE {
            return true;
        }
        if crate::winlist::pid_has_onscreen_window(d.child.id()) {
            d.shown = true;
            return true;
        }
        mark_failed(&d.display);
        let _ = d.child.kill();
        let _ = d.child.wait();
        false
    });
}

pub(crate) fn detached_display_ids() -> Vec<String> {
    let instance = current_instance();
    let mut g = instance.detached_children.lock().unwrap_or_else(|e| e.into_inner());
    prune_detached(&mut g);
    g.iter().map(|d| d.display.clone()).collect()
}

pub fn tracked_child(display: &str) -> Option<u32> {
    let instance = current_instance();
    let mut g = instance.detached_children.lock().unwrap_or_else(|e| e.into_inner());
    prune_detached(&mut g);
    g.iter().find_map(|d| (d.display == display).then_some(d.child.id()))
}

pub fn opening_ids() -> Vec<String> {
    let instance = current_instance();
    let mut g = instance.detached_children.lock().unwrap_or_else(|e| e.into_inner());
    prune_detached(&mut g);
    let mut out = Vec::new();
    for d in g.iter_mut() {
        if d.shown {
            continue;
        }
        if crate::winlist::pid_has_onscreen_window(d.child.id()) {
            d.shown = true;
        } else {
            out.push(d.display.clone());
        }
    }
    out
}

pub fn failed_ids() -> Vec<String> {
    let instance = current_instance();
    let mut g = instance.detached_failed.lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|(_, at)| at.elapsed() < FAILED_SHOW);
    g.iter().map(|(d, _)| d.clone()).collect()
}

pub fn focus_tracked_child(pid: u32, _display: &str) {
    autoreleasepool(|_| {
        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid as i32) {
            let _ = app.activateWithOptions(NSApplicationActivationOptions::empty());
        }
    });
}

pub fn preparing_display(_label: &str, open: impl FnOnce(&dyn Fn() -> bool) -> Result<()>) -> Result<()> {
    open(&is_closed)
}

pub fn show_popout_error(_label: &str, message: String) {
    set_vdisplay_error(message);
}

pub fn starting_child_shown(pid: u32) -> Option<bool> {
    let instance = current_instance();
    let mut g = instance.detached_children.lock().unwrap_or_else(|e| e.into_inner());
    let d = g.iter_mut().find(|d| d.child.id() == pid)?;
    if !matches!(d.child.try_wait(), Ok(None)) {
        return None;
    }
    if d.shown {
        return Some(true);
    }
    drop(g);
    let shown = crate::winlist::pid_has_onscreen_window(pid);
    if shown {
        let mut g = instance.detached_children.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(d) = g.iter_mut().find(|d| d.child.id() == pid) {
            d.shown = true;
        }
    }
    Some(shown)
}

pub fn cancel_starting_child(pid: u32) {
    let instance = current_instance();
    let mut g = instance.detached_children.lock().unwrap_or_else(|e| e.into_inner());
    let Some(i) = g.iter().position(|d| d.child.id() == pid) else {
        return;
    };
    let mut d = g.swap_remove(i);
    drop(g);
    crate::toolbar::refresh();
    drop(d._pipe);
    if !matches!(d.child.try_wait(), Ok(None)) {
        return;
    }
    if unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) } == 0 {
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            if !matches!(d.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = d.child.kill();
    let _ = d.child.wait();
}

pub fn mark_failed(display: &str) {
    current_instance().detached_failed.lock().unwrap_or_else(|e| e.into_inner()).push((display.to_string(), Instant::now()));
}

pub fn close_all_detached(timeout: Duration) {
    if detached() {
        return;
    }
    let children = std::mem::take(&mut *current_instance().detached_children.lock().unwrap_or_else(|e| e.into_inner()));
    if children.is_empty() {
        return;
    }
    crate::toolbar::refresh();
    let mut closing = Vec::new();
    for DetachedChild { display, mut child, _pipe, .. } in children {
        drop(_pipe);
        if !matches!(child.try_wait(), Ok(None)) {
            continue;
        }
        let pid = child.id();
        if unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) } == 0 {
            closing.push((display, child));
        } else {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    let deadline = Instant::now() + timeout;
    while !closing.is_empty() && Instant::now() < deadline {
        closing.retain_mut(|(_, child)| matches!(child.try_wait(), Ok(None)));
        if !closing.is_empty() {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    for (display, mut child) in closing {
        if matches!(child.try_wait(), Ok(None)) {
            log!("window for {display}: did not close in {}ms, ending it", timeout.as_millis());
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Relative (game) mouse state shared between the control session and AppKit UI.
pub(crate) mod game_mouse {
    use super::*;

    #[derive(Default)]
    pub(super) struct Hint {
        stream: u32,
        want: bool,
        dirty: bool,
    }

    pub(crate) fn active() -> bool {
        current_instance().game_mode.load(Ordering::Acquire) & 1 != 0
    }

    pub(crate) fn set_active(on: bool) {
        let instance = current_instance();
        set_host_cursor(None);
        if let Some(s) = instance.state.get() {
            instance.game_mode.store((s.ctrl.elapsed_ms() << 1) | u64::from(on), Ordering::Release);
        } else {
            instance.game_mode.store(u64::from(on), Ordering::Release);
        }
    }

    pub(crate) fn accepts_motion(relative: bool, tick: Option<u32>, now: u64) -> bool {
        let instance = current_instance();
        (!relative || instance.connected.load(Ordering::Acquire)) && permits(instance.game_mode.load(Ordering::Acquire), relative, tick, now)
    }

    fn permits(mode: u64, relative: bool, tick: Option<u32>, now: u64) -> bool {
        if relative != (mode & 1 != 0) {
            return false;
        }
        let Some(tick) = tick else { return !relative };
        let age = (now as u32).wrapping_sub(tick) as u64;
        age <= now.saturating_sub(mode >> 1) && (!relative || age < 250)
    }

    pub(crate) fn connected(on: bool) {
        current_instance().connected.store(on, Ordering::Release);
        if !on {
            begin_hint_stream();
        }
    }

    pub(crate) fn begin_hint_stream() -> u32 {
        let instance = current_instance();
        set_host_cursor(None);
        let mut h = instance.game_hint.lock().unwrap();
        h.stream = h.stream.wrapping_add(1);
        h.want = false;
        h.dirty = true;
        let stream = h.stream;
        drop(h);
        crate::macviewer::wake_game_mouse();
        stream
    }

    pub(crate) fn remote_hint(stream: u32, want: bool) {
        let instance = current_instance();
        let mut h = instance.game_hint.lock().unwrap();
        if h.stream != stream {
            return;
        }
        h.want = want;
        h.dirty = true;
        drop(h);
        crate::macviewer::wake_game_mouse();
    }

    pub(crate) fn take_remote_hint() -> Option<bool> {
        let instance = current_instance();
        let mut h = instance.game_hint.lock().unwrap();
        if !h.dirty {
            return None;
        }
        h.dirty = false;
        Some(h.want)
    }
}
