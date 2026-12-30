//! Linux viewer window: winit 0.30 + egui 0.35 + egui-wgpu 0.35 single-pass presenter.
//!
//! Renders decoded NV12/I420 frames and premultiplied RGBA cursor overlays via
//! `video.wgsl` and composites the custom caption bar / fullscreen capsule in the
//! same render pass. Handles HiDPI physical-pixel pointer mapping, Set-1 keyboard
//! routing + IME text commits, locked/confined game mouse, and detached popouts.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    os::{
        fd::AsRawFd,
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::Child,
    sync::{
        Arc, Condvar, LazyLock, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use egui::{Pos2, ViewportId};
use egui_wgpu::wgpu;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    error::ExternalError,
    event::{
        DeviceEvent, DeviceId, ElementState, Ime, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent,
    },
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
    platform::scancode::PhysicalKeyExtScancode,
    window::{CursorGrabMode, Fullscreen, Window, WindowId, WindowLevel},
};

use crate::{
    codec::{Picture, PixelFormat},
    cursor::CursorImage,
    hotkeys::{Action, KeyboardPrefs},
    keys::{KeyRouter, Mods, Route},
    linux_keys, log,
    popout_link::{self, ChildMsg, Pipe},
    proto::{MonitorDesc, Msg, WIN_WATCH_LIST, WIN_WATCH_OFF, WindowDesc},
    tabs::{HostWindowId, OpenTarget, SessionId, TabWorkspace},
    theme,
    toolbar::{self, ToolbarUi},
    view::{
        CtrlTx,
        render::{
            PresentAck, VIDEO_FLAG_SRGB_TARGET, VIDEO_WGSL,
            VideoUniforms, cursor_to_rgba,
            frame_slot, with_present_epoch,
        },
    },
    winit_util::{init_wgpu, keycode_to_vk, load_cjk_font, resize_cursor, resize_edge, winit_theme},
};

#[path = "file_picker.rs"]
pub(crate) mod file_picker;
#[path = "liquid_glass.rs"]
mod liquid_glass;

/// One-line toggle for the WGSL Liquid Glass backdrop on the floating fullscreen
/// capsule and toolbar popups. Set to `false` to revert to plain egui panels.
pub(crate) const ENABLE_LIQUID_GLASS: bool = true;

const ESC_HOLD_MS: u64 = 1000;
const DRAG_HOVER_INTERVAL: Duration = Duration::from_millis(40);
const DRAG_HOVER_THRESHOLD: f64 = 8.0;

#[derive(Clone, Default)]
pub struct Handle {
    closed: Arc<AtomicBool>,
}

pub struct WindowState {
    pub ctrl: CtrlTx,
    pub stream: Mutex<(u32, u32)>,
    pub closed: AtomicBool,
    pub focused: Arc<AtomicBool>,
    pub input: bool,
    pub hook_test: bool,
    pub title: Mutex<String>,
}

/// Per-remote session state owned by the Linux viewer host.
///
/// The legacy module-level functions below still serve the standalone `view`
/// command. Hosted sessions bind this instance through `with`/`task`, so all
/// worker callbacks resolve the correct quality, audio, clipboard, and frame
/// state without relying on the currently focused tab.
pub(crate) struct WindowInstance {
    pub(crate) local: Arc<crate::view::ViewLocal>,
    pub(crate) session_id: AtomicU64,
    pub(crate) host_window_id: AtomicU64,
    pub(crate) tab_visible: Arc<AtomicBool>,
    pub(crate) frames: OnceLock<Arc<crate::video_rx::FrameQueue>>,
    pub(crate) tab_clipboard: OnceLock<crate::clipsync::TabClipboard>,
    pub(crate) frame_slot: Arc<crate::view::render::FrameSlot>,
    pub(crate) toolbar: crate::toolbar::ToolbarSession,
    passthrough_paused: AtomicBool,
    fullscreen: AtomicBool,
    captured: AtomicBool,
    picture_ready: AtomicBool,
    host_cursor: Mutex<Option<(u16, u16)>>,
    cursor_wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    cursors: Mutex<Option<Cursors>>,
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
    remote_locked: AtomicBool,
    remote_can_unlock: AtomicBool,
    unlock_dialog_action: std::sync::atomic::AtomicU8,
    unlock_feedback: Mutex<Option<(bool, String, Instant)>>,
    detached_display: Mutex<Option<String>>,
    dock: Mutex<DockState>,
    detached_children: Mutex<HashMap<String, TrackedChild>>,
    detached_failed: Mutex<Vec<(String, Instant)>>,
    ready_parent: OnceLock<isize>,
    game_active: AtomicBool,
    game_connected: AtomicBool,
    game_hint: Mutex<crate::view::game_mouse::Hint>,
    sessions: OnceLock<(Arc<crate::quality::QualitySession>, Arc<crate::audio::config::AudioSession>)>,
    state: OnceLock<Arc<WindowState>>,
    lifecycle: Mutex<(Option<Result<(), String>>, bool)>,
    lifecycle_changed: Condvar,
    closing: tokio::sync::watch::Sender<bool>,
    size: (u32, u32),
    handle: Handle,
}

impl WindowInstance {
    fn empty() -> Self {
        Self {
            local: Arc::new(crate::view::ViewLocal::default()),
            session_id: AtomicU64::new(0),
            host_window_id: AtomicU64::new(0),
            tab_visible: Arc::new(AtomicBool::new(true)),
            frames: OnceLock::new(),
            tab_clipboard: OnceLock::new(),
            frame_slot: Arc::new(crate::view::render::FrameSlot::new()),
            toolbar: Default::default(),
            passthrough_paused: AtomicBool::new(false),
            fullscreen: AtomicBool::new(false),
            captured: AtomicBool::new(true),
            picture_ready: AtomicBool::new(false),
            host_cursor: Mutex::default(),
            cursor_wake: Mutex::default(),
            cursors: Mutex::default(),
            vdriver: Mutex::default(),
            vdisp_err: Mutex::default(),
            no_display: AtomicBool::new(false),
            privacy_screen: AtomicBool::new(false),
            privacy_physical: AtomicBool::new(false),
            privacy_allowed: AtomicBool::new(true),
            privacy_err: Mutex::default(),
            privacy_request: Mutex::default(),
            monitors: Mutex::default(),
            remote_windows: Mutex::default(),
            remote_locked: AtomicBool::new(false),
            remote_can_unlock: AtomicBool::new(false),
            unlock_dialog_action: std::sync::atomic::AtomicU8::new(0),
            unlock_feedback: Mutex::default(),
            detached_display: Mutex::default(),
            dock: Mutex::default(),
            detached_children: Mutex::default(),
            detached_failed: Mutex::default(),
            ready_parent: OnceLock::new(),
            game_active: AtomicBool::new(false),
            game_connected: AtomicBool::new(false),
            game_hint: Mutex::new(crate::view::game_mouse::Hint::EMPTY),
            sessions: OnceLock::new(),
            state: OnceLock::new(),
            lifecycle: Mutex::new((None, false)),
            lifecycle_changed: Condvar::new(),
            closing: tokio::sync::watch::channel(false).0,
            size: (1280, 720),
            handle: Handle::default(),
        }
    }

    fn bind_sessions(
        &self,
        quality: Arc<crate::quality::QualitySession>,
        audio: Arc<crate::audio::config::AudioSession>,
    ) -> Result<()> {
        self.sessions.set((quality, audio)).map_err(|_| anyhow!("viewer session already bound"))
    }

    pub(crate) fn quality(&self) -> Arc<crate::quality::QualitySession> {
        self.sessions.get().expect("unbound Linux viewer session").0.clone()
    }

    pub(crate) fn audio(&self) -> Arc<crate::audio::config::AudioSession> {
        self.sessions.get().expect("unbound Linux viewer session").1.clone()
    }

    fn state(&self) -> Option<Arc<WindowState>> { self.state.get().cloned() }
    pub(crate) fn is_tab_visible(&self) -> bool { self.tab_visible.load(Ordering::Acquire) }

    fn ready(&self, result: Result<(), String>) {
        let mut lifecycle = self.lifecycle.lock().unwrap();
        lifecycle.0.get_or_insert(result);
        self.lifecycle_changed.notify_all();
    }

    fn closed(&self) {
        self.closing.send_replace(true);
        self.dock.lock().unwrap().pending.take();
        self.handle.closed.store(true, Ordering::Release);
        if let Some(state) = self.state.get() {
            state.closed.store(true, Ordering::Release);
            state.focused.store(false, Ordering::Release);
        }
        self.frame_slot.close();
        if let Some(tab) = self.tab_clipboard.get() { tab.release(); }
        let mut lifecycle = self.lifecycle.lock().unwrap();
        lifecycle.0.get_or_insert_with(|| Err("viewer closed during startup".into()));
        lifecycle.1 = true;
        self.lifecycle_changed.notify_all();
    }
}

static PRIMARY: LazyLock<Arc<WindowInstance>> = LazyLock::new(|| Arc::new(WindowInstance::empty()));
thread_local! {
    static BOUND: RefCell<Option<Arc<WindowInstance>>> = const { RefCell::new(None) };
    // Only the winit thread owns tab membership and the active window.
    static WORKSPACE: RefCell<TabWorkspace<Arc<WindowInstance>>> = RefCell::default();
    static ACTIVE_HOST: Cell<Option<HostWindowId>> = const { Cell::new(None) };
}

tokio::task_local! { static TASK_WINDOW: Option<Arc<WindowInstance>>; }

pub(crate) fn bound_instance() -> Option<Arc<WindowInstance>> {
    BOUND.with_borrow(Clone::clone).or_else(|| TASK_WINDOW.try_with(Clone::clone).ok().flatten())
}

pub(crate) fn current_instance() -> Arc<WindowInstance> {
    bound_instance().unwrap_or_else(|| PRIMARY.clone())
}

pub(crate) fn task<F: std::future::Future>(f: F) -> impl std::future::Future<Output = F::Output> {
    TASK_WINDOW.scope(bound_instance(), f)
}

struct WindowBinding(Option<Arc<WindowInstance>>);

impl Drop for WindowBinding {
    fn drop(&mut self) { BOUND.set(self.0.take()); }
}

fn bind_instance(instance: Arc<WindowInstance>) -> WindowBinding {
    let hosted = !Arc::ptr_eq(&instance, &PRIMARY);
    WindowBinding(BOUND.replace(hosted.then_some(instance)))
}

fn with_instance<R>(instance: Arc<WindowInstance>, f: impl FnOnce() -> R) -> R {
    let _binding = bind_instance(instance);
    f()
}

impl WindowState {
    pub fn new(ctrl: CtrlTx, stream: (u32, u32), input: bool, hook_test: bool) -> Arc<WindowState> {
        Arc::new(WindowState {
            ctrl,
            stream: Mutex::new(stream),
            closed: AtomicBool::new(false),
            focused: Arc::new(AtomicBool::new(false)),
            input,
            hook_test,
            title: Mutex::default(),
        })
    }
}

struct ViewerEvent {
    session: SessionId,
    command: WinCmd,
}

enum WinCmd {
    Open(PendingOpen),
    WindowRepaint(WindowId, Option<Instant>),
    Exit,
    Frame,
    Repaint,
    CloseHost(HostWindowId),
    RefreshChrome,
    ToggleFullscreen,
    ToggleGameMouse,
    SetGameMouse(bool),
    RemoteGameMouseHint { stream: u32, want: bool },
    GameMouseReset,
    SyncLockKeys,
    Tab(crate::toolbar::TabAction),
    SelectDisplay(HostWindowId, SessionId, usize, String),
    DockChild(DockOwner, PendingDock, Option<(f64, f64)>),
    DockConfirmed(u64),
    Close,
}

static INITIAL_SIZE: Mutex<(u32, u32)> = Mutex::new((1280, 720));
static PROXY: Mutex<Option<EventLoopProxy<ViewerEvent>>> = Mutex::new(None);
static CLIPBOARD_OWNER: LazyLock<Arc<AtomicU64>> = LazyLock::new(Default::default);
static HOTKEYS: LazyLock<Mutex<KeyboardPrefs>> =
    LazyLock::new(|| Mutex::new(KeyboardPrefs::load_for_key(&crate::net::default_key_path())));
static SETTINGS_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

pub(super) fn configured_passthrough() -> crate::hotkeys::LocalPassthrough {
    HOTKEYS.lock().unwrap().local_passthrough
}

pub(super) fn local_passthrough_paused() -> bool {
    current_instance().passthrough_paused.load(Ordering::Relaxed)
}

pub(super) fn toggle_local_passthrough_enabled() -> bool {
    if HOTKEYS.lock().unwrap().local_passthrough.is_empty() {
        return false;
    }
    current_instance().passthrough_paused.fetch_xor(true, Ordering::Relaxed);
    true
}

pub use crate::view::actions::pick_monitor;
pub(crate) use crate::quality::displays::{active_monitor_dpi, supports_dpi};
pub use crate::quality::displays::{
    on_vdisplay_memory, reset_session_monitor_dpi, reset_vdisplay_memory, set_monitor_dpi,
    toggle_remember_monitor_dpi, toggle_remember_vdisplays, vdisplay_memory_supported,
};

// Detached pop-out window tracking
const FAILED_SHOW: Duration = Duration::from_secs(10);

struct TrackedChild {
    child: Child,
    pipe: Arc<Pipe>,
    shown: bool,
    failed: bool,
}

#[derive(Clone)]
pub(crate) struct DockOwner(Weak<WindowInstance>);

pub(crate) fn dock_owner() -> DockOwner { DockOwner(Arc::downgrade(&current_instance())) }

const DOCK_TTL: Duration = Duration::from_secs(10);

#[derive(Default)]
struct DockState {
    roster_fresh: bool,
    pending: Option<PendingDock>,
}

pub(crate) fn invalidate_dock_roster() {
    *current_instance().dock.lock().unwrap() = DockState::default();
}

struct PendingDock {
    ticket: u64,
    display: String,
    at: Instant,
    // None in the child. The owner retains identity, not an extra live pipe.
    child: Option<(u32, Weak<Pipe>)>,
}

fn dock_row(display: &str, current: usize, list: &[MonitorDesc]) -> Option<usize> {
    use crate::viewer_menu::{MonitorBarAction, resolve_monitor_bar_action};
    let row = resolve_monitor_bar_action(&MonitorBarAction::Select(display), list, current)?;
    (row <= u8::MAX as usize && pending_privacy().is_none()
        && (row == current || !monitor_switch_locked())).then_some(row)
}

impl PendingDock {
    // Only a host-confirmed row can consume the intent. An effective row is
    // merely queued; once it disappears the host rejected/superseded the switch.
    fn observe_owner(&self, session: &WindowInstance, row: usize, current: usize, effective: usize, switching: bool) -> bool {
        let Some(pipe) = self.live_pipe(session) else { return false };
        if row != effective { return false; }
        if row != current || switching { return true; }
        pipe.request_dock_close(self.ticket);
        false
    }

    fn live_pipe(&self, session: &WindowInstance) -> Option<Arc<Pipe>> {
        let (pid, original) = self.child.as_ref()?;
        let mut children = session.detached_children.lock().unwrap();
        let entry = children.get_mut(&self.display)?;
        (entry.child.id() == *pid && original.ptr_eq(&Arc::downgrade(&entry.pipe)) && !entry.failed
            && matches!(entry.child.try_wait(), Ok(None))).then(|| entry.pipe.clone())
    }
}

pub(crate) fn on_child_dock_msg(owner: &DockOwner, child_pid: u32, ticket: u64, msg: ChildMsg) {
    let Some(instance) = owner.0.upgrade() else { return };
    let children = instance.detached_children.lock().unwrap();
    let Some(child) = children.values().find(|e| e.child.id() == child_pid) else { return };
    let (display, point) = match msg {
        ChildMsg::TryDock { display, x, y } => (display, Some((x, y))),
        ChildMsg::DockNow { display } => (display, None),
        ChildMsg::DockPreview { .. } | ChildMsg::DockPreviewClear => return,
    };
    let dock = PendingDock { ticket, display, at: Instant::now(),
        child: Some((child_pid, Arc::downgrade(&child.pipe))) };
    let _ = post_event(SessionId(instance.session_id.load(Ordering::Acquire)), WinCmd::DockChild(owner.clone(), dock, point));
}

fn propose_dock(point: Option<(f64, f64)>) {
    let session = current_instance();
    let mut state = session.dock.lock().unwrap();
    let Some(display) = pinned_display() else { return };
    let (current, list) = monitors_list();
    if !state.roster_fresh || dock_row(&display, current, &list) != Some(current)
        || crate::quality::displays::has_pending_monitor_switch()
        || popout_link::next(0, &display).is_none() { return; }
    let msg = match point {
        Some((x, y)) => ChildMsg::TryDock { display: display.clone(), x, y },
        None => ChildMsg::DockNow { display: display.clone() },
    };
    if let Some(ticket) = popout_link::send_dock_request(&msg) {
        state.pending = Some(PendingDock { display, ticket, at: Instant::now(), child: None });
    }
}

fn close_confirmed_child(ticket: u64) {
    let session = current_instance();
    let mut state = session.dock.lock().unwrap();
    let Some(dock) = state.pending.as_ref().filter(|d| d.ticket == ticket && d.child.is_none()) else { return };
    let (current, list) = monitors_list();
    let confirmed = state.roster_fresh && dock.at.elapsed() < DOCK_TTL && popout_link::next(0, &dock.display).is_some()
        && pinned_display().as_deref() == Some(dock.display.as_str())
        && dock_row(&dock.display, current, &list) == Some(current)
        && !crate::quality::displays::has_pending_monitor_switch();
    state.pending.take();
    drop(state);
    if confirmed { close(); }
}

fn post_event(session: SessionId, command: WinCmd) -> Result<()> {
    let proxy = PROXY.lock().unwrap().clone().context("Linux viewer UI is unavailable")?;
    proxy.send_event(ViewerEvent { session, command }).map_err(|_| anyhow!("Linux viewer UI closed"))
}

fn send_cmd(command: WinCmd) {
    let _ = post_event(SessionId(current_instance().session_id.load(Ordering::Acquire)), command);
}

fn state_for_current() -> Option<Arc<WindowState>> { current_instance().state() }

pub(crate) fn bound_handle() -> Option<ViewerWindowHandle> {
    bound_instance().map(ViewerWindowHandle)
}

pub(crate) struct SessionTab {
    pub id: SessionId,
    pub title: String,
    pub chips: Vec<crate::viewer_menu::MonitorChip>,
    pub can_popout: bool,
}

pub(crate) fn session_tabs() -> Vec<SessionTab> {
    if detached() { return Vec::new(); }
    let current = current_instance();
    let tab = |id| {
        let instance = current_instance();
        let chips = {
            let monitors = instance.monitors.lock().unwrap();
            let locked = monitor_switch_locked();
            crate::viewer_menu::monitor_tab_labels(&monitors.1, monitors.0, false, &crate::view::detached_displays(), |_, active| locked && !active)
        };
        let can_popout = chips.len() > 1 && crate::view::can_detach_display();
        SessionTab { id, title: name(), chips, can_popout }
    };
    if current.session_id.load(Ordering::Acquire) == 0 {
        return vec![tab(SessionId(0))];
    }
    let host = HostWindowId(current.host_window_id.load(Ordering::Acquire));
    WORKSPACE.with_borrow(|workspace| {
        let Some(group) = workspace.group(host) else { return Vec::new() };
        group.tabs().iter().map(|&id| {
            with_instance(workspace.session(id).unwrap().clone(), || tab(id))
        }).collect()
    })
}

fn adjacent_tab_index(index: usize, len: usize, previous: bool) -> Option<usize> {
    if len < 2 || index >= len { return None; }
    Some(if previous { (index + len - 1) % len } else { (index + 1) % len })
}

fn monitor_switch_locked() -> bool {
    !crate::quality::host_mac() && privacy_screen() && privacy_physical()
}

pub(crate) fn monitor_bar(list: &[MonitorDesc], current: usize, detached: bool) -> crate::viewer_menu::MonitorBarState {
    let locked = monitor_switch_locked();
    crate::viewer_menu::monitor_bar_state(list, current, detached, |_, active| locked && !active)
}

pub(crate) fn select_tab_display(id: SessionId, index: usize, display: &str) {
    let source = current_instance();
    if source.session_id.load(Ordering::Acquire) == id.0 {
        select_monitor(index, display);
    } else {
        send_cmd(WinCmd::SelectDisplay(HostWindowId(source.host_window_id.load(Ordering::Acquire)), id, index, display.to_owned()));
    }
}

pub(crate) fn detach_tab_display(id: SessionId, display: &str) {
    let source = current_instance();
    let target = if id == SessionId(0) {
        (source.session_id.load(Ordering::Acquire) == 0).then_some(source)
    } else {
        tab_in_host(HostWindowId(source.host_window_id.load(Ordering::Acquire)), id)
    };
    if let Some(target) = target {
        with_instance(target, || crate::view::detach_screen_tab(display, None));
    }
}

fn tab_in_host(host: HostWindowId, id: SessionId) -> Option<Arc<WindowInstance>> {
    WORKSPACE.with_borrow(|workspace| {
        if workspace.window_for(id) != Some(host) { return None; }
        workspace.session(id).cloned()
    })
}

fn tab_display_available(index: usize, display: &str) -> bool {
    let instance = current_instance();
    let (current, list) = &*instance.monitors.lock().unwrap();
    let Some(row) = crate::viewer_menu::resolve_monitor_row(list, index, display) else { return false };
    let owned = crate::view::detached_displays();
    if crate::viewer_menu::is_display_detached(&owned, &list[row]) || crate::viewer_menu::remaining_display_count(list, &owned) <= 1 { return false; }
    let bar = monitor_bar(list, *current, detached());
    bar.visible && row <= u8::MAX as usize && !bar.chips[row].locked_by_privacy
}

pub(crate) fn other_windows() -> Vec<(HostWindowId, String)> {
    let current = current_instance().host_window_id.load(Ordering::Acquire);
    WORKSPACE.with_borrow(|workspace| workspace.active_sessions()
        .filter(|(host, _)| host.0 != current)
        .map(|(host, session)| (host, session.state.get().unwrap().title.lock().unwrap().clone()))
        .collect())
}

fn visible_sessions() -> Vec<(HostWindowId, Arc<WindowInstance>)> {
    WORKSPACE.with_borrow(|workspace| {
        workspace.active_sessions().map(|(host, instance)| (host, instance.clone())).collect()
    })
}

fn session_host(id: SessionId) -> Option<HostWindowId> {
    WORKSPACE.with_borrow(|workspace| workspace.window_for(id))
}

fn focus_session(instance: &Arc<WindowInstance>, focused: bool) {
    let focused = focused && instance.is_tab_visible() && !*instance.closing.borrow();
    if let Some(state) = instance.state.get() {
        state.focused.store(focused, Ordering::Release);
    }
    if focused && let Some(tab) = instance.tab_clipboard.get() {
        ACTIVE_HOST.set(Some(HostWindowId(instance.host_window_id.load(Ordering::Acquire))));
        tab.activate();
    }
}

fn update_workspace(edit: impl FnOnce(&mut TabWorkspace<Arc<WindowInstance>>)) {
    let before = visible_sessions();
    WORKSPACE.with_borrow_mut(edit);
    let after = visible_sessions();
    for (host, instance) in &before {
        if after.iter().any(|(next, view)| host == next && Arc::ptr_eq(view, instance)) { continue; }
        instance.dock.lock().unwrap().pending.take();
        focus_session(instance, false);
        if !after.iter().any(|(_, view)| Arc::ptr_eq(view, instance)) {
            if let Some(tab) = instance.tab_clipboard.get() { tab.release(); }
            instance.tab_visible.store(false, Ordering::Release);
            if let Some(frames) = instance.frames.get() { frames.set_tab_visible(false); }
            instance.audio().set_tab_muted(true);
        }
        crate::view::render::invalidate_tab_picture(&instance.local);
        instance.frame_slot.clear_pending();
    }
    for (host, instance) in &after {
        instance.host_window_id.store(host.0, Ordering::Release);
        if !instance.tab_visible.swap(true, Ordering::AcqRel) {
            if let Some(frames) = instance.frames.get() { frames.set_tab_visible(true); }
            instance.audio().set_tab_muted(false);
        }
        if let Some(tab) = instance.tab_clipboard.get() {
            let was_active = tab.is_active();
            tab.activate_if_unowned();
            if !was_active && tab.is_active() { crate::clipboard::sync_on_focus(); }
        }
    }
    if !after.iter().any(|(host, _)| Some(*host) == ACTIVE_HOST.get()) {
        ACTIVE_HOST.set(after.first().map(|(host, _)| *host));
    }
}

fn attach_presenter(instance: &WindowInstance, id: SessionId) {
    instance.frame_slot.attach_presenter(Arc::new(move || {
        let _ = post_event(id, WinCmd::Frame);
    }));
}

fn open_on_ui(open: PendingOpen) -> Arc<WindowInstance> {
    let PendingOpen { instance, target } = open;
    update_workspace(|workspace| {
        let (id, host) = workspace.open(instance.clone(), target, ACTIVE_HOST.get());
        ACTIVE_HOST.set(Some(host));
        instance.session_id.store(id.0, Ordering::Release);
        let _ = instance.tab_clipboard.set(crate::clipsync::TabClipboard::new(id, CLIPBOARD_OWNER.clone()));
        attach_presenter(&instance, id);
    });
    instance
}

pub(crate) fn tab_action(action: crate::toolbar::TabAction) {
    if matches!(action, crate::toolbar::TabAction::Close(SessionId(0))) {
        close();
    } else {
        send_cmd(WinCmd::Tab(action));
    }
}

fn apply_tab_action(action: crate::toolbar::TabAction) {
    use crate::toolbar::TabAction;
    update_workspace(|workspace| match action {
        TabAction::Select(id) => { workspace.select(id); }
        TabAction::Close(id) => {
            if let Some(session) = workspace.close_session(id) { session.closed(); }
        }
        TabAction::Reorder(id, index) => {
            if let Some(host) = workspace.window_for(id) {
                workspace.place(id, host, index);
            }
        }
        TabAction::Detach(id, _) => {
            if let Some(host) = workspace.window_for(id)
                && workspace.group(host).is_some_and(|group| group.tabs().len() > 1)
            {
                let dest = workspace.new_window();
                workspace.place(id, dest, 0);
            }
        }
        TabAction::Merge(id, host) => {
            if let Some(group) = workspace.group(host) {
                workspace.place(id, host, group.tabs().len());
            }
        }
    });
}

fn close_current_host() {
    let host = HostWindowId(current_instance().host_window_id.load(Ordering::Acquire));
    send_cmd(WinCmd::CloseHost(host));
}

fn close_host(host: HostWindowId) {
    update_workspace(|workspace| {
        for session in workspace.close_window(host) { session.closed(); }
    });
}

#[derive(Default)]
pub(crate) struct Cursors {
    pub shapes: HashMap<u32, CursorImage>,
    pub current: Option<u32>,
    pub hidden: bool,
    pub generation: u64,
}

pub(crate) enum CursorChoice {
    Arrow,
    Hidden,
    Image(CursorImage),
}

impl Cursors {
    pub(crate) fn choice(&self) -> CursorChoice {
        if self.hidden {
            CursorChoice::Hidden
        } else if let Some(img) = self.current.and_then(|id| self.shapes.get(&id)) {
            CursorChoice::Image(img.clone())
        } else {
            CursorChoice::Arrow
        }
    }
}

pub fn init_hotkeys(key: &Path) {
    *SETTINGS_PATH.lock().unwrap() = Some(crate::store::settings_path(key));
    *HOTKEYS.lock().unwrap() = KeyboardPrefs::load_for_key(key);
}

pub fn initial_client_size(stream: (u32, u32)) -> (u32, u32) {
    let w = stream.0.clamp(640, 1600);
    let h = stream.1.clamp(400, 1000);
    (w, h)
}

pub fn create(state: Arc<WindowState>, title: &str, size: (u32, u32)) -> Result<Handle> {
    *state.title.lock().unwrap() = title.to_owned();
    current_instance().captured.store(state.input, Ordering::Release);
    *INITIAL_SIZE.lock().unwrap() = (size.0.max(640), size.1.max(400));
    init_state(state)?;
    Ok(PRIMARY.handle.clone())
}

struct PendingOpen {
    instance: Arc<WindowInstance>,
    target: OpenTarget,
}

#[derive(Clone)]
pub struct ViewerWindowHandle(Arc<WindowInstance>);

impl ViewerWindowHandle {
    pub fn with<R>(&self, f: impl FnOnce() -> R) -> R { with_instance(self.0.clone(), f) }

    pub fn picture(&self) -> Handle { self.0.handle.clone() }

    pub fn ready(&self) -> Result<()> {
        let state = self.0.lifecycle_changed.wait_while(self.0.lifecycle.lock().unwrap(), |s| s.0.is_none())
            .map_err(|_| anyhow!("viewer lifecycle lock poisoned"))?;
        state.0.as_ref().unwrap().clone().map_err(anyhow::Error::msg)
    }

    pub fn reveal(&self) {
        if let Some(id) = self.session_id() {
            let _ = post_event(id, WinCmd::Tab(crate::toolbar::TabAction::Select(id)));
        }
    }

    pub fn close(&self) {
        if !self.0.closing.send_replace(true)
            && let Some(id) = self.session_id()
            && post_event(id, WinCmd::Close).is_err()
        {
            self.0.closed();
        }
    }

    pub(crate) async fn cancelled(&self) {
        let mut closed = self.0.closing.subscribe();
        let _ = closed.wait_for(|v| *v).await;
    }

    pub(crate) fn failed(&self) -> bool {
        self.0.lifecycle.lock().unwrap().0.as_ref().is_some_and(|r| r.is_err())
    }

    pub fn wait_closed(&self) {
        drop(self.0.lifecycle_changed.wait_while(self.0.lifecycle.lock().unwrap(), |s| !s.1));
    }

    pub(crate) fn tab_visible_flag(&self) -> Arc<AtomicBool> { self.0.tab_visible.clone() }
    pub(crate) fn tab_clipboard(&self) -> Option<crate::clipsync::TabClipboard> { self.0.tab_clipboard.get().cloned() }
    pub(crate) fn session_id(&self) -> Option<crate::tabs::SessionId> {
        let id = self.0.session_id.load(Ordering::Acquire);
        (id != 0).then_some(crate::tabs::SessionId(id))
    }
}

pub(crate) fn create_instance_with_target(
    state: Arc<WindowState>, quality: Arc<crate::quality::QualitySession>,
    audio: Arc<crate::audio::config::AudioSession>, title: &str, size: (u32, u32), _show: bool,
    target: OpenTarget, init: impl FnOnce(),
) -> Result<ViewerWindowHandle> {
    let instance = Arc::new(WindowInstance { size, ..WindowInstance::empty() });
    instance.bind_sessions(quality, audio)?;
    *state.title.lock().unwrap() = title.to_owned();
    instance.captured.store(state.input, Ordering::Release);
    instance.state.set(state).map_err(|_| anyhow!("viewer state already bound"))?;
    let handle = ViewerWindowHandle(instance.clone());
    handle.with(init);
    post_event(SessionId(0), WinCmd::Open(PendingOpen { instance, target }))?;
    handle.ready()?;
    Ok(handle)
}

pub(crate) fn run_viewer_host(key: PathBuf) -> Result<()> {
    run_loop_inner(Some(key))
}

pub fn run_loop() {
    if let Err(e) = run_loop_inner(None) {
        log!("Linux viewer window error: {e:#}");
    }
    close();
    close_all_detached(Duration::from_secs(2));
}

fn run_loop_inner(key: Option<PathBuf>) -> Result<()> {
    let event_loop = EventLoop::<ViewerEvent>::with_user_event().build()?;
    let _clipboard = crate::clipboard::SharedClipboardOwner::attach(event_loop.owned_display_handle());
    let proxy = event_loop.create_proxy();
    *PROXY.lock().unwrap() = Some(proxy.clone());
    if key.is_none() {
        popout_link::set_dock_close_handler(|ticket| { let _ = post_event(SessionId(0), WinCmd::DockConfirmed(ticket)); });
    }
    let mut app = ViewerApp::new(proxy, key.is_some());
    if let Some(key) = key {
        crate::viewer_host_ipc::start(&key, || send_cmd(WinCmd::Exit))?;
    } else {
        attach_presenter(&PRIMARY, SessionId(0));
    }
    let result = event_loop.run_app(&mut app);
    *PROXY.lock().unwrap() = None;
    for (host, _) in visible_sessions() { close_host(host); }
    result?;
    app.error.map_or(Ok(()), Err)
}

pub fn close() {
    if let Some(handle) = bound_handle() {
        handle.close();
    } else {
        PRIMARY.closed();
        send_cmd(WinCmd::Close);
    }
}

pub fn fullscreen() -> bool {
    current_instance().fullscreen.load(Ordering::Acquire)
}

pub fn toggle_fullscreen() {
    send_cmd(WinCmd::ToggleFullscreen);
}

pub fn refresh_chrome() {
    send_cmd(WinCmd::RefreshChrome);
}

pub fn cursor_changed() {
    send_cmd(WinCmd::Repaint);
}

pub fn set_preview_mode() {}

pub fn set_cursor_dump(_dir: PathBuf) {}

pub fn set_cursor_wake(cb: Arc<dyn Fn() + Send + Sync>) {
    *current_instance().cursor_wake.lock().unwrap() = Some(cb);
}

pub fn set_host_cursor(pos: Option<(u16, u16)>) {
    let session = current_instance();
    let changed = {
        let mut g = session.host_cursor.lock().unwrap();
        let changed = *g != pos;
        *g = pos;
        changed
    };
    if changed {
        let wake = session.cursor_wake.lock().unwrap().clone();
        if let Some(cb) = wake {
            cb();
        }
        send_cmd(WinCmd::Repaint);
    }
}

pub fn set_vdriver_status(status: u8, error: String) {
    *current_instance().vdriver.lock().unwrap() = (status, error);
    crate::toolbar::refresh();
}

pub fn vdriver_status() -> (u8, String) {
    current_instance().vdriver.lock().unwrap().clone()
}

pub fn set_vdisplay_error(msg: String) {
    *current_instance().vdisp_err.lock().unwrap() = Some(msg);
    crate::toolbar::refresh();
}

pub fn vdisplay_error() -> Option<String> {
    current_instance().vdisp_err.lock().unwrap().clone()
}

pub fn clear_vdisplay_error() {
    *current_instance().vdisp_err.lock().unwrap() = None;
}

pub fn show_host_notice(_msg: String) {}

pub fn set_no_display(on: bool) {
    if current_instance().no_display.swap(on, Ordering::SeqCst) != on {
        if on {
            game_mouse::reset_display();
        }
        crate::toolbar::refresh();
    }
}

pub fn no_display() -> bool {
    current_instance().no_display.load(Ordering::SeqCst)
}

pub fn set_privacy_screen(on: bool, error: String, allowed: bool, physical: bool) {
    let session = current_instance();
    let mut dock = session.dock.lock().unwrap();
    if session.privacy_request.lock().unwrap().take().is_some() || privacy_screen() != on
        || privacy_physical() != (on && physical) || privacy_allowed() != allowed {
        dock.pending.take();
    }
    session.privacy_screen.store(on, Ordering::SeqCst);
    session.privacy_physical.store(on && physical, Ordering::SeqCst);
    session.privacy_allowed.store(allowed, Ordering::SeqCst);
    *session.privacy_err.lock().unwrap() = (!error.is_empty()).then_some(error);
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

pub fn pending_privacy() -> Option<bool> {
    let session = current_instance();
    let mut request = session.privacy_request.lock().unwrap();
    if request.is_some_and(|(_, when)| when.elapsed().as_secs() >= 15) {
        *request = None;
        *session.privacy_err.lock().unwrap() = Some(
            crate::i18n::tr("主机尚未确认，请重试", "No confirmation from host. Try again.").into(),
        );
    }
    request.map(|(on, _)| on)
}

pub fn request_privacy_screen(on: bool) {
    if pending_privacy().is_some() {
        return;
    }
    let session = current_instance();
    *session.privacy_err.lock().unwrap() = None;
    let mut dock = session.dock.lock().unwrap();
    let prefer_physical = !crate::quality::current().privacy_overlay();
    if state_for_current()
        .is_some_and(|s| s.ctrl.send(Msg::SetPrivacyScreen { on, prefer_physical }).is_ok())
    {
        dock.pending.take();
        *session.privacy_request.lock().unwrap() = Some((on, Instant::now()));
    }
}

pub fn clear_privacy_error() {
    *current_instance().privacy_err.lock().unwrap() = None;
}

pub fn try_send_ctrl(msg: Msg) -> bool {
    state_for_current().is_some_and(|s| !s.closed.load(Ordering::Acquire) && s.ctrl.send(msg).is_ok())
}

pub fn move_window_to_monitor(hwnd: u64, monitor: usize) {
    if input() && hwnd != 0 && monitor <= u8::MAX as usize {
        send_ctrl(Msg::MoveWindowToMonitor { hwnd, monitor: monitor as u8 });
    }
}

pub fn send_ctrl(msg: Msg) {
    if let Some(s) = state_for_current() {
        let _ = s.ctrl.send(msg);
    }
}

pub(crate) fn send_input(msg: Msg) {
    let instance = current_instance();
    let Some(state) = instance.state.get() else { return };
    if !state.input { return; }
    // ReleaseAll must reach the previous tab after it has lost focus.
    if instance.session_id.load(Ordering::Acquire) != 0 && !matches!(msg, Msg::ReleaseAll)
        && (!state.focused.load(Ordering::Acquire) || !instance.picture_ready.load(Ordering::Acquire))
    {
        return;
    }
    let _ = state.ctrl.send(msg);
}

pub fn monitors_list() -> (usize, Vec<MonitorDesc>) {
    current_instance().monitors.lock().unwrap().clone()
}

pub fn set_remote_windows(list: Vec<WindowDesc>) {
    {
        let session = current_instance();
        let mut snapshot = session.remote_windows.lock().unwrap();
        snapshot.0 = snapshot.0.wrapping_add(1);
        snapshot.1 = list;
    }
    crate::toolbar::refresh();
}

const UNLOCK_FEEDBACK_TTL: std::time::Duration = std::time::Duration::from_secs(6);

pub fn open_unlock_dialog() {
    if !input() || detached() || !remote_can_unlock() {
        return;
    }
    current_instance().unlock_dialog_action.store(1, Ordering::Release);
    crate::toolbar::refresh();
}

pub fn close_unlock_dialog() {
    current_instance().unlock_dialog_action.store(2, Ordering::Release);
    crate::toolbar::refresh();
}

pub(crate) fn take_unlock_dialog_action() -> u8 {
    current_instance().unlock_dialog_action.swap(0, Ordering::AcqRel)
}

pub fn set_remote_lock_state(locked: bool, can_unlock: bool) {
    let can = locked && can_unlock;
    let session = current_instance();
    session.remote_locked.store(locked, Ordering::Release);
    session.remote_can_unlock.store(can, Ordering::Release);
    if !can {
        close_unlock_dialog();
    }
    if !locked {
        let mut g = session.unlock_feedback.lock().unwrap();
        if g.as_ref().is_some_and(|(ok, _, _)| !ok) {
            *g = None;
        }
    }
    crate::toolbar::refresh();
}

pub fn remote_locked() -> bool {
    current_instance().remote_locked.load(Ordering::Acquire)
}

pub fn remote_can_unlock() -> bool {
    current_instance().remote_can_unlock.load(Ordering::Acquire)
}

pub fn unlock_feedback() -> Option<(bool, String)> {
    let session = current_instance();
    let mut g = session.unlock_feedback.lock().unwrap();
    if let Some((ok, msg, when)) = g.as_ref() {
        if when.elapsed() < UNLOCK_FEEDBACK_TTL {
            return Some((*ok, msg.clone()));
        }
        *g = None;
    }
    None
}

fn set_unlock_feedback(ok: bool, msg: String) {
    *current_instance().unlock_feedback.lock().unwrap() = Some((ok, msg, std::time::Instant::now()));
    crate::toolbar::refresh();
}

pub(crate) fn wipe_string(s: &mut String) {
    // SAFETY: writing zeros to every byte preserves UTF-8 validity and avoids dead-store elimination.
    unsafe {
        for b in s.as_bytes_mut() {
            std::ptr::write_volatile(b, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    s.clear();
}

pub fn submit_unlock_password(mut secret: String) {
    if secret.is_empty() {
        return;
    }
    let sent = if let Some(s) = state_for_current() {
        match s.ctrl.send(Msg::Unlock {
            secret: std::mem::take(&mut secret),
            is_pin: false,
            auto: false,
        }) {
            Ok(()) => true,
            Err(err) => {
                if let Msg::Unlock { mut secret, .. } = err.0.msg {
                    wipe_string(&mut secret);
                }
                false
            }
        }
    } else {
        wipe_string(&mut secret);
        false
    };
    if sent {
        set_unlock_feedback(
            true,
            crate::i18n::tr("已发送解锁请求…", "Unlock request sent…").to_owned(),
        );
    } else {
        set_unlock_feedback(
            false,
            crate::i18n::tr("连接未就绪，未能发送解锁请求", "Connection not ready — unlock not sent").to_owned(),
        );
    }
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
        (false, UNLOCK_DISABLED) => tr("对方未启用远程解锁或缺少权限", "Remote unlock is disabled or missing permission"),
        (false, UNLOCK_RATE_LIMITED) => tr("解锁尝试过于频繁，请稍后重试", "Too many unlock attempts — try again later"),
        (false, UNLOCK_CURTAIN_TIMEOUT) => tr("对方锁屏界面未就绪，请重试", "Remote lock screen did not respond — try again"),
        (false, UNLOCK_STILL_LOCKED) => tr("解锁未成功，请检查密码", "Unlock failed — check password"),
        (false, UNLOCK_INVALID) => tr("密码格式无效", "Invalid password format"),
        (true, _) => tr("远程解锁成功", "Remote unlock succeeded"),
        (false, _) => tr("远程解锁失败", "Remote unlock failed"),
    };
    set_unlock_feedback(ok, msg.to_owned());
}

pub fn remote_windows() -> Vec<WindowDesc> {
    current_instance().remote_windows.lock().unwrap().1.clone()
}

pub fn request_remote_windows(on: bool) {
    send_ctrl(Msg::WatchWindows { mode: if on { WIN_WATCH_LIST } else { WIN_WATCH_OFF } });
}

pub(crate) fn select_monitor(old_index: usize, id: &str) {
    use crate::viewer_menu::resolve_monitor_row;

    if detached() || monitor_switch_locked() || crate::view::detached_displays().contains(id) {
        return;
    }
    let session = current_instance();
    let mut dock = session.dock.lock().unwrap();
    let (current, list) = &*session.monitors.lock().unwrap();
    if let Some(index) = resolve_monitor_row(list, old_index, id) {
        dock.pending.take();
        request_listed_monitor(index, *current, list);
    }
}

pub fn select_monitor_index(index: usize) {
    let session = current_instance();
    let mut dock = session.dock.lock().unwrap();
    let (current, list) = &*session.monitors.lock().unwrap();
    dock.pending.take();
    request_listed_monitor(index, *current, list);
}

fn request_listed_monitor(index: usize, current: usize, list: &[MonitorDesc]) -> bool {
    let Some(target) = list.get(index) else { return false };
    index <= u8::MAX as usize && (index == crate::quality::displays::effective_monitor(current, list)
        || crate::quality::displays::request_monitor(index as u8, &target.id))
}

pub fn set_monitors(current: usize, list: &[MonitorDesc]) {
    let session = current_instance();
    let mut state = session.dock.lock().unwrap();
    state.roster_fresh = true;
    let mut previous = session.monitors.lock().unwrap();
    let roster_changed = previous.1 != list;
    *previous = (current, list.to_vec());
    drop(previous);
    let popout = detached();
    crate::quality::current().observe_monitors(current, list, popout, roster_changed);
    if let Some(dock) = state.pending.as_ref() {
        let row = dock_row(&dock.display, current, list);
        let switching = crate::quality::displays::has_pending_monitor_switch();
        let waiting = dock.at.elapsed() < DOCK_TTL && !*session.closing.borrow() && row.is_some_and(|row| {
            if popout { row == current && !switching }
            else { crate::view::can_detach_display() && dock.observe_owner(&session, row, current,
                crate::quality::displays::effective_monitor(current, list), switching) }
        });
        if !waiting { state.pending.take(); }
    }
    drop(state);
    cursor_changed();
    if !list.is_empty() {
        set_no_display(false);
    }
    crate::toolbar::refresh();
}

pub fn set_stream(size: (u32, u32)) {
    if let Some(s) = state_for_current() {
        let mut stream = s.stream.lock().unwrap();
        if *stream == size {
            return;
        }
        *stream = size;
        drop(stream);
        log!("stream now {}x{}", size.0, size.1);
        cursor_changed();
    }
}

pub fn stream_size() -> (u32, u32) {
    state_for_current().map_or((1, 1), |s| *s.stream.lock().unwrap())
}

pub fn remote_cursor(m: Msg) {
    let session = current_instance();
    let mut g = session.cursors.lock().unwrap();
    let c = g.get_or_insert_with(Cursors::default);
    match m {
        Msg::CursorShape { id, image } => {
            if !image.valid() {
                return;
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
    cursor_changed();
}

pub fn name() -> String {
    state_for_current().map(|s| s.title.lock().unwrap().clone()).unwrap_or_default()
}

pub fn monitors() -> (usize, usize) {
    let session = current_instance();
    let m = session.monitors.lock().unwrap();
    (m.0, m.1.len())
}

pub fn input() -> bool {
    state_for_current().is_some_and(|s| s.input)
}

pub fn send_sas() {
    send_input(Msg::ReleaseAll);
    send_ctrl(Msg::SendSas);
}

pub fn send_chord(scans: &[u16]) {
    send_input(Msg::ReleaseAll);
    for &scan in scans {
        send_input(Msg::Key { scan, down: true });
    }
    for &scan in scans.iter().rev() {
        send_input(Msg::Key { scan, down: false });
    }
}

pub fn disconnect() {
    send_input(Msg::ReleaseAll);
    close();
}

pub fn release_remote_keys() {
    send_input(Msg::ReleaseAll);
}

pub fn release_mouse_capture() {
    game_mouse::release();
}

pub fn captured() -> bool {
    input() && current_instance().captured.load(Ordering::Acquire)
}

pub(crate) fn init_state(state: Arc<WindowState>) -> Result<()> {
    PRIMARY.state.set(state).map_err(|_| anyhow!("the session window was already made"))
}

pub fn is_closed() -> bool {
    state_for_current().is_some_and(|s| s.closed.load(Ordering::Acquire))
}

pub fn enable_lock_keys(enabled: bool) {
    if enabled {
        send_cmd(WinCmd::SyncLockKeys);
    }
}

pub(crate) const START_GRACE: Duration = Duration::from_secs(120);

// Only a private launch waits for a picture. The preparation worker owns the listener
// for exactly that wait; --parent carries its address to the spawned child.
thread_local! {
    static READY_LISTENER: RefCell<Option<(isize, UnixListener)>> = const { RefCell::new(None) };
}

fn ready_address(parent: isize) -> std::io::Result<SocketAddr> {
    SocketAddr::from_abstract_name(format!("remote-control.popout-ready.{parent}"))
}

pub fn set_parent(parent: isize) {
    if parent != 0 {
        let _ = current_instance().ready_parent.set(parent);
    }
}

pub(crate) fn notify_first_present() {
    if let Some(&parent) = current_instance().ready_parent.get()
        && let Err(e) = ready_address(parent).and_then(|addr| UnixStream::connect_addr(&addr))
    {
        log!("notify popout first present: {e}");
    }
}

fn ready_from(listener: &UnixListener, pid: u32) -> bool {
    let Ok((stream, _)) = listener.accept() else { return false };
    // SO_PEERCRED identifies the connecting process, not a PID supplied by it.
    let mut cred = std::mem::MaybeUninit::<libc::ucred>::uninit();
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, cred.as_mut_ptr().cast(), &mut len)
    };
    rc == 0 && unsafe { cred.assume_init() }.pid as u32 == pid
}

pub fn set_detached(display: &str) {
    *current_instance().detached_display.lock().unwrap() = Some(display.to_owned());
}

pub fn detached() -> bool {
    current_instance().detached_display.lock().unwrap().is_some()
}

pub fn pinned_display() -> Option<String> {
    current_instance().detached_display.lock().unwrap().clone()
}

pub fn this_window() -> isize {
    READY_LISTENER.with_borrow(|slot| slot.as_ref().map_or(0, |(parent, _)| *parent))
}

pub(crate) fn on_child_exit(owner: &DockOwner, child_pid: u32) {
    let Some(session) = owner.0.upgrade() else { return };
    let entry = {
        let mut children = session.detached_children.lock().unwrap();
        let id = children.iter().find(|(_, e)| e.child.id() == child_pid).map(|(id, _)| id.clone());
        id.and_then(|id| children.remove_entry(&id))
    };
    if let Some((id, mut entry)) = entry {
        drop(entry.pipe);
        if entry.child.wait().is_ok_and(|code| !code.success()) && !entry.shown && !entry.failed {
            session.detached_failed.lock().unwrap().push((id, Instant::now()));
        }
    }
    let _ = post_event(SessionId(session.session_id.load(Ordering::Acquire)), WinCmd::RefreshChrome);
}

pub fn track_detached(display: String, mut child: Child, pipe: Pipe) {
    let session = current_instance();
    if let Ok(Some(code)) = child.try_wait() {
        if !code.success() { session.detached_failed.lock().unwrap().push((display, Instant::now())); }
        crate::toolbar::refresh();
        return;
    }
    let mut map = session.detached_children.lock().unwrap();
    // Only private pop-outs wait on READY_LISTENER (`this_window() != 0`);
    // ordinary pop-outs don't report readiness back and should not stay "Opening".
    map.insert(display, TrackedChild { child, pipe: Arc::new(pipe), shown: this_window() == 0, failed: false });
    drop(map);
    crate::toolbar::refresh();
}

pub fn tracked_child(display: &str) -> Option<u32> {
    let session = current_instance();
    let mut map = session.detached_children.lock().unwrap();
    let entry = map.get_mut(display)?;
    matches!(entry.child.try_wait(), Ok(None)).then(|| entry.child.id())
}

fn x11_window_id(window: &Window) -> Option<u32> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

// X translates against current stacking, including WM frames and override-redirect
// popups not present in _NET_CLIENT_LIST_STACKING. Never infer a Wayland origin.
fn x11_drop_local(window: &Window, x: f64, y: f64, scale: f32) -> Option<Pos2> {
    let xid = x11_window_id(window)?;
    x11_client_drop(xid, x, y, scale)
}

fn x11_hit_is_target(target: u32, hit: u32) -> bool { target == hit }

fn x11_client_drop(xid: u32, x: f64, y: f64, scale: f32) -> Option<Pos2> {
    use x11rb::protocol::xproto::ConnectionExt;
    let coord = |v: f64| (v >= f64::from(i16::MIN) && v <= f64::from(i16::MAX)).then(|| v.round() as i16);
    let (x, y) = (coord(x)?, coord(y)?);
    let (conn, _) = x11rb::connect(None).ok()?;
    let root = conn.get_geometry(xid).ok()?.reply().ok()?.root;
    let mut top = root;
    loop {
        let hit = conn.translate_coordinates(root, top, x, y).ok()?.reply().ok()?;
        if !hit.same_screen { return None; }
        if x11_hit_is_target(xid, top) { return Some(Pos2::new(f32::from(hit.dst_x) / scale, f32::from(hit.dst_y) / scale)); }
        if hit.child == x11rb::NONE { return None; }
        top = hit.child;
    }
}

pub fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland")
}

pub fn focus_tracked_child(pid: u32, _display: &str) {
    if is_wayland() {
        return;
    }
    let _ = request_x11_focus(pid);
}

fn request_x11_focus(pid: u32) -> Result<()> {
    use x11rb::{connection::Connection, protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask}};

    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| -> Result<u32> { Ok(conn.intern_atom(true, name)?.reply()?.atom) };
    let clients = atom(b"_NET_CLIENT_LIST")?;
    let pid_atom = atom(b"_NET_WM_PID")?;
    let active = atom(b"_NET_ACTIVE_WINDOW")?;
    if [clients, pid_atom, active].contains(&x11rb::NONE) {
        return Ok(());
    }
    let list = conn.get_property(false, root, clients, AtomEnum::WINDOW, 0, u32::MAX)?.reply()?;
    for window in list.value32().into_iter().flatten() {
        // A listed window may close while we're walking the snapshot.
        let Ok(property) = conn.get_property(false, window, pid_atom, AtomEnum::CARDINAL, 0, 1)?.reply() else { continue };
        if property.value32().and_then(|mut values| values.next()) == Some(pid) {
            let event = ClientMessageEvent::new(32, window, active, [1, x11rb::CURRENT_TIME, 0, 0, 0]);
            conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event)?.check()?;
            break;
        }
    }
    Ok(())
}

pub(crate) fn detached_display_ids() -> Vec<String> { live_child_ids(false) }

pub fn opening_ids() -> Vec<String> { live_child_ids(true) }

fn live_child_ids(only_opening: bool) -> Vec<String> {
    let session = current_instance();
    let mut map = session.detached_children.lock().unwrap();
    let mut newly_failed = Vec::new();
    map.retain(|display, entry| match entry.child.try_wait() {
        Ok(None) => true,
        Ok(Some(code)) => {
            if !code.success() && !entry.shown && !entry.failed {
                newly_failed.push(display.clone());
            }
            false
        }
        Err(_) => false,
    });
    let ids = map
        .iter()
        .filter(|(_, entry)| !only_opening || (!entry.shown && !entry.failed))
        .map(|(display, _)| display.clone())
        .collect();
    drop(map);
    if !newly_failed.is_empty() {
        let now = Instant::now();
        let mut f = session.detached_failed.lock().unwrap();
        for display in newly_failed {
            f.push((display, now));
        }
    }
    ids
}

pub fn failed_ids() -> Vec<String> {
    let session = current_instance();
    let mut f = session.detached_failed.lock().unwrap();
    f.retain(|(_, at)| at.elapsed() < FAILED_SHOW);
    f.iter().map(|(d, _)| d.clone()).collect()
}

pub fn preparing_display(
    _label: &str,
    open: impl FnOnce(&dyn Fn() -> bool) -> Result<()>,
) -> Result<()> {
    let parent = (getrandom::u64().map_err(|e| anyhow!("popout readiness address: {e}"))? as isize
        & isize::MAX) | 1;
    let listener = UnixListener::bind_addr(&ready_address(parent)?)?;
    listener.set_nonblocking(true)?;
    READY_LISTENER.replace(Some((parent, listener)));
    let result = open(&is_closed);
    READY_LISTENER.take();
    result
}

pub fn show_popout_error(_label: &str, message: String) {
    set_vdisplay_error(message);
}

pub fn starting_child_shown(pid: u32) -> Option<bool> {
    let session = current_instance();
    let mut map = session.detached_children.lock().unwrap();
    let entry = map.values_mut().find(|e| e.child.id() == pid)?;
    if entry.failed || !matches!(entry.child.try_wait(), Ok(None)) {
        return None;
    }
    let shown = READY_LISTENER.with_borrow(|slot| {
        slot.as_ref().is_some_and(|(_, listener)| ready_from(listener, pid))
    });
    if shown {
        entry.shown = true;
    }
    Some(shown)
}

pub fn cancel_starting_child(pid: u32) {
    let session = current_instance();
    let mut map = session.detached_children.lock().unwrap();
    map.retain(|_, entry| {
        if entry.child.id() == pid {
            let _ = entry.child.kill();
            let _ = entry.child.wait();
            false
        } else {
            true
        }
    });
    drop(map);
    crate::toolbar::refresh();
}

pub fn mark_failed(display: &str) {
    let session = current_instance();
    if let Some(entry) = session.detached_children.lock().unwrap().get_mut(display) {
        entry.failed = true;
    }
    session.detached_failed.lock().unwrap().push((display.to_string(), Instant::now()));
}

pub fn close_all_detached(timeout: Duration) {
    let mut children: Vec<TrackedChild> =
        current_instance().detached_children.lock().unwrap().drain().map(|(_, v)| v).collect();
    if children.is_empty() {
        return;
    }
    crate::toolbar::refresh();
    // Dropping `pipe` signals EOF on child stdin so popout children shut down cleanly.
    let mut procs: Vec<Child> = children.drain(..).map(|t| t.child).collect();
    let deadline = Instant::now() + timeout;
    loop {
        procs.retain_mut(|c| c.try_wait().ok().flatten().is_none());
        if procs.is_empty() || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    for mut c in procs {
        let _ = c.kill();
        let _ = c.wait();
    }
}

pub(crate) mod game_mouse {
    use super::*;

    pub(super) use crate::view::game_mouse::{AutoAction, AutoState};

    pub(crate) fn active() -> bool {
        current_instance().game_active.load(Ordering::Acquire)
    }

    pub(super) fn is_connected() -> bool {
        current_instance().game_connected.load(Ordering::Acquire)
    }

    pub(super) fn set_active_flag(on: bool) {
        current_instance().game_active.store(on, Ordering::Release);
    }

    pub(crate) fn toggle() {
        send_cmd(WinCmd::ToggleGameMouse);
    }

    pub(crate) fn request_start() {
        send_cmd(WinCmd::SetGameMouse(true));
    }

    pub(crate) fn release() {
        send_cmd(WinCmd::SetGameMouse(false));
    }

    pub(crate) fn accepts_motion(relative: bool, tick: Option<u32>, now: u64) -> bool {
        let on = active();
        if relative != on {
            return false;
        }
        tick.is_none_or(|t| u64::from((now as u32).wrapping_sub(t)) <= now)
    }

    pub(crate) fn connected(on: bool) {
        current_instance().game_connected.store(on, Ordering::Release);
        if on {
            replay_hint();
        } else {
            begin_hint_stream();
        }
    }

    pub(crate) fn begin_hint_stream() -> u32 {
        let session = current_instance();
        let stream = session.game_hint.lock().unwrap().next();
        send_cmd(WinCmd::GameMouseReset);
        stream
    }

    pub(super) fn reset_display() {
        let session = current_instance();
        session.game_hint.lock().unwrap().clear();
        send_cmd(WinCmd::GameMouseReset);
    }

    pub(crate) fn remote_hint(stream: u32, want: bool) {
        let session = current_instance();
        let changed = session.game_hint.lock().unwrap().update(stream, want);
        if changed && is_connected() {
            send_cmd(WinCmd::RemoteGameMouseHint { stream, want });
        }
    }

    pub(super) fn replay_hint() {
        let session = current_instance();
        let (want, stream) = {
            let hint = session.game_hint.lock().unwrap();
            (hint.want, hint.stream)
        };
        if want && is_connected() {
            send_cmd(WinCmd::RemoteGameMouseHint { stream, want: true });
        }
    }
}

// ---------------------------------------------------------------------------
// Letterbox geometry and pointer mapping
// ---------------------------------------------------------------------------

/// Computes the aspect-preserving letterbox rect `[x, y, w, h]` in physical pixels.
fn letterbox_rect(container: [f32; 4], src: (u32, u32)) -> [f32; 4] {
    let [cx, cy, cw, ch] = container;
    if cw <= 0.0 || ch <= 0.0 || src.0 == 0 || src.1 == 0 {
        return [cx, cy, cw.max(0.0), ch.max(0.0)];
    }
    let sw = src.0 as f32;
    let sh = src.1 as f32;
    let scale = (cw / sw).min(ch / sh);
    let dw = (sw * scale).round().clamp(1.0, cw);
    let dh = (sh * scale).round().clamp(1.0, ch);
    let dx = cx + ((cw - dw) * 0.5).floor();
    let dy = cy + ((ch - dh) * 0.5).floor();
    [dx, dy, dw, dh]
}

/// Maps a physical-pixel cursor position against the physical letterbox rect to `(0..=65535, 0..=65535)`.
fn map_physical_pointer(pos: (f64, f64), video_rect: [f32; 4]) -> Option<(u16, u16)> {
    let [vx, vy, vw, vh] = video_rect;
    if vw <= 0.0 || vh <= 0.0 {
        return None;
    }
    let rx = (pos.0 as f32 - vx) / vw;
    let ry = (pos.1 as f32 - vy) / vh;
    if !(0.0..=1.0).contains(&rx) || !(0.0..=1.0).contains(&ry) {
        return None;
    }
    let x = (rx.clamp(0.0, 1.0) * 65535.0).round() as u16;
    let y = (ry.clamp(0.0, 1.0) * 65535.0).round() as u16;
    Some((x, y))
}

// ---------------------------------------------------------------------------
// Single-pass wgpu + egui-wgpu presenter
// ---------------------------------------------------------------------------

struct VideoGpu {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    sampler_nearest: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    t_y: wgpu::Texture,
    t_u_or_uv: wgpu::Texture,
    t_v: wgpu::Texture,
    t_cursor: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    srgb_target: bool,
    src_size: (u32, u32),
    format: PixelFormat,
    full_range: bool,
    frame_epoch: Option<u64>,
    cursor_gen: u64,
    cursor_size: (u32, u32),
    cursor_disp_size: (u32, u32),
    cursor_hotspot: (i32, i32),
    cursor_visible: bool,
    cursor_hidden: bool,
    cursor_nearest: bool,
}

impl VideoGpu {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("linux video.wgsl"),
            source: wgpu::ShaderSource::Wgsl(VIDEO_WGSL.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("video pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(target_format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let bgl = pipeline.get_bind_group_layout(0);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video linear sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let sampler_nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cursor nearest sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("video uniforms"),
            size: std::mem::size_of::<VideoUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let t_y = make_tex(device, "y", 1, 1, wgpu::TextureFormat::R8Unorm).expect("1x1 y tex");
        let t_u_or_uv =
            make_tex(device, "u_or_uv", 1, 1, wgpu::TextureFormat::R8Unorm).expect("1x1 uv tex");
        let t_v = make_tex(device, "v", 1, 1, wgpu::TextureFormat::R8Unorm).expect("1x1 v tex");
        let t_cursor =
            make_tex(device, "cursor", 1, 1, wgpu::TextureFormat::Rgba8Unorm).expect("1x1 cursor");
        queue.write_texture(
            t_cursor.as_image_copy(),
            &[0u8, 0, 0, 0],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: None },
            t_cursor.size(),
        );
        let bind_group = make_bind_group(
            device,
            &bgl,
            &uniform_buf,
            &sampler,
            &sampler,
            &t_y,
            &t_u_or_uv,
            &t_v,
            &t_cursor,
        );
        Self {
            pipeline,
            bgl,
            sampler,
            sampler_nearest,
            uniform_buf,
            t_y,
            t_u_or_uv,
            t_v,
            t_cursor,
            bind_group,
            srgb_target: target_format.is_srgb(),
            src_size: (1, 1),
            format: PixelFormat::I420,
            full_range: false,
            frame_epoch: None,
            cursor_gen: 0,
            cursor_size: (1, 1),
            cursor_disp_size: (1, 1),
            cursor_hotspot: (0, 0),
            cursor_visible: false,
            cursor_hidden: false,
            cursor_nearest: false,
        }
    }

    fn upload_picture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pic: &Picture, epoch: u64) -> bool {
        let (w, h) = (pic.width, pic.height);
        let max_dim = device.limits().max_texture_dimension_2d;
        if w == 0 || h == 0 || w > max_dim || h > max_dim {
            if w > max_dim || h > max_dim {
                log!("dropping oversized video frame {w}x{h} (max_texture_dimension_2d={max_dim})");
            }
            return false;
        }
        let cw = w.div_ceil(2);
        let ch = h.div_ceil(2);
        let need_realloc = self.frame_epoch.is_none()
            || self.src_size != (w, h)
            || self.format != pic.format;
        if need_realloc {
            let Some(t_y) = make_tex(device, "y", w, h, wgpu::TextureFormat::R8Unorm) else {
                return false;
            };
            let (t_u_or_uv, t_v) = match pic.format {
                PixelFormat::Nv12 => {
                    let Some(uv) = make_tex(device, "uv", cw, ch, wgpu::TextureFormat::Rg8Unorm)
                    else {
                        return false;
                    };
                    let Some(v) = make_tex(device, "v_dummy", 1, 1, wgpu::TextureFormat::R8Unorm)
                    else {
                        return false;
                    };
                    (uv, v)
                }
                PixelFormat::I420 => {
                    let Some(u) = make_tex(device, "u", cw, ch, wgpu::TextureFormat::R8Unorm) else {
                        return false;
                    };
                    let Some(v) = make_tex(device, "v", cw, ch, wgpu::TextureFormat::R8Unorm) else {
                        return false;
                    };
                    (u, v)
                }
            };
            self.t_y = t_y;
            self.t_u_or_uv = t_u_or_uv;
            self.t_v = t_v;
            self.src_size = (w, h);
            self.format = pic.format;
            self.rebuild_bind_group(device);
        }
        self.full_range = pic.full_range;
        self.frame_epoch = Some(epoch);

        let (y_data, y_stride) = pic.plane(0);
        write_plane(queue, &self.t_y, y_data, y_stride);
        let (u_data, u_stride) = pic.plane(1);
        write_plane(queue, &self.t_u_or_uv, u_data, u_stride);
        if pic.format == PixelFormat::I420 {
            let (v_data, v_stride) = pic.plane(2);
            write_plane(queue, &self.t_v, v_data, v_stride);
        }
        true
    }

    fn sync_cursor(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let snapshot = {
            let session = current_instance();
            let g = session.cursors.lock().unwrap();
            g.as_ref().and_then(|c| {
                (c.generation != self.cursor_gen).then(|| (c.generation, c.choice()))
            })
        };
        let Some((generation, choice)) = snapshot else {
            return;
        };
        self.cursor_gen = generation;
        match choice {
            CursorChoice::Hidden => {
                self.cursor_visible = false;
                self.cursor_hidden = true;
            }
            CursorChoice::Arrow => {
                self.cursor_visible = false;
                self.cursor_hidden = false;
            }
            CursorChoice::Image(img) => {
                let ov = cursor_to_rgba(&img);
                let (w, h) = (ov.width, ov.height);
                let mut rebind = false;
                if self.t_cursor.width() != w || self.t_cursor.height() != h {
                    let Some(tex) =
                        make_tex(device, "cursor", w, h, wgpu::TextureFormat::Rgba8Unorm)
                    else {
                        log!("dropping oversized cursor texture {w}x{h}");
                        self.cursor_visible = false;
                        self.cursor_hidden = false;
                        return;
                    };
                    self.t_cursor = tex;
                    rebind = true;
                }
                if self.cursor_nearest != ov.nearest {
                    self.cursor_nearest = ov.nearest;
                    rebind = true;
                }
                if rebind {
                    self.rebuild_bind_group(device);
                }
                queue.write_texture(
                    self.t_cursor.as_image_copy(),
                    &ov.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: None,
                    },
                    self.t_cursor.size(),
                );
                let (disp_w, disp_h) = img.display_size();
                self.cursor_size = (w, h);
                self.cursor_disp_size = (u32::from(disp_w).max(1), u32::from(disp_h).max(1));
                self.cursor_hotspot = (img.hot_x as i32, img.hot_y as i32);
                self.cursor_visible = true;
                self.cursor_hidden = false;
            }
        }
    }

    fn update_uniforms(
        &self,
        queue: &wgpu::Queue,
        dst_rect: [f32; 4],
        local_cursor_pos: Option<(f64, f64)>,
        game_mouse: bool,
    ) {
        let cursor_rect = if !game_mouse && self.cursor_visible {
            let pos = local_cursor_pos.or_else(|| {
                current_instance().host_cursor.lock().unwrap().map(|(hx, hy)| {
                    (
                        dst_rect[0] as f64 + (hx as f64 / 65535.0) * dst_rect[2] as f64,
                        dst_rect[1] as f64 + (hy as f64 / 65535.0) * dst_rect[3] as f64,
                    )
                })
            });
            pos.map(|(cx, cy)| {
                let (current, list) = monitors_list();
                let stream_w = self.src_size.0.max(1) as f32;
                let stream_h = self.src_size.1.max(1) as f32;
                let stream_aspect = stream_w / stream_h;
                let (desktop_w, desktop_h) = list
                    .get(current)
                    .map(|m| (m.width, m.height))
                    .filter(|&(mw, mh)| mw > 0 && mh > 0)
                    .filter(|&(mw, mh)| {
                        let ma = mw as f32 / mh as f32;
                        (ma - stream_aspect).abs() <= stream_aspect * 0.03
                    })
                    .map_or((stream_w, stream_h), |(mw, mh)| (mw as f32, mh as f32));
                let sx = dst_rect[2] / desktop_w;
                let sy = dst_rect[3] / desktop_h;
                let cw = (self.cursor_disp_size.0 as f32 * sx).round().max(4.0);
                let ch = (self.cursor_disp_size.1 as f32 * sy).round().max(4.0);
                let hot_x = (self.cursor_hotspot.0 as f32 * cw / self.cursor_size.0.max(1) as f32).round();
                let hot_y = (self.cursor_hotspot.1 as f32 * ch / self.cursor_size.1.max(1) as f32).round();
                [(cx as f32).round() - hot_x, (cy as f32).round() - hot_y, cw, ch]
            })
        } else {
            None
        };
        let mut uniforms = VideoUniforms::new(
            self.src_size,
            (self.t_y.width(), self.t_y.height()),
            (self.t_u_or_uv.width(), self.t_u_or_uv.height()),
            dst_rect,
            self.format,
            self.full_range,
            cursor_rect,
        );
        if self.srgb_target {
            uniforms.flags |= VIDEO_FLAG_SRGB_TARGET;
        }
        queue.write_buffer(&self.uniform_buf, 0, uniforms.as_bytes());
    }

    fn rebuild_bind_group(&mut self, device: &wgpu::Device) {
        let cursor_sampler = if self.cursor_nearest { &self.sampler_nearest } else { &self.sampler };
        self.bind_group = make_bind_group(
            device,
            &self.bgl,
            &self.uniform_buf,
            &self.sampler,
            cursor_sampler,
            &self.t_y,
            &self.t_u_or_uv,
            &self.t_v,
            &self.t_cursor,
        );
    }
}

fn make_tex(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> Option<wgpu::Texture> {
    let max_dim = device.limits().max_texture_dimension_2d;
    if width == 0 || height == 0 || width > max_dim || height > max_dim {
        return None;
    }
    Some(device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    }))
}

fn write_plane(queue: &wgpu::Queue, tex: &wgpu::Texture, data: &[u8], stride: u32) {
    queue.write_texture(
        tex.as_image_copy(),
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(stride),
            rows_per_image: None,
        },
        tex.size(),
    );
}

#[allow(clippy::too_many_arguments)]
fn make_bind_group(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    cursor_sampler: &wgpu::Sampler,
    t_y: &wgpu::Texture,
    t_u_or_uv: &wgpu::Texture,
    t_v: &wgpu::Texture,
    t_cursor: &wgpu::Texture,
) -> wgpu::BindGroup {
    let vy = t_y.create_view(&Default::default());
    let vu = t_u_or_uv.create_view(&Default::default());
    let vv = t_v.create_view(&Default::default());
    let vc = t_cursor.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("video bind group"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&vy) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&vu) },
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&vv) },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&vc) },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(cursor_sampler),
            },
        ],
    })
}

const WINDOW_CORNER_RADIUS_PT: f32 = 12.0;

const WINDOW_FRAME_WGSL: &str = r#"
struct FrameUniforms {
    rect_info: vec4<f32>,
    target_info: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: FrameUniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    var out: VsOut;
    let xy = p[idx];
    out.pos = vec4<f32>(xy, 0.0, 1.0);
    out.uv = vec2<f32>(xy.x * 0.5 + 0.5, 0.5 - xy.y * 0.5);
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(lo, hi, c > vec3<f32>(0.04045));
}

fn rounded_rect_sdf(pos: vec2<f32>, size: vec2<f32>, radius: f32) -> f32 {
    let half = size * 0.5;
    let r = min(max(radius, 0.0), min(half.x, half.y));
    let q = abs(pos - half) - (half - vec2<f32>(r));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_window_rim(i: VsOut) -> @location(0) vec4<f32> {
    if u.rect_info.w > 0.5 {
        discard;
    }
    let sdf = rounded_rect_sdf(i.pos.xy, u.rect_info.xy, u.rect_info.z);
    let w = max(1.0, u.target_info.w * 0.75);
    if sdf > 0.75 || sdf < -(2.0 * w + 0.75) {
        discard;
    }
    let is_light = u.target_info.z > 0.5;
    let outer_band = smoothstep(-w - 0.5, -w + 0.5, sdf) * smoothstep(0.5, -0.5, sdf);
    let outer_a = outer_band * select(0.55, 0.20, is_light);
    let inner_band = smoothstep(-2.0 * w - 0.5, -2.0 * w + 0.5, sdf) * smoothstep(-w + 0.5, -w - 0.5, sdf);
    let top_fade = mix(1.0, 0.48, smoothstep(0.0, 0.28, i.uv.y));
    let vert_fade = mix(top_fade, 0.26, smoothstep(0.72, 1.0, i.uv.y));
    let inner_a = inner_band * select(0.20, 0.85, is_light) * vert_fade;
    let out_a = clamp(outer_a + inner_a * (1.0 - outer_a), 0.0, 1.0);
    if out_a < 1e-4 {
        discard;
    }
    let straight_rgb = vec3<f32>((inner_a * (1.0 - outer_a)) / out_a);
    var out_rgb = straight_rgb;
    if u.target_info.x > 0.5 {
        out_rgb = srgb_to_linear(out_rgb);
    }
    if u.target_info.y > 0.5 {
        out_rgb = out_rgb * out_a;
    }
    return vec4<f32>(out_rgb, out_a);
}

@fragment
fn fs_corner_mask(i: VsOut) -> @location(0) vec4<f32> {
    if u.rect_info.z <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let sdf = rounded_rect_sdf(i.pos.xy, u.rect_info.xy, u.rect_info.z);
    let mask = smoothstep(0.5, -0.5, sdf);
    return vec4<f32>(0.0, 0.0, 0.0, mask);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct WindowFrameUniforms {
    rect_info: [f32; 4],
    target_info: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<WindowFrameUniforms>() == 32);

impl WindowFrameUniforms {
    fn as_bytes(&self) -> &[u8] {
        // SAFETY: `WindowFrameUniforms` is `#[repr(C)]` of `[f32; 4]` fields with no padding.
        unsafe {
            std::slice::from_raw_parts(
                (self as *const Self).cast::<u8>(),
                std::mem::size_of::<Self>(),
            )
        }
    }
}

struct WindowFrameGpu {
    rim_pipeline: wgpu::RenderPipeline,
    rim_bind_group: wgpu::BindGroup,
    mask_pipeline: wgpu::RenderPipeline,
    mask_bind_group: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    srgb_target: bool,
    premultiplied: bool,
}

impl WindowFrameGpu {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, premultiplied: bool) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("linux viewer window frame"),
            source: wgpu::ShaderSource::Wgsl(WINDOW_FRAME_WGSL.into()),
        });
        let rim_blend = wgpu::BlendState {
            color: if premultiplied {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                }
            } else {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::SrcAlpha,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                }
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let rim_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewer window rim pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_window_rim"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(rim_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let mask_blend = wgpu::BlendState {
            color: if premultiplied {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::SrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                }
            } else {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                }
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::SrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let mask_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewer corner mask pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_corner_mask"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(mask_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewer window frame uniforms"),
            size: std::mem::size_of::<WindowFrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let rim_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer window rim bind group"),
            layout: &rim_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });
        let mask_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer corner mask bind group"),
            layout: &mask_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });
        Self {
            rim_pipeline,
            rim_bind_group,
            mask_pipeline,
            mask_bind_group,
            uniform_buf,
            srgb_target: format.is_srgb(),
            premultiplied,
        }
    }

    fn update(&self, queue: &wgpu::Queue, width: u32, height: u32, corner_radius_px: f32, ppp: f32) {
        let u = WindowFrameUniforms {
            rect_info: [width as f32, height as f32, corner_radius_px, 0.0],
            target_info: [
                if self.srgb_target { 1.0 } else { 0.0 },
                if self.premultiplied { 1.0 } else { 0.0 },
                if theme::viewer_light() { 1.0 } else { 0.0 },
                ppp,
            ],
        };
        queue.write_buffer(&self.uniform_buf, 0, u.as_bytes());
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'static>, width: u32, height: u32) {
        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, width, height);
        pass.set_pipeline(&self.rim_pipeline);
        pass.set_bind_group(0, &self.rim_bind_group, &[]);
        pass.draw(0..3, 0..1);
        pass.set_pipeline(&self.mask_pipeline);
        pass.set_bind_group(0, &self.mask_bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

struct GpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    supported_modes: Vec<wgpu::PresentMode>,
    egui_renderer: egui_wgpu::Renderer,
    video: VideoGpu,
    glass: liquid_glass::LiquidGlass,
    window_frame: WindowFrameGpu,
    transparent: bool,
    device_lost: Arc<AtomicBool>,
}

fn pick_present_mode(modes: &[wgpu::PresentMode], fullscreen: bool) -> wgpu::PresentMode {
    if fullscreen && modes.contains(&wgpu::PresentMode::Mailbox) {
        wgpu::PresentMode::Mailbox
    } else if modes.contains(&wgpu::PresentMode::Fifo) {
        wgpu::PresentMode::Fifo
    } else {
        modes.first().copied().unwrap_or(wgpu::PresentMode::AutoVsync)
    }
}

fn should_recreate_surface(is_lost_variant: bool, device_lost: bool) -> bool {
    is_lost_variant || device_lost
}

impl GpuState {
    fn new(
        display: winit::event_loop::OwnedDisplayHandle,
        window: Arc<Window>,
        fullscreen: bool,
    ) -> Result<Self> {
        let size = window.inner_size();
        let (init, config) = init_wgpu(display, &window, wgpu::PowerPreference::HighPerformance, |init| {
            let mut config = init
                .surface
                .get_default_config(&init.adapter, size.width.max(1), size.height.max(1))
                .ok_or_else(|| anyhow!("surface not supported"))?;
            config.format = init.format;
            config.alpha_mode = if init.caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
                wgpu::CompositeAlphaMode::PreMultiplied
            } else if init.caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PostMultiplied) {
                wgpu::CompositeAlphaMode::PostMultiplied
            } else if init.caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Inherit) {
                wgpu::CompositeAlphaMode::Inherit
            } else {
                init.caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto)
            };
            config.present_mode = pick_present_mode(&init.caps.present_modes, fullscreen);
            config.desired_maximum_frame_latency = 1;
            init.surface.configure(&init.device, &config);
            Ok(config)
        })?;
        let info = init.adapter.get_info();
        let transparent = crate::winit_util::surface_transparent(info.backend, config.alpha_mode);
        let premultiplied = !matches!(config.alpha_mode, wgpu::CompositeAlphaMode::PostMultiplied);
        let device_lost = Arc::new(AtomicBool::new(false));
        let lost_flag = Arc::clone(&device_lost);
        init.device.set_device_lost_callback(move |reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                lost_flag.store(true, Ordering::Release);
                log!("Linux viewer GPU device lost ({reason:?}): {message}");
                send_cmd(WinCmd::Repaint);
            }
        });
        let egui_renderer =
            egui_wgpu::Renderer::new(&init.device, init.format, egui_wgpu::RendererOptions::default());
        let video = VideoGpu::new(&init.device, &init.queue, init.format);
        let glass = liquid_glass::LiquidGlass::new(&init.device, init.format);
        let window_frame = WindowFrameGpu::new(&init.device, init.format, premultiplied);
        log!(
            "Linux viewer GPU: {} ({:?}, fallback={}, present={:?}, alpha={:?}, transparent={})",
            info.name,
            info.backend,
            init.fallback,
            config.present_mode,
            config.alpha_mode,
            transparent
        );
        Ok(Self {
            surface: init.surface,
            device: init.device,
            queue: init.queue,
            config,
            supported_modes: init.caps.present_modes,
            egui_renderer,
            video,
            glass,
            window_frame,
            transparent,
            device_lost,
        })
    }

    fn is_device_lost(&self) -> bool {
        self.device_lost.load(Ordering::Acquire)
    }

    fn reconfigure(&mut self, w: u32, h: u32, fullscreen: bool) {
        let w = w.max(1);
        let h = h.max(1);
        let mode = pick_present_mode(&self.supported_modes, fullscreen);
        if self.config.width == w && self.config.height == h && self.config.present_mode == mode {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.config.present_mode = mode;
        self.surface.configure(&self.device, &self.config);
    }

    /// Single-pass render: video quad (`video.wgsl`) + egui toolbar/capsule in the same render pass.
    /// When `ENABLE_LIQUID_GLASS && !glass_rects.is_empty()`, renders video to a cached offscreen
    /// texture, blits to swapchain, composites the Liquid Glass backdrop, then renders egui.
    #[allow(clippy::too_many_arguments)]
    fn paint_single_pass(
        &mut self,
        window: &Window,
        frame: wgpu::SurfaceTexture,
        video_rect: [f32; 4],
        local_cursor_pos: Option<(f64, f64)>,
        game_mouse: bool,
        fullscreen: bool,
        maximized: bool,
        ppp: f32,
        textures: &egui::TexturesDelta,
        prims: &[egui::epaint::ClippedPrimitive],
        glass_rects: &[toolbar::GlassRect],
    ) {
        for (id, delta) in &textures.set {
            self.egui_renderer.update_texture(&self.device, &self.queue, *id, delta);
        }
        if self.video.frame_epoch.is_some() {
            self.video.update_uniforms(&self.queue, video_rect, local_cursor_pos, game_mouse);
        }
        let corner_radius_px = if !fullscreen && !maximized && self.transparent {
            WINDOW_CORNER_RADIUS_PT * ppp
        } else {
            0.0
        };
        if corner_radius_px > 0.0 {
            self.window_frame.update(
                &self.queue,
                self.config.width,
                self.config.height,
                corner_radius_px,
                ppp,
            );
        }

        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ppp,
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("linux viewer single-pass"),
        });
        let extra =
            self.egui_renderer.update_buffers(&self.device, &self.queue, &mut enc, prims, &screen);

        let clear_color = wgpu::Color { r: 0.03, g: 0.035, b: 0.045, a: 1.0 };
        let use_glass = ENABLE_LIQUID_GLASS && !glass_rects.is_empty();

        if use_glass {
            let rect_count = self.glass.prepare(
                &self.device,
                &self.queue,
                self.config.width,
                self.config.height,
                ppp,
                theme::viewer_light(),
                glass_rects,
            );
            if let Some(backdrop_view) = self.glass.backdrop_view() {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("viewer video offscreen pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: backdrop_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if self.video.frame_epoch.is_some() {
                    pass.set_viewport(
                        0.0,
                        0.0,
                        self.config.width as f32,
                        self.config.height as f32,
                        0.0,
                        1.0,
                    );
                    pass.set_pipeline(&self.video.pipeline);
                    pass.set_bind_group(0, &self.video.bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
            self.glass.blur_horizontal(&mut enc, rect_count);
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewer glass+egui pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            self.glass.render(&mut pass, self.config.width, self.config.height, rect_count);
            self.egui_renderer.render(&mut pass, prims, &screen);
            if corner_radius_px > 0.0 {
                self.window_frame.draw(&mut pass, self.config.width, self.config.height);
            }
        } else {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewer video+egui pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            if self.video.frame_epoch.is_some() {
                pass.set_viewport(
                    0.0,
                    0.0,
                    self.config.width as f32,
                    self.config.height as f32,
                    0.0,
                    1.0,
                );
                pass.set_pipeline(&self.video.pipeline);
                pass.set_bind_group(0, &self.video.bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            self.egui_renderer.render(&mut pass, prims, &screen);
            if corner_radius_px > 0.0 {
                self.window_frame.draw(&mut pass, self.config.width, self.config.height);
            }
        }

        self.queue.submit(extra.into_iter().chain([enc.finish()]));
        window.pre_present_notify();
        frame.present();
        for id in &textures.free {
            self.egui_renderer.free_texture(id);
        }
    }
}

// ---------------------------------------------------------------------------
// winit ApplicationHandler
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum TouchTarget { Chrome, Remote, Ignored }

fn accumulate_wheel(rem: &mut (f64, f64), delta: MouseScrollDelta, scale: f64) -> (i16, i16) {
    let (add_x, add_y) = match delta {
        MouseScrollDelta::LineDelta(x, y) => (-f64::from(x) * 120.0, f64::from(y) * 120.0),
        MouseScrollDelta::PixelDelta(PhysicalPosition { x, y }) => {
            let s = if scale > 0.0 { scale } else { 1.0 };
            (-x / s * 2.5, y / s * 2.5)
        }
    };
    let fx = rem.0 + add_x;
    let fy = rem.1 + add_y;
    let ix = fx.trunc();
    let iy = fy.trunc();
    *rem = (fx - ix, fy - iy);
    (ix as i16, iy as i16)
}

struct ActiveViewer {
    instance: Arc<WindowInstance>,
    window: Arc<Window>,
    ctx: egui::Context,
    egui_state: egui_winit::State,
    gpu: GpuState,
    toolbar: ToolbarUi,
    dropped_files: Vec<PathBuf>,
    file_drop_hovered: bool,
    router: KeyRouter,
    mod_swap: crate::keys::ModSwapLatch,
    modifiers: ModifiersState,
    cursor_phys: Option<(f64, f64)>,
    drag_hover_pos: Option<(f64, f64)>,
    drag_hover_at: Option<Instant>,
    video_rect_phys: [f32; 4],
    fullscreen: bool,
    pinned: bool,
    minimize_requested: bool,
    game_mouse: bool,
    game_auto: game_mouse::AutoState,
    local_cursor_visible: bool,
    chrome_buttons: u8,
    remote_buttons: u8,
    local_keys: std::collections::HashSet<PhysicalKey>,
    touch: Option<(u64, TouchTarget)>,
    rel_rem: (f64, f64),
    wheel_rem: (f64, f64),
    esc_down_at: Option<Instant>,
    next_repaint: Option<Instant>,
    restored_logical_size: Option<(u32, u32)>,
}

struct ViewerApp {
    proxy: EventLoopProxy<ViewerEvent>,
    hosted: bool,
    windows: HashMap<WindowId, ActiveViewer>,
    host_windows: HashMap<crate::tabs::HostWindowId, WindowId>,
    drag_source: Option<crate::tabs::HostWindowId>,
    error: Option<anyhow::Error>,
}

impl ViewerApp {
    fn new(proxy: EventLoopProxy<ViewerEvent>, hosted: bool) -> Self {
        Self { proxy, hosted, windows: HashMap::new(), host_windows: HashMap::new(), drag_source: None, error: None }
    }

    fn init_viewer(&self, el: &ActiveEventLoop, instance: Arc<WindowInstance>, show: bool) -> Result<ActiveViewer> {
        self.init_viewer_with_size(el, instance, show, None)
    }

    fn init_viewer_with_size(
        &self,
        el: &ActiveEventLoop,
        instance: Arc<WindowInstance>,
        show: bool,
        size_override: Option<(u32, u32)>,
    ) -> Result<ActiveViewer> {
        let state = instance.state().ok_or_else(|| anyhow!("viewer state missing"))?;
        let (w, h) = if let Some(size) = size_override {
            size
        } else if self.hosted {
            instance.size
        } else {
            *INITIAL_SIZE.lock().unwrap()
        };
        let title = state.title.lock().unwrap().clone();
        let (w, h) = (w.max(1), h.max(1));
        let start_full = show && instance.fullscreen.load(Ordering::Acquire);
        let attrs = Window::default_attributes()
            .with_title(if title.is_empty() { "Remote Control".to_owned() } else { title })
            .with_inner_size(LogicalSize::new(w as f64, h as f64))
            .with_min_inner_size(LogicalSize::new(480.0, 320.0))
            .with_decorations(false)
            .with_transparent(true)
            .with_theme(Some(winit_theme()))
            .with_fullscreen(start_full.then_some(Fullscreen::Borderless(None)))
            .with_visible(show);
        let window = Arc::new(el.create_window(attrs).context("create Linux viewer window")?);
        window.set_ime_allowed(true);

        let gpu = GpuState::new(el.owned_display_handle(), window.clone(), start_full)?;
        let ctx = egui::Context::default();
        ctx.set_visuals(if theme::viewer_light() { egui::Visuals::light() } else { egui::Visuals::dark() });
        ctx.style_mut_of(egui::Theme::Dark, |s| s.interaction.tooltip_delay = 0.5);
        ctx.style_mut_of(egui::Theme::Light, |s| s.interaction.tooltip_delay = 0.5);

        let proxy = self.proxy.clone();
        let window_id = window.id();
        ctx.set_request_repaint_callback(move |info| {
            let when = (!info.delay.is_zero()).then(|| Instant::now().checked_add(info.delay)).flatten();
            let _ = proxy.send_event(ViewerEvent {
                session: SessionId(0),
                command: WinCmd::WindowRepaint(window_id, when),
            });
        });

        // Load system CJK font synchronously before first paint to avoid tofu flash.
        if let Some(font) = load_cjk_font() {
            let mut defs = egui::FontDefinitions::default();
            defs.font_data.insert("CJK".into(), Arc::new(font));
            for fam in defs.families.values_mut() {
                fam.push("CJK".into());
            }
            ctx.set_fonts(defs);
        }

        let egui_state = egui_winit::State::new(
            ctx.clone(),
            ViewportId::ROOT,
            el,
            Some(window.scale_factor() as f32),
            Some(winit_theme()),
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );

        let toolbar = ToolbarUi::new(matches!(window.window_handle().map(|h| h.as_raw()),
            Ok(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_))));
        Ok(ActiveViewer {
            instance,
            window,
            ctx,
            egui_state,
            gpu,
            toolbar,
            dropped_files: Vec::new(),
            file_drop_hovered: false,
            router: KeyRouter::default(),
            mod_swap: crate::keys::ModSwapLatch::default(),
            modifiers: ModifiersState::empty(),
            cursor_phys: None,
            drag_hover_pos: None,
            drag_hover_at: None,
            video_rect_phys: [0.0; 4],
            fullscreen: start_full,
            pinned: false,
            minimize_requested: false,
            game_mouse: false,
            game_auto: game_mouse::AutoState::default(),
            local_cursor_visible: true,
            chrome_buttons: 0,
            remote_buttons: 0,
            local_keys: std::collections::HashSet::new(),
            touch: None,
            rel_rem: (0.0, 0.0),
            wheel_rem: (0.0, 0.0),
            esc_down_at: None,
            next_repaint: None,
            restored_logical_size: (!start_full).then_some((w, h)),
        })
    }

    fn reveal(&mut self, id: SessionId) {
        self.with_session(id, |viewer| {
            if viewer.window.is_minimized() == Some(true) {
                viewer.window.set_minimized(false);
            }
            viewer.window.focus_window();
        });
    }

    fn clear_drag_hover(&mut self) {
        self.drag_source = None;
        for viewer in self.windows.values_mut() {
            let redraw = viewer.toolbar.drop_hovered() || viewer.drag_hover_pos.is_some();
            viewer.toolbar.set_drop_hovered(false);
            viewer.drag_hover_pos = None;
            viewer.drag_hover_at = None;
            if redraw { viewer.window.request_redraw(); }
        }
    }

    fn update_drag_hover(&mut self, id: WindowId, position: PhysicalPosition<f64>) {
        let Some(current_host) = self.host_windows.iter().find_map(|(host, window)| (*window == id).then_some(*host)) else {
            self.clear_drag_hover();
            return;
        };
        let source = self.drag_source.or_else(|| {
            let viewer = self.windows.get(&id)?;
            (viewer.toolbar.is_tab_dragging() && x11_window_id(&viewer.window).is_some()).then_some(current_host)
        });
        let Some(source) = source else {
            self.clear_drag_hover();
            return;
        };
        let Some(&source_window) = self.host_windows.get(&source) else {
            self.clear_drag_hover();
            return;
        };
        let Some(source_viewer) = self.windows.get(&source_window) else {
            self.clear_drag_hover();
            return;
        };
        if !source_viewer.toolbar.is_tab_dragging() || x11_window_id(&source_viewer.window).is_none() {
            self.clear_drag_hover();
            return;
        }
        self.drag_source = Some(source);
        let now = Instant::now();
        let Some(current_viewer) = self.windows.get(&id) else { self.clear_drag_hover(); return };
        let Some(origin) = current_viewer.window.inner_position().ok() else { self.clear_drag_hover(); return };
        let x = origin.x as f64 + position.x;
        let y = origin.y as f64 + position.y;
        if let (Some(previous), Some(at)) = (source_viewer.drag_hover_pos, source_viewer.drag_hover_at) {
            let distance = (x - previous.0).hypot(y - previous.1);
            if now.saturating_duration_since(at) < DRAG_HOVER_INTERVAL && distance < DRAG_HOVER_THRESHOLD {
                return;
            }
        }
        if let Some(source_viewer) = self.windows.get_mut(&source_window) {
            source_viewer.drag_hover_pos = Some((x, y));
            source_viewer.drag_hover_at = Some(now);
        }
        let target = self.host_windows.iter().find_map(|(&host, window)| {
            if host == source { return None; }
            let viewer = self.windows.get(window)?;
            if viewer.window.is_minimized() == Some(true) { return None; }
            let drop_zone = viewer.toolbar.tab_drop_zone()?;
            let origin = viewer.window.inner_position().ok()?;
            let ppp = viewer.ctx.pixels_per_point().max(1.0);
            let approx = Pos2::new(
                ((x - origin.x as f64) / ppp as f64) as f32,
                ((y - origin.y as f64) / ppp as f64) as f32,
            );
            if !drop_zone.contains(approx) { return None; }
            let xid = x11_window_id(&viewer.window)?;
            let local = x11_client_drop(xid, x, y, ppp)?;
            drop_zone.contains(local).then_some(host)
        });
        for (&host, &window) in &self.host_windows {
            if let Some(viewer) = self.windows.get_mut(&window) {
                let hovered = Some(host) == target;
                if viewer.toolbar.drop_hovered() != hovered {
                    viewer.toolbar.set_drop_hovered(hovered);
                    viewer.window.request_redraw();
                }
            }
        }
    }

    // X11 exposes client origins. On Wayland the tab menu supplies the destination.
    fn drop_target(&self, source: HostWindowId, pos: Pos2) -> Option<HostWindowId> {
        let from = self.windows.get(self.host_windows.get(&source)?)?;
        let origin = from.window.inner_position().ok()?;
        let x = origin.x as f64 + f64::from(pos.x * from.ctx.pixels_per_point());
        let y = origin.y as f64 + f64::from(pos.y * from.ctx.pixels_per_point());
        let x11 = x11_window_id(&from.window).is_some();
        self.host_windows.iter().find_map(|(&host, id)| {
            let viewer = self.windows.get(id)?;
            if host == source || viewer.window.is_minimized() == Some(true) { return None; }
            if x11 {
                let xid = x11_window_id(&viewer.window)?;
                x11_client_drop(xid, x, y, viewer.ctx.pixels_per_point())?;
            }
            let origin = viewer.window.inner_position().ok()?;
            let scale = f64::from(viewer.ctx.pixels_per_point());
            let local = Pos2::new(((x - origin.x as f64) / scale) as f32, ((y - origin.y as f64) / scale) as f32);
            viewer.toolbar.tab_drop_zone()?.contains(local).then_some(host)
        })
    }

    fn dock_child(&mut self, el: &ActiveEventLoop, id: SessionId, owner: DockOwner,
        dock: PendingDock, point: Option<(f64, f64)>) {
        let Some(session) = owner.0.upgrade() else { return };
        let host = if self.hosted {
            let Some(host) = WORKSPACE.with_borrow(|ws| {
                ws.window_for(id).filter(|_| ws.session(id).is_some_and(|s| Arc::ptr_eq(s, &session)))
            }) else { return };
            host
        } else {
            if !Arc::ptr_eq(&session, &PRIMARY) { return; }
            HostWindowId(0)
        };
        let Some(viewer) = self.host_windows.get(&host).and_then(|wid| self.windows.get(wid)) else { return };
        if viewer.toolbar.has_popup() || point.is_some_and(|(x, y)| {
            !x11_drop_local(&viewer.window, x, y, viewer.ctx.pixels_per_point())
                .is_some_and(|pos| viewer.dock_hit(id, pos))
        }) { return; }
        let _bound = bind_instance(session.clone());
        let target = |state: &DockState| {
            if !state.roster_fresh || dock.at.elapsed() >= DOCK_TTL || *session.closing.borrow() || !crate::view::can_detach_display() { return None; }
            let pipe = dock.live_pipe(&session)?;
            let (current, list) = monitors_list();
            let row = dock_row(&dock.display, current, &list)?;
            Some((pipe, row, current, list))
        };
        if target(&session.dock.lock().unwrap()).is_none() { return; }
        if self.hosted { self.handle_tab_action(el, toolbar::TabAction::Select(id)); } else { self.reveal(id); }
        let mut state = session.dock.lock().unwrap();
        let Some((pipe, row, current, list)) = target(&state) else { return };
        if row == current && !crate::quality::displays::has_pending_monitor_switch() {
            state.pending.take();
            pipe.request_dock_close(dock.ticket);
        } else if request_listed_monitor(row, current, &list) {
            state.pending = Some(dock);
        }
    }

    fn handle_tab_action(&mut self, el: &ActiveEventLoop, action: toolbar::TabAction) {
        use toolbar::TabAction;
        let mut show = None;
        match action {
            TabAction::Detach(id, pos) => {
                let Some(source) = session_host(id) else { return };
                if let Some(target) = pos.and_then(|point| self.drop_target(source, point)) {
                    apply_tab_action(TabAction::Merge(id, target));
                } else {
                    let instance = WORKSPACE.with_borrow(|workspace| {
                        if workspace.group(source)?.tabs().len() < 2 { return None; }
                        workspace.session(id).cloned()
                    });
                    let Some(instance) = instance else { return };
                    let (inherited_size, x11_drop_pos) = self.host_windows
                        .get(&source)
                        .and_then(|wid| self.windows.get(wid))
                        .map(|from| {
                            let size = from.restored_logical_size;
                            let drop_pos = pos.and_then(|point| {
                                x11_window_id(&from.window)?;
                                let origin = from.window.inner_position().ok()?;
                                let ppp = from.ctx.pixels_per_point();
                                let x = origin.x + ((point.x - 80.0) * ppp).round() as i32;
                                let y = origin.y + ((point.y - 16.0) * ppp).round() as i32;
                                Some(PhysicalPosition::new(x, y))
                            });
                            (size, drop_pos)
                        })
                        .unwrap_or((None, None));
                    // Allocate the new presenter first. On failure the old window
                    // continues serving the connection with its original selection.
                    let viewer = with_instance(instance.clone(), || {
                        self.init_viewer_with_size(el, instance, false, inherited_size)
                    });
                    let viewer = match viewer {
                        Ok(viewer) => viewer,
                        Err(error) => {
                            log!("detach Linux viewer window: {error:#}");
                            return;
                        }
                    };
                    apply_tab_action(action);
                    let host = session_host(id).unwrap();
                    let window_id = viewer.window.id();
                    self.host_windows.insert(host, window_id);
                    if let Some(outer_pos) = x11_drop_pos {
                        viewer.window.set_outer_position(outer_pos);
                    }
                    viewer.window.set_visible(true);
                    self.windows.insert(window_id, viewer);
                }
                show = Some(id);
            }
            TabAction::Select(id) | TabAction::Merge(id, _) => {
                apply_tab_action(action);
                show = Some(id);
            }
            TabAction::Close(_) | TabAction::Reorder(_, _) => apply_tab_action(action),
        }
        self.sync_windows(el);
        if let Some(id) = show { self.reveal(id); }
    }

    fn sync_windows(&mut self, el: &ActiveEventLoop) {
        let wanted: HashMap<_, _> = if self.hosted {
            visible_sessions().into_iter().collect()
        } else {
            HashMap::from([(HostWindowId(0), PRIMARY.clone())])
        };
        // Release input before activating a moved session in its destination.
        // A retired OS window may still have a live session in another group.
        self.host_windows.retain(|host, id| {
            let viewer = self.windows.get_mut(id).unwrap();
            if wanted.get(host).is_some_and(|next| Arc::ptr_eq(&viewer.instance, next)) {
                return true;
            }
            with_instance(viewer.instance.clone(), || {
                viewer.lose_focus();
                viewer.toolbar.reset_session();
                viewer.instance.picture_ready.store(false, Ordering::Release);
                viewer.instance.fullscreen.store(false, Ordering::Release);
            });
            if wanted.contains_key(host) { return true; }
            viewer.window.set_visible(false);
            self.windows.remove(id);
            false
        });

        for (host, instance) in wanted {
            let id = match self.host_windows.get(&host) {
                Some(&id) => id,
                None => {
                    let viewer = with_instance(instance.clone(), || self.init_viewer(el, instance.clone(), true));
                    match viewer {
                        Ok(viewer) => {
                            let id = viewer.window.id();
                            self.host_windows.insert(host, id);
                            self.windows.insert(id, viewer);
                            id
                        }
                        Err(error) => {
                            log!("create Linux viewer window: {error:#}");
                            instance.ready(Err(error.to_string()));
                            if self.hosted {
                                close_host(host);
                            } else {
                                self.error = Some(error);
                                el.exit();
                            }
                            continue;
                        }
                    }
                }
            };
            let viewer = self.windows.get_mut(&id).unwrap();
            if !Arc::ptr_eq(&viewer.instance, &instance) {
                with_instance(instance.clone(), || viewer.switch_to(instance.clone()));
            }
            viewer.window.request_redraw();
            instance.ready(Ok(()));
        }
    }

    fn with_session(&mut self, session: SessionId, f: impl FnOnce(&mut ActiveViewer)) {
        if let Some(viewer) = self.windows.values_mut().find(|viewer| {
            viewer.instance.session_id.load(Ordering::Acquire) == session.0
        }) {
            with_instance(viewer.instance.clone(), || f(viewer));
        }
    }
}

impl ActiveViewer {
    fn switch_to(&mut self, instance: Arc<WindowInstance>) {
        // A presenter can switch tabs between DroppedFile and about_to_wait.
        self.dropped_files.clear();
        self.file_drop_hovered = false;
        self.instance = instance;
        self.instance.fullscreen.store(self.fullscreen, Ordering::Release);
        self.window.set_title(&name());
        self.gpu.video.frame_epoch = None;
        self.gpu.video.cursor_gen = u64::MAX;
        self.gpu.video.cursor_visible = false;
        self.gpu.video.cursor_hidden = false;
        self.video_rect_phys = [0.0; 4];
        self.router = KeyRouter::default();
        self.game_auto = game_mouse::AutoState::default();
        self.modifiers = ModifiersState::empty();
        self.local_keys.clear();
        self.chrome_buttons = 0;
        self.esc_down_at = None;
        self.rel_rem = (0.0, 0.0);
        egui::Popup::close_all(&self.ctx);
        let focused = self.window.has_focus();
        focus_session(&self.instance, focused);
        frame_slot().set_minimized(self.window.is_minimized().unwrap_or(false));
        self.sync_os_cursor();
        if focused {
            self.sync_lock_keys();
            crate::clipboard::sync_on_focus();
        }
        game_mouse::replay_hint();
    }

    fn schedule_repaint(&mut self, when: Instant) {
        self.next_repaint = Some(self.next_repaint.map_or(when, |old| old.min(when)));
    }

    fn is_focused(&self) -> bool {
        state_for_current().is_some_and(|s| s.focused.load(Ordering::Acquire))
    }

    fn pointer_over_video(&self) -> bool {
        !self.pointer_in_chrome()
            && !self.toolbar.has_popup()
            && self
                .cursor_phys
                .is_some_and(|p| map_physical_pointer(p, self.video_rect_phys).is_some())
    }

    fn sync_os_cursor(&mut self) {
        let hide = self.game_mouse
            || (self.is_focused()
                && captured()
                && self.pointer_over_video()
                && (self.gpu.video.cursor_visible || self.gpu.video.cursor_hidden));
        let want_visible = !hide;
        if self.local_cursor_visible != want_visible {
            self.local_cursor_visible = want_visible;
            self.window.set_cursor_visible(want_visible);
        }
    }

    fn minimize(&mut self) {
        self.minimize_requested = true;
        frame_slot().set_minimized(true);
        self.toolbar.dismiss(Instant::now(), self.fullscreen);
        self.window.set_minimized(true);
    }

    fn set_fullscreen(&mut self, on: bool) {
        if self.fullscreen == on {
            return;
        }
        self.fullscreen = on;
        current_instance().fullscreen.store(on, Ordering::Release);
        if self.pinned && on {
            self.window.set_window_level(WindowLevel::Normal);
        }
        self.window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
        if self.pinned && !on {
            self.window.set_window_level(WindowLevel::AlwaysOnTop);
        }
        let sz = self.window.inner_size();
        self.gpu.reconfigure(sz.width, sz.height, on);
        self.window.request_redraw();
    }

    fn start_game_mouse(&mut self, manual: bool) -> bool {
        if manual {
            current_instance().game_hint.lock().unwrap().suppressed = false;
        }
        if self.game_mouse {
            if manual {
                self.game_auto.on_manual_start(true);
            }
            return true;
        }
        if !game_mouse::is_connected()
            || !captured()
            || !self.is_focused()
            || no_display()
            || self.gpu.video.frame_epoch.is_none()
            || self.toolbar.has_popup()
        {
            return false;
        }
        if !manual && !self.pointer_over_video() {
            return false;
        }
        if let Err(e) = grab_relative(&self.window) {
            log!("Linux game mouse grab failed: {e}");
            return false;
        }
        self.game_mouse = true;
        self.rel_rem = (0.0, 0.0);
        self.esc_down_at = None;
        self.game_auto.captured(manual);
        game_mouse::set_active_flag(true);
        set_host_cursor(None);
        self.sync_os_cursor();
        self.window.request_redraw();
        true
    }

    fn stop_game_mouse(&mut self) {
        self.game_auto.on_stop();
        if !self.game_mouse {
            return;
        }
        let _ = self.window.set_cursor_grab(CursorGrabMode::None);
        self.game_mouse = false;
        self.rel_rem = (0.0, 0.0);
        self.esc_down_at = None;
        game_mouse::set_active_flag(false);
        self.sync_os_cursor();
        self.window.request_redraw();
    }

    fn manual_release_game_mouse(&mut self, release_input: bool) {
        self.game_auto.release_with_hint(&mut current_instance().game_hint.lock().unwrap(), release_input, self.game_mouse);
        self.stop_game_mouse();
    }

    fn on_remote_game_mouse_hint(&mut self, stream: u32, want: bool) {
        let Some(suppressed) = current_instance().game_hint.lock().unwrap().current(stream, want) else { return };
        self.game_auto.auto_suppressed = suppressed;
        match self.game_auto.on_remote(want, self.game_mouse) {
            game_mouse::AutoAction::StartAuto => {
                self.start_game_mouse(false);
            }
            game_mouse::AutoAction::Stop => {
                self.stop_game_mouse();
            }
            game_mouse::AutoAction::None => {}
        }
    }

    fn sync_auto_game_mouse(&mut self) {
        if self.game_auto.should_sync_auto(self.game_mouse) && current_instance().game_hint.lock().unwrap().allows_capture() {
            self.start_game_mouse(false);
        }
    }

    fn lose_focus(&mut self) {
        self.modifiers = ModifiersState::empty();
        self.chrome_buttons = 0;
        self.remote_buttons = 0;
        self.local_keys.clear();
        self.touch = None;
        self.wheel_rem = (0.0, 0.0);
        self.esc_down_at = None;
        self.stop_game_mouse();
        for scan in self.router.drain_remote() {
            let scan = self.mod_swap.map(scan, false, false);
            send_input(Msg::Key { scan, down: false });
        }
        self.router.clear();
        self.router.reset_shortcuts();
        self.mod_swap.clear();
        send_input(Msg::ReleaseAll);
    }

    fn release_input(&mut self) {
        self.manual_release_game_mouse(true);
        for scan in self.router.drain_remote() {
            let scan = self.mod_swap.map(scan, false, false);
            send_input(Msg::Key { scan, down: false });
        }
        self.mod_swap.clear();
        self.wheel_rem = (0.0, 0.0);
        self.remote_buttons = 0;
        self.touch = None;
        send_input(Msg::ReleaseAll);
        current_instance().captured.store(false, Ordering::Release);
        self.sync_os_cursor();
        self.window.request_redraw();
    }

    fn resume_input(&mut self) {
        if input() {
            let session = current_instance();
            session.captured.store(true, Ordering::Release);
            self.sync_os_cursor();
            if self.game_auto.take_rearm() {
                session.game_hint.lock().unwrap().suppressed = false;
                self.start_game_mouse(false);
            } else {
                self.sync_auto_game_mouse();
            }
            self.sync_lock_keys();
            self.window.request_redraw();
        }
    }

    fn sync_lock_keys(&self) {
        if !captured() || !self.is_focused() || self.toolbar.has_popup() {
            return;
        }
        let host_supported = crate::view::local().lock_keys_supported.load(Ordering::Acquire);
        if host_supported == 0 {
            return;
        }
        if let Some((valid, mask)) = crate::x11::viewer_lock_keys() {
            let valid = valid & host_supported;
            if valid != 0 {
                send_input(Msg::LockKeys { valid, mask: mask & valid });
            }
        }
    }

    fn compute_video_rect(&self) -> [f32; 4] {
        let size = self.window.inner_size();
        let scale = self.window.scale_factor() as f32;
        let caption_phys = (self.toolbar.caption_height(self.fullscreen) * scale).round();
        let container = [
            0.0,
            caption_phys,
            size.width as f32,
            (size.height as f32 - caption_phys).max(0.0),
        ];
        let src = if self.gpu.video.frame_epoch.is_some() {
            self.gpu.video.src_size
        } else {
            stream_size()
        };
        letterbox_rect(container, src)
    }

    fn draw(&mut self, el: &ActiveEventLoop, frame: wgpu::SurfaceTexture, suboptimal: bool) {
        let waiting_for_picture = self.gpu.video.frame_epoch.is_none();
        let uploaded_ack = frame_slot().take_latest().and_then(|vf| {
            self.gpu.video.upload_picture(&self.gpu.device, &self.gpu.queue, &vf.pic, vf.epoch)
                .then_some((vf.frame, vf.complete_at, vf.host_us))
        });
        self.gpu.video.sync_cursor(&self.gpu.device, &self.gpu.queue);
        self.video_rect_phys = self.compute_video_rect();

        let mut raw = self.egui_state.take_egui_input(&self.window);
        let mut vp_info = egui::ViewportInfo::default();
        egui_winit::update_viewport_info(&mut vp_info, &self.ctx, &self.window, false);
        raw.viewports.insert(ViewportId::ROOT, vp_info);

        let mut tb_out = toolbar::ToolbarOutput::default();
        let mut out = self.ctx.run_ui(raw, |ui| {
            tb_out = self.toolbar.show(ui, &self.window, self.fullscreen, self.pinned, self.file_drop_hovered);
        });
        if self.toolbar.has_popup() && self.game_mouse {
            self.stop_game_mouse();
        }
        self.sync_os_cursor();
        if !self.local_cursor_visible {
            out.platform_output.cursor_icon = egui::CursorIcon::None;
            out.platform_output.cursor_image = None;
        } else if !self.fullscreen
            && !self.window.is_maximized()
            && !self.game_mouse
            && let Some(pos) = self.cursor_phys
            && let Some(dir) = {
                let sz = self.window.inner_size();
                resize_edge(pos, (sz.width, sz.height), self.window.scale_factor(), self.caption_buttons_px())
            }
        {
            out.platform_output.cursor_icon = resize_cursor(dir);
            out.platform_output.cursor_image = None;
        }
        self.egui_state
            .handle_platform_output_with_event_loop(&self.window, el, out.platform_output);
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);

        let local_cursor_pos = if !self.game_mouse
            && self.is_focused()
            && captured()
            && self.pointer_over_video()
        {
            self.cursor_phys
        } else {
            None
        };

        with_present_epoch(|epoch| {
            if epoch & 1 != 0 || self.gpu.video.frame_epoch != Some(epoch) {
                self.gpu.video.frame_epoch = None;
            }
            self.gpu.paint_single_pass(
                &self.window,
                frame,
                self.video_rect_phys,
                local_cursor_pos,
                self.game_mouse,
                self.fullscreen,
                self.window.is_maximized(),
                out.pixels_per_point,
                &out.textures_delta,
                &prims,
                self.toolbar.glass_rects(),
            );
            if self.gpu.video.frame_epoch.is_some()
                && let Some((frame, complete_at, host_us)) = uploaded_ack
            {
                frame_slot().ack_presented(PresentAck {
                    frame,
                    complete_at,
                    host_us,
                    presented_at: Instant::now(),
                    gap_reset: frame_slot().take_gap_reset(),
                });
            }
        });
        let ready = self.gpu.video.frame_epoch.is_some();
        self.instance.picture_ready.store(ready, Ordering::Release);
        if waiting_for_picture && ready {
            self.sync_lock_keys();
            self.sync_auto_game_mouse();
        }
        if suboptimal {
            self.gpu.surface.configure(&self.gpu.device, &self.gpu.config);
        }

        if tb_out.start_drag {
            self.chrome_buttons = 0;
            crate::winit_util::release_stale_primary_pointer(&mut self.egui_state);
            self.window.request_redraw();
        }
        if tb_out.minimize {
            self.minimize();
        }
        match tb_out.dock {
            Some(toolbar::DockGesture::Return) => propose_dock(None),
            Some(toolbar::DockGesture::Drop(pos)) => {
                if let Ok(origin) = self.window.inner_position() {
                    let scale = self.ctx.pixels_per_point();
                    propose_dock(Some((f64::from(origin.x) + f64::from(pos.x * scale),
                        f64::from(origin.y) + f64::from(pos.y * scale))));
                }
            }
            None => {}
        }
        if tb_out.toggle_pin {
            self.pinned = !self.pinned;
            self.window.set_window_level(if self.pinned { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal });
            self.window.request_redraw();
        }
        if tb_out.toggle_fullscreen {
            self.set_fullscreen(!self.fullscreen);
        }
        if tb_out.toggle_game_mouse {
            if self.game_mouse {
                self.manual_release_game_mouse(false);
            } else {
                self.start_game_mouse(true);
            }
        }
        if tb_out.release_input {
            if captured() {
                self.release_input();
            } else {
                self.resume_input();
            }
        }
        if tb_out.close_window {
            close_current_host();
        }
    }

    fn pointer_logical(&self) -> Option<Pos2> {
        let (px, py) = self.cursor_phys?;
        let s = self.window.scale_factor();
        Some(Pos2::new((px / s) as f32, (py / s) as f32))
    }

    fn pointer_in_chrome(&self) -> bool {
        self.cursor_phys.is_some_and(|p| self.chrome_at(p))
    }

    fn dock_hit(&self, owner: SessionId, pos: Pos2) -> bool {
        if self.fullscreen || !self.toolbar.accepts_dock(owner, pos) { return false; }
        let size = self.window.inner_size();
        let scale = f64::from(self.ctx.pixels_per_point());
        self.window.is_maximized() || resize_edge((f64::from(pos.x) * scale, f64::from(pos.y) * scale),
            (size.width, size.height), self.window.scale_factor(), self.caption_buttons_px()).is_none()
    }

    fn caption_buttons_px(&self) -> (f64, f64) {
        let ppp = f64::from(self.ctx.pixels_per_point());
        (f64::from(toolbar::CAP_BTN_W) * 3.0 * ppp, f64::from(toolbar::CAPTION_H) * ppp)
    }

    fn chrome_at(&self, pos: (f64, f64)) -> bool {
        let s = f64::from(self.ctx.pixels_per_point());
        let lp = Pos2::new((pos.0 / s) as f32, (pos.1 / s) as f32);
        let screen_w = self.window.inner_size().width as f32 / s as f32;
        self.toolbar.pointer_over_chrome(lp, self.fullscreen, screen_w)
    }

    fn canvas_point(&self, pos: (f64, f64)) -> Option<(u16, u16)> {
        if self.chrome_at(pos) { None } else { map_physical_pointer(pos, self.video_rect_phys) }
    }

    fn canvas_button(&mut self, button: MouseButton, down: bool, pos: Option<(f64, f64)>) -> bool {
        if down {
            let (closed_popup, collapsed_pill) = self.toolbar.dismiss(Instant::now(), self.fullscreen);
            if closed_popup || collapsed_pill { self.window.request_redraw(); }
            if closed_popup {
                self.sync_lock_keys();
                return false;
            }
            if input() && !captured() {
                self.resume_input();
                return false;
            }
        }
        let bit = mouse_button_bit(button);
        let Some(btn) = map_mouse_button(button) else { return false };
        if !captured() || (!down && self.remote_buttons & bit == 0) { return false; }
        if !self.game_mouse {
            if let Some((x, y)) = pos.and_then(|p| self.canvas_point(p)) {
                send_input(Msg::MouseMove { x, y });
            } else if down {
                return false;
            }
        }
        if down { self.remote_buttons |= bit; } else { self.remote_buttons &= !bit; }
        send_input(Msg::MouseButton { button: btn, down });
        true
    }

    fn touch_resize(&self, pos: (f64, f64)) -> bool {
        let sz = self.window.inner_size();
        if !self.fullscreen && !self.window.is_maximized() && !self.game_mouse
            && let Some(dir) = crate::winit_util::touch_resize_edge(
                pos, (sz.width, sz.height), self.window.scale_factor(), self.caption_buttons_px(),
            )
        {
            let _ = self.window.drag_resize_window(dir);
            return true;
        }
        false
    }

    // A native wl_touch sequence has no accompanying mouse click. Route its primary
    // contact by where it began; crossing chrome must never steal its button-up.
    fn wayland_touch_for_chrome(&mut self, touch: &Touch) -> bool {
        let pos = (touch.location.x, touch.location.y);
        if touch.phase == TouchPhase::Started {
            if self.touch.is_some() { return false; }
            let target = if self.chrome_at(pos) {
                TouchTarget::Chrome
            } else if self.touch_resize(pos) {
                TouchTarget::Ignored
            } else if !self.game_mouse && self.chrome_buttons == 0
                && self.remote_buttons & mouse_button_bit(MouseButton::Left) == 0
                && self.canvas_button(MouseButton::Left, true, Some(pos))
            {
                TouchTarget::Remote
            } else {
                TouchTarget::Ignored
            };
            self.touch = Some((touch.id, target));
            return target == TouchTarget::Chrome;
        }
        let Some((id, target)) = self.touch else { return false };
        if id != touch.id { return false; }
        let finished = matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled);
        if finished { self.touch = None; }
        if target == TouchTarget::Remote {
            if finished {
                let last = (touch.phase == TouchPhase::Ended).then_some(pos);
                self.canvas_button(MouseButton::Left, false, last);
            } else if captured() && !self.game_mouse && let Some((x, y)) = self.canvas_point(pos) {
                send_input(Msg::MouseMove { x, y });
            }
        }
        target == TouchTarget::Chrome
    }

    fn handle_key(&mut self, event: &winit::event::KeyEvent) {
        let down = event.state == ElementState::Pressed;

        if down
            && !event.repeat
            && event.physical_key == PhysicalKey::Code(KeyCode::Escape)
            && self.toolbar.has_popup()
        {
            self.local_keys.insert(event.physical_key);
            self.toolbar.dismiss(Instant::now(), self.fullscreen);
            egui::Popup::close_all(&self.ctx);
            self.window.request_redraw();
            self.sync_lock_keys();
            return;
        }

        // Hold Esc >= 1s leaves game mouse even if shortcuts or OS key-repeat are disabled.
        if event.physical_key == PhysicalKey::Code(KeyCode::Escape) {
            if self.game_mouse {
                if down {
                    let start = *self.esc_down_at.get_or_insert_with(Instant::now);
                    let deadline = start + Duration::from_millis(ESC_HOLD_MS);
                    if Instant::now() >= deadline {
                        self.manual_release_game_mouse(false);
                    } else {
                        self.schedule_repaint(deadline);
                    }
                } else {
                    self.esc_down_at = None;
                }
            } else {
                self.esc_down_at = None;
            }
        }

        let Some(scancode) = event.physical_key.to_scancode() else {
            return;
        };
        let Some(scan) = linux_keys::set1(scancode) else {
            return;
        };
        let vk = match event.physical_key {
            PhysicalKey::Code(code) => u32::from(keycode_to_vk(code).unwrap_or(0)),
            PhysicalKey::Unidentified(_) => 0,
        };
        let mods = Mods {
            ctrl: self.modifiers.control_key(),
            alt: self.modifiers.alt_key(),
            shift: self.modifiers.shift_key(),
            win: self.modifiers.super_key(),
        };
        let mut prefs = *HOTKEYS.lock().unwrap();
        if current_instance().passthrough_paused.load(Ordering::Relaxed) {
            prefs.local_passthrough = crate::hotkeys::LocalPassthrough::EMPTY;
        }
        let route = self.router.route(vk, scan, down, mods, prefs);
        let release_mods = self.router.take_passthrough_release();
        if !release_mods.is_empty() && captured() {
            let q = crate::quality::current();
            let swap = q.show_swap_ctrl_cmd() && !q.effective_swap_ctrl_cmd();
            for mod_scan in release_mods {
                let scan = self.mod_swap.map(mod_scan, false, swap);
                send_input(Msg::Key { scan, down: false });
            }
        }
        match route {
            Route::Shortcut(action) => match action {
                Action::Quit => disconnect(),
                Action::Fullscreen => self.set_fullscreen(!self.fullscreen),
                Action::Release => {
                    if captured() {
                        self.release_input();
                    } else {
                        self.resume_input();
                    }
                }
                Action::Sas => {
                    self.mod_swap.clear();
                    send_sas();
                }
                Action::GameMouse => {
                    if self.game_mouse {
                        self.manual_release_game_mouse(false);
                    } else {
                        self.start_game_mouse(true);
                    }
                }
                Action::Boss => {
                    self.release_input();
                    self.minimize();
                }
                Action::PrevTab | Action::NextTab => {
                    let tabs = session_tabs();
                    let current = SessionId(current_instance().session_id.load(Ordering::Acquire));
                    let Some(index) = tabs.iter().position(|tab| tab.id == current) else { return };
                    let Some(next) = adjacent_tab_index(index, tabs.len(), action == Action::PrevTab) else { return };
                    self.lose_focus();
                    self.sync_os_cursor();
                    tab_action(toolbar::TabAction::Select(tabs[next].id));
                }
            },
            Route::Monitor(m) => pick_monitor(m),
            Route::Remote { scan, down } => {
                if captured() {
                    let q = crate::quality::current();
                    let swap = q.show_swap_ctrl_cmd() && !q.effective_swap_ctrl_cmd();
                    let scan = self.mod_swap.map(scan, down, swap);
                    send_input(Msg::Key { scan, down });
                }
            }
            Route::Local | Route::Drop => {}
        }
    }
}

impl ApplicationHandler<ViewerEvent> for ViewerApp {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.sync_windows(el);
        if !self.hosted { game_mouse::replay_hint(); }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: ViewerEvent) {
        let ViewerEvent { session, command } = event;
        match command {
            WinCmd::Open(open) => {
                let instance = open_on_ui(open);
                self.sync_windows(el);
                self.reveal(SessionId(instance.session_id.load(Ordering::Acquire)));
            }
            WinCmd::Exit => el.exit(),
            WinCmd::WindowRepaint(id, when) => {
                if let Some(viewer) = self.windows.get_mut(&id) {
                    if let Some(when) = when {
                        viewer.schedule_repaint(when);
                    } else {
                        viewer.window.request_redraw();
                    }
                }
            }
            WinCmd::Frame | WinCmd::Repaint => {
                if session.0 == 0 {
                    for viewer in self.windows.values() { viewer.window.request_redraw(); }
                } else {
                    self.with_session(session, |viewer| viewer.window.request_redraw());
                }
            }
            WinCmd::RefreshChrome => {
                let host = session_host(session);
                for (host_id, window_id) in &self.host_windows {
                    if session.0 != 0 && host != Some(*host_id) { continue; }
                    let viewer = &self.windows[window_id];
                    viewer.ctx.set_visuals(if theme::viewer_light() {
                        egui::Visuals::light()
                    } else {
                        egui::Visuals::dark()
                    });
                    viewer.window.set_theme(Some(winit_theme()));
                    viewer.window.request_redraw();
                }
            }
            WinCmd::ToggleFullscreen => {
                self.with_session(session, |viewer| viewer.set_fullscreen(!viewer.fullscreen));
            }
            WinCmd::ToggleGameMouse => {
                self.with_session(session, |viewer| {
                    if viewer.game_mouse {
                        viewer.manual_release_game_mouse(false);
                    } else {
                        viewer.start_game_mouse(true);
                    }
                });
            }
            WinCmd::SetGameMouse(enabled) => {
                self.with_session(session, |viewer| {
                    if enabled {
                        viewer.start_game_mouse(true);
                    } else {
                        viewer.manual_release_game_mouse(false);
                    }
                });
            }
            WinCmd::RemoteGameMouseHint { stream, want } => {
                self.with_session(session, |viewer| viewer.on_remote_game_mouse_hint(stream, want));
            }
            WinCmd::GameMouseReset => {
                self.with_session(session, |viewer| {
                    viewer.game_auto.on_reset();
                    viewer.stop_game_mouse();
                });
            }
            WinCmd::SyncLockKeys => {
                self.with_session(session, |viewer| viewer.sync_lock_keys());
            }
            WinCmd::DockChild(owner, dock, point) => self.dock_child(el, session, owner, dock, point),
            WinCmd::DockConfirmed(ticket) => close_confirmed_child(ticket),
            WinCmd::Tab(action) => self.handle_tab_action(el, action),
            WinCmd::SelectDisplay(host, id, index, display) => {
                if let Some(target) = tab_in_host(host, id)
                    && with_instance(target, || tab_display_available(index, &display))
                {
                    self.handle_tab_action(el, toolbar::TabAction::Select(id));
                    self.with_session(id, |_| select_monitor(index, &display));
                }
            }
            WinCmd::Close => {
                if self.hosted {
                    if session.0 != 0 {
                        apply_tab_action(crate::toolbar::TabAction::Close(session));
                        self.sync_windows(el);
                    }
                } else {
                    el.exit();
                }
            }
            WinCmd::CloseHost(host) => {
                if self.hosted {
                    close_host(host);
                    self.sync_windows(el);
                } else {
                    el.exit();
                }
            }
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        let DeviceEvent::MouseMotion { delta: (dx, dy) } = event else { return };
        for viewer in self.windows.values_mut().filter(|viewer| viewer.game_mouse) {
            let _binding = bind_instance(viewer.instance.clone());
            if !viewer.is_focused() || !captured() { continue; }
            let fx = dx + viewer.rel_rem.0;
            let fy = dy + viewer.rel_rem.1;
            let ix = fx.trunc() as i32;
            let iy = fy.trunc() as i32;
            viewer.rel_rem = (fx - ix as f64, fy - iy as f64);
            if ix != 0 || iy != 0 {
                send_input(Msg::MouseDelta {
                    dx: ix.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    dy: iy.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                });
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match &event {
            WindowEvent::CursorMoved { position, .. } => self.update_drag_hover(id, *position),
            WindowEvent::CursorLeft { .. } => {
                if self.drag_source.is_none() { self.clear_drag_hover(); }
            }
            WindowEvent::Focused(false) => self.clear_drag_hover(),
            WindowEvent::MouseInput { state: ElementState::Released, .. } => self.clear_drag_hover(),
            _ => {}
        }
        let Some(v) = self.windows.get_mut(&id) else { return };
        let _binding = bind_instance(v.instance.clone());
        match event {
            WindowEvent::CloseRequested => {
                close_current_host();
            }
            WindowEvent::ThemeChanged(_) => {
                // Viewer chrome is locked to Dark regardless of host desktop theme.
            }
            WindowEvent::RedrawRequested => {
                v.next_repaint = None;
                let size = v.window.inner_size();
                if size.width == 0 || size.height == 0 {
                    return;
                }
                v.gpu.reconfigure(size.width, size.height, v.fullscreen);
                use wgpu::CurrentSurfaceTexture::*;
                // A failed acquisition must not consume the mailbox frame (or its ACK).
                // draw takes it only once this redraw owns a surface it will present.
                match v.gpu.surface.get_current_texture() {
                    Success(frame) => v.draw(el, frame, false),
                    Suboptimal(frame) => v.draw(el, frame, true),
                    Outdated => {
                        v.gpu.surface.configure(&v.gpu.device, &v.gpu.config);
                        v.window.request_redraw();
                    }
                    tex @ (Lost | Validation) => {
                        if should_recreate_surface(matches!(tex, Lost), v.gpu.is_device_lost()) {
                            if matches!(tex, Validation) {
                                log!("Linux viewer surface invalid after GPU device loss; recreating GPU state");
                            }
                            // Release the old swapchain before configuring its replacement.
                            let mut v = self.windows.remove(&id).unwrap();
                            drop(v.gpu);
                            match GpuState::new(el.owned_display_handle(), v.window.clone(), v.fullscreen) {
                                Ok(gpu) => {
                                    v.gpu = gpu;
                                    // The toolbar's only texture is egui's font atlas.
                                    if v.ctx.cumulative_pass_nr() > 0 {
                                        let atlas = v.ctx.fonts(|fonts| fonts.image());
                                        v.ctx.tex_manager().write().set(
                                            egui::TextureId::default(),
                                            egui::epaint::ImageDelta::full(atlas, egui::TextureOptions::LINEAR),
                                        );
                                    }
                                    send_ctrl(Msg::NeedKey { epoch: 0 });
                                    v.window.request_redraw();
                                    self.windows.insert(id, v);
                                }
                                Err(e) => {
                                    self.host_windows.retain(|_, window| *window != id);
                                    log!("recreate lost Linux viewer surface: {e:#}");
                                    close_current_host();
                                }
                            }
                        } else {
                            log!("invalid Linux viewer surface");
                            close_current_host();
                        }
                    }
                    Timeout => v.window.request_redraw(),
                    Occluded => {}
                }
            }
            WindowEvent::Resized(size) => {
                let minimized =
                    size.width == 0 || size.height == 0 || v.window.is_minimized().unwrap_or(v.minimize_requested);
                frame_slot().set_minimized(minimized);
                if !minimized && !v.window.is_maximized() && v.window.fullscreen().is_none() {
                    let scale = v.window.scale_factor().max(f64::EPSILON);
                    let lw = (size.width as f64 / scale).round().max(1.0) as u32;
                    let lh = (size.height as f64 / scale).round().max(1.0) as u32;
                    v.restored_logical_size = Some((lw, lh));
                }
                let _ = v.egui_state.on_window_event(&v.window, &event);
                v.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                let _ = v.egui_state.on_window_event(&v.window, &event);
                v.window.request_redraw();
            }
            WindowEvent::Occluded(occluded) => {
                frame_slot().set_minimized(occluded || v.window.is_minimized().unwrap_or(false));
                if !occluded {
                    v.minimize_requested = false;
                    v.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                focus_session(&v.instance, focused);
                if !focused {
                    v.lose_focus();
                } else {
                    if let Some(path) = SETTINGS_PATH.lock().unwrap().clone()
                        && let Ok(s) = crate::store::Settings::load_read_only(&path)
                    {
                        *HOTKEYS.lock().unwrap() = s.keyboard_prefs();
                    }
                    v.minimize_requested = false;
                    frame_slot().set_minimized(false);
                    v.sync_auto_game_mouse();
                    v.sync_lock_keys();
                    crate::clipboard::sync_on_focus();
                }
                v.sync_os_cursor();
                let _ = v.egui_state.on_window_event(&v.window, &event);
                v.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => {
                v.modifiers = m.state();
                let _ = v.egui_state.on_window_event(&v.window, &event);
            }
            WindowEvent::CursorMoved { position, .. } => {
                v.cursor_phys = Some((position.x, position.y));
                let resp = v.egui_state.on_window_event(&v.window, &event);
                if resp.repaint {
                    v.window.request_redraw();
                }
                v.sync_os_cursor();
                if !v.game_mouse
                    && captured()
                    && v.chrome_buttons == 0
                    && !v.toolbar.is_dragging()
                    && !v.pointer_in_chrome()
                    && !v.toolbar.has_popup()
                {
                    if let Some((x, y)) = map_physical_pointer((position.x, position.y), v.video_rect_phys) {
                        send_input(Msg::MouseMove { x, y });
                        if v.gpu.video.cursor_visible && v.is_focused() {
                            v.window.request_redraw();
                        }
                        v.sync_auto_game_mouse();
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                v.cursor_phys = None;
                v.sync_os_cursor();
                if v.egui_state.on_window_event(&v.window, &event).repaint {
                    v.window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                if button == MouseButton::Left && matches!(v.touch, Some((_, TouchTarget::Remote))) {
                    return;
                }
                // Caption buttons keep their clicks even on the outer resize border.
                if down
                    && button == MouseButton::Left
                    && !v.fullscreen
                    && !v.window.is_maximized()
                    && !v.game_mouse
                    && let Some(pos) = v.cursor_phys
                {
                    let sz = v.window.inner_size();
                    if let Some(dir) =
                        resize_edge(pos, (sz.width, sz.height), v.window.scale_factor(), v.caption_buttons_px())
                    {
                        let _ = v.window.drag_resize_window(dir);
                        return;
                    }
                }

                let btn_bit = mouse_button_bit(button);
                let remote_up = !down && v.remote_buttons & btn_bit != 0;
                if !v.game_mouse && !remote_up {
                    if down {
                        if v.pointer_in_chrome() || v.chrome_buttons != 0 {
                            v.chrome_buttons |= btn_bit;
                            if v.egui_state.on_window_event(&v.window, &event).repaint {
                                v.window.request_redraw();
                            }
                            return;
                        }
                    } else if (v.chrome_buttons & btn_bit) != 0 {
                        v.chrome_buttons &= !btn_bit;
                        let _ = v.egui_state.on_window_event(&v.window, &event);
                        v.window.request_redraw();
                        return;
                    } else if v.pointer_in_chrome() {
                        if v.egui_state.on_window_event(&v.window, &event).repaint {
                            v.window.request_redraw();
                        }
                        return;
                    }
                }

                v.canvas_button(button, down, v.cursor_phys);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if v.chrome_buttons != 0 || v.toolbar.is_dragging() || (!v.game_mouse && v.pointer_in_chrome()) {
                    if v.egui_state.on_window_event(&v.window, &event).repaint {
                        v.window.request_redraw();
                    }
                    return;
                }
                if captured() {
                    let (dx, dy) = accumulate_wheel(&mut v.wheel_rem, delta, v.window.scale_factor());
                    if dy != 0 {
                        send_input(Msg::Wheel { delta: dy, horizontal: false });
                    }
                    if dx != 0 {
                        send_input(Msg::Wheel { delta: dx, horizontal: true });
                    }
                }
            }
            WindowEvent::PinchGesture { delta, phase, .. } => {
                if v.chrome_buttons != 0 || v.toolbar.is_dragging() || (!v.game_mouse && v.pointer_in_chrome()) {
                    return;
                }
                if captured() && delta.is_finite() {
                    let phase = match phase {
                        TouchPhase::Started => crate::proto::MAGNIFY_BEGAN,
                        TouchPhase::Moved => crate::proto::MAGNIFY_CHANGED,
                        TouchPhase::Ended => crate::proto::MAGNIFY_ENDED,
                        TouchPhase::Cancelled => crate::proto::MAGNIFY_CANCELLED,
                    };
                    let d = (delta * 10_000.0).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
                    send_input(Msg::Magnify { phase, delta: d });
                }
            }
            WindowEvent::KeyboardInput { event: ref key_ev, is_synthetic: false, .. } => {
                let down = key_ev.state == ElementState::Pressed;
                let local_focus = v.ctx.egui_wants_keyboard_input();
                let owned_key = if down {
                    v.local_keys.contains(&key_ev.physical_key)
                } else {
                    v.local_keys.remove(&key_ev.physical_key)
                };
                if (down && local_focus) || owned_key {
                    if down {
                        v.local_keys.insert(key_ev.physical_key);
                    }
                    if v.egui_state.on_window_event(&v.window, &event).repaint {
                        v.window.request_redraw();
                    }
                } else {
                    v.handle_key(key_ev);
                }
            }
            WindowEvent::Ime(ref ime) => {
                if v.ctx.egui_wants_keyboard_input() {
                    if v.egui_state.on_window_event(&v.window, &event).repaint {
                        v.window.request_redraw();
                    }
                } else if let Ime::Commit(text) = ime && captured() && !text.is_empty() {
                    send_input(Msg::TextInput { text: text.clone() });
                }
            }
            WindowEvent::Touch(ref touch) => {
                if v.window.window_handle().is_ok_and(|h| matches!(h.as_raw(), RawWindowHandle::Wayland(_))) {
                    if !v.wayland_touch_for_chrome(touch) { return; }
                } else if touch.phase == TouchPhase::Started
                    && !v.chrome_at((touch.location.x, touch.location.y))
                    && v.touch_resize((touch.location.x, touch.location.y))
                {
                    return;
                }
                let cancelled = touch.phase == TouchPhase::Cancelled;
                if v.egui_state.on_window_event(&v.window, &event).repaint {
                    v.window.request_redraw();
                }
                if cancelled {
                    crate::winit_util::release_stale_primary_pointer(&mut v.egui_state);
                    v.window.request_redraw();
                }
            }
            WindowEvent::HoveredFile(_) => {
                v.file_drop_hovered = true;
                v.window.request_redraw();
            }
            WindowEvent::HoveredFileCancelled => {
                v.file_drop_hovered = false;
                v.window.request_redraw();
            }
            WindowEvent::DroppedFile(path) => {
                v.file_drop_hovered = false;
                if toolbar::can_drop_files() {
                    v.dropped_files.push(path);
                }
                v.window.request_redraw();
            }
            other => {
                if v.egui_state.on_window_event(&v.window, &other).repaint {
                    v.window.request_redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if !self.hosted && is_closed() {
            el.exit();
            return;
        }
        let now = Instant::now();
        let mut next = None;
        for viewer in self.windows.values_mut() {
            let _binding = bind_instance(viewer.instance.clone());
            if !viewer.dropped_files.is_empty() {
                toolbar::send_files(std::mem::take(&mut viewer.dropped_files));
            }
            let esc_deadline = viewer
                .esc_down_at
                .filter(|_| viewer.game_mouse)
                .map(|t| t + Duration::from_millis(ESC_HOLD_MS));
            if esc_deadline.is_some_and(|d| now >= d) {
                viewer.manual_release_game_mouse(false);
            }
            let esc_wait = viewer
                .esc_down_at
                .filter(|_| viewer.game_mouse)
                .map(|t| t + Duration::from_millis(ESC_HOLD_MS));
            let (pill_deadline, pill_changed) =
                viewer.toolbar.next_deadline(now, viewer.fullscreen, viewer.pointer_logical());
            let repaint_due = viewer.next_repaint.is_some_and(|at| now >= at);
            if repaint_due {
                viewer.next_repaint = None;
            }
            if pill_changed || repaint_due {
                viewer.window.request_redraw();
            }
            let deadline = viewer.next_repaint.into_iter().chain(pill_deadline).chain(esc_wait).min();
            if let Some(deadline) = deadline {
                next = Some(next.map_or(deadline, |old: Instant| old.min(deadline)));
            }
        }
        el.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

// ---------------------------------------------------------------------------
// Input helpers
// ---------------------------------------------------------------------------

fn grab_relative(window: &Window) -> Result<(), ExternalError> {
    // winit's X11 backend implements Confined, not Locked. Never downgrade Wayland denials.
    match window.set_cursor_grab(CursorGrabMode::Locked) {
        Err(ExternalError::NotSupported(_))
            if window.window_handle().is_ok_and(|w| {
                matches!(w.as_raw(), RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_))
            }) =>
        {
            window.set_cursor_grab(CursorGrabMode::Confined)
        }
        result => result,
    }
}

fn mouse_button_bit(b: MouseButton) -> u8 {
    match b {
        MouseButton::Left => 1 << 0,
        MouseButton::Right => 1 << 1,
        MouseButton::Middle => 1 << 2,
        MouseButton::Back => 1 << 3,
        MouseButton::Forward => 1 << 4,
        MouseButton::Other(_) => 1 << 5,
    }
}

fn map_mouse_button(b: MouseButton) -> Option<u8> {
    Some(match b {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
        MouseButton::Back => 3,
        MouseButton::Forward => 4,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_tab_index_wraps_and_rejects_singletons() {
        assert_eq!(adjacent_tab_index(0, 3, true), Some(2));
        assert_eq!(adjacent_tab_index(2, 3, false), Some(0));
        assert_eq!(adjacent_tab_index(1, 1, false), None);
        assert_eq!(adjacent_tab_index(3, 3, true), None);
    }

    #[test]
    fn popout_ownership_filters_session_chips_until_real_child_eof() {
        use std::{os::fd::OwnedFd, process::{Command, Stdio}, sync::mpsc};
        let owner = Arc::new(WindowInstance::empty());
        let other = Arc::new(WindowInstance::empty());
        let list = ["A", "B", "C"].map(|id| MonitorDesc { id: id.into(), ..Default::default() });
        for session in [&owner, &other] {
            session.bind_sessions(crate::quality::QualitySession::new_with_default("screen-test", None, None, true),
                crate::audio::config::AudioSession::new("screen-test")).unwrap();
            with_instance(session.clone(), || set_monitors(0, &list));
        }
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        owner.state.set(WindowState::new(CtrlTx::new(tx, Instant::now()), (640, 400), true, false)).ok().unwrap();
        let (socket, stdin) = UnixStream::pair().unwrap();
        let end = socket.try_clone().unwrap();
        let child = Command::new("cat").stdin(OwnedFd::from(stdin)).stdout(Stdio::null()).spawn().unwrap();
        let pid = child.id();
        let (tx, exited) = mpsc::channel();
        let dock = DockOwner(Arc::downgrade(&owner));
        let hub = popout_link::ParentHub::default();
        let pipe = hub.writer_duplex(socket, |_, _| unreachable!(), move || {
            on_child_exit(&dock, pid);
            tx.send(()).unwrap();
        }).unwrap();
        with_instance(owner.clone(), || {
            track_detached("B".into(), child, pipe);
            assert_eq!(detached_display_ids(), ["B"]);
            let chips = session_tabs().pop().unwrap().chips;
            assert_eq!(chips.iter().map(|c| c.index).collect::<Vec<_>>(), [0, 2]);
            assert!(!tab_display_available(1, "B"));
            select_tab_display(SessionId(0), 1, "B");
            assert!(rx.try_recv().is_err());
            select_tab_display(SessionId(0), chips[1].index, &chips[1].display_id);
            assert_eq!(crate::quality::displays::effective_monitor(0, &list), 2);
            set_monitors(0, &list[..2]);
            assert_eq!(session_tabs()[0].chips.iter().map(|c| c.index).collect::<Vec<_>>(), [0]);
            assert!(!tab_display_available(0, "A"));
        });
        with_instance(other, || assert_eq!(session_tabs()[0].chips.len(), 3));
        end.shutdown(std::net::Shutdown::Write).unwrap();
        exited.recv_timeout(Duration::from_secs(5)).unwrap();
        with_instance(owner, || {
            assert!(current_instance().detached_children.lock().unwrap().is_empty());
            assert!(tab_display_available(1, "B"));
            assert_eq!(session_tabs()[0].chips.len(), 2);
        });
    }

    #[test]
    fn dock_close_requires_same_live_ticket_pin_and_confirmation() {
        use std::{os::fd::OwnedFd, process::Command, sync::mpsc};
        const TEST: &str = "window::tests::dock_close_requires_same_live_ticket_pin_and_confirmation";
        if std::env::var_os("RC_DOCK_TEST_CHILD").is_none() {
            let (parent, child) = UnixStream::pair().unwrap();
            let hub = popout_link::ParentHub::default();
            let (tx, rx) = mpsc::channel();
            let pipe = hub.writer_duplex(parent, move |ticket, msg| tx.send((ticket, msg)).unwrap(), || {}).unwrap();
            hub.publish(popout_link::Scope { mode: popout_link::Mode::Ordinary, targets: vec!["B".into()] }, true);
            let worker = Command::new(std::env::current_exe().unwrap()).args(["--exact", TEST, "--nocapture"])
                .env("RC_DOCK_TEST_CHILD", "1").stdin(OwnedFd::from(child)).spawn().unwrap();
            let pipe = Arc::new(pipe);
            let origin = WindowInstance::empty();
            let (ticket, msg) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(msg, ChildMsg::DockNow { display: "B".into() });
            let dock = PendingDock { ticket, display: "B".into(), at: Instant::now(),
                child: Some((worker.id(), Arc::downgrade(&pipe))) };
            origin.detached_children.lock().unwrap().insert("B".into(),
                TrackedChild { child: worker, pipe, shown: true, failed: false });
            let wrong_display = PendingDock { display: "A".into(), child: dock.child.clone(), ..dock };
            assert!(wrong_display.live_pipe(&origin).is_none());
            assert!(!dock.observe_owner(&WindowInstance::empty(), 1, 1, 1, false)); // another session
            assert!(dock.observe_owner(&origin, 1, 0, 1, true));  // queued, not confirmed
            assert!(!dock.observe_owner(&origin, 1, 0, 0, false)); // rejected, no close
            assert!(!dock.observe_owner(&origin, 1, 1, 0, true)); // conflicting later selection
            assert!(dock.observe_owner(&origin, 1, 1, 1, true)); // B→A→B still in flight
            assert!(!dock.observe_owner(&origin, 1, 1, 1, false)); // actual same-target confirmation
            let mut entry = origin.detached_children.lock().unwrap().remove("B").unwrap();
            assert!(entry.child.wait().unwrap().success());
            return;
        }
        popout_link::start_reader().unwrap();
        assert!(popout_link::has_parent_pipe());
        let (tx, confirmations) = mpsc::channel();
        popout_link::set_dock_close_handler(move |ticket| tx.send(ticket).unwrap());
        let start = Instant::now();
        while popout_link::next(0, "B").is_none() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2));
        }
        let session = Arc::new(WindowInstance::empty());
        session.bind_sessions(crate::quality::QualitySession::new_with_default("dock-test", None, None, true),
            crate::audio::config::AudioSession::new("dock-test")).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        session.state.set(WindowState::new(CtrlTx::new(tx, Instant::now()), (640, 400), true, false)).ok().unwrap();
        with_instance(session.clone(), || {
            let display = |id: &str| MonitorDesc { id: id.into(), ..Default::default() };
            let list = [display("A"), display("B")];
            set_detached("B");
            set_monitors(0, &list);
            assert_eq!(pinned_display().as_deref(), Some("B"), "a transitional roster cannot repin the child");
            set_monitors(1, &list);
            let stage = |id: &str, at| {
                session.dock.lock().unwrap().pending = Some(PendingDock { ticket: 2, display: id.into(), at, child: None });
            };
            stage("B", Instant::now());
            close_confirmed_child(1);
            assert!(!*session.closing.borrow() && session.dock.lock().unwrap().pending.is_some());
            select_monitor(0, "A");
            assert!(!crate::quality::displays::has_pending_monitor_switch(), "a child cannot take another screen");
            select_monitor_index(0); // inject a queued selection, not a user click
            close_confirmed_child(2);
            assert!(!*session.closing.borrow() && session.dock.lock().unwrap().pending.is_none());
            set_monitors(0, &list);
            stage("A", Instant::now() - DOCK_TTL);
            close_confirmed_child(2);
            assert!(!*session.closing.borrow());
            stage("A", Instant::now());
            set_monitors(1, &list);
            close_confirmed_child(2);
            assert!(!*session.closing.borrow());
            stage("B", Instant::now());
            set_privacy_screen(true, String::new(), false, true);
            close_confirmed_child(2);
            assert!(!*session.closing.borrow());
            set_privacy_screen(false, String::new(), true, false);
            assert_eq!(dock_row("B", 0, &[display("B"), display("B")]), None);
            set_monitors(0, &list);
            stage("A", Instant::now());
            close_confirmed_child(2);
            assert!(!*session.closing.borrow(), "A is outside the live parent scope");
            set_monitors(1, &list);
            stage("B", Instant::now());
            invalidate_dock_roster();
            assert_eq!(monitors_list(), (1, list.to_vec()), "reconnect keeps the UI list");
            propose_dock(None);
            assert!(session.dock.lock().unwrap().pending.is_none());
            close_confirmed_child(2);
            assert!(!*session.closing.borrow());

            set_monitors(1, &list);
            select_monitor_index(0);
            select_monitor_index(1);
            assert!(crate::quality::displays::has_pending_monitor_switch());
            assert_eq!(crate::quality::displays::effective_monitor(1, &list), 1);
            propose_dock(None);
            assert!(session.dock.lock().unwrap().pending.is_none(), "old B is not a settled B");
            stage("B", Instant::now());
            close_confirmed_child(2);
            assert!(!*session.closing.borrow());
            set_monitors(0, &list);
            assert!(crate::quality::displays::has_pending_monitor_switch());
            set_monitors(1, &list);
            assert!(!crate::quality::displays::has_pending_monitor_switch());

            propose_dock(None);
            close_confirmed_child(confirmations.recv_timeout(Duration::from_secs(5)).unwrap());
            assert!(*session.closing.borrow());
        });
    }

    #[test]
    #[ignore = "requires an isolated X11 server"]
    fn dock_x11_hit_requires_topmost_owner_client() {
        use x11rb::{connection::Connection, protocol::xproto::{ConnectionExt, CreateWindowAux, WindowClass}};
        let (conn, n) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[n].root;
        let make = |parent, x, y, w, h| {
            let id = conn.generate_id().unwrap();
            conn.create_window(x11rb::COPY_DEPTH_FROM_PARENT, id, parent, x, y, w, h, 0, WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT, &CreateWindowAux::new().override_redirect(1)).unwrap().check().unwrap();
            conn.map_window(id).unwrap().check().unwrap();
            id
        };
        let frame = make(root, 30, 40, 140, 100);
        let owner = make(frame, 10, 10, 110, 80);
        assert_eq!(x11_client_drop(owner, 60.0, 70.0, 2.0), Some(Pos2::new(10.0, 10.0)));
        let cover = make(root, 50, 60, 40, 40);
        assert_eq!(x11_client_drop(owner, 60.0, 70.0, 2.0), None);
        conn.unmap_window(cover).unwrap().check().unwrap();
        assert_eq!(x11_client_drop(owner, 60.0, 70.0, 2.0), Some(Pos2::new(10.0, 10.0)));
        assert_eq!(x11_client_drop(owner, 35.0, 45.0, 1.0), None);
        assert_eq!(x11_client_drop(owner, f64::NAN, 70.0, 1.0), None);
    }

    #[test]
    fn x11_hit_accepts_only_the_candidate_window() {
        assert!(x11_hit_is_target(7, 7));
        assert!(!x11_hit_is_target(7, 8));
    }

    #[test]
    #[ignore = "requires an isolated X11 display and a wgpu adapter"]
    fn dropped_files_flush_once_to_their_own_viewer() {
        use crate::files::{FileCommand, FileTransferHandle};
        use winit::platform::{pump_events::EventLoopExtPumpEvents, x11::EventLoopBuilderExtX11};

        let mut events = EventLoop::<ViewerEvent>::with_user_event()
            .with_x11().with_any_thread(true).build().unwrap();
        let mut app = ViewerApp::new(events.create_proxy(), true);
        let mut ran = false;
        #[allow(deprecated)]
        events.pump_events(Some(Duration::ZERO), |event, el| {
            if !matches!(event, winit::event::Event::Resumed) { return; }
            let mut open = |key| {
                let instance = Arc::new(WindowInstance::empty());
                let (tx, _) = tokio::sync::mpsc::unbounded_channel();
                instance.state.set(WindowState::new(CtrlTx::new(tx, Instant::now()), (640, 400), true, false)).ok().unwrap();
                let (handle, rx) = FileTransferHandle::channel();
                let peer = iroh::SecretKey::from_bytes(&[key; 32]).public();
                let viewer = with_instance(instance.clone(), || {
                    toolbar::set_file_transfer(Some((peer, handle)));
                    app.init_viewer(el, instance, false).unwrap()
                });
                let id = viewer.window.id();
                app.windows.insert(id, viewer);
                (id, peer, rx)
            };
            let (a, peer_a, mut rx_a) = open(1);
            let (b, peer_b, mut rx_b) = open(2);
            app.window_event(el, a, WindowEvent::HoveredFile("first".into()));
            assert!(app.windows[&a].file_drop_hovered && !app.windows[&b].file_drop_hovered);
            app.window_event(el, a, WindowEvent::HoveredFileCancelled);
            assert!(!app.windows[&a].file_drop_hovered);
            for (id, path) in [(a, "first"), (b, "other"), (a, "second")] {
                app.window_event(el, id, WindowEvent::DroppedFile(path.into()));
            }
            assert!(rx_a.try_recv().is_err() && rx_b.try_recv().is_err());
            app.about_to_wait(el);
            for (rx, peer, expected) in [
                (&mut rx_a, peer_a, vec![PathBuf::from("first"), "second".into()]),
                (&mut rx_b, peer_b, vec![PathBuf::from("other")]),
            ] {
                assert!(matches!(rx.try_recv(), Ok(FileCommand::Send { peer: to, sources }) if to == peer && sources == expected));
            }
            app.about_to_wait(el);
            assert!(rx_a.try_recv().is_err() && rx_b.try_recv().is_err());
            ran = true;
        });
        assert!(ran);
    }

    // Exercises the actual winit presenter and event routing under xvfb-run.
    #[test]
    #[ignore = "requires an isolated X11 display and a wgpu adapter"]
    fn hosted_windows_move_live_sessions_without_closing_their_workers() {
        use crate::toolbar::TabAction;
        use winit::platform::{pump_events::EventLoopExtPumpEvents, x11::EventLoopBuilderExtX11};

        let mut events = EventLoop::<ViewerEvent>::with_user_event()
            .with_x11().with_any_thread(true).build().unwrap();
        let proxy = events.create_proxy();
        *PROXY.lock().unwrap() = Some(proxy.clone());
        let mut app = ViewerApp::new(proxy, true);
        let mut pump = |app: &mut ViewerApp| {
            events.pump_app_events(Some(Duration::from_millis(10)), app);
        };
        pump(&mut app);
        assert!(app.windows.is_empty());
        let open = |title: &str| {
            let title = title.to_owned();
            std::thread::spawn(move || {
                let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
                let state = WindowState::new(CtrlTx::new(tx, Instant::now()), (640, 400), true, false);
                create_instance_with_target(
                    state, crate::quality::QualitySession::new_with_default(&title, None, None, true),
                    crate::audio::config::AudioSession::new(&title), &title, (640, 400),
                    true, OpenTarget::ActiveTabWindow, || {},
                ).unwrap()
            })
        };
        let mut connect = |name: &str, app: &mut ViewerApp| {
            let worker = open(name);
            let start = Instant::now();
            while !worker.is_finished() {
                assert!(start.elapsed() < Duration::from_secs(20), "pending window creation");
                pump(app);
            }
            worker.join().unwrap()
        };
        let a = connect("tab-test-a", &mut app);
        let b = connect("tab-test-b", &mut app);
        let a_id = a.session_id().unwrap();
        let b_id = b.session_id().unwrap();
        let host = session_host(a_id).unwrap();
        assert_eq!(session_host(b_id), Some(host));
        assert_eq!(app.windows.len(), 1);
        assert!(a.0.audio().is_tab_muted());
        assert!(!b.0.audio().is_tab_muted());

        // Paint the real windowed caption at a size that fits both groups and the lobby button.
        let screens = ["L", "R"].map(|id| MonitorDesc { id: id.into(), ..Default::default() });
        a.with(|| set_monitors(0, &screens));
        b.with(|| set_monitors(0, &screens));
        let viewer = app.windows.get_mut(&app.host_windows[&host]).unwrap();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 500.0))),
            ..Default::default()
        };
        let _ = b.with(|| viewer.ctx.run_ui(raw, |ui| { viewer.toolbar.show(ui, &viewer.window, false, false, false); }));
        let strip = viewer.toolbar.tab_drop_zone().unwrap();
        let point = |x| Pos2::new(x, strip.center().y);
        let first = point(strip.left() + 10.0);
        let last_chip = point(strip.right() - 30.0 - 4.0 - 24.0);
        assert!(viewer.dock_hit(a_id, first) && !viewer.dock_hit(b_id, first));
        assert!(viewer.dock_hit(b_id, last_chip) && !viewer.dock_hit(a_id, last_chip));
        assert!(!viewer.dock_hit(b_id, point(strip.right() - 44.0))); // close
        assert!(!viewer.dock_hit(b_id, point(strip.right() - 15.0))); // lobby
        assert!(viewer.dock_hit(a_id, Pos2::new(first.x, strip.bottom() - 1.0))); // title blank
        assert!(!viewer.dock_hit(a_id, Pos2::new(first.x, strip.top() + 1.0))); // resize border
        viewer.fullscreen = true;
        assert!(!viewer.dock_hit(a_id, first));
        viewer.fullscreen = false;
        assert!(!viewer.dock_hit(a_id, Pos2::new(first.x, strip.bottom() + 10.0)));

        focus_session(&b.0, true);
        let b_clip = b.tab_clipboard().unwrap();
        assert!(b_clip.is_active());
        let epoch = b_clip.epoch();
        focus_session(&b.0, false);
        assert_eq!(b_clip.epoch(), epoch, "native blur keeps clipboard ownership");
        b.0.dock.lock().unwrap().pending = Some(PendingDock {
            ticket: 1, display: "B".into(), at: Instant::now(), child: Some((1, Weak::new())),
        });
        a.reveal();
        pump(&mut app);
        assert!(!b_clip.is_active());
        assert!(b.0.dock.lock().unwrap().pending.is_none(), "switching tabs cancels the owner's pending dock");
        assert!(Arc::ptr_eq(&app.windows[&app.host_windows[&host]].instance, &a.0));
        assert!(b.0.audio().is_tab_muted());
        a.with(|| tab_action(TabAction::Detach(a_id, Some(Pos2::new(-100.0, -100.0)))));
        pump(&mut app);
        assert_eq!(app.windows.len(), 2);
        assert!(!b.0.audio().is_tab_muted());
        let detached = session_host(a_id).unwrap();
        let from = &app.windows[&app.host_windows[&detached]];
        let to = &app.windows[&app.host_windows[&host]];
        let start = from.window.inner_position().unwrap();
        let end = to.window.inner_position().unwrap();
        let drop_point = Pos2::new(
            (end.x - start.x + 20) as f32 / from.ctx.pixels_per_point(),
            (end.y - start.y + 10) as f32 / from.ctx.pixels_per_point(),
        );
        a.with(|| tab_action(TabAction::Detach(a_id, Some(drop_point))));
        pump(&mut app);
        assert_eq!(app.windows.len(), 1);
        assert!(!*a.0.closing.borrow());
        assert!(b.0.audio().is_tab_muted());
        b.close();
        pump(&mut app);
        assert!(!*a.0.closing.borrow());
        assert!(b.0.lifecycle.lock().unwrap().1);
        a.with(close_current_host);
        pump(&mut app);
        assert!(a.0.lifecycle.lock().unwrap().1);
        assert!(app.windows.is_empty());
        assert!(visible_sessions().is_empty());
        *PROXY.lock().unwrap() = None;
    }

    #[test]
    fn remote_lock_state_tracks_locked_and_unlock_capability() {
        set_remote_lock_state(false, false);
        assert!(!remote_locked());
        assert!(!remote_can_unlock());

        set_remote_lock_state(true, true);
        assert!(remote_locked());
        assert!(remote_can_unlock());

        on_unlock_result(false, crate::proto::UNLOCK_STILL_LOCKED);
        assert!(unlock_feedback().is_some_and(|(ok, _)| !ok));

        set_remote_lock_state(false, true);
        assert!(!remote_locked());
        assert!(!remote_can_unlock());
        assert!(unlock_feedback().is_none());
    }

    #[test]
    fn letterbox_and_physical_pointer_mapping() {
        // 16:9 stream in 2000x1200 container with 51px caption bar (1.5x fractional HiDPI)
        let rect = letterbox_rect([0.0, 51.0, 2000.0, 1149.0], (1920, 1080));
        assert_eq!(rect, [0.0, 63.0, 2000.0, 1125.0]);
        assert_eq!(map_physical_pointer((1000.0, 62.0), rect), None);
        // Inside caption bar -> None
        assert_eq!(map_physical_pointer((1000.0, 20.0), rect), None);
        // Top-left corner of video -> (0, 0)
        assert_eq!(map_physical_pointer((rect[0] as f64, rect[1] as f64), rect), Some((0, 0)));
        // Bottom-right corner of video -> (65535, 65535)
        assert_eq!(
            map_physical_pointer(((rect[0] + rect[2]) as f64, (rect[1] + rect[3]) as f64), rect),
            Some((65535, 65535))
        );
    }

    #[test]
    fn wheel_accumulation_preserves_sub_unit_deltas_and_horizontal_sign() {
        let mut rem = (0.0, 0.0);
        // LineDelta: positive x in winit is scroll left, protocol positive is scroll right.
        assert_eq!(accumulate_wheel(&mut rem, MouseScrollDelta::LineDelta(1.0, 1.0), 1.0), (-120, 120));
        assert_eq!(rem, (0.0, 0.0));

        // PixelDelta: scale 2.0, small sub-unit increments accumulate instead of dropping.
        assert_eq!(
            accumulate_wheel(&mut rem, MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.4, 0.4)), 2.0),
            (0, 0)
        );
        assert_eq!(
            accumulate_wheel(&mut rem, MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.4, 0.4)), 2.0),
            (-1, 1)
        );
        assert!(rem.0.abs() < 1e-9 && rem.1.abs() < 1e-9);
    }

    #[test]
    fn private_popout_ready_requires_the_presenting_child() {
        use std::io::{Read, Write};
        use std::process::{Command, Stdio};
        const TOKEN: &str = "RC_TEST_POPOUT_READY_PARENT";
        if let Ok(token) = std::env::var(TOKEN) {
            set_parent(token.parse().unwrap());
            std::io::stdin().read_exact(&mut [0]).unwrap();
            notify_first_present();
            std::io::stderr().write_all(b"R").unwrap();
            std::io::stdin().read_exact(&mut [0]).unwrap();
            return;
        }
        preparing_display("", |_| {
            let parent = this_window();
            let mut child = Command::new(std::env::current_exe()?)
                .args(["--exact", "window::tests::private_popout_ready_requires_the_presenting_child"])
                .env(TOKEN, parent.to_string())
                .stdin(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
            let pid = child.id();
            let poll = || READY_LISTENER.with_borrow(|slot| ready_from(&slot.as_ref().unwrap().1, pid));
            assert!(!poll()); // Alive, still waiting for its picture.
            UnixStream::connect_addr(&ready_address(parent)?)?;
            assert!(!poll()); // Same listener, wrong PID.
            child.stdin.as_ref().unwrap().write_all(b"p")?;
            let mut ready = [0];
            child.stderr.as_mut().unwrap().read_exact(&mut ready)?;
            assert_eq!(&ready, b"R");
            assert!(child.try_wait()?.is_none() && poll());
            child.stdin.as_ref().unwrap().write_all(b"q")?;
            assert!(child.wait()?.success());
            Ok(())
        }).unwrap();
        assert_eq!(this_window(), 0);
    }

    #[test]
    fn present_mode_prefers_mailbox_in_fullscreen() {
        use wgpu::PresentMode::*;
        assert_eq!(pick_present_mode(&[Fifo, Mailbox], true), Mailbox);
        assert_eq!(pick_present_mode(&[Fifo], true), Fifo);
        assert_eq!(pick_present_mode(&[Fifo, Mailbox], false), Fifo);
    }

    #[test]
    fn surface_recreation_recovers_device_lost_validation_only() {
        assert!(should_recreate_surface(true, false));
        assert!(should_recreate_surface(true, true));
        assert!(should_recreate_surface(false, true));
        assert!(!should_recreate_surface(false, false));
    }

    #[test]
    fn viewer_pipelines_compile_on_gles() {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::GL;
        let instance = wgpu::Instance::new(desc);
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        })) else {
            return;
        };
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("GL device");
        let val = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let fmt = wgpu::TextureFormat::Bgra8Unorm;
        let _video = VideoGpu::new(&device, &queue, fmt);
        let _glass = liquid_glass::LiquidGlass::new(&device, fmt);
        let _frame = WindowFrameGpu::new(&device, fmt, true);
        if let Some(err) = pollster::block_on(val.pop()) {
            panic!("GLES viewer pipeline validation failed: {err}");
        }
    }
}
