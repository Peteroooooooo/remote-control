//! Shared Windows viewer-UI thread owning top-level `TabWindow`s and their `TabWorkspace`.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::Ordering,
        mpsc,
    },
};

use anyhow::{Result, anyhow, bail};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

use crate::{
    clipsync::TabClipboard,
    log,
    tabs::{HostWindowId, OpenTarget, SessionId, TabWorkspace},
    toolbar::{TabItem, TabStrip},
};

use super::{
    ViewerUiCtx, ViewerWindowHandle, WM_APP_KEYMAP_DIALOG, WM_APP_UNLOCK_DIALOG, WindowInstance,
    WindowState, detached, input, invalidate_caption, keymap_dialog, open_on_ui, placement,
    refresh_cursor, reveal_on_ui, show_title, unlock_dialog, with_ui_and_session,
};

const WM_APP_TAB_CMD: u32 = WM_APP + 64;

/// Process-wide clipboard owner slot shared across all tabbed viewer sessions.
static WORKSPACE_CLIPBOARD_OWNER: LazyLock<Arc<Mutex<crate::clipboard::Selection>>> = LazyLock::new(Default::default);

pub(super) struct TabWindow {
    pub(super) id: HostWindowId,
    pub(super) hwnd: HWND,
    pub(super) picture: HWND,
    pub(super) toolbar_hwnd: HWND,
    pub(super) ui: Rc<ViewerUiCtx>,
    pub(super) render_host: Option<Arc<crate::view::decode::RenderHost>>,
    hevc_hint: Option<u8>,
    gpu_cache: Option<crate::view::ViewerGpuCache>,
}

enum UiCommand {
    Open {
        session: Arc<WindowInstance>,
        state: Arc<WindowState>,
        title: String,
        client: (u32, u32),
        show: bool,
        target: OpenTarget,
        reply: mpsc::Sender<Result<()>>,
    },
    Select(SessionId),
    Reorder {
        host: HostWindowId,
        from: usize,
        to: usize,
    },
    Detach {
        session: SessionId,
        pos: Option<(POINT, POINT, u32)>,
    },
    Merge {
        session: SessionId,
        target: HostWindowId,
        index: Option<usize>,
    },
    CloseSession(SessionId),
    Reveal(SessionId),
    Connected(SessionId),
    ClipboardBound(SessionId),
    AttachRender(SessionId),
    GetRenderHost {
        session: SessionId,
        hint: Option<u8>,
        cache: Option<crate::view::ViewerGpuCache>,
        reply: mpsc::Sender<Result<Arc<crate::view::decode::RenderHost>>>,
    },
}

struct TabUiSender {
    dispatch_hwnd: isize,
    tx: mpsc::Sender<UiCommand>,
}

impl TabUiSender {
    fn send(&self, cmd: UiCommand) -> Result<()> {
        self.tx.send(cmd).map_err(|_| anyhow!("viewer UI host stopped"))?;
        unsafe {
            PostMessageW(Some(HWND(self.dispatch_hwnd as *mut _)), WM_APP_TAB_CMD, WPARAM(0), LPARAM(0))?;
        }
        Ok(())
    }
}

static VIEWER_UI_HOST: OnceLock<TabUiSender> = OnceLock::new();

struct TabUiHost {
    rx: mpsc::Receiver<UiCommand>,
    workspace: TabWorkspace<Arc<WindowInstance>>,
    windows: HashMap<HostWindowId, TabWindow>,
    ctx_to_window: HashMap<isize, HostWindowId>,
    hwnd_to_window: HashMap<isize, HostWindowId>,
    active_window: Option<HostWindowId>,
}

thread_local! {
    static TAB_HOST: RefCell<Option<TabUiHost>> = const { RefCell::new(None) };
}

fn ensure_host() -> Result<&'static TabUiSender> {
    static START: Mutex<()> = Mutex::new(());
    let _start = START.lock().unwrap();
    if let Some(sender) = VIEWER_UI_HOST.get() {
        return Ok(sender);
    }
    let (tx, rx) = mpsc::channel::<UiCommand>();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<isize>>();
    std::thread::Builder::new().name("viewer-ui".into()).spawn(move || {
        let hwnd = match create_dispatch_window() {
            Ok(h) => h,
            Err(e) => {
                let _ = ready_tx.send(Err(e));
                return;
            }
        };
        TAB_HOST.set(Some(TabUiHost {
            rx,
            workspace: TabWorkspace::default(),
            windows: HashMap::new(),
            ctx_to_window: HashMap::new(),
            hwnd_to_window: HashMap::new(),
            active_window: None,
        }));
        let _ = ready_tx.send(Ok(hwnd.0 as isize));
        run_shared_loop();
        TAB_HOST.set(None);
    })?;
    let dispatch_hwnd = ready_rx.recv().map_err(|_| anyhow!("viewer UI host failed to start"))??;
    Ok(VIEWER_UI_HOST.get_or_init(|| TabUiSender { dispatch_hwnd, tx }))
}

fn create_dispatch_window() -> Result<HWND> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let class = w!("remote-control-tab-host");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(dispatch_wndproc),
            hInstance: inst.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!(""),
            WINDOW_STYLE::default(),
            0, 0, 0, 0,
            Some(HWND_MESSAGE),
            None,
            Some(inst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}

unsafe extern "system" fn dispatch_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_APP_TAB_CMD {
        drain_commands();
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn run_shared_loop() {
    unsafe {
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                0 => break,
                -1 => {
                    log!("viewer-ui message loop: {}", std::io::Error::last_os_error());
                    break;
                }
                _ => {
                    if wants_translate(&msg) {
                        let _ = TranslateMessage(&msg);
                    }
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

fn wants_translate(msg: &MSG) -> bool {
    if msg.hwnd.is_invalid() {
        return false;
    }
    let owner = unsafe { GetWindowLongPtrW(msg.hwnd, GWLP_USERDATA) };
    if let Some((ui, session)) = lookup_by_ctx_ptr(owner) {
        return with_ui_and_session(ui, session, || {
            crate::toolbar::wants_keyboard() || unlock_dialog::wants_msg(msg)
        });
    }
    false
}

pub(super) fn is_shared_ui_thread() -> bool {
    TAB_HOST.with_borrow(Option::is_some)
}

pub(super) fn lookup_by_ctx_ptr(ctx_ptr: isize) -> Option<(Rc<ViewerUiCtx>, Arc<WindowInstance>)> {
    if ctx_ptr == 0 {
        return None;
    }
    TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        let &host_id = host.ctx_to_window.get(&ctx_ptr)?;
        let tab_win = host.windows.get(&host_id)?;
        let active_id = host.workspace.group(host_id)?.active()?;
        let session = host.workspace.session(active_id)?.clone();
        Some((tab_win.ui.clone(), session))
    })
}

pub(super) fn on_window_activated(hwnd: HWND) {
    if unsafe { GetForegroundWindow() } != hwnd {
        return;
    }
    TAB_HOST.with_borrow_mut(|host| {
        let Some(host) = host.as_mut() else { return };
        if let Some(&host_id) = host.hwnd_to_window.get(&(hwnd.0 as isize)) {
            if let Some(active_id) = host.workspace.group(host_id).and_then(|g| g.active())
                && let Some(session) = host.workspace.session(active_id)
            {
                if !session.detached.is_pinned() {
                    host.active_window = Some(host_id);
                    if let Some(tc) = session.tab_clipboard.get() {
                        tc.activate();
                    }
                }
            }
        }
    });
}

pub(super) fn close_window_for_hwnd(hwnd: HWND) -> bool {
    let host_id = TAB_HOST.with_borrow(|host| {
        host.as_ref()?.hwnd_to_window.get(&(hwnd.0 as isize)).copied()
    });
    let Some(host_id) = host_id else { return false };
    close_window_on_ui(host_id);
    true
}

pub(super) fn on_window_destroyed(hwnd: HWND) {
    let retired = TAB_HOST.with_borrow_mut(|host| {
        let host = host.as_mut()?;
        let id = host.hwnd_to_window.remove(&(hwnd.0 as isize))?;
        let window = host.windows.remove(&id)?;
        host.ctx_to_window.remove(&(Rc::as_ptr(&window.ui) as isize));
        if host.active_window == Some(id) {
            host.active_window = None;
        }
        Some((window, host.workspace.close_window(id)))
    });
    if let Some((window, sessions)) = retired {
        if let Some(rh) = window.render_host {
            rh.shutdown();
        }
        for session in sessions {
            finish_session_closed(&session);
        }
    }
}

fn drain_commands() {
    loop {
        let cmd = TAB_HOST.with_borrow(|host| host.as_ref().and_then(|h| h.rx.try_recv().ok()));
        let Some(cmd) = cmd else { break };
        match cmd {
            UiCommand::Open { session, state, title, client, show, target, reply } => {
                let res = open_session_on_ui(session, state, &title, client, show, target);
                let _ = reply.send(res);
            }
            UiCommand::Select(id) => select_tab_on_ui(id),
            UiCommand::Reorder { host, from, to } => reorder_tab_on_ui(host, from, to),
            UiCommand::Detach { session, pos } => detach_tab_on_ui(session, pos),
            UiCommand::Merge { session, target, index } => merge_tab_on_ui(session, target, index),
            UiCommand::CloseSession(id) => close_session_on_ui(id),
            UiCommand::Reveal(id) => reveal_session_on_ui(id, true),
            UiCommand::Connected(id) => reveal_session_on_ui(id, false),
            UiCommand::ClipboardBound(id) => {
                let target = TAB_HOST.with_borrow(|host| {
                    let host = host.as_ref()?;
                    let window = host.workspace.window_for(id)?;
                    if host.workspace.group(window)?.active() != Some(id) {
                        return None;
                    }
                    let session = host.workspace.session(id)?.clone();
                    Some((host.windows.get(&window)?.hwnd, session))
                });
                if let Some((hwnd, session)) = target {
                    if unsafe { GetForegroundWindow() == hwnd } {
                        on_window_activated(hwnd);
                    } else if let Some(tc) = session.tab_clipboard.get() {
                        tc.activate_if_unowned();
                    }
                }
            }
            UiCommand::AttachRender(id) => attach_render_on_ui(id),
            UiCommand::GetRenderHost { session, hint, cache, reply } => {
                let _ = reply.send(render_host_on_ui(session, hint, cache));
            }
        }
    }
}

fn bind_session_to_window(session: &Arc<WindowInstance>, tab_win: &TabWindow) {
    session.host_window_id.store(tab_win.id.0, Ordering::Release);
    session.window.store(tab_win.hwnd.0 as isize, Ordering::Release);
    session.picture.store(tab_win.picture.0 as isize, Ordering::Release);
    session.toolbar.hwnd.store(tab_win.toolbar_hwnd.0 as isize, Ordering::Release);
}

pub(super) fn sync_embedded_caption(hwnd: HWND, ready: bool) {
    TAB_HOST.with_borrow(|host| {
        let Some(host) = host.as_ref() else { return };
        let Some(&host_id) = host.hwnd_to_window.get(&(hwnd.0 as isize)) else { return };
        let Some(group) = host.workspace.group(host_id) else { return };
        for &sid in group.tabs() {
            if let Some(s) = host.workspace.session(sid) {
                s.embedded_caption.store(ready, Ordering::Release);
                if !ready {
                    *s.caption_snapshot.lock().unwrap() = None;
                }
            }
        }
    });
}

pub(super) fn sync_fullscreen_state(hwnd: HWND, wp: Option<WINDOWPLACEMENT>) {
    TAB_HOST.with_borrow(|host| {
        let Some(host) = host.as_ref() else { return };
        let Some(&host_id) = host.hwnd_to_window.get(&(hwnd.0 as isize)) else { return };
        let Some(group) = host.workspace.group(host_id) else { return };
        for &sid in group.tabs() {
            if let Some(s) = host.workspace.session(sid) {
                s.placement.set_full_wp(wp);
            }
        }
    });
}

pub(super) fn sync_boss_hidden(hwnd: HWND, hidden: bool) {
    TAB_HOST.with_borrow(|host| {
        let Some(host) = host.as_ref() else { return };
        let Some(&host_id) = host.hwnd_to_window.get(&(hwnd.0 as isize)) else { return };
        let Some(group) = host.workspace.group(host_id) else { return };
        for &sid in group.tabs() {
            if let Some(s) = host.workspace.session(sid) {
                s.boss_hidden.store(hidden, Ordering::Relaxed);
                s.audio().set_boss_muted(hidden);
            }
        }
    });
}

fn set_tab_visible(session: &WindowInstance, visible: bool) {
    session.tab_visible.store(visible, Ordering::Release);
    if let Some(rt) = session.render_target.lock().unwrap().as_ref() {
        rt.frames.set_tab_visible(visible);
    }
}

fn finish_session_closed(session: &Arc<WindowInstance>) {
    // Close the attachment gate before taking the self-referencing RenderTarget.
    session.closing.send_replace(true);
    session.displays.cancel_dock();
    set_tab_visible(session, false);
    session.audio().set_tab_muted(true);
    if let Some(tc) = session.tab_clipboard.get() {
        tc.release();
    }
    if let Some(rt) = session.render_target.lock().unwrap().take() {
        rt.frames.close();
    }
    *session.resize_wake.lock().unwrap() = None;
    session.window.store(0, Ordering::Release);
    session.picture.store(0, Ordering::Release);
    session.toolbar.hwnd.store(0, Ordering::Release);
    session.host_window_id.store(0, Ordering::Release);
    if let Some(s) = session.state.get() {
        s.closed.store(true, Ordering::SeqCst);
    }
    session.lifecycle.lock().unwrap().1 = true;
    session.lifecycle_changed.notify_all();
}

/// Cleans up UI/input/audio/clipboard/video state on the outgoing active tab before switching.
fn deactivate_tab_on_ui(ui: Rc<ViewerUiCtx>, session: Arc<WindowInstance>) {
    let owner = HostWindowId(session.host_window_id.load(Ordering::Acquire));
    let render = TAB_HOST.with_borrow(|host| host.as_ref()?.windows.get(&owner)?.render_host.clone());
    if let Some(rh) = render {
        rh.suspend();
    }
    with_ui_and_session(ui, session.clone(), || {
        if let Some(tsf) = super::ui_ctx().tsf.borrow().as_ref() {
            tsf.set_active(false);
        }
        input::release_remote_keys();
        super::game_mouse::clear_auto();
        input::release_mouse_capture();
        input::remove_hook();
        input::set_focused(false);
        super::clear_built_cursors();
        crate::toolbar::dismiss();
        unlock_dialog::hide_for_tab_switch();
        keymap_dialog::hide();
        session.has_frame.store(false, Ordering::Release);
        set_tab_visible(&session, false);
        session.displays.cancel_dock();
        session.audio().set_tab_muted(true);
        if let Some(tc) = session.tab_clipboard.get() {
            tc.release();
        }
        if let Some(rt) = session.render_target.lock().unwrap().as_ref() {
            rt.frames.clear_for_tab_switch();
        }
    });
}

/// Activates the incoming tab on its hosting `TabWindow`.
fn activate_tab_on_ui(
    ui: Rc<ViewerUiCtx>,
    hwnd: HWND,
    picture: HWND,
    render_host: Option<Arc<crate::view::decode::RenderHost>>,
    session: Arc<WindowInstance>,
) {
    with_ui_and_session(ui, session.clone(), || {
        session.audio().set_tab_muted(false);
        set_tab_visible(&session, true);
        detached::sync_session_group_prop(hwnd);
        if let Some(rh) = render_host {
            let target = session.render_target.lock().unwrap().clone();
            rh.set_active(ViewerWindowHandle(session.clone()), target);
        }
        if unsafe { GetForegroundWindow() == hwnd } {
            on_window_activated(hwnd);
            input::set_focused(true);
            if input::captured() {
                input::install_hook();
            }
            unsafe {
                let _ = SetFocus(Some(picture));
            }
            super::sync_tsf_active();
        } else {
            if let Some(tsf) = super::ui_ctx().tsf.borrow().as_ref() {
                tsf.set_active(false);
            }
            if let Some(tc) = session.tab_clipboard.get() {
                tc.activate_if_unowned();
            }
        }
        show_title(hwnd);
        placement::place_picture(hwnd);
        refresh_cursor(picture);
        invalidate_caption(hwnd);
        crate::toolbar::follow();
        crate::toolbar::refresh();
        if session.unlock.has_pending() {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_UNLOCK_DIALOG, WPARAM(0), LPARAM(0));
            }
        }
        if session.keymap.has_pending() {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_KEYMAP_DIALOG, WPARAM(0), LPARAM(0));
            }
        }
    });
}

fn open_session_on_ui(
    session: Arc<WindowInstance>,
    state: Arc<WindowState>,
    title: &str,
    client: (u32, u32),
    show: bool,
    target: OpenTarget,
) -> Result<()> {
    // Detached display pop-outs always get their own OS window, never a tab.
    let is_detached = session.detached.is_pinned();
    let effective_target = if is_detached { OpenTarget::NewWindow } else { target };

    let existing_window = TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        if effective_target != OpenTarget::ActiveTabWindow {
            return None;
        }
        host.active_window.into_iter().chain(host.windows.keys().copied()).find(|&id| {
            host.workspace.group(id).and_then(|group| group.active())
                .and_then(|sid| host.workspace.session(sid))
                .is_some_and(|session| !session.detached.is_pinned())
        })
    });

    if let Some(host_id) = existing_window {
        // Joining an existing TabWindow.
        if session.state.set(state).is_err() {
            bail!("this viewer instance already owns a window");
        }
        if let Some(s) = session.state.get() {
            *s.title.lock().unwrap() = title.to_owned();
        }
        let (old_active, ui, win_hwnd, pic_hwnd, render_host, sid) = TAB_HOST.with_borrow_mut(|host| {
            let host = host.as_mut().expect("tab host running");
            let prev = host.workspace.group(host_id).and_then(|g| g.active())
                .and_then(|id| host.workspace.session(id).cloned());
            if let Some(ref p) = prev {
                session.embedded_caption.store(p.embedded_caption.load(Ordering::Acquire), Ordering::Release);
                session.placement.set_full_wp(p.placement.clone_full_wp());
                let boss = p.boss_hidden.load(Ordering::Relaxed);
                session.boss_hidden.store(boss, Ordering::Relaxed);
                session.audio().set_boss_muted(boss);
            }
            let (sid, _) = host.workspace.open(session.clone(), OpenTarget::ActiveTabWindow, Some(host_id));
            session.session_id.store(sid.0, Ordering::Release);
            let _ = session.tab_clipboard.set(TabClipboard::new(sid, Arc::clone(&WORKSPACE_CLIPBOARD_OWNER)));
            let tab_win = host.windows.get(&host_id).expect("existing window");
            bind_session_to_window(&session, tab_win);
            host.active_window = Some(host_id);
            (prev, tab_win.ui.clone(), tab_win.hwnd, tab_win.picture, tab_win.render_host.clone(), sid)
        });
        if let Some(prev) = old_active {
            deactivate_tab_on_ui(ui.clone(), prev);
        }
        activate_tab_on_ui(ui, win_hwnd, pic_hwnd, render_host, session);
        if show {
            reveal_session_on_ui(sid, true);
        }
        return Ok(());
    }

    // Creating a brand-new TabWindow on the shared viewer-ui thread.
    let ui = Rc::new(ViewerUiCtx::new());
    let (sid, host_id) = TAB_HOST.with_borrow_mut(|host| {
        let host = host.as_mut().expect("tab host running");
        let (sid, host_id) = host.workspace.open(session.clone(), OpenTarget::NewWindow, None);
        session.session_id.store(sid.0, Ordering::Release);
        session.host_window_id.store(host_id.0, Ordering::Release);
        if !is_detached {
            let _ = session.tab_clipboard.set(TabClipboard::new(sid, Arc::clone(&WORKSPACE_CLIPBOARD_OWNER)));
        }
        (sid, host_id)
    });

    // Register ctx_to_window BEFORE CreateWindowExW so WM_NCCREATE / initial messages route here.
    let ctx_ptr = Rc::as_ptr(&ui) as isize;
    TAB_HOST.with_borrow_mut(|host| {
        let host = host.as_mut().expect("tab host running");
        host.ctx_to_window.insert(ctx_ptr, host_id);
        host.windows.insert(host_id, TabWindow {
            id: host_id,
            hwnd: HWND::default(),
            picture: HWND::default(),
            toolbar_hwnd: HWND::default(),
            ui: ui.clone(),
            render_host: None,
            hevc_hint: None,
            gpu_cache: None,
        });
    });

    let opened = with_ui_and_session(ui.clone(), session.clone(), || {
        open_on_ui(state, title, client, show)
    });
    match opened {
        Ok(pic) => {
            let win_hwnd = HWND(session.window.load(Ordering::Acquire) as *mut _);
            let tb_hwnd = HWND(session.toolbar.hwnd.load(Ordering::Acquire) as *mut _);
            TAB_HOST.with_borrow_mut(|host| {
                let host = host.as_mut().expect("tab host running");
                if let Some(tw) = host.windows.get_mut(&host_id) {
                    tw.hwnd = win_hwnd;
                    tw.picture = pic;
                    tw.toolbar_hwnd = tb_hwnd;
                }
                host.hwnd_to_window.insert(win_hwnd.0 as isize, host_id);
                if !is_detached {
                    host.active_window = Some(host_id);
                }
            });
            set_tab_visible(&session, true);
            session.audio().set_tab_muted(false);
            if unsafe { GetForegroundWindow() == win_hwnd } {
                on_window_activated(win_hwnd);
            } else if let Some(tc) = session.tab_clipboard.get() {
                tc.activate_if_unowned();
            }
            Ok(())
        }
        Err(e) => {
            TAB_HOST.with_borrow_mut(|host| {
                if let Some(host) = host.as_mut() {
                    host.ctx_to_window.remove(&ctx_ptr);
                    host.windows.remove(&host_id);
                    let _ = host.workspace.close_session(sid);
                }
            });
            let hwnd = HWND(session.window.load(Ordering::Acquire) as *mut _);
            if !hwnd.is_invalid() {
                unsafe { let _ = DestroyWindow(hwnd); }
            }
            Err(e)
        }
    }
}

pub(super) fn select_tab_on_ui(id: SessionId) {
    let transition = TAB_HOST.with_borrow_mut(|host| {
        let host = host.as_mut()?;
        let host_id = host.workspace.window_for(id)?;
        let prev_id = host.workspace.group(host_id)?.active();
        if prev_id == Some(id) {
            return None;
        }
        let prev = prev_id.and_then(|pid| host.workspace.session(pid).cloned());
        let next = host.workspace.session(id)?.clone();
        let tab_win = host.windows.get(&host_id)?;
        Some((host_id, prev, next, tab_win.ui.clone(), tab_win.hwnd, tab_win.picture, tab_win.render_host.clone()))
    });
    let Some((host_id, prev, next, ui, win_hwnd, pic_hwnd, render_host)) = transition else { return };
    if let Some(prev) = prev {
        deactivate_tab_on_ui(ui.clone(), prev);
    }
    TAB_HOST.with_borrow_mut(|host| {
        if let Some(host) = host.as_mut() {
            let _ = host.workspace.select(id);
            host.active_window = Some(host_id);
        }
    });
    activate_tab_on_ui(ui, win_hwnd, pic_hwnd, render_host, next);
}

pub(super) fn reorder_tab_on_ui(host_id: HostWindowId, from: usize, to: usize) {
    let repaint = TAB_HOST.with_borrow_mut(|host| {
        let host = host.as_mut()?;
        let id = *host.workspace.group(host_id)?.tabs().get(from)?;
        if !host.workspace.place(id, host_id, to) {
            return None;
        }
        let active = host.workspace.group(host_id)?.active()?;
        let session = host.workspace.session(active)?.clone();
        let tab_win = host.windows.get(&host_id)?;
        Some((tab_win.ui.clone(), tab_win.hwnd, session))
    });
    if let Some((ui, win_hwnd, session)) = repaint {
        with_ui_and_session(ui, session, || {
            invalidate_caption(win_hwnd);
            crate::toolbar::refresh();
        });
    }
}

pub(super) fn detach_tab_on_ui(id: SessionId, pos: Option<(POINT, POINT, u32)>) {
    let prep = TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        let src_host = host.workspace.window_for(id)?;
        if host.workspace.group(src_host)?.tabs().len() <= 1 {
            return None;
        }
        let session = host.workspace.session(id)?.clone();
        let src_win = host.windows.get(&src_host)?;
        let group = host.workspace.group(src_host)?;
        let old_index = group.tabs().iter().position(|sid| *sid == id)?;
        Some((src_host, session, src_win.ui.clone(), src_win.hwnd, src_win.picture, src_win.render_host.clone(),
            src_win.hevc_hint, src_win.gpu_cache.clone(), group.active()?, old_index))
    });
    let Some((src_host, session, src_ui, src_hwnd, src_pic, src_rh, hint, cache, previous, old_index)) = prep else { return };
    let was_active = previous == id;
    let old_fullscreen = session.placement.clone_full_wp();
    let old_caption = session.embedded_caption.load(Ordering::Acquire);

    if was_active {
        deactivate_tab_on_ui(src_ui.clone(), session.clone());
    }
    session.placement.set_full_wp(None);
    session.embedded_caption.store(false, Ordering::Release);
    *session.caption_snapshot.lock().unwrap() = None;

    let new_ui = Rc::new(ViewerUiCtx::new());
    let new_ctx_ptr = Rc::as_ptr(&new_ui) as isize;
    let new_host = TAB_HOST.with_borrow_mut(|host| {
        let host = host.as_mut().expect("tab host running");
        let new_host = host.workspace.new_window();
        host.workspace.place(id, new_host, 0);
        session.host_window_id.store(new_host.0, Ordering::Release);
        host.ctx_to_window.insert(new_ctx_ptr, new_host);
        host.windows.insert(new_host, TabWindow {
            id: new_host,
            hwnd: HWND::default(),
            picture: HWND::default(),
            toolbar_hwnd: HWND::default(),
            ui: new_ui.clone(),
            render_host: None,
            hevc_hint: hint,
            gpu_cache: cache.clone(),
        });
        new_host
    });

    let detach_rect = pos.and_then(|(cursor, grab, dpi)| {
        placement::detach_window_rect(src_hwnd, cursor, grab, dpi, old_fullscreen)
    });
    let fallback_client = if detach_rect.is_some() {
        (960, 540)
    } else {
        placement::scaled_fallback_client((960, 540))
    };
    let title = session.state.get().map(|s| s.title.lock().unwrap().clone()).unwrap_or_default();
    let opened = with_ui_and_session(new_ui.clone(), session.clone(), || {
        super::open_existing_session_window(&title, fallback_client, true, detach_rect)
    }).and_then(|pic| {
        // Before the first renderer request, let that request supply its actual hint and cache.
        let render = src_rh.as_ref().map(|_| crate::view::decode::RenderHost::start_for_picture(pic, hint, cache)).transpose()?;
        Ok((pic, render))
    });
    match opened {
        Ok((pic, new_rh)) => {
            let new_hwnd = HWND(session.window.load(Ordering::Acquire) as *mut _);
            let new_tb = HWND(session.toolbar.hwnd.load(Ordering::Acquire) as *mut _);
            let src_next = TAB_HOST.with_borrow_mut(|host| {
                let host = host.as_mut().expect("tab host running");
                if let Some(tw) = host.windows.get_mut(&new_host) {
                    tw.hwnd = new_hwnd;
                    tw.picture = pic;
                    tw.toolbar_hwnd = new_tb;
                    tw.render_host = new_rh.clone();
                }
                host.hwnd_to_window.insert(new_hwnd.0 as isize, new_host);
                host.active_window = Some(new_host);
                host.workspace.group(src_host)
                    .and_then(|g| g.active())
                    .and_then(|aid| host.workspace.session(aid).cloned())
            });
            activate_tab_on_ui(new_ui, new_hwnd, pic, new_rh, session);
            if let Some(next) = src_next {
                if was_active {
                    activate_tab_on_ui(src_ui, src_hwnd, src_pic, src_rh, next);
                } else {
                    refresh_tabs(src_ui, src_hwnd, next);
                }
            }
        }
        Err(e) => {
            log!("detach tab failed: {e:#}");
            let failed = HWND(session.window.load(Ordering::Acquire) as *mut _);
            session.placement.set_full_wp(old_fullscreen);
            session.embedded_caption.store(old_caption, Ordering::Release);
            TAB_HOST.with_borrow_mut(|host| {
                if let Some(host) = host.as_mut() {
                    host.ctx_to_window.remove(&new_ctx_ptr);
                    host.windows.remove(&new_host);
                    host.workspace.place(id, src_host, old_index);
                    host.workspace.select(previous);
                    if let Some(tw) = host.windows.get(&src_host) {
                        bind_session_to_window(&session, tw);
                    }
                }
            });
            if failed != src_hwnd && !failed.is_invalid() {
                unsafe { let _ = DestroyWindow(failed); }
            }
            if was_active {
                activate_tab_on_ui(src_ui, src_hwnd, src_pic, src_rh, session);
            }
        }
    }
}

pub(super) fn merge_tab_on_ui(id: SessionId, target_host: HostWindowId, index: Option<usize>) {
    let prep = TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        let src_host = host.workspace.window_for(id)?;
        if src_host == target_host || !host.windows.contains_key(&target_host) {
            return None;
        }
        let session = host.workspace.session(id)?.clone();
        let src_win = host.windows.get(&src_host)?;
        let dst_win = host.windows.get(&target_host)?;
        let src_group = host.workspace.group(src_host)?;
        let dst_prev = host.workspace.group(target_host)?.active()
            .and_then(|pid| host.workspace.session(pid).cloned());
        Some((
            src_host,
            session,
            src_win.ui.clone(),
            src_win.hwnd,
            src_win.picture,
            src_win.render_host.clone(),
            src_group.active() == Some(id),
            src_group.tabs().len() == 1,
            dst_win.ui.clone(),
            dst_win.hwnd,
            dst_win.picture,
            dst_win.render_host.clone(),
            dst_prev,
        ))
    });
    let Some((src_host, session, src_ui, src_hwnd, src_pic, src_rh, src_was_active, src_last,
        dst_ui, dst_hwnd, dst_pic, dst_rh, dst_prev)) = prep else {
        return;
    };

    let dst_rh = match (dst_rh, dst_prev.as_ref()) {
        (None, Some(prev)) if src_rh.is_some() => {
            let sid = SessionId(prev.session_id.load(Ordering::Acquire));
            match render_host_on_ui(sid, None, None) {
                Ok(rh) => Some(rh),
                Err(e) => {
                    log!("merge tab renderer: {e:#}");
                    return;
                }
            }
        }
        (rh, _) => rh,
    };
    if src_was_active {
        deactivate_tab_on_ui(src_ui.clone(), session.clone());
        if src_last && src_ui.local.pending_reveal.get().is_none() {
            with_ui_and_session(src_ui.clone(), session.clone(), || placement::save_current_window_pref(src_hwnd));
        }
    }
    if let Some(ref prev) = dst_prev {
        session.embedded_caption.store(prev.embedded_caption.load(Ordering::Acquire), Ordering::Release);
        session.placement.set_full_wp(prev.placement.clone_full_wp());
        let boss = prev.boss_hidden.load(Ordering::Relaxed);
        session.boss_hidden.store(boss, Ordering::Relaxed);
        session.audio().set_boss_muted(boss);
        deactivate_tab_on_ui(dst_ui.clone(), prev.clone());
    }

    let (src_empty, src_next) = TAB_HOST.with_borrow_mut(|host| {
        let host = host.as_mut().expect("tab host running");
        let insert_at = index.unwrap_or_else(|| host.workspace.group(target_host).map_or(0, |g| g.tabs().len()));
        host.workspace.place(id, target_host, insert_at);
        if let Some(dst_tw) = host.windows.get(&target_host) {
            bind_session_to_window(&session, dst_tw);
        }
        host.active_window = Some(target_host);
        let src_next = host.workspace.group(src_host)
            .and_then(|g| g.active())
            .and_then(|aid| host.workspace.session(aid).cloned());
        (host.workspace.group(src_host).is_none(), src_next)
    });

    activate_tab_on_ui(dst_ui, dst_hwnd, dst_pic, dst_rh, session);
    placement::bring_to_foreground(dst_hwnd, false);
    if src_empty {
        // The source no longer has a session to dispatch WM_DESTROY to.
        // Retire the empty host directly without closing the migrated tab.
        on_window_destroyed(src_hwnd);
        if !src_hwnd.is_invalid() && unsafe { IsWindow(Some(src_hwnd)).as_bool() } {
            unsafe { let _ = DestroyWindow(src_hwnd); }
        }
    } else if let Some(next) = src_next {
        if src_was_active {
            activate_tab_on_ui(src_ui, src_hwnd, src_pic, src_rh, next);
        } else {
            refresh_tabs(src_ui, src_hwnd, next);
        }
    }
}

pub(super) fn close_session_on_ui(id: SessionId) {
    let step = TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        let host_id = host.workspace.window_for(id)?;
        let session = host.workspace.session(id)?.clone();
        let group = host.workspace.group(host_id)?;
        let tab_win = host.windows.get(&host_id)?;
        Some((host_id, session, group.active() == Some(id), group.tabs().len() == 1,
            tab_win.ui.clone(), tab_win.hwnd, tab_win.picture, tab_win.render_host.clone()))
    });
    let Some((host_id, session, was_active, last, ui, win_hwnd, pic_hwnd, render_host)) = step else { return };
    if last {
        close_window_on_ui(host_id);
        return;
    }
    if was_active {
        deactivate_tab_on_ui(ui.clone(), session.clone());
    }

    let next = TAB_HOST.with_borrow_mut(|host| {
        let host = host.as_mut()?;
        host.workspace.close_session(id)?;
        let next = host.workspace.group(host_id)?.active()?;
        host.workspace.session(next).cloned()
    });
    finish_session_closed(&session);
    if let Some(next) = next {
        if was_active {
            activate_tab_on_ui(ui, win_hwnd, pic_hwnd, render_host, next);
        } else {
            refresh_tabs(ui, win_hwnd, next);
        }
    }
}

/// Keep the workspace owner attached until WM_DESTROY saves placement and
/// tears down native state. The callback retires all remaining sessions.
pub(super) fn close_window_on_ui(host_id: HostWindowId) {
    let info = TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        let tab_win = host.windows.get(&host_id)?;
        let active = host.workspace.group(host_id)?.active()?;
        Some((tab_win.ui.clone(), tab_win.hwnd, host.workspace.session(active)?.clone()))
    });
    let Some((ui, hwnd, active)) = info else { return };
    deactivate_tab_on_ui(ui, active);
    if unsafe { IsWindow(Some(hwnd)).as_bool() } {
        if let Err(e) = unsafe { DestroyWindow(hwnd) } {
            log!("destroy viewer window failed: {e}");
        }
    } else {
        on_window_destroyed(hwnd);
    }
}

fn refresh_tabs(ui: Rc<ViewerUiCtx>, hwnd: HWND, active: Arc<WindowInstance>) {
    with_ui_and_session(ui, active, || {
        placement::place_picture(hwnd);
        invalidate_caption(hwnd);
        crate::toolbar::follow();
        crate::toolbar::refresh();
    });
}

fn reveal_session_on_ui(id: SessionId, explicit: bool) {
    if explicit {
        select_tab_on_ui(id);
    }
    let info = TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        let host_id = host.workspace.window_for(id)?;
        let tab_win = host.windows.get(&host_id)?;
        let active = host.workspace.group(host_id)?.active()?;
        let session = host.workspace.session(active)?.clone();
        Some((tab_win.ui.clone(), tab_win.hwnd, session))
    });
    let Some((ui, win_hwnd, session)) = info else { return };
    with_ui_and_session(ui, session, || {
        if !explicit {
            // Only show a newly created, still-hidden host. A later handshake must
            // respect subsequent tab choices, task switching and minimization.
            reveal_on_ui(win_hwnd);
            invalidate_caption(win_hwnd);
        } else if unsafe { IsWindowVisible(win_hwnd).as_bool() } {
            if unsafe { IsIconic(win_hwnd).as_bool() } {
                unsafe { let _ = ShowWindow(win_hwnd, SW_RESTORE); }
            }
            placement::bring_to_foreground(win_hwnd, false);
        } else {
            reveal_on_ui(win_hwnd);
        }
    });
}

fn attach_render_on_ui(id: SessionId) {
    let info = TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        let host_id = host.workspace.window_for(id)?;
        let is_active = host.workspace.group(host_id)?.active() == Some(id);
        let session = host.workspace.session(id)?.clone();
        let render_host = host.windows.get(&host_id)?.render_host.clone();
        Some((is_active, session, render_host))
    });
    let Some((is_active, session, Some(rh))) = info else { return };
    let target = session.render_target.lock().unwrap().clone();
    if let Some(rt) = &target {
        // A tab can switch after the queue's watch was initialized but before this binding.
        rt.frames.set_tab_visible(is_active);
    }
    if is_active {
        rh.set_active(ViewerWindowHandle(session), target);
    }
}

/// All lookups and creation run on the thread owning the current picture HWND.
fn render_host_on_ui(
    id: SessionId,
    hint: Option<u8>,
    cache: Option<crate::view::ViewerGpuCache>,
) -> Result<Arc<crate::view::decode::RenderHost>> {
    TAB_HOST.with_borrow_mut(|host| {
        let host = host.as_mut().ok_or_else(|| anyhow!("viewer UI stopped"))?;
        let window = host.workspace.window_for(id).ok_or_else(|| anyhow!("viewer closed"))?;
        let tw = host.windows.get_mut(&window).ok_or_else(|| anyhow!("viewer window closed"))?;
        if let Some(rh) = &tw.render_host {
            return Ok(rh.clone());
        }
        let active = host.workspace.group(window).and_then(|group| group.active())
            .and_then(|sid| host.workspace.session(sid)).ok_or_else(|| anyhow!("no active viewer"))?;
        let viewer = ViewerWindowHandle(active.clone());
        let rh = crate::view::decode::RenderHost::start_for_picture(tw.picture, hint, cache.clone())?;
        tw.hevc_hint = hint;
        tw.gpu_cache = cache;
        rh.set_active(viewer, active.render_target.lock().unwrap().clone());
        tw.render_host = Some(rh.clone());
        Ok(rh)
    })
}

pub(crate) fn current_host_window_id() -> Option<HostWindowId> {
    let cur = super::current_instance();
    let id = cur.host_window_id.load(Ordering::Acquire);
    (id != 0 && !cur.detached.is_pinned()).then_some(HostWindowId(id))
}

/// Active session and group size for UI gestures, without building labels.
pub(crate) fn current_tab_group() -> Option<(SessionId, usize)> {
    let host_id = current_host_window_id()?;
    TAB_HOST.with_borrow(|host| {
        let group = host.as_ref()?.workspace.group(host_id)?;
        Some((group.active()?, group.tabs().len()))
    })
}

/// Builds a `TabStrip` snapshot for the currently bound `TabWindow` (UI thread).
pub(crate) fn current_tab_strip() -> Option<TabStrip> {
    let Some(host_id) = current_host_window_id() else {
        // Direct `view` has a primary session but no TabWorkspace.
        let viewer = super::current_instance();
        if viewer.detached.is_pinned() || viewer.session_id.load(Ordering::Acquire) != 0 { return None; }
        let screens = super::displays::tab_monitor_labels();
        if screens.is_empty() { return None; }
        let active = SessionId(0);
        let tab = TabItem { id: active, title: super::name(), screens };
        return Some(TabStrip { tabs: vec![tab], active });
    };
    TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        let group = host.workspace.group(host_id)?;
        let active = group.active()?;
        let mut tabs = Vec::with_capacity(group.tabs().len());
        for &sid in group.tabs() {
            let s = host.workspace.session(sid)?;
            let title = s.state.get().map(|st| st.title.lock().unwrap().clone()).unwrap_or_default();
            let screens = ViewerWindowHandle(s.clone()).with(super::displays::tab_monitor_labels);
            tabs.push(TabItem { id: sid, title, screens });
        }
        Some(TabStrip { tabs, active })
    })
}

/// Resolve the gesture against the window where the press began.
fn screen_owner(id: SessionId, ctx: isize) -> Option<ViewerWindowHandle> {
    if id.0 == 0 {
        let session = super::current_instance();
        return (session.session_id.load(Ordering::Acquire) == 0).then_some(ViewerWindowHandle(session));
    }
    TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        let owner = host.workspace.window_for(id)?;
        if host.ctx_to_window.get(&ctx) != Some(&owner) { return None; }
        host.workspace.session(id).cloned().map(ViewerWindowHandle)
    })
}

pub(crate) fn can_detach_tab_monitor(id: SessionId, display_id: &str) -> bool {
    let ctx = Rc::as_ptr(&super::ui_ctx()) as isize;
    screen_owner(id, ctx).is_some_and(|owner| owner.with(|| crate::view::can_detach_screen_tab(display_id)))
}

pub(crate) fn detach_tab_monitor(id: SessionId, display_id: &str, pos: (i32, i32)) {
    let ctx = Rc::as_ptr(&super::ui_ctx()) as isize;
    if let Some(owner) = screen_owner(id, ctx) {
        owner.with(|| crate::view::detach_screen_tab(display_id, Some(pos)));
    }
}

pub(crate) fn select_tab_monitor(id: SessionId, index: usize, display_id: &str) {
    let ctx = Rc::as_ptr(&super::ui_ctx()) as isize;
    let Some(target) = screen_owner(id, ctx) else { return };
    if id.0 == 0 {
        return super::displays::select_tab_screen(index, display_id);
    }
    if !target.with(|| super::displays::tab_screen_available(index, display_id)) {
        return;
    }
    select_tab_on_ui(id);
    // Activation may dispatch native messages. Resolve the window's active session again.
    if let Some((ui, session)) = lookup_by_ctx_ptr(ctx)
        && session.session_id.load(Ordering::Acquire) == id.0
    {
        with_ui_and_session(ui, session, || super::displays::select_tab_screen(index, display_id));
    }
}

fn find_tab_owner(hwnd: HWND, mut pred: impl FnMut() -> bool) -> Option<ViewerWindowHandle> {
    if is_shared_ui_thread() {
        TAB_HOST.with_borrow(|host| {
            let host = host.as_ref()?;
            let group = host.workspace.group(*host.hwnd_to_window.get(&(hwnd.0 as isize))?)?;
            group.tabs().iter().filter_map(|&sid| host.workspace.session(sid))
                .map(|s| ViewerWindowHandle(s.clone())).find(|s| s.with(&mut pred))
        })
    } else {
        pred().then(|| ViewerWindowHandle(super::current_instance()))
    }
}

fn dock_owner_for(hwnd: HWND, child: &detached::DockChild) -> Option<ViewerWindowHandle> {
    find_tab_owner(hwnd, || child.matches())
}

pub(super) fn has_tracked_child(hwnd: HWND, source: HWND, token: u64) -> bool {
    find_tab_owner(hwnd, || detached::matches_tracked_child(source, hwnd, token)).is_some()
}

/// Shows an inline ghost screen chip inside the owning device capsule while a
/// detached display window is dragged over the parent's caption.
pub(super) fn preview_dock_at(hwnd: HWND, pt: POINT, child: detached::DockChild) {
    if super::fullscreen() || super::boss_hidden() {
        crate::toolbar::clear_dock_preview(false);
        return;
    }
    let mut client = pt;
    let mut bounds = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut bounds).is_err() || !ScreenToClient(hwnd, &mut client).as_bool() }
        || !(0..bounds.right).contains(&client.x)
        || !(0..crate::gdi::scale(hwnd)(crate::toolbar::CAPTION)).contains(&client.y)
    {
        crate::toolbar::clear_dock_preview(false);
        return;
    }
    let Some(owner) = dock_owner_for(hwnd, &child) else {
        crate::toolbar::clear_dock_preview(false);
        return;
    };
    let sid = owner.session_id();
    if !crate::toolbar::dock_caption_accepts(client, sid) {
        crate::toolbar::clear_dock_preview(false);
        return;
    }
    let Some((is_virtual, short_number)) = owner.with(|| super::displays::dock_chip_info(&child.display)) else {
        crate::toolbar::clear_dock_preview(false);
        return;
    };
    crate::toolbar::set_dock_screen_preview(
        sid.unwrap_or(SessionId(0)),
        child.display,
        is_virtual,
        short_number,
    );
}

/// The destination HWND can host multiple sessions. Match the tracked child in
/// this group only; focus changes must never redirect a proposal to another tab.
pub(super) fn dock_at(hwnd: HWND, pt: POINT, child: detached::DockChild) {
    if super::fullscreen() || super::boss_hidden() { return; }
    let mut client = pt;
    let mut bounds = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut bounds).is_err() || !ScreenToClient(hwnd, &mut client).as_bool() }
        || !(0..bounds.right).contains(&client.x) || !(0..crate::gdi::scale(hwnd)(crate::toolbar::CAPTION)).contains(&client.y) {
        return;
    }
    let Some(owner) = dock_owner_for(hwnd, &child) else { return };
    let sid = owner.session_id();
    if !crate::toolbar::dock_caption_accepts(client, sid)
        || !owner.with(|| super::displays::can_dock_display(&child.display)) { return; }
    if let Some(sid) = sid {
        reveal_session_on_ui(sid, true);
    } else {
        placement::bring_to_foreground(hwnd, false);
    }
    owner.with(|| super::displays::dock_display(child));
}

impl SessionId {
    /// Snapshot for the context menu; dispatch by stable host ID after the native menu returns.
    pub(crate) fn merge_targets(self) -> Vec<(HostWindowId, String)> {
        TAB_HOST.with_borrow(|host| {
            let Some(host) = host.as_ref() else { return Vec::new() };
            let Some(source) = host.workspace.window_for(self) else { return Vec::new() };
            let mut targets: Vec<_> = host.windows.iter().filter_map(|(&id, tw)| {
                if id == source || tw.hwnd.is_invalid() { return None; }
                let active = host.workspace.session(host.workspace.group(id)?.active()?)?;
                if active.detached.is_pinned() || active.boss_hidden.load(Ordering::Relaxed) { return None; }
                Some((id, active.state.get()?.title.lock().unwrap().clone()))
            }).collect();
            targets.sort_by_key(|(id, _)| id.0);
            targets
        })
    }
}

/// Finds another top-level `TabWindow` whose caption/tab-strip area contains `screen_pt`,
/// returning `(target_host_id, target_hwnd, insert_index)` for drag-to-merge.
pub(crate) fn find_merge_target(
    session_id: SessionId,
    screen_pt: POINT,
) -> Option<(HostWindowId, HWND, Option<usize>)> {
    TAB_HOST.with_borrow(|host| {
        let host = host.as_ref()?;
        let src_host = host.workspace.window_for(session_id)?;
        let source = host.windows.get(&src_host)?;
        let mut under = unsafe { WindowFromPoint(screen_pt) };
        if under == source.hwnd || under == source.picture {
            if host.workspace.group(src_host)?.tabs().len() != 1 { return None; }
            under = detached::first_window_below(source.hwnd, screen_pt)?;
        }
        for (&host_id, tw) in &host.windows {
            if host_id == src_host || tw.hwnd.is_invalid() {
                continue;
            }
            let Some(group) = host.workspace.group(host_id) else { continue };
            let Some(active_id) = group.active() else { continue };
            let Some(active_sess) = host.workspace.session(active_id) else { continue };
            if active_sess.detached.is_pinned() || active_sess.placement.clone_full_wp().is_some() {
                continue;
            }
            unsafe {
                if !IsWindowVisible(tw.hwnd).as_bool() || IsIconic(tw.hwnd).as_bool() {
                    continue;
                }
            }
            if under != tw.hwnd && under != tw.picture {
                continue;
            }
            let mut cr = RECT::default();
            let mut pt = screen_pt;
            unsafe {
                if GetClientRect(tw.hwnd, &mut cr).is_err() || !ScreenToClient(tw.hwnd, &mut pt).as_bool() {
                    continue;
                }
            }
            let px = crate::gdi::scale(tw.hwnd);
            let cap_h = px(crate::toolbar::CAPTION);
            if pt.x >= 0 && pt.x < cr.right && (0..cap_h).contains(&pt.y) {
                let insert_idx = crate::toolbar::drop_index_in_ui(&tw.ui.toolbar, pt.x);
                return Some((host_id, tw.hwnd, insert_idx));
            }
        }
        None
    })
}

// Public cross-thread dispatch helpers called from ViewerWindowHandle / toolbar / view.

pub(super) fn launch_session(
    session: Arc<WindowInstance>,
    state: Arc<WindowState>,
    title: String,
    client: (u32, u32),
    show: bool,
    target: OpenTarget,
) -> Result<()> {
    let host = ensure_host()?;
    let (reply, rx) = mpsc::channel();
    host.send(UiCommand::Open { session: session.clone(), state, title, client, show, target, reply })?;
    let res = rx.recv().map_err(|_| anyhow!("viewer UI host closed during open"))?;
    let lifecycle_res = res.as_ref().map(|()| ()).map_err(|e| format!("{e:#}"));
    session.lifecycle.lock().unwrap().0 = Some(lifecycle_res);
    session.lifecycle_changed.notify_all();
    if res.is_err() {
        finish_session_closed(&session);
    }
    res
}

// Queue all void tab/session lifecycle commands onto the top-level UI loop so
// WndProc callbacks never trigger synchronous DestroyWindow re-entrancy.
pub(crate) fn select_tab(id: SessionId) {
    if let Some(host) = VIEWER_UI_HOST.get() {
        let _ = host.send(UiCommand::Select(id));
    }
}

pub(crate) fn reorder_tab(host_id: HostWindowId, from: usize, to: usize) {
    if let Some(host) = VIEWER_UI_HOST.get() {
        let _ = host.send(UiCommand::Reorder { host: host_id, from, to });
    }
}

pub(crate) fn detach_tab(id: SessionId, pos: Option<(POINT, POINT, u32)>) {
    if let Some(host) = VIEWER_UI_HOST.get() {
        let _ = host.send(UiCommand::Detach { session: id, pos });
    }
}

pub(crate) fn merge_tab(id: SessionId, target: HostWindowId, index: Option<usize>) {
    if let Some(host) = VIEWER_UI_HOST.get() {
        let _ = host.send(UiCommand::Merge { session: id, target, index });
    }
}

pub(crate) fn close_session(id: SessionId) {
    if let Some(host) = VIEWER_UI_HOST.get() {
        let _ = host.send(UiCommand::CloseSession(id));
    }
}

pub(crate) fn reveal_session(id: SessionId) {
    if let Some(host) = VIEWER_UI_HOST.get() {
        let _ = host.send(UiCommand::Reveal(id));
    }
}

pub(crate) fn attach_render(id: SessionId) {
    if let Some(host) = VIEWER_UI_HOST.get() {
        let _ = host.send(UiCommand::AttachRender(id));
    }
}

pub(super) fn connected(id: SessionId) {
    if let Some(host) = VIEWER_UI_HOST.get() {
        let _ = host.send(UiCommand::Connected(id));
    }
}

pub(crate) fn clipboard_bound(id: SessionId) {
    if let Some(host) = VIEWER_UI_HOST.get() {
        let _ = host.send(UiCommand::ClipboardBound(id));
    }
}

pub(crate) fn render_host(
    session: SessionId,
    hint: Option<u8>,
    cache: Option<crate::view::ViewerGpuCache>,
) -> Result<Arc<crate::view::decode::RenderHost>> {
    if is_shared_ui_thread() {
        return render_host_on_ui(session, hint, cache);
    }
    let (reply, rx) = mpsc::channel();
    ensure_host()?.send(UiCommand::GetRenderHost { session, hint, cache, reply })?;
    rx.recv().map_err(|_| anyhow!("viewer UI stopped during renderer creation"))?
}
