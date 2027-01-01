//! Public toolbar API, window creation, input/action dispatch, timers, and Win32 window procs.

use std::{
    collections::HashSet,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{ClientToScreen, ScreenToClient, ValidateRect},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
                TrackMouseEvent,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, w},
};

use super::*;
use crate::window::invalidate_caption;
use crate::{
    audio, gdi,
    i18n::tr,
    log,
    proto::{Msg, VDISP_KIND_PERSISTENT},
    quality, theme,
    vdisplay::{DEFAULT_HEIGHT, DEFAULT_HZ, DEFAULT_WIDTH},
    view::actions as viewer_actions,
    window,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_APP_DISPLAY_RESTORED: u32 = WM_APP + 4;
const WM_APP_FILES_SENT: u32 = WM_APP + 5;
pub(crate) const WM_APP_TAB_PREVIEW: u32 = WM_APP + 65;

fn apply_merge_preview_step(
    bar_hwnd: HWND,
    owner: HWND,
    proxy_hwnd: HWND,
    full: bool,
    need_timer: bool,
    show_proxy: bool,
) {
    if !bar_hwnd.is_invalid() {
        unsafe {
            if need_timer {
                SetTimer(Some(bar_hwnd), TIMER_MERGE_ANIM, 16, None);
            } else {
                let _ = KillTimer(Some(bar_hwnd), TIMER_MERGE_ANIM);
            }
        }
    }
    if full {
        hide_caption_proxy(proxy_hwnd);
        if !bar_hwnd.is_invalid() {
            sync_ui(bar_hwnd, SyncDirty::BAR_AND_TIP);
        }
    } else {
        invalidate_caption(owner);
        if show_proxy {
            paint_caption_proxy(owner, proxy_hwnd);
        } else {
            hide_caption_proxy(proxy_hwnd);
        }
    }
}

/// Applies a transient insertion marker on the receiving window only. The
/// marker is UI state and is never consulted by merge/reorder commit paths.
pub(crate) fn set_tab_drop_preview(index: Option<usize>, snap_clear: bool) {
    let now = Instant::now();
    let bar_hwnd = toolbar();
    let action = with(|s| {
        let snap_clear = index.is_none() && snap_clear;
        if s.merge_preview == index
            && !snap_clear
            && (index.is_some() || s.merge_anim.is_none())
        {
            return None;
        }
        s.merge_preview = index;
        let mut need_timer = false;
        let mut show_proxy = false;
        match index {
            Some(idx) => {
                let meta = drag_preview_meta();
                let kind = MergePreviewKind::Tab {
                    insert_idx: idx,
                    title: meta.title,
                    screen_numbers: meta.screen_numbers,
                };
                if let Some(anim) = s.merge_anim.as_mut() {
                    anim.set_target(kind, now);
                } else {
                    s.merge_anim = Some(MergePreviewAnim::open(kind, now));
                }
                need_timer = s.merge_anim.as_ref().is_some_and(|a| !a.is_settled());
                show_proxy = !s.full;
            }
            None => {
                if snap_clear || s.merge_anim.is_none() {
                    s.merge_anim = None;
                } else if let Some(anim) = s.merge_anim.as_mut() {
                    anim.collapse(now);
                    need_timer = !anim.is_settled();
                    show_proxy = !s.full && anim.progress > 1e-4;
                }
            }
        }
        Some((s.owner, s.proxy_hwnd, s.full, need_timer, show_proxy))
    })
    .flatten();
    if let Some((owner, proxy_hwnd, full, need_timer, show_proxy)) = action {
        apply_merge_preview_step(bar_hwnd, owner, proxy_hwnd, full, need_timer, show_proxy);
    }
}

/// Shows an inline ghost screen chip inside the owning device's capsule while
/// a detached display child window is dragged over the parent's title bar.
pub(crate) fn set_dock_screen_preview(
    session_id: crate::tabs::SessionId,
    display_id: String,
    is_virtual: bool,
    short_number: String,
) {
    let now = Instant::now();
    let bar_hwnd = toolbar();
    let kind = MergePreviewKind::Screen { session_id, display_id, is_virtual, short_number };
    let action = with(|s| {
        if s.full {
            return None;
        }
        if s.merge_anim.as_ref().is_some_and(|a| a.kind == kind && a.is_opening()) {
            return None;
        }
        s.merge_preview = None;
        if let Some(anim) = s.merge_anim.as_mut() {
            anim.set_target(kind, now);
        } else {
            s.merge_anim = Some(MergePreviewAnim::open(kind, now));
        }
        let need_timer = s.merge_anim.as_ref().is_some_and(|a| !a.is_settled());
        Some((s.owner, s.proxy_hwnd, s.full, need_timer, true))
    })
    .flatten();
    if let Some((owner, proxy_hwnd, full, need_timer, show_proxy)) = action {
        apply_merge_preview_step(bar_hwnd, owner, proxy_hwnd, full, need_timer, show_proxy);
    }
}

/// Collapses or immediately clears an active display dock-back preview.
pub(crate) fn clear_dock_preview(snap_clear: bool) {
    let now = Instant::now();
    let bar_hwnd = toolbar();
    let action = with(|s| {
        let is_screen = s.merge_anim.as_ref().is_some_and(|a| matches!(a.kind, MergePreviewKind::Screen { .. }));
        if !is_screen {
            return None;
        }
        let (need_timer, show_proxy) = if snap_clear {
            s.merge_anim = None;
            (false, false)
        } else if let Some(anim) = s.merge_anim.as_mut() {
            anim.collapse(now);
            (!anim.is_settled(), !s.full && anim.progress > 1e-4)
        } else {
            (false, false)
        };
        Some((s.owner, s.proxy_hwnd, s.full, need_timer, show_proxy))
    })
    .flatten();
    if let Some((owner, proxy_hwnd, full, need_timer, show_proxy)) = action {
        apply_merge_preview_step(bar_hwnd, owner, proxy_hwnd, full, need_timer, show_proxy);
    }
}

fn animate_merge_preview(bar_hwnd: HWND) {
    let now = Instant::now();
    let step = with(|s| {
        let Some(anim) = s.merge_anim.as_mut() else {
            return (s.owner, s.proxy_hwnd, s.full, false, false);
        };
        let running = anim.advance(now);
        if !running && !anim.is_opening() && anim.progress <= 1e-4 {
            s.merge_anim = None;
            (s.owner, s.proxy_hwnd, s.full, false, false)
        } else {
            (s.owner, s.proxy_hwnd, s.full, running, !s.full)
        }
    });
    if let Some((owner, proxy_hwnd, full, running, show_proxy)) = step {
        apply_merge_preview_step(bar_hwnd, owner, proxy_hwnd, full, running, show_proxy);
    }
}

/// The latest numbers (any thread).
pub fn update(tone: Tone, badge: String, rows: Vec<(String, String)>, hold: bool) {
    let win = crate::window::current_instance();
    {
        let mut i = win.toolbar.info.lock().unwrap();
        *i = Info { tone, badge, rows };
        win.toolbar.hold.store(hold, Ordering::Relaxed);
    }
    post(WM_APP_STATS);
}

/// The session ended: `why` in red, until the window closes (any thread).
pub fn closed(why: &str) {
    let win = crate::window::current_instance();
    {
        let mut i = win.toolbar.info.lock().unwrap();
        i.tone = Tone::Bad;
        i.badge = why.to_string();
        win.toolbar.hold.store(true, Ordering::Relaxed);
    }
    post(WM_APP_STATS);
}

/// Draw again: capture, displays, title or full screen changed (any thread).
pub fn refresh() {
    post(WM_APP_UPDATE);
}

/// The session window moved or changed size.
pub fn follow() {
    post(WM_APP_FOLLOW);
}

/// Closes any open title-bar / floating-bar popup (session window's thread).
/// Also collapses an open full-screen floating bar immediately on canvas click
/// without consuming the click (only returns `true` if a popup menu was closed).
pub fn dismiss() -> bool {
    let mut stop_win_watch = false;
    let mut collapse_bar = false;
    let held = toolbar_hold_flags();
    let closed = with(|s| {
        stop_win_watch = s.monitor_menu;
        let closed = dismiss_popup_state(s);
        if s.full && s.open && !held && s.slider_drag.is_none() && s.tab_drag.is_none() {
            let now = Instant::now();
            s.started = now.checked_sub(FIRST_SHOW).unwrap_or(now);
            s.last_near = now.checked_sub(LINGER).unwrap_or(now);
            s.open = false;
            s.hover = None;
            s.pressed = None;
            s.pressed_screen_id = None;
            s.r_pressed = None;
            s.m_pressed = None;
            s.collapsed_drawn = false;
            collapse_bar = true;
        }
        closed
    })
    .unwrap_or(false);
    if collapse_bar {
        let hwnd = toolbar();
        if !hwnd.is_invalid() {
            with(|s| start_animation(hwnd, s));
        }
    }
    if closed {
        window::release_mouse_capture();
        if stop_win_watch {
            window::request_remote_windows(false);
        }
        changed();
    }
    closed
}

/// Whether any title-bar / floating-bar popup is currently open.
pub fn has_popup() -> bool {
    with(|s| s.stats || s.menu || s.audio_menu || s.files_menu || s.monitor_menu || s.more_menu)
        .unwrap_or(false)
}

pub fn set_file_transfer(target: Option<(iroh::EndpointId, crate::files::FileTransferHandle)>) {
    let win = crate::window::current_instance();
    let empty = target.is_none();
    *win.toolbar.file_peer.lock().unwrap() = target;
    if empty {
        win.toolbar.file_jobs.lock().unwrap().clear();
    }
    refresh();
}

pub fn set_file_jobs(jobs: Vec<crate::files::TransferJobSnapshot>) {
    let win = crate::window::current_instance();
    *win.toolbar.file_jobs.lock().unwrap() = jobs;
    refresh();
}

pub fn send_files(sources: Vec<std::path::PathBuf>) {
    if sources.is_empty() {
        return;
    }
    let win = crate::window::current_instance();
    let target = win.toolbar.file_peer.lock().unwrap().clone();
    if !crate::viewer_menu::files_caps(window::input(), target.is_some()).can_send {
        return;
    }
    if let Some((peer, handle)) = target {
        let _ = handle.request(crate::files::FileCommand::Send { peer, sources });
        post(WM_APP_FILES_SENT);
    }
}

fn pick_files_async(owner: HWND) {
    let owner_raw = owner.0 as isize;
    let win_handle = crate::window::bound_handle();
    std::thread::spawn(move || {
        let Ok(paths) = pick_windows_files(owner_raw) else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        if let Some(w) = win_handle {
            w.with(|| send_files(paths));
        }
    });
}

fn pick_windows_files(owner: isize) -> anyhow::Result<Vec<std::path::PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows::Win32::{
        Foundation::ERROR_CANCELLED,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FileOpenDialog,
            IFileOpenDialog, SIGDN_FILESYSPATH,
        },
    };

    unsafe {
        let coinit = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let res = (|| -> anyhow::Result<Vec<PathBuf>> {
            let picker: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            picker.SetOptions(
                picker.GetOptions()?
                    | FOS_FORCEFILESYSTEM
                    | FOS_NOCHANGEDIR
                    | FOS_ALLOWMULTISELECT,
            )?;
            if let Err(e) = picker.Show((owner != 0).then_some(HWND(owner as *mut _))) {
                if e.code() == ERROR_CANCELLED.to_hresult() {
                    return Ok(Vec::new());
                }
                return Err(e.into());
            }
            let items = picker.GetResults()?;
            let mut out = Vec::new();
            for i in 0..items.GetCount()? {
                let raw = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let mut len = 0usize;
                while *raw.0.add(len) != 0 {
                    len += 1;
                }
                let s = OsString::from_wide(std::slice::from_raw_parts(raw.0, len));
                CoTaskMemFree(Some(raw.0 as *const _));
                out.push(PathBuf::from(s));
            }
            Ok(out)
        })();
        if coinit {
            CoUninitialize();
        }
        res
    }
}

pub fn on_no_display_changed(on: bool) {
    post(if on { WM_APP_UPDATE } else { WM_APP_DISPLAY_RESTORED });
}

pub fn on_privacy_changed() {
    post(WM_APP_UPDATE);
    if let Some(owner) = with(|s| (!s.full).then_some(s.owner)).flatten()
        && !owner.0.is_null()
    {
        invalidate_caption(owner);
    }
}

pub fn wants_keyboard() -> bool {
    with(|s| {
        s.tab_drag.is_some()
            || (((s.monitor_menu && s.mon_view == MonView::Create)
                || (window::no_display() && s.no_disp_create_open))
                && s.mon_preset == MonPreset::Custom && s.mon_field.is_some())
    })
    .unwrap_or(false)
}

pub fn has_modal_popup() -> bool {
    window::no_display()
}

pub fn on_char(ch: char) {
    if !ch.is_ascii_digit() {
        return;
    }
    let updated = with(|s| {
        if s.tab_drag.is_some() { return false; }
        let Some(field) = s.mon_field else { return false };
        let (buf, max_len) = match field {
            CreateField::Width => (&mut s.mon_w_buf, 4),
            CreateField::Height => (&mut s.mon_h_buf, 4),
            CreateField::Hz => (&mut s.mon_hz_buf, 3),
        };
        if buf.len() < max_len {
            buf.push(ch);
            true
        } else {
            false
        }
    })
    .unwrap_or(false);
    if updated {
        changed();
    }
}

pub fn on_key(vk: u32) {
    // The floating bar doesn't take keyboard focus. Both picture and owner
    // forward local keys here; cancel through the same path as capture loss.
    if let Some(owner) = with(|s| s.tab_drag.is_some().then_some(s.owner)).flatten() {
        if vk == 0x1B {
            let _ = strip_mouse(owner, WM_CANCELMODE, LPARAM(0), false);
        }
        return;
    }
    let effect = with(|s| {
        let field = s.mon_field?;
        match vk {
            0x08 => {
                // VK_BACK
                let buf = match field {
                    CreateField::Width => &mut s.mon_w_buf,
                    CreateField::Height => &mut s.mon_h_buf,
                    CreateField::Hz => &mut s.mon_hz_buf,
                };
                buf.pop();
                Some(MonEffect::Refresh)
            }
            0x09 => {
                // VK_TAB
                s.mon_field = Some(match field {
                    CreateField::Width => CreateField::Height,
                    CreateField::Height => CreateField::Hz,
                    CreateField::Hz => CreateField::Width,
                });
                Some(MonEffect::Refresh)
            }
            0x0D => Some(run_mon_action(s, MonAction::CreateSubmit)),
            0x1B => {
                // VK_ESCAPE
                s.mon_field = None;
                Some(MonEffect::Refresh)
            }
            _ => None,
        }
    }).flatten();
    if let Some(effect) = effect {
        effect.dispatch();
    }
}

pub(crate) fn open(owner: HWND) -> windows::core::Result<()> {
    let win = crate::window::current_instance();
    let native_ctx = crate::window::ui_ctx();
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let bar_class = w!("remote-control-toolbar");
        let pop_class = w!("remote-control-toolbar-pop");
        let tip_class = w!("remote-control-toolbar-tip");
        let tab_class = w!("remote-control-toolbar-tab");
        let proxy_class = w!("remote-control-toolbar-proxy");
        let arrow = LoadCursorW(None, IDC_ARROW)?;
        for (cls, proc, cur) in [
            (bar_class, Some(wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), Some(arrow)),
            (pop_class, Some(pop_wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), Some(arrow)),
            (tip_class, Some(tip_wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), None),
            (tab_class, Some(tab_wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), None),
            (proxy_class, Some(tip_wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), None),
        ] {
            let wc = WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: inst.into(),
                lpszClassName: cls,
                hCursor: cur.unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
        }
        let glass_style = WS_POPUP | WS_CLIPCHILDREN;
        let glass_ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            glass_ex,
            bar_class,
            &HSTRING::from("remote control toolbar"),
            glass_style,
            0,
            0,
            10,
            10,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )?;
        let pop_hwnd = CreateWindowExW(
            glass_ex,
            pop_class,
            &HSTRING::from("remote control menu"),
            glass_style,
            0,
            0,
            10,
            10,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )?;
        let tip_hwnd = CreateWindowExW(
            glass_ex | WS_EX_TRANSPARENT,
            tip_class,
            &HSTRING::from(""),
            glass_style,
            0,
            0,
            10,
            10,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )?;
        let tab_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            tab_class,
            &HSTRING::from(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )?;
        let proxy_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW,
            proxy_class,
            &HSTRING::from(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(inst.into()),
            None,
        )?;

        let now = Instant::now();
        native_ctx.toolbar.state.replace(Some(State {
            owner,
            full: false,
            started: now,
            t: 0.0,
            open: false,
            last_frame: now,
            last_near: now,
            held: false,
            tip_at: None,
            hide_at: None,
            files_autoclose_at: None,
            files_autoclose_armed: false,
            files_hover: false,
            measure_dc: None,
            stats: false,
            menu: false,
            audio_menu: false,
            files_menu: false,
            files_scroll: 0,
            files_wheel_remainder: 0,
            monitor_menu: false,
            more_menu: false,
            more_guide: false,
            mon_view: MonView::List,
            no_disp_create_open: false,
            mon_preset: MonPreset::Follow,
            mon_w_buf: DEFAULT_WIDTH.to_string(),
            mon_h_buf: DEFAULT_HEIGHT.to_string(),
            mon_hz_buf: DEFAULT_HZ.to_string(),
            mon_field: None,
            mon_synced_dev: String::new(),
            mon_hits: Vec::new(),
            mon_closing: HashSet::new(),
            mon_hover: None,
            mon_pressed: None,
            sliders: Vec::new(),
            slider_hover: None,
            slider_drag: None,
            hover: None,
            pressed: None,
            pressed_screen_id: None,
            r_pressed: None,
            m_pressed: None,
            tip_shown: false,
            caption: Vec::new(),
            screen_keys: Vec::new(),
            tab_slots: Vec::new(),
            tab_viewport: TabViewport::default(),
            moving_single: false,
            in_nc_move: false,
            moving_merge_target: None,
            tab_drag: None,
            merge_preview: None,
            merge_anim: None,
            bar_hits: Vec::new(),
            pop_hwnd,
            tip_hwnd,
            tab_hwnd,
            proxy_hwnd,
            bar_gpu_glass: false,
            pop_gpu_glass: false,
            tip_gpu_glass: false,
            last_light: theme::viewer_light(),
            last_trans: theme::transparency_enabled(),
            parts: Vec::new(),
            bar_screen: RECT::default(),
            panel_screen: None,
            cascade: CascadeState::new(),
            tip_text: String::new(),
            tab_x_ratio: 0.5,
            tab_hover: false,
            tab_pressed: false,
            tab_dragging: false,
            tab_drag_start_x: 0,
            tab_drag_start_ratio: 0.5,
            collapsed_drawn: false,
            collapsed_geom: (0, 0, 0, 0),
            last_stats_bar: None,
            last_stats_tabs: Vec::new(),
        }));
        win.toolbar.hwnd.store(hwnd.0 as isize, Ordering::Relaxed);
        if window::no_display() {
            post(WM_APP_UPDATE);
        }
        Ok(())
    }
}

/// Something shown changed: sync floating glass windows and, in windowed mode, repaint the title bar.
fn changed() {
    let hwnd = toolbar();
    sync_ui(hwnd, SyncDirty::ALL);
    if let Some((owner, full)) = with(|s| (s.owner, s.full))
        && !full
    {
        invalidate_caption(owner);
    }
    window::sync_tsf_active();
}

/// Hovering onto or off a cascading submenu: relayout and repaint only `pop_hwnd`,
/// reusing the cached item tree without repainting the bar or title bar.
fn cascade_layout_changed() {
    with(|s| s.cascade.reuse_items_once = true);
    sync_ui(toolbar(), SyncDirty { bar: false, pop: true, tip: false });
}

/// Keep static menus out of periodic repaints. The connection badge can also
/// appear inside More when the window is too narrow for it.
fn stats_changed() {
    let win = crate::window::current_instance();
    let hwnd = toolbar();
    let sig = {
        let i = win.toolbar.info.lock().unwrap();
        (i.tone, if i.badge.is_empty() { tr("正在连接…", "Connecting…").to_owned() } else { i.badge.clone() }, win.toolbar.hold.load(Ordering::Relaxed))
    };
    let tabs_sig = window::current_tab_strip().map(|strip| strip.tabs).unwrap_or_default();
    let (owner, full, bar_changed, stats_open) = with(|s| {
        let bar_changed = s.last_stats_bar.as_ref() != Some(&sig) || s.last_stats_tabs != tabs_sig;
        s.last_stats_bar = Some(sig);
        s.last_stats_tabs = tabs_sig;
        let badge_in_more = s.more_menu && !s.more_guide && !s.shows_part(Part::Badge);
        (s.owner, s.full, bar_changed, s.stats || (bar_changed && badge_in_more))
    })
    .unwrap_or((HWND::default(), false, true, false));
    if bar_changed || stats_open {
        sync_ui(hwnd, SyncDirty { bar: full && bar_changed, pop: stats_open, tip: false });
        if !full && bar_changed && !owner.0.is_null() {
            invalidate_caption(owner);
        }
    }
}

fn is_client_hot(k: Hot) -> bool {
    matches!(k, Hot::Part(_) | Hot::Tab(_) | Hot::Screen(..) | Hot::TabClose(_) | Hot::TabAdd)
}

impl State {
    pub(super) fn press_hot(&mut self, hot: Option<Hot>) {
        self.pressed = hot;
        self.pressed_screen_id = match hot {
            Some(key @ Hot::Screen(..)) => self.screen_keys.iter()
                .find(|(k, _)| *k == key)
                .map(|(_, id)| id.clone()),
            _ => None,
        };
    }

    pub(super) fn take_click(&mut self, under_pointer: Option<Hot>) -> Option<(Hot, Option<String>)> {
        let screen_id = self.pressed_screen_id.take();
        let hot = self.pressed.take().filter(|k| Some(*k) == under_pointer)?;
        if let Hot::Screen(..) = hot {
            let id = screen_id.as_ref()?;
            if !self.screen_keys.iter().any(|(k, current)| *k == hot && current == id) {
                return None;
            }
        }
        Some((hot, screen_id))
    }
}

// Dispatch after releasing the toolbar borrow: changing a tab can synchronously repaint it.
fn activate_click(hit: Option<(Hot, Option<String>)>) {
    let Some((hot, screen_id)) = hit else { return };
    match hot {
        Hot::Part(part) => act(part),
        Hot::Tab(id) => window::select_tab(id),
        Hot::Screen(session, index) => {
            if let Some(id) = screen_id {
                window::select_tab_monitor(session, index, &id);
            }
        }
        Hot::TabClose(id) => window::close_session(id),
        Hot::TabAdd => crate::lobby::focus_window(),
        Hot::Min | Hot::Max | Hot::Close => {}
    }
}

pub(super) fn drop_index_from_slots(
    slots: &[(usize, crate::tabs::SessionId, RECT)],
    client_x: i32,
) -> usize {
    drop_index_from_slots_with_hysteresis(slots, client_x, None, 0)
}

pub(super) fn drop_index_from_slots_with_hysteresis(
    slots: &[(usize, crate::tabs::SessionId, RECT)],
    client_x: i32,
    active_preview: Option<usize>,
    hysteresis_px: i32,
) -> usize {
    let hyst = hysteresis_px.max(0);
    for &(idx, _, r) in slots {
        let mid = (r.left + r.right) / 2;
        let threshold = match active_preview {
            Some(cur) if cur == idx => mid + hyst,
            Some(cur) if cur == idx + 1 => mid - hyst,
            _ => mid,
        };
        if client_x < threshold {
            return idx;
        }
    }
    slots.last().map_or(0, |(idx, _, _)| idx + 1)
}

pub(crate) fn drop_index_in_ui(ui: &ToolbarUi, client_x: i32) -> Option<usize> {
    let guard = ui.state.try_borrow().ok()?;
    let st = guard.as_ref()?;
    if st.tab_slots.is_empty() {
        return None;
    }
    let hyst = gdi::scale(st.owner)(MERGE_HYSTERESIS_DP);
    Some(drop_index_from_slots_with_hysteresis(&st.tab_slots, client_x, st.merge_preview, hyst))
}

fn open_tab_context_menu(hwnd: HWND, session_id: crate::tabs::SessionId, client_pt: POINT) {
    let mut pt = client_pt;
    unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
        let Ok(menu) = CreatePopupMenu() else { return };
        let can_detach = window::current_tab_group().is_some_and(|(_, count)| count >= 2);
        if can_detach {
            let move_label = HSTRING::from(tr("移到新窗口", "Move to new window"));
            let _ = AppendMenuW(menu, MF_STRING, 1, &move_label);
        }
        let targets = session_id.merge_targets();
        for (i, (_, title)) in targets.iter().enumerate() {
            let label = HSTRING::from(format!("{} · {}", tr("合并至", "Merge into"), title.replace('&', "&&")));
            let _ = AppendMenuW(menu, MF_STRING, 3 + i, &label);
        }
        let close_label = HSTRING::from(tr("关闭标签页", "Close tab"));
        let _ = AppendMenuW(menu, MF_STRING, 2, &close_label);
        let cmd = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_TOPALIGN).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        )
        .0 as u32;
        let _ = DestroyMenu(menu);
        match cmd {
            1 => window::detach_tab(session_id, Some((pt, POINT::default(), GetDpiForWindow(hwnd)))),
            2 => window::close_session(session_id),
            n if n >= 3 => {
                if let Some((target, _)) = targets.get((n - 3) as usize) {
                    window::merge_tab(session_id, *target, None);
                }
            }
            _ => {}
        }
    }
}

fn caption_at(x: i32, y: i32) -> Option<Hot> {
    with(|s| s.caption.iter().find(|(_, r)| gdi::inside(r, x, y)).map(|(k, _)| *k)).flatten()
}

/// What the title bar has at (`x`, `y`) in client pixels, for WM_NCHITTEST:
/// the controls are client area, the rest drags the window.
pub fn caption_hit(x: i32, y: i32) -> u32 {
    match caption_at(x, y) {
        Some(k) if is_client_hot(k) => HTCLIENT,
        Some(Hot::Min) => HTMINBUTTON,
        Some(Hot::Max) => HTMAXBUTTON,
        Some(Hot::Close) => HTCLOSE,
        None | Some(_) => HTCAPTION,
    }
}

pub(crate) fn drop_caption_accepts(pt: POINT) -> bool {
    with(|s| {
        if s.full {
            return true;
        }
        let session = crate::window::current_instance().session_id.load(Ordering::Acquire);
        let monitor = crate::window::monitors().0;
        match s.caption.iter().find(|(_, r)| gdi::inside(r, pt.x, pt.y)).map(|(hot, _)| *hot) {
            None => true,
            Some(Hot::Tab(id)) => id.0 == session,
            Some(Hot::Screen(id, index)) => id.0 == session && index == monitor,
            _ => false,
        }
    })
    .unwrap_or(false)
}

pub(crate) fn dock_caption_accepts(pt: POINT, session: Option<crate::tabs::SessionId>) -> bool {
    with(|s| !s.full && match s.caption.iter().find(|(_, r)| gdi::inside(r, pt.x, pt.y)).map(|(hot, _)| hot) {
        None => true, // caption background in the window holding the owner
        Some(Hot::Tab(sid) | Hot::Screen(sid, _)) => sid.0 == session.map_or(0, |s| s.0),
        _ => false, // never a close button, toolbar action or unrelated tab
    }).unwrap_or(false)
}

fn cap_of(ht: usize) -> Option<Hot> {
    match ht as u32 {
        HTMINBUTTON => Some(Hot::Min),
        HTMAXBUTTON => Some(Hot::Max),
        HTCLOSE => Some(Hot::Close),
        _ => None,
    }
}

fn set_hover(owner: HWND, k: Option<Hot>) {
    let (changed, hide_tip) = with(|s| {
        if s.hover.map(|h| h.0) == k {
            return (false, false);
        }
        s.hover = k.map(|k| (k, Instant::now()));
        s.pressed = s.pressed.filter(|p| Some(*p) == k);
        s.r_pressed = s.r_pressed.filter(|p| Some(*p) == k);
        s.m_pressed = s.m_pressed.filter(|p| Some(*p) == k);
        (true, s.tip_shown)
    })
    .unwrap_or((false, false));
    if changed {
        with(|s| sync_timers(toolbar(), s));
        invalidate_caption(owner);
        if hide_tip {
            sync_ui(toolbar(), SyncDirty::TIP_ONLY);
        }
        if let Some(Hot::Part(p)) = k {
            hover_switch_popup(p);
        }
    }
}

fn track(hwnd: HWND, nonclient: bool) {
    let flags = if nonclient { TME_LEAVE | TME_NONCLIENT } else { TME_LEAVE };
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: flags, hwndTrack: hwnd, dwHoverTime: 0 };
    unsafe {
        let _ = TrackMouseEvent(&mut t);
    }
}

/// A wheel message can be delivered to the focused picture even when
/// the pointer is over the floating bar or the native caption.
pub(crate) fn scroll_tabs(wp: WPARAM, lp: LPARAM) -> bool {
    let mut p = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
    let Some((owner, full)) = with(|s| {
        let hits = if s.full {
            if s.t < 0.9 { return None; }
            p.x -= s.bar_screen.left;
            p.y -= s.bar_screen.top;
            &s.bar_hits
        } else {
            if !unsafe { ScreenToClient(s.owner, &mut p).as_bool() } { return None; }
            &s.caption
        };
        let over_tab = hits.iter().any(|(hot, r)| {
            matches!(hot, Hot::Tab(_) | Hot::TabClose(_) | Hot::Screen(..)) && gdi::inside(r, p.x, p.y)
        });
        if !over_tab { return None; }
        s.tab_viewport.scroll((wp.0 >> 16) as i16);
        s.hover = None;
        Some((s.owner, s.full))
    }).flatten() else { return false };
    if full {
        sync_ui(toolbar(), SyncDirty::BAR_AND_TIP);
    } else {
        invalidate_caption(owner);
    }
    true
}

// Use the same threshold and final coordinates on MOVE and UP: Windows can
// coalesce the last move, including a return from outside the bar.
fn update_strip_drag(
    drag: &mut TabDragState, slots: &[(usize, crate::tabs::SessionId, RECT)], hwnd: HWND, bar: bool, p: POINT, sp: POINT,
) {
    drag.last_screen = sp;
    let dy = (sp.y - drag.start_screen.y).abs();
    let thresh_y = unsafe { GetSystemMetrics(SM_CYDRAG) }.max(4);
    drag.active |= dy >= thresh_y
        || (sp.x - drag.start_screen.x).abs() >= unsafe { GetSystemMetrics(SM_CXDRAG) }.max(4);
    if !drag.active { return; }

    let px = gdi::scale(hwnd);
    if drag.display_id.is_some() {
        let mut bounds = RECT::default();
        drag.detached_zone = unsafe { GetClientRect(hwnd, &mut bounds) }.is_ok() && {
            let h = if bar { bounds.bottom } else { px(CAPTION) };
            let pad = px(8);
            !gdi::inside(&rect(-pad, -pad, bounds.right + pad, h + pad), p.x, p.y)
        };
    } else {
        let detach_y = px(CAPTION + 16).max(thresh_y * 3);
        let mut bounds = RECT::default();
        let outside_caption = unsafe { GetClientRect(hwnd, &mut bounds) }.is_ok() && {
            let h = if bar { bounds.bottom } else { px(CAPTION) };
            let pad = px(12);
            pointer_outside_caption(p, bounds, h, pad)
        };
        // A tab drag is detached as soon as the pointer leaves either edge of the
        // title bar.  Checking only Y made a horizontal pull accidentally reorder.
        drag.detached_zone = dy >= detach_y || outside_caption;
        drag.drop_index = drop_index_from_slots(slots, p.x);
    }
}

pub(super) fn pointer_outside_caption(p: POINT, bounds: RECT, caption_h: i32, pad: i32) -> bool {
    !gdi::inside(&rect(-pad, -pad, bounds.right + pad, caption_h + pad), p.x, p.y)
}

fn publish_drag_preview_meta(session_id: crate::tabs::SessionId) {
    let meta = window::current_tab_strip()
        .and_then(|strip| {
            strip.tabs.into_iter().find(|t| t.id == session_id).map(|t| DragPreviewMeta {
                title: t.title,
                screen_numbers: t.screens.into_iter().map(|s| s.short_number).collect(),
            })
        })
        .unwrap_or_default();
    set_drag_preview_meta(meta);
}

fn update_merge_preview(session_id: crate::tabs::SessionId, screen: POINT) {
    let next = with(|s| {
        let drag = s.tab_drag.as_ref()?;
        if !drag.active || drag.display_id.is_some() { return Some(None); }
        Some(window::find_merge_target(session_id, screen).map(|(_, hwnd, idx)| (hwnd, idx)))
    }).flatten().flatten();
    let changed = with(|s| {
        let drag = s.tab_drag.as_mut()?;
        let old = drag.merge_target.map(|hwnd| (hwnd, drag.merge_index));
        if old.as_ref().map(|(hwnd, index)| (hwnd.0, *index))
            == next.as_ref().map(|(hwnd, index)| (hwnd.0, *index)) {
            return None;
        }
        drag.merge_target = next.map(|(hwnd, _)| hwnd);
        drag.merge_index = next.and_then(|(_, index)| index);
        Some((old.map(|(hwnd, _)| hwnd), next))
    }).flatten();
    let Some((old, new)) = changed else { return; };
    if let Some(hwnd) = old && old != new.map(|(h, _)| h) {
        unsafe { let _ = PostMessageW(Some(hwnd), WM_APP_TAB_PREVIEW, WPARAM(usize::MAX), LPARAM(0)); }
    }
    if let Some((hwnd, index)) = new {
        publish_drag_preview_meta(session_id);
        let value = index.unwrap_or(usize::MAX - 1);
        unsafe { let _ = PostMessageW(Some(hwnd), WM_APP_TAB_PREVIEW, WPARAM(value), LPARAM(0)); }
    }
}

pub(super) fn clear_merge_preview(drag: &TabDragState, snap: bool) {
    if let Some(hwnd) = drag.merge_target {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_TAB_PREVIEW, WPARAM(usize::MAX), LPARAM(isize::from(snap)));
        }
    }
}

fn update_single_move_preview(session_id: crate::tabs::SessionId, screen: POINT) {
    let next = window::find_merge_target(session_id, screen).map(|(_, hwnd, idx)| (hwnd, idx));
    let changed = with(|s| {
        let old = s.moving_merge_target;
        if old.as_ref().map(|(h, i)| (h.0, *i)) == next.as_ref().map(|(h, i)| (h.0, *i)) {
            return None;
        }
        s.moving_merge_target = next;
        Some((old.map(|(h, _)| h), next))
    })
    .flatten();
    let Some((old, new)) = changed else { return; };
    if let Some(hwnd) = old && old != new.map(|(h, _)| h) {
        unsafe { let _ = PostMessageW(Some(hwnd), WM_APP_TAB_PREVIEW, WPARAM(usize::MAX), LPARAM(0)); }
    }
    if let Some((hwnd, index)) = new {
        publish_drag_preview_meta(session_id);
        let value = index.unwrap_or(usize::MAX - 1);
        unsafe { let _ = PostMessageW(Some(hwnd), WM_APP_TAB_PREVIEW, WPARAM(value), LPARAM(0)); }
    }
}

fn clear_single_move_preview(snap: bool) {
    if let Some((hwnd, _)) = with(|s| s.moving_merge_target.take()).flatten() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_TAB_PREVIEW, WPARAM(usize::MAX), LPARAM(isize::from(snap)));
        }
    }
}

fn strip_mouse(hwnd: HWND, msg: u32, lp: LPARAM, bar: bool) -> Option<LRESULT> {
    let point = || POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
    let screen_point = |mut p| {
        unsafe { let _ = ClientToScreen(hwnd, &mut p); }
        p
    };
    let client_at = || {
        if bar {
            with(|s| bar_hot_at(s, lp)).flatten()
        } else {
            let p = point();
            caption_at(p.x, p.y)
        }
    };
    let redraw = |target, full| {
        if full { sync_ui(target, SyncDirty::BAR_AND_TIP); } else { invalidate_caption(target); }
    };
    match msg {
        WM_MOUSEMOVE => {
            let p = point();
            let dirty = with(|s| {
                let drag = s.tab_drag.as_mut()?;
                let prev = (drag.active, drag.detached_zone, drag.drop_index);
                update_strip_drag(drag, &s.tab_slots, hwnd, bar, p, screen_point(p));
                Some(prev != (drag.active, drag.detached_zone, drag.drop_index))
            }).flatten()?;
            if dirty { redraw(hwnd, bar); }
            if let Some(session_id) = with(|s| s.tab_drag.as_ref().map(|drag| drag.session_id)).flatten() {
                update_merge_preview(session_id, screen_point(p));
            }
            if with(|s| s.tab_drag.as_ref().is_some_and(|drag| drag.active)).unwrap_or(false) {
                let bar_hwnd = toolbar();
                if !bar_hwnd.is_invalid() {
                    sync_ui(bar_hwnd, SyncDirty::MOVE_ONLY);
                }
            }
            Some(LRESULT(0))
        }
        WM_MOUSELEAVE | super::WM_NCMOUSELEAVE if with(|s| s.tab_drag.is_some()).unwrap_or(false) => Some(LRESULT(0)),
        WM_LBUTTONDOWN => {
            let p = point();
            let k = client_at();
            let press = with(|s| {
                s.press_hot(k);
                let (session_id, display_id, drop_index) = match k? {
                    Hot::Tab(id) => {
                        let &(i, _, _) = s.tab_slots.iter().find(|(_, sid, _)| *sid == id)?;
                        (id, None, i)
                    }
                    Hot::Screen(id, _) => {
                        let display = s.pressed_screen_id.as_ref()?;
                        if !window::can_detach_tab_monitor(id, display) { return None; }
                        (id, Some(display.clone()), 0)
                    }
                    _ => return None,
                };
                let grab_offset = s.tab_slots.iter()
                    .find(|(_, sid, _)| *sid == session_id)
                    .map(|(_, _, r)| POINT { x: p.x - r.left, y: p.y - r.top })
                    .unwrap_or_default();
                Some((s.owner, TabDragState {
                    session_id, display_id, start_screen: screen_point(p),
                    last_screen: screen_point(p), grab_offset,
                    merge_target: None, merge_index: None,
                    active: false, detached_zone: false, drop_index,
                }))
            }).flatten();
            if let Some((owner, drag)) = press {
                unsafe {
                    if bar && drag.display_id.is_some() { let _ = SetForegroundWindow(owner); }
                    SetCapture(hwnd);
                }
                with(|s| s.tab_drag = Some(drag));
                if window::input() && window::captured() {
                    // The local drag now owns keys; don't strand an already-held remote modifier.
                    window::release_remote_keys();
                }
            }
            redraw(hwnd, bar);
            Some(LRESULT(0))
        }
        WM_LBUTTONUP => {
            let p = point();
            let k = client_at();
            let sp = screen_point(p);
            let (hit, drag) = with(|s| {
                let drag = s.tab_drag.take().map(|mut drag| {
                    update_strip_drag(&mut drag, &s.tab_slots, hwnd, bar, p, sp);
                    s.hover = k.filter(|h| is_client_hot(*h)).map(|h| (h, Instant::now()));
                    let from = s.tab_slots.iter().find(|(_, id, _)| *id == drag.session_id).map(|(i, _, _)| *i);
                    (drag, from)
                });
                (s.take_click(k), drag)
                }).unwrap_or_default();
            let merge_commit = drag
                .as_ref()
                .filter(|(d, _)| d.active && d.display_id.is_none())
                .and_then(|(d, _)| window::find_merge_target(d.session_id, sp));
            if let Some((drag, _)) = &drag { clear_merge_preview(drag, merge_commit.is_some()); }
            // WM_CAPTURECHANGED is synchronous. Clear the press and release the borrow first.
            if drag.is_some() && unsafe { GetCapture() == hwnd } {
                unsafe { let _ = ReleaseCapture(); }
            }
            redraw(hwnd, bar);
            if drag.is_some() && !bar {
                let bar_hwnd = toolbar();
                if !bar_hwnd.is_invalid() {
                    sync_ui(bar_hwnd, SyncDirty::MOVE_ONLY);
                }
            }
            let had_drag = drag.is_some();
            if let Some((drag, from)) = drag
                && drag.active
            {
                if let Some(display_id) = drag.display_id {
                    if drag.detached_zone {
                        window::detach_tab_monitor(drag.session_id, &display_id, (sp.x, sp.y));
                    }
                } else if let Some((target_win, _, drop_idx)) = merge_commit {
                    window::merge_tab(drag.session_id, target_win, drop_idx);
                } else if drag.detached_zone {
                    window::detach_tab(
                        drag.session_id,
                        Some((sp, drag.grab_offset, unsafe { GetDpiForWindow(hwnd) })),
                    );
                } else if let (Some(win_id), Some(from)) = (window::current_host_window_id(), from) {
                    let raw = drag.drop_index;
                    let to = if raw > from { raw - 1 } else { raw };
                    if to != from {
                        window::reorder_tab(win_id, from, to);
                    }
                }
                window::sync_tsf_active();
                return Some(LRESULT(0));
            }
            activate_click(hit);
            if had_drag {
                window::sync_tsf_active();
            }
            Some(LRESULT(0))
        }
        WM_MBUTTONDOWN => {
            let k = client_at();
            if matches!(k, Some(Hot::Tab(_) | Hot::TabClose(_))) {
                with(|s| s.m_pressed = k);
                return Some(LRESULT(0));
            }
            None
        }
        WM_MBUTTONUP => {
            let k = client_at();
            let was = with(|s| s.m_pressed.take()).flatten();
            if let (Some(Hot::Tab(id) | Hot::TabClose(id)), true) = (was, was == k) {
                window::close_session(id);
                return Some(LRESULT(0));
            }
            None
        }
        WM_RBUTTONDOWN => {
            let k = client_at();
            if matches!(k, Some(Hot::Part(Part::Audio) | Hot::Tab(_) | Hot::TabClose(_))) {
                with(|s| s.r_pressed = k);
                return Some(LRESULT(0));
            }
            None
        }
        WM_RBUTTONUP => {
            let p = point();
            let k = client_at();
            let was = with(|s| s.r_pressed.take()).flatten();
            if was == Some(Hot::Part(Part::Audio)) && k == was && !window::detached() {
                audio::config::current().toggle_enabled();
                return Some(LRESULT(0));
            }
            if let (Some(Hot::Tab(id) | Hot::TabClose(id)), true) = (was, was == k) {
                open_tab_context_menu(hwnd, id, p);
                return Some(LRESULT(0));
            }
            None
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            if msg == WM_CANCELMODE {
                clear_single_move_preview(true);
            }
            let (target, full) = with(|s| {
                if msg == WM_CANCELMODE { s.moving_single = false; }
                let drag = s.tab_drag.take();
                if let Some(drag) = &drag { clear_merge_preview(drag, true); }
                let had = drag.is_some();
                if !had { return None; }
                s.press_hot(None);
                s.hover = None;
                Some((if s.full { toolbar() } else { s.owner }, s.full))
            }).flatten()?;
            if msg == WM_CANCELMODE && unsafe { GetCapture() == target } {
                unsafe { let _ = ReleaseCapture(); }
            }
            redraw(target, full);
            if !full {
                let bar_hwnd = toolbar();
                if !bar_hwnd.is_invalid() {
                    sync_ui(bar_hwnd, SyncDirty::MOVE_ONLY);
                }
            }
            window::sync_tsf_active();
            Some(LRESULT(0))
        }
        _ => None,
    }
}

/// The title bar's mouse messages; None to leave the message to Windows
/// (dragging, the window menu).
pub fn caption_mouse(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if let Some(result) = strip_mouse(hwnd, msg, lp, false) { return Some(result); }
    match msg {
        WM_MOUSEMOVE => {
            let hot = caption_at(lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
            set_hover(hwnd, hot.filter(|k| is_client_hot(*k)));
            track(hwnd, false);
            Some(LRESULT(0))
        }
        WM_NCMOUSEMOVE => {
            set_hover(hwnd, cap_of(wp.0));
            track(hwnd, true);
            // Windows would draw its old buttons over the caption buttons.
            cap_of(wp.0).map(|_| LRESULT(0))
        }
        WM_MOUSELEAVE | super::WM_NCMOUSELEAVE => {
            // Leaving the client area for the caption buttons (or back) sends
            // a leave too: what is under the pointer now decides.
            let mut p = POINT::default();
            let mut k = None;
            unsafe {
                if GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == hwnd {
                    let _ = ScreenToClient(hwnd, &mut p);
                    k = caption_at(p.x, p.y);
                }
            }
            set_hover(hwnd, k);
            if let Some(k) = k {
                track(hwnd, !is_client_hot(k));
            }
            Some(LRESULT(0))
        }
        WM_MOUSEWHEEL => scroll_tabs(wp, lp).then_some(LRESULT(0)),
        WM_NCLBUTTONDOWN if wp.0 == HTCAPTION as usize
            && (window::detached() || matches!(window::current_tab_group(), Some((_, 1)))) =>
        {
            // DefWindowProc runs the native mouse move loop synchronously. Do not
            // arm a dock or tab merge from keyboard Move, caption double-click, ESC cancel or resize.
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON};
            let mut start = RECT::default();
            let got_start = unsafe { GetWindowRect(hwnd, &mut start) }.is_ok();
            with(|s| {
                s.moving_single = false;
                s.in_nc_move = true;
            });
            let result = unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            let moved = with(|s| {
                s.in_nc_move = false;
                std::mem::take(&mut s.moving_single)
            })
            .unwrap_or(false);
            let mut end = RECT::default();
            let mut pt = POINT::default();
            let mut merged = false;
            if moved && got_start && unsafe {
                GetAsyncKeyState(i32::from(VK_LBUTTON.0)) >= 0 && GetAsyncKeyState(i32::from(VK_ESCAPE.0)) >= 0
                    && GetWindowRect(hwnd, &mut end).is_ok() && GetCursorPos(&mut pt).is_ok()
            } && (end.left, end.top) != (start.left, start.top) {
                if window::detached() {
                    window::propose_display_dock(hwnd, pt);
                    merged = true;
                } else if let Some((session, 1)) = window::current_tab_group()
                    && let Some((target, _, index)) = window::find_merge_target(session, pt)
                {
                    clear_single_move_preview(true);
                    window::merge_tab(session, target, index);
                    merged = true;
                }
            }
            if !merged {
                if window::detached() {
                    window::clear_display_dock_preview(hwnd, true);
                } else {
                    clear_single_move_preview(false);
                }
            }
            Some(result)
        }
        WM_MOVING => {
            let child = window::detached();
            if child { window::cancel_child_dock(); }
            let single_session = (!child)
                .then(|| window::current_tab_group().and_then(|(s, count)| (count == 1).then_some(s)))
                .flatten();
            let single = child || single_session.is_some();
            let in_nc_move = with(|s| {
                s.moving_single = single;
                s.in_nc_move
            })
            .unwrap_or(false);
            if in_nc_move {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                    if child {
                        window::preview_display_dock(hwnd, pt);
                    } else if let Some(session_id) = single_session {
                        update_single_move_preview(session_id, pt);
                    }
                }
            }
            None
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            let k = cap_of(wp.0)?;
            with(|s| s.press_hot(Some(k)));
            invalidate_caption(hwnd);
            Some(LRESULT(0))
        }
        WM_NCLBUTTONUP => {
            let k = cap_of(wp.0)?;
            let was = with(|s| s.pressed.take()).flatten();
            invalidate_caption(hwnd);
            if was == Some(k) {
                let cmd = match k {
                    Hot::Min => SC_MINIMIZE,
                    Hot::Max if unsafe { IsZoomed(hwnd) }.as_bool() => SC_RESTORE,
                    Hot::Max => SC_MAXIMIZE,
                    _ => SC_CLOSE,
                };
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
                }
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}

/// Prepared under the toolbar borrow, dispatched after it drops (native actions can re-enter).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum MonEffect {
    Refresh, Toolbar(Part), Chip(Chip), Minimize, Disconnect,
    Select(usize, String), Detach(String, String, bool), SetMonitorDpi(String, u16),
    ToggleRememberMonitorDpi, CloseVirtual(String), PullWindow(u64),
    CreateDraft(Option<(u16, u16, u16)>), CreatePreset(Option<(u16, u16, u16)>), InstallDriver,
    DismissErr, TogglePrivacy, ToggleAutoPrivacy, ToggleLockOnDisconnect,
    SetPrivacyMode(bool), ToggleRememberVdisplays, VirtualMain(bool),
    ToggleClipboardSync, ToggleInvertScroll, OpenKeymap, ToggleLocalPassthrough,
    GameMouse, SendSas, Unlock, Terminal, SendChord(&'static [u16]),
    FilesPick(HWND), FilesOpenDefaultDir, FilesCancel(String), FilesRetry(String),
    FilesOpenFolder(std::path::PathBuf),
}

pub(super) fn run_mon_action(st: &mut State, action: MonAction) -> MonEffect {
    use MonEffect as E;
    match action {
        MonAction::SetMonitorDpi(id, dpi) => return E::SetMonitorDpi(id, dpi),
        MonAction::ToggleRememberMonitorDpi => return E::ToggleRememberMonitorDpi,
        MonAction::SelectMonitor(idx, id) => return E::Select(idx, id),
        MonAction::Detach(id, label, private) => {
            st.monitor_menu = false;
            st.mon_view = MonView::List;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_pressed = None;
            return E::Detach(id, label, private);
        }
        MonAction::CloseVirtual(id) if !st.mon_closing.contains(&id) => return E::CloseVirtual(id),
        MonAction::CloseVirtual(_) => {}
        MonAction::PullWindow(hwnd) => {
            st.monitor_menu = false;
            st.mon_view = MonView::List;
            st.mon_field = None;
            return E::PullWindow(hwnd);
        }
        MonAction::OpenCreate => {
            st.mon_view = MonView::Create;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::BackToList => {
            st.mon_view = MonView::List;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::SetPreset(p) => {
            st.mon_preset = p;
            if p == MonPreset::Follow {
                st.mon_field = None;
            }
        }
        MonAction::PickRes(w, h) => {
            st.mon_w_buf = w.to_string();
            st.mon_h_buf = h.to_string();
        }
        MonAction::PickHz(hz) => {
            st.mon_hz_buf = hz.to_string();
        }
        MonAction::FocusField(f) => {
            st.mon_field = Some(f);
        }
        MonAction::CreateSubmit => return validate_mon_draft(st).map_or(E::Refresh, E::CreateDraft),
        MonAction::InstallDriver => return E::InstallDriver,
        MonAction::DismissErr => return E::DismissErr,
        MonAction::TogglePrivacy => return E::TogglePrivacy,
        MonAction::ToggleAutoPrivacy => return E::ToggleAutoPrivacy,
        MonAction::ToggleLockOnDisconnect => return E::ToggleLockOnDisconnect,
        MonAction::SetPrivacyMode(overlay) => return E::SetPrivacyMode(overlay),
        MonAction::ToggleRememberVdisplays => return E::ToggleRememberVdisplays,
        MonAction::VirtualMain(on) => return E::VirtualMain(on),
        MonAction::OpenNoDisplayCreate => {
            st.no_disp_create_open = true;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::CancelNoDisplayCreate => {
            st.no_disp_create_open = false;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::ToggleClipboardSync => return E::ToggleClipboardSync,
        MonAction::ToggleInvertScroll => return E::ToggleInvertScroll,
        MonAction::OpenKeymap => {
            st.more_menu = false;
            st.more_guide = false;
            return E::OpenKeymap;
        }
        MonAction::ToggleLocalPassthrough => return E::ToggleLocalPassthrough,
        MonAction::MoreGameMouse | MonAction::MoreSendSas | MonAction::MoreUnlock | MonAction::MoreTerminal => {
            st.more_menu = false;
            st.more_guide = false;
            return match action {
                MonAction::MoreGameMouse => E::GameMouse,
                MonAction::MoreSendSas => E::SendSas,
                MonAction::MoreUnlock => E::Unlock,
                _ => E::Terminal,
            };
        }
        MonAction::MoreOpenGuide => {
            st.more_guide = true;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::MoreBackFromGuide => {
            st.more_guide = false;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::MoreMinimize => {
            st.hover = None;
            return MonEffect::Minimize;
        }
        MonAction::MoreDisconnect => return MonEffect::Disconnect,
        MonAction::SendMacShortcut(i) => {
            if let Some(k) = crate::mac_keys::SHORTCUTS.get(i) {
                st.more_menu = false;
                return E::SendChord(k.scans);
            }
        }
        MonAction::FilesPick => return E::FilesPick(st.owner),
        MonAction::FilesOpenDefaultDir => return E::FilesOpenDefaultDir,
        MonAction::FilesCancel(id) => return E::FilesCancel(id),
        MonAction::FilesRetry(id) => return E::FilesRetry(id),
        MonAction::FilesOpenFolder(path) => return E::FilesOpenFolder(path),
    }
    E::Refresh
}

impl MonEffect {
    /// False means the command was not applied: repaint the pressed row without a full refresh.
    pub(super) fn dispatch(self) -> bool {
        match self {
            Self::Refresh => {}
            Self::Toolbar(part) => {
                if matches!(part, Part::Pin | Part::Full) { dismiss(); }
                act(part);
                return true;
            }
            Self::Chip(c) => c.choose(),
            Self::Minimize => { dismiss(); window::minimize(); return true; }
            Self::Disconnect => { dismiss(); window::disconnect(); return true; }
            Self::SetMonitorDpi(id, dpi) => window::set_monitor_dpi(id, dpi),
            Self::ToggleRememberMonitorDpi => {
                if window::input() { window::toggle_remember_monitor_dpi(); }
            }
            Self::Select(idx, id) => {
                let (_, list) = window::monitors_list();
                if let Some(index) = resolve_monitor_row(&list, idx, &id) {
                    with(|st| {
                        st.monitor_menu = false;
                        st.mon_view = MonView::List;
                        st.mon_field = None;
                        st.mon_hover = None;
                        st.mon_pressed = None;
                    });
                    window::select_monitor_index(index);
                    if !window::detached() { window::request_remote_windows(false); }
                }
            }
            Self::Detach(id, label, private) => {
                crate::view::detach_display(id, label, private);
                window::request_remote_windows(false);
            }
            Self::CloseVirtual(id) => {
                let (_, list) = window::monitors_list();
                if !crate::view::detached_displays().contains(&id)
                    && !list.iter().any(|m| m.id == id && (m.protected || m.kind == VDISP_KIND_PERSISTENT))
                {
                    window::clear_vdisplay_error();
                    if window::try_send_ctrl(Msg::VirtualDisplayClose { id: id.clone() }) {
                        with(|st| st.mon_closing.insert(id));
                    } else {
                        window::set_vdisplay_error(tr("连接已断开，未发送关闭请求", "Disconnected; display closure was not sent").into());
                    }
                }
            }
            Self::PullWindow(hwnd) => {
                window::move_window_to_monitor(hwnd, window::monitors_list().0);
                window::request_remote_windows(false);
            }
            Self::CreateDraft(custom) => {
                if viewer_actions::create_vdisplay(custom) {
                    with(|st| {
                        st.mon_field = None;
                        st.monitor_menu = false;
                        st.mon_view = MonView::List;
                        st.no_disp_create_open = false;
                    });
                    window::request_remote_windows(false);
                }
            }
            Self::CreatePreset(custom) => {
                if viewer_actions::create_vdisplay(custom) { with(dismiss_popup_state); }
            }
            Self::InstallDriver => viewer_actions::install_vdisplay_driver(),
            Self::DismissErr => { window::clear_vdisplay_error(); window::clear_privacy_error(); }
            Self::TogglePrivacy => {
                if window::privacy_allowed() {
                    window::clear_vdisplay_error();
                    window::request_privacy_screen(!window::privacy_screen());
                }
            }
            Self::ToggleAutoPrivacy => {
                if window::privacy_allowed() { quality::current().toggle_auto_privacy(); }
            }
            Self::ToggleLockOnDisconnect => {
                if window::privacy_allowed() && !window::privacy_screen() {
                    let on = quality::current().toggle_lock_on_disconnect();
                    window::send_ctrl(Msg::SetLockOnDisconnect { on });
                }
            }
            Self::SetPrivacyMode(overlay) => {
                if !window::privacy_screen() && (overlay || !quality::host_linux()) {
                    quality::current().set_privacy_overlay(overlay);
                }
            }
            Self::ToggleRememberVdisplays => {
                if window::input() && !window::detached() { window::toggle_remember_vdisplays(); }
            }
            Self::VirtualMain(on) => viewer_actions::set_virtual_main(on),
            Self::ToggleClipboardSync => { if viewer_actions::toggle_clipboard_sync().is_none() { return false; } }
            Self::ToggleInvertScroll => { if viewer_actions::toggle_invert_scroll().is_none() { return false; } }
            Self::OpenKeymap => {
                if !window::input() { return false; }
                window::open_keymap_dialog();
            }
            Self::ToggleLocalPassthrough => {
                if !window::input() || !window::toggle_local_passthrough_enabled() { return false; }
            }
            Self::GameMouse => window::request_game_mouse(),
            Self::SendSas => window::send_sas(),
            Self::Unlock => { if !window::request_manual_unlock() { window::open_unlock_dialog(); } }
            Self::Terminal => crate::term::open_for_session(),
            Self::SendChord(scans) => window::send_chord(scans),
            Self::FilesPick(owner) => {
                let win = window::current_instance();
                let has_peer = win.toolbar.file_peer.lock().unwrap().is_some();
                if crate::viewer_menu::files_caps(window::input(), has_peer).can_send { pick_files_async(owner); }
            }
            Self::FilesOpenDefaultDir => {
                if crate::viewer_menu::files_caps(window::input(), false).can_open_remote_dir {
                    window::send_ctrl(Msg::OpenFileTransferDir);
                }
            }
            Self::FilesCancel(job_id) => request_file_job(crate::files::FileCommand::Cancel { job_id }),
            Self::FilesRetry(job_id) => request_file_job(crate::files::FileCommand::Retry { job_id }),
            Self::FilesOpenFolder(path) => { let _ = crate::files::open_containing_folder(&path); }
        }
        changed();
        true
    }
}

fn request_file_job(command: crate::files::FileCommand) {
    let win = window::current_instance();
    if let Some((_, handle)) = win.toolbar.file_peer.lock().unwrap().clone() {
        let _ = handle.request(command);
    }
}

fn start_animation(hwnd: HWND, st: &mut State) {
    st.last_frame = Instant::now();
    unsafe {
        SetTimer(Some(hwnd), TIMER_ANIMATE, 15, None);
    }
}

/// Full screen: keeps the bar open while the pointer is on the expanded bar
/// or an open popup panel. Hovering at the top edge while collapsed never
/// auto-opens the bar (the user clicks the top pill handle to expand).
fn near(hwnd: HWND, st: &State) -> bool {
    let px = gdi::scale(st.owner);
    let mut p = POINT::default();
    unsafe {
        if GetCursorPos(&mut p).is_err() {
            return false;
        }
        let under = WindowFromPoint(p);
        if under != st.owner
            && under != hwnd
            && under != st.pop_hwnd
            && under != st.tip_hwnd
            && under != st.tab_hwnd
            && under != window::picture()
        {
            return false;
        }
    }
    let (origin, _) = owner_top(st.owner);
    let on_bar = st.t > 0.5
        && st.bar_screen.right > st.bar_screen.left
        && p.x >= st.bar_screen.left
        && p.x < st.bar_screen.right
        && p.y >= origin.y
        && p.y < st.bar_screen.bottom + px(8);
    let on_panel = st.panel_screen.is_some_and(|pr| gdi::inside(&pr, p.x, p.y));
    on_bar || on_panel
}

fn toolbar_hold_flags() -> bool {
    let win = crate::window::current_instance();
    win.toolbar.hold.load(Ordering::Relaxed) || (window::input() && !window::captured()) || window::no_display()
}

fn popup(st: &State) -> bool {
    st.stats || st.menu || st.audio_menu || st.files_menu || st.monitor_menu || st.more_menu
}

pub(super) fn autohide_deadline(st: &mut State, held: bool, now: Instant) -> Option<Instant> {
    let held = held || st.tab_drag.is_some();
    if st.held && !held { st.last_near = now; }
    st.held = held;
    (st.full && st.open && !held).then(|| (st.started + FIRST_SHOW).max(st.last_near + LINGER))
}

fn set_deadline(hwnd: HWND, id: usize, armed: &mut Option<Instant>, at: Option<Instant>, now: Instant) {
    if *armed == at { return; }
    unsafe {
        if let Some(at) = at {
            let delay = at.saturating_duration_since(now).as_millis().max(1) as u32;
            if SetTimer(Some(hwnd), id, delay, None) == 0 {
                log!("toolbar: could not arm timer {id}");
                *armed = None;
                return;
            }
        } else {
            let _ = KillTimer(Some(hwnd), id);
        }
    }
    *armed = at;
}

pub(super) fn sync_timers(hwnd: HWND, st: &mut State) {
    let now = Instant::now();
    let held = toolbar_hold_flags() || popup(st) || st.slider_drag.is_some();
    let hide = autohide_deadline(st, held, now);
    set_deadline(hwnd, TIMER_AUTOHIDE, &mut st.hide_at, hide, now);
    let tip = if !popup(st) {
        st.hover.and_then(|(k, t)| matches!(k, Hot::Part(p) if has_tip(p)).then_some(t + TIP_DELAY))
    } else {
        None
    };
    set_deadline(hwnd, TIMER_TIP, &mut st.tip_at, tip.filter(|t| *t > now), now);
    let win = crate::window::current_instance();
    if st.files_menu && win.toolbar.has_active_files() {
        st.files_autoclose_armed = true;
    }
    let files_done = st.files_menu
        && !st.files_hover
        && st.files_autoclose_armed
        && win.toolbar.all_files_completed();
    let files_at = files_done.then(|| st.files_autoclose_at.unwrap_or(now + FILES_AUTOCLOSE));
    set_deadline(hwnd, TIMER_FILES_AUTOCLOSE, &mut st.files_autoclose_at, files_at, now);
}

fn timer_fired(hwnd: HWND, id: usize) {
    let (repaint_tip, repaint_all) = with(|st| {
        let now = Instant::now();
        if id == TIMER_FILES_AUTOCLOSE {
            if st.files_autoclose_at.is_none_or(|at| at > now) {
                return (false, false);
            }
            set_deadline(hwnd, id, &mut st.files_autoclose_at, None, now);
            let win = crate::window::current_instance();
            if st.files_menu
                && !st.files_hover
                && st.files_autoclose_armed
                && win.toolbar.all_files_completed()
            {
                dismiss_popup_state(st);
                sync_timers(hwnd, st);
                return (false, true);
            }
            sync_timers(hwnd, st);
            return (false, false);
        }
        let slot = if id == TIMER_TIP { &mut st.tip_at } else { &mut st.hide_at };
        // A queued WM_TIMER can outlive a mouse move, hold transition or cancellation.
        if slot.is_none_or(|at| at > now) { return (false, false); }
        set_deadline(hwnd, id, slot, None, now);
        if id == TIMER_TIP { return (true, false); }
        let held = toolbar_hold_flags() || popup(st) || st.slider_drag.is_some();
        if autohide_deadline(st, held, now).is_some_and(|at| at <= now) {
            if near(hwnd, st) {
                st.last_near = now;
            } else {
                st.open = false;
                st.hover = None;
                st.press_hot(None);
                st.r_pressed = None;
                st.m_pressed = None;
                start_animation(hwnd, st);
            }
        }
        sync_timers(hwnd, st);
        (false, false)
    }).unwrap_or((false, false));
    if repaint_all {
        changed();
    } else if repaint_tip {
        sync_ui(hwnd, SyncDirty::TIP_ONLY);
    }
}

fn animate(hwnd: HWND) {
    let (done, live_changed) = with(|st| {
        let was_live = st.t > 0.9;
        let now = Instant::now();
        let dt = (now - st.last_frame).as_secs_f32().min(0.05);
        st.last_frame = now;
        let target = if st.open { 1.0 } else { 0.0 };
        let step = dt / SLIDE;
        st.t = if st.t < target { (st.t + step).min(target) } else { (st.t - step).max(target) };
        (st.t == target, (st.t > 0.9) != was_live)
    })
    .unwrap_or((true, false));
    sync_ui(hwnd, SyncDirty { bar: live_changed, pop: false, tip: false });
    if done {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_ANIMATE);
        }
    }
}

/// The full-screen bar's control or tab pill at a point in this window.
fn bar_hot_at(st: &State, lp: LPARAM) -> Option<Hot> {
    let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
    if !st.full || st.t < 0.9 {
        return None;
    }
    st.bar_hits.iter().find(|(_, r)| gdi::inside(r, x, y)).map(|(hot, _)| *hot)
        .or_else(|| st.parts.iter().find(|(_, r)| gdi::inside(r, x, y)).map(|(p, _)| Hot::Part(*p)))
}

pub(super) fn slider_at(st: &State, lp: LPARAM) -> Option<(SliderId, RECT)> {
    let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
    st.sliders
        .iter()
        .find(|(_, sr)| gdi::inside(&sr.hit, x, y))
        .map(|(id, sr)| (*id, sr.track))
}

fn slider_track(st: &State, id: SliderId) -> Option<RECT> {
    st.sliders.iter().find(|(sid, _)| *sid == id).map(|(_, sr)| sr.track)
}

fn apply_slider_live(id: SliderId, vol: u8) {
    match id {
        SliderId::Viewer => audio::config::current().set_volume_live(vol),
        SliderId::Host => audio::config::current().set_host_volume_live(vol),
    }
}

fn commit_slider(id: SliderId) {
    match id {
        SliderId::Viewer => audio::config::current().commit_volume(),
        SliderId::Host => audio::config::current().commit_host_volume(),
    }
}

pub(super) fn slider_vol(track: &RECT, x: i32) -> u8 {
    let w = (track.right - track.left).max(1);
    let t = (x - track.left).clamp(0, w);
    ((t * 100 + w / 2) / w) as u8
}

pub(super) fn mon_hit_at(st: &State, lp: LPARAM) -> Option<usize> {
    let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
    st.mon_hits.iter().rposition(|(_, r)| gdi::inside(r, x, y))
}

fn set_popup(field: fn(&mut State) -> &mut bool, open: impl FnOnce(bool) -> bool) {
    let watch = with(|s| {
        let was_watching = s.monitor_menu;
        let opened = open(*field(s));
        dismiss_popup_state(s);
        *field(s) = opened;
        (was_watching != s.monitor_menu).then_some(s.monitor_menu)
    }).flatten();
    if let Some(watch) = watch && !window::detached() {
        window::request_remote_windows(watch);
    }
    changed();
}

fn hover_switch_popup(part: Part) {
    let field: fn(&mut State) -> &mut bool = match part {
        Part::Badge => |s| &mut s.stats,
        Part::Quality => |s| &mut s.menu,
        Part::Audio => {
            if window::detached() {
                return;
            }
            |s| &mut s.audio_menu
        }
        Part::Files => |s| &mut s.files_menu,
        Part::Monitor => |s| &mut s.monitor_menu,
        Part::More => |s| &mut s.more_menu,
        Part::Pin | Part::Full => return,
    };
    let should_switch = with(|s| {
        popup(s)
            && s.slider_drag.is_none()
            && s.pressed.is_none()
            && !(s.monitor_menu && s.mon_view == MonView::Create)
            && !*field(s)
    })
    .unwrap_or(false);
    if !should_switch {
        return;
    }
    if part == Part::Badge && look().rows.is_empty() {
        return;
    }
    if part == Part::More {
        window::release_mouse_capture();
    }
    set_popup(field, |_| true);
}

fn act(part: Part) {
    match part {
        Part::Badge => {
            let has_rows = !look().rows.is_empty();
            set_popup(|s| &mut s.stats, |was| !was && has_rows);
        }
        Part::Quality => set_popup(|s| &mut s.menu, |was| !was),
        Part::Audio => {
            if !window::detached() {
                set_popup(|s| &mut s.audio_menu, |was| !was);
            }
        }
        Part::Files => set_popup(|s| &mut s.files_menu, |was| !was),
        Part::Monitor => set_popup(|s| &mut s.monitor_menu, |was| !was),
        Part::More => {
            window::release_mouse_capture();
            set_popup(|s| &mut s.more_menu, |was| !was);
        }
        Part::Pin => window::toggle_pin(),
        Part::Full => window::toggle_fullscreen(),
    }
    if has_popup() {
        window::release_remote_keys();
    }
}

/// Bar window proc (also the control/timer hub for `TOOLBAR`).
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::window::dispatch_ui(hwnd, msg, wp, lp, wndproc_message)
}

unsafe fn wndproc_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(result) = strip_mouse(hwnd, msg, lp, true) { return result; }
    let win = crate::window::current_instance();
    let native_ctx = crate::window::ui_ctx();
    unsafe {
        match msg {
            WM_NCHITTEST => LRESULT(HTCLIENT as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                LRESULT(0)
            }
            WM_TIMER => {
                match wp.0 {
                    TIMER_ANIMATE => animate(hwnd),
                    TIMER_POP_ANIM => animate_pop(hwnd),
                    TIMER_MERGE_ANIM => animate_merge_preview(hwnd),
                    TIMER_TIP | TIMER_AUTOHIDE | TIMER_FILES_AUTOCLOSE => timer_fired(hwnd, wp.0),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                scroll_tabs(wp, lp);
                LRESULT(0)
            }
            WM_APP_DISPLAY_RESTORED => {
                if window::no_display() { return LRESULT(0); }
                with(|s| {
                    if s.no_disp_create_open {
                        s.no_disp_create_open = false;
                        if !(s.monitor_menu && s.mon_view == MonView::Create) {
                            s.mon_field = None;
                            s.mon_hover = None;
                            s.mon_pressed = None;
                        }
                    }
                });
                changed();
                LRESULT(0)
            }
            WM_APP_FILES_SENT => {
                with(|s| {
                    let collapsed = s.full && !s.open;
                    s.open = true;
                    if collapsed {
                        start_animation(hwnd, s);
                    }
                });
                set_popup(|s| &mut s.files_menu, |_| true);
                with(|s| {
                    if s.files_menu {
                        s.files_autoclose_armed = true;
                        sync_timers(hwnd, s);
                    }
                });
                LRESULT(0)
            }
            WM_APP_UPDATE => {
                changed();
                LRESULT(0)
            }
            WM_APP_STATS => {
                stats_changed();
                LRESULT(0)
            }
            WM_APP_FOLLOW => {
                with(|s| s.collapsed_drawn = false);
                sync_ui(hwnd, SyncDirty::MOVE_ONLY);
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR => {
                let hand = with(|s| s.hover.is_some() && s.full).unwrap_or(false);
                if let Ok(c) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                    SetCursor(Some(c));
                }
                LRESULT(1)
            }
            WM_MOUSEMOVE => {
                let next_hover = with(|s| {
                    if !s.full {
                        return None;
                    }
                    let on = bar_hot_at(s, lp);
                    s.r_pressed = s.r_pressed.filter(|p| Some(*p) == on);
                    s.m_pressed = s.m_pressed.filter(|p| Some(*p) == on);
                    if on != s.hover.map(|h| h.0) {
                        s.hover = on.map(|p| (p, Instant::now()));
                        s.pressed = s.pressed.filter(|p| Some(*p) == on);
                        return Some(on);
                    }
                    None
                })
                .flatten();
                if let Some(on) = next_hover {
                    sync_ui(hwnd, SyncDirty::BAR_AND_TIP);
                    if let Some(Hot::Part(p)) = on {
                        hover_switch_popup(p);
                    }
                }
                track(hwnd, false);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with(|s| { s.last_near = Instant::now(); sync_timers(hwnd, s); });
                let again = with(|s| {
                    if s.full && (s.hover.is_some() || s.pressed.is_some() || s.r_pressed.is_some() || s.m_pressed.is_some()) {
                        s.hover = None;
                        s.press_hot(None);
                        s.r_pressed = None;
                        s.m_pressed = None;
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
                if again {
                    sync_ui(hwnd, SyncDirty::BAR_AND_TIP);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = KillTimer(Some(hwnd), TIMER_MERGE_ANIM);
                let pic = window::picture();
                if crate::liquid_glass::clear_overlay(pic) {
                    window::wake_present();
                }
                if let Some(proxy) = with(|s| {
                    s.measure_dc = None;
                    s.merge_anim = None;
                    s.proxy_hwnd
                }) {
                    hide_caption_proxy(proxy);
                }
                LRESULT(0)
            }
            WM_NCDESTROY => {
                clear_single_move_preview(true);
                if let Some(drag) = with(|s| s.tab_drag.take()).flatten() {
                    clear_merge_preview(&drag, true);
                }
                if let Some((pop, tip, tab, proxy)) = with(|s| (s.pop_hwnd, s.tip_hwnd, s.tab_hwnd, s.proxy_hwnd)) {
                    for h in [pop, tip, tab, proxy] {
                        if !h.0.is_null() {
                            let _ = DestroyWindow(h);
                        }
                    }
                }
                win.toolbar.hwnd.store(0, Ordering::Relaxed);
                native_ctx.toolbar.state.replace(None);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn repaint_pop_now(hwnd: HWND) {
    if let Some((Some(r), owner)) = with(|s| (s.panel_screen, s.owner)) {
        let px = gdi::scale(owner);
        paint_pop_layered(hwnd, r, px(14) as f32);
    }
}

fn animate_pop(hwnd: HWND) {
    let (repaint, keep, pop_hwnd) = with(|s| {
        if !is_cascade_active(s) {
            s.cascade.pills = Default::default();
            s.cascade.anim_running = false;
            return (false, false, HWND::default());
        }
        let (repaint, keep) = step_cascade_anim(s);
        (repaint, keep, s.pop_hwnd)
    })
    .unwrap_or((false, false, HWND::default()));
    if !keep {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_POP_ANIM);
        }
    }
    if repaint && !pop_hwnd.0.is_null() {
        repaint_pop_now(pop_hwnd);
    }
}

pub(super) fn run_cascade_action(st: &mut State, action: CascadeAction) -> MonEffect {
    match action {
        CascadeAction::Toolbar(part) => MonEffect::Toolbar(part),
        CascadeAction::Chip(c) => MonEffect::Chip(c),
        CascadeAction::Mon(m) => {
            let close_after = matches!(
                m,
                MonAction::SetMonitorDpi(..)
                    | MonAction::VirtualMain(_)
                    | MonAction::InstallDriver
                    | MonAction::MoreGameMouse
                    | MonAction::MoreSendSas
                    | MonAction::MoreUnlock
                    | MonAction::MoreTerminal
                    | MonAction::SendMacShortcut(_)
            );
            let eff = run_mon_action(st, m);
            if close_after {
                dismiss_popup_state(st);
            }
            eff
        }
        CascadeAction::SendPcShortcut(i) => {
            let Some(sc) = crate::viewer_menu::PC_SHORTCUTS.get(i) else { return MonEffect::Refresh };
            dismiss_popup_state(st);
            MonEffect::SendChord(sc.scans)
        }
        CascadeAction::CreateVdisplayPreset { width, height, hz, follow } =>
            MonEffect::CreatePreset((!follow).then_some((width, height, hz))),
    }
}

/// Popup window proc (Stats, Quality, Audio, Monitor, More, No-Display card).
unsafe extern "system" fn pop_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::window::dispatch_ui(hwnd, msg, wp, lp, pop_wndproc_message)
}

unsafe fn pop_wndproc_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCHITTEST => LRESULT(HTCLIENT as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_DROPFILES => {
                crate::window::handle_drop_files(hwnd, wp, false);
                LRESULT(0)
            },
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let hand = with(|s| {
                    s.mon_hover.is_some()
                        || s.cascade.hover.is_some()
                        || s.slider_hover.is_some()
                        || s.slider_drag.is_some()
                })
                .unwrap_or(false);
                if let Ok(c) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                    SetCursor(Some(c));
                }
                LRESULT(1)
            }
            WM_MOUSEWHEEL if with(|s| s.files_menu).unwrap_or(false) => {
                let delta = (wp.0 >> 16) as i16;
                let count = window::current_instance().toolbar.file_jobs.lock().unwrap().len();
                if with(|s| scroll_files(s, count, delta)) == Some(true) {
                    sync_ui(toolbar(), SyncDirty { bar: false, pop: true, tip: false });
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (dragging_vol, cascade_res, again, hide_tip, files_hover_changed) = with(|s| {
                    if let Some(id) = s.slider_drag
                        && let Some(track) = slider_track(s, id)
                    {
                        let x = (lp.0 & 0xffff) as i16 as i32;
                        return (Some((id, slider_vol(&track, x))), None, false, false, false);
                    }
                    let files_hover_changed = s.files_menu && !s.files_hover;
                    if s.files_menu {
                        s.files_hover = true;
                    }
                    let s_hover = slider_at(s, lp).map(|(id, _)| id);
                    let slider_changed = s_hover != s.slider_hover;
                    s.slider_hover = s_hover;
                    if is_cascade_active(s) {
                        let pt = POINT {
                            x: (lp.0 & 0xffff) as i16 as i32,
                            y: ((lp.0 >> 16) & 0xffff) as i16 as i32,
                        };
                        let res = handle_cascade_move(s, pt);
                        return (None, Some(res), slider_changed, false, files_hover_changed);
                    }
                    let mon_h = mon_hit_at(s, lp);
                    let mon_changed = mon_h != s.mon_hover;
                    let again = mon_changed || slider_changed;
                    if mon_changed {
                        s.mon_hover = mon_h;
                    }
                    s.mon_pressed = s.mon_pressed.filter(|i| Some(*i) == mon_h);
                    (None, None, again, mon_changed && s.tip_shown, files_hover_changed)
                })
                .unwrap_or((None, None, false, false, false));
                if let Some((id, vol)) = dragging_vol {
                    apply_slider_live(id, vol);
                    repaint_pop_now(hwnd);
                } else if let Some(res) = cascade_res {
                    if res.start_anim {
                        SetTimer(Some(toolbar()), TIMER_POP_ANIM, 10, None);
                    }
                    if res.layout_changed {
                        cascade_layout_changed();
                    } else if res.repaint || again {
                        let paint_now = again
                            || res.start_anim
                            || with(|s| !s.cascade.anim_running || s.cascade.last_anim.elapsed() >= Duration::from_millis(8))
                                .unwrap_or(true);
                        if paint_now {
                            repaint_pop_now(hwnd);
                        }
                    }
                } else if again {
                    repaint_pop_now(hwnd);
                }
                if again || files_hover_changed { with(|s| sync_timers(toolbar(), s)); }
                if hide_tip {
                    sync_ui(toolbar(), SyncDirty::TIP_ONLY);
                }
                track(hwnd, false);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                let (again, start_anim, hide_tip) = with(|s| {
                    s.files_hover = false;
                    if s.slider_drag.is_some() {
                        return (false, false, false);
                    }
                    if is_cascade_active(s) {
                        let (changed_hover, anim) = handle_cascade_leave(s);
                        let had_slider = s.slider_hover.take().is_some();
                        return (changed_hover || had_slider, anim, false);
                    }
                    if s.mon_hover.is_some() || s.slider_hover.is_some() {
                        s.mon_hover = None;
                        s.mon_pressed = None;
                        s.slider_hover = None;
                        return (true, false, s.tip_shown);
                    }
                    (false, false, false)
                })
                .unwrap_or((false, false, false));
                with(|s| { s.last_near = Instant::now(); sync_timers(toolbar(), s); });
                if start_anim {
                    SetTimer(Some(toolbar()), TIMER_POP_ANIM, 10, None);
                }
                if again {
                    repaint_pop_now(hwnd);
                }
                if hide_tip {
                    sync_ui(toolbar(), SyncDirty::TIP_ONLY);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (start_vol, hide_tip) = with(|s| {
                    let hide_tip = s.tip_shown;
                    if let Some((id, track)) = slider_at(s, lp) {
                        s.slider_drag = Some(id);
                        s.slider_hover = Some(id);
                        s.mon_pressed = None;
                        s.cascade.pressed = None;
                        let x = (lp.0 & 0xffff) as i16 as i32;
                        return (Some((id, slider_vol(&track, x))), hide_tip);
                    }
                    if is_cascade_active(s) {
                        let pt = POINT {
                            x: (lp.0 & 0xffff) as i16 as i32,
                            y: ((lp.0 >> 16) & 0xffff) as i16 as i32,
                        };
                        let hit = s.cascade.hit_at(pt);
                        s.cascade.pressed = hit;
                        return (None, hide_tip);
                    }
                    s.mon_pressed = mon_hit_at(s, lp);
                    (None, hide_tip)
                })
                .unwrap_or((None, false));
                if let Some((id, vol)) = start_vol {
                    SetCapture(hwnd);
                    apply_slider_live(id, vol);
                }
                if hide_tip {
                    sync_ui(toolbar(), SyncDirty::TIP_ONLY);
                }
                repaint_pop_now(hwnd);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let drag_end = with(|s| {
                    let id = s.slider_drag.take()?;
                    s.slider_hover = slider_at(s, lp).map(|(hid, _)| hid);
                    let x = (lp.0 & 0xffff) as i16 as i32;
                    let vol = slider_track(s, id).map(|track| slider_vol(&track, x));
                    Some((id, vol))
                })
                .flatten();
                if let Some((id, vol_opt)) = drag_end {
                    if GetCapture() == hwnd {
                        let _ = ReleaseCapture();
                    }
                    if let Some(vol) = vol_opt {
                        apply_slider_live(id, vol);
                    }
                    commit_slider(id);
                    changed();
                    return LRESULT(0);
                }
                let effect = with(|s| {
                    if is_cascade_active(s) {
                        let pt = POINT {
                            x: (lp.0 & 0xffff) as i16 as i32,
                            y: ((lp.0 >> 16) & 0xffff) as i16 as i32,
                        };
                        let hit = s.cascade.hit_at(pt);
                        let action = s.cascade.pressed.take()
                            .filter(|i| hit == Some(*i))
                            .and_then(|i| s.cascade.hits.get(i)?.action.clone())?;
                        Some(run_cascade_action(s, action))
                    } else {
                        let action = s.mon_pressed.take()
                            .filter(|i| mon_hit_at(s, lp) == Some(*i))
                            .and_then(|i| s.mon_hits.get(i).map(|(a, _)| a.clone()))?;
                        Some(run_mon_action(s, action))
                    }
                }).flatten();
                if !effect.is_some_and(MonEffect::dispatch) {
                    repaint_pop_now(hwnd);
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                let was_drag = with(|s| s.slider_drag.take()).flatten();
                if let Some(id) = was_drag {
                    commit_slider(id);
                    changed();
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Tooltip window proc (click-through layered pill).
unsafe extern "system" fn tip_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::window::dispatch_ui(hwnd, msg, wp, lp, tip_wndproc_message)
}

unsafe fn tip_wndproc_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Collapsed fullscreen grabber window proc (click-through tiny pill).
unsafe extern "system" fn tab_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::window::dispatch_ui(hwnd, msg, wp, lp, tab_wndproc_message)
}

unsafe fn tab_wndproc_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST => {
                let drag_card = with(|s| s.tab_drag.as_ref().is_some_and(|drag| drag.active)).unwrap_or(false);
                LRESULT(if drag_card { HTTRANSPARENT as isize } else { HTCLIENT as isize })
            },
            WM_SETCURSOR => {
                let dragging = with(|s| s.tab_dragging).unwrap_or(false);
                let cur = if dragging { IDC_SIZEWE } else { IDC_HAND };
                if let Ok(c) = LoadCursorW(None, cur) {
                    SetCursor(Some(c));
                }
                LRESULT(1)
            }
            WM_MOUSEMOVE => {
                let mut p = POINT::default();
                let have_cursor = GetCursorPos(&mut p).is_ok();
                let need_redraw = with(|s| {
                    if !s.full {
                        return false;
                    }
                    if s.tab_pressed && have_cursor {
                        let px = gdi::scale(s.owner);
                        let dx = p.x - s.tab_drag_start_x;
                        if !s.tab_dragging && dx.abs() >= px(BAR_TAB_DRAG_THRESHOLD) {
                            s.tab_dragging = true;
                        }
                        if s.tab_dragging {
                            let (_, client_w) = owner_top(s.owner);
                            let tab_w = px(BAR_TAB_W + 6) + px(BAR_TAB_PAD_X) * 2;
                            let next = dragged_tab_ratio(s.tab_drag_start_ratio, dx, client_w, tab_w, px(16));
                            if (next - s.tab_x_ratio).abs() > 1e-4 {
                                s.tab_x_ratio = next;
                                s.collapsed_drawn = false;
                                return true;
                            }
                        }
                        return false;
                    }
                    if !s.tab_hover {
                        s.tab_hover = true;
                        s.collapsed_drawn = false;
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
                if need_redraw {
                    let bar = toolbar();
                    if !bar.is_invalid() {
                        sync_ui(bar, SyncDirty::MOVE_ONLY);
                    }
                }
                track(hwnd, false);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                let need_redraw = with(|s| {
                    if s.tab_hover && !s.tab_pressed {
                        s.tab_hover = false;
                        s.collapsed_drawn = false;
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
                if need_redraw {
                    let bar = toolbar();
                    if !bar.is_invalid() {
                        sync_ui(bar, SyncDirty::MOVE_ONLY);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let captured = with(|s| {
                    if !s.full {
                        return false;
                    }
                    s.tab_pressed = true;
                    s.tab_dragging = false;
                    s.tab_hover = true;
                    s.tab_drag_start_x = p.x;
                    s.tab_drag_start_ratio = s.tab_x_ratio;
                    s.collapsed_drawn = false;
                    true
                })
                .unwrap_or(false);
                if captured {
                    SetCapture(hwnd);
                    let bar = toolbar();
                    if !bar.is_invalid() {
                        sync_ui(bar, SyncDirty::MOVE_ONLY);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                // Take pressed/dragging state BEFORE ReleaseCapture(), because
                // ReleaseCapture() synchronously sends WM_CAPTURECHANGED which
                // clears tab_pressed/tab_dragging.
                let (was_pressed, expand, redraw) = with(|s| {
                    if !s.tab_pressed {
                        return (false, false, false);
                    }
                    let was_drag = s.tab_dragging;
                    s.tab_pressed = false;
                    s.tab_dragging = false;
                    s.collapsed_drawn = false;
                    if !was_drag && s.full {
                        let now = Instant::now();
                        s.open = true;
                        s.last_near = now;
                        s.tab_hover = false;
                        (true, true, true)
                    } else {
                        (true, false, true)
                    }
                })
                .unwrap_or((false, false, false));
                if was_pressed && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                let bar = toolbar();
                if !bar.is_invalid() {
                    if expand {
                        with(|s| start_animation(bar, s));
                        sync_ui(bar, SyncDirty::BAR_AND_TIP);
                    } else if redraw {
                        sync_ui(bar, SyncDirty::MOVE_ONLY);
                    }
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                let redraw = with(|s| {
                    if s.tab_pressed || s.tab_dragging || s.tab_hover {
                        s.tab_pressed = false;
                        s.tab_dragging = false;
                        s.tab_hover = false;
                        s.collapsed_drawn = false;
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
                if redraw {
                    let bar = toolbar();
                    if !bar.is_invalid() {
                        sync_ui(bar, SyncDirty::MOVE_ONLY);
                    }
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
