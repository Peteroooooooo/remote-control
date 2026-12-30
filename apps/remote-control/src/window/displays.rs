use std::{
    sync::{Mutex, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};

use windows::Win32::Foundation::HWND;

use crate::proto::{MonitorDesc, Msg, VDRIVER_NOT_INSTALLED, WIN_WATCH_LIST, WIN_WATCH_OFF, WindowDesc};
use crate::viewer_menu::{self, MonitorChip};

use super::{
    cursor_state::invalidate_cursor, detached, game_mouse, input, send_ctrl, set_detached,
    WM_APP_REFRESH_TITLE,
};

pub use crate::view::actions::pick_monitor;
pub(crate) use crate::quality::displays::{active_monitor_dpi, supports_dpi};
pub use crate::quality::displays::{
    on_vdisplay_memory, reset_session_monitor_dpi, reset_vdisplay_memory, set_monitor_dpi,
    toggle_remember_monitor_dpi, toggle_remember_vdisplays, vdisplay_memory_supported,
};

use super::detached::DockChild;

struct DisplayState {
    /// The host's displays: (streamed index, full list), from its latest list.
    monitors: Mutex<(usize, Vec<MonitorDesc>)>,
    /// True when host has no display (`HINT_NO_DISPLAY`).
    no_display: AtomicBool,
    /// Visible top-level windows reported by the host (on-demand when the display menu opens).
    remote_windows: Mutex<Vec<WindowDesc>>,
    /// Host virtual display driver status (`VDRIVER_*`, error message).
    vdriver: Mutex<(u8, String)>,
    /// Last virtual display error sent by host (`Msg::VirtualDisplayError`).
    vdisp_err: Mutex<Option<String>>,
}

impl DisplayState {
    const fn new() -> Self {
        Self {
            monitors: Mutex::new((0, Vec::new())),
            no_display: AtomicBool::new(false),
            remote_windows: Mutex::new(Vec::new()),
            vdriver: Mutex::new((VDRIVER_NOT_INSTALLED, String::new())),
            vdisp_err: Mutex::new(None),
        }
    }
}

struct PrivacyState {
    /// True when host privacy screen is active (`Msg::PrivacyScreenState`).
    active: AtomicBool,
    /// True when host privacy screen is using physical display isolation.
    physical: AtomicBool,
    allowed: AtomicBool,
    request: Mutex<Option<(bool, Instant)>>,
    /// Last privacy screen error sent by host (`Msg::PrivacyScreenState`).
    error: Mutex<Option<String>>,
}

impl PrivacyState {
    const fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            physical: AtomicBool::new(false),
            allowed: AtomicBool::new(true),
            request: Mutex::new(None),
            error: Mutex::new(None),
        }
    }
}

pub fn set_vdriver_status(status: u8, error: String) {
    let win = crate::window::current_instance();
    *win.displays.roster.vdriver.lock().unwrap() = (status, error);
    crate::toolbar::refresh();
}

pub fn vdriver_status() -> (u8, String) {
    let win = crate::window::current_instance();
    win.displays.roster.vdriver.lock().unwrap().clone()
}

pub fn set_vdisplay_error(msg: String) {
    let win = crate::window::current_instance();
    *win.displays.roster.vdisp_err.lock().unwrap() = Some(msg);
    crate::toolbar::refresh();
}

pub fn vdisplay_error() -> Option<String> {
    let win = crate::window::current_instance();
    win.displays.roster.vdisp_err.lock().unwrap().clone()
}

pub fn clear_vdisplay_error() {
    let win = crate::window::current_instance();
    *win.displays.roster.vdisp_err.lock().unwrap() = None;
}

pub fn set_no_display(on: bool) {
    let win = crate::window::current_instance();
    if on { win.displays.cancel_dock(); }
    if win.displays.roster.no_display.swap(on, Ordering::SeqCst) != on {
        super::invalidate_absolute_position();
        if on {
            game_mouse::request_stop();
        }
        if win.is_tab_visible() {
            crate::toolbar::on_no_display_changed(on);
        }
    }
}

pub fn no_display() -> bool {
    let win = crate::window::current_instance();
    win.displays.roster.no_display.load(Ordering::SeqCst)
}

pub fn set_privacy_screen(on: bool, error: String, allowed: bool, physical: bool) {
    let win = crate::window::current_instance();
    let mut dock = win.displays.pending_dock.lock().unwrap();
    if win.displays.privacy.request.lock().unwrap().take().is_some()
        || privacy_screen() != on || privacy_physical() != (on && physical) || privacy_allowed() != allowed {
        *dock = None;
    }
    {
        let mut monitors = win.displays.roster.monitors.lock().unwrap();
        if win.displays.privacy.active.swap(on, Ordering::SeqCst) != on {
            super::invalidate_absolute_position();
        }
        win.displays.privacy.physical.store(on && physical, Ordering::SeqCst);
        if !crate::monitors::roster_allowed(on && physical, &monitors.1) {
            *monitors = (0, Vec::new());
        }
    }
    win.displays.privacy.allowed.store(allowed, Ordering::SeqCst);
    *win.displays.privacy.error.lock().unwrap() = (!error.is_empty()).then_some(error);
    drop(dock);
    crate::toolbar::on_privacy_changed();
}

pub fn privacy_screen() -> bool {
    let win = crate::window::current_instance();
    win.displays.privacy.active.load(Ordering::SeqCst)
}

pub fn privacy_physical() -> bool {
    let win = crate::window::current_instance();
    win.displays.privacy.physical.load(Ordering::SeqCst)
}

pub fn privacy_allowed() -> bool {
    let win = crate::window::current_instance();
    win.displays.privacy.allowed.load(Ordering::SeqCst)
}

pub fn privacy_error() -> Option<String> {
    let win = crate::window::current_instance();
    win.displays.privacy.error.lock().unwrap().clone()
}

pub fn clear_privacy_error() {
    let win = crate::window::current_instance();
    *win.displays.privacy.error.lock().unwrap() = None;
}

pub fn pending_privacy() -> Option<bool> {
    let win = crate::window::current_instance();
    let mut request = win.displays.privacy.request.lock().unwrap();
    if request.is_some_and(|(_, when)| when.elapsed().as_secs() >= 15) {
        *request = None;
        *win.displays.privacy.error.lock().unwrap() =
            Some(crate::i18n::tr("主机尚未确认，请重试", "No confirmation from host. Try again.").into());
    }
    request.map(|(on, _)| on)
}

pub fn request_privacy_screen(on: bool) {
    let win = crate::window::current_instance();
    let mut dock = win.displays.pending_dock.lock().unwrap();
    if pending_privacy().is_some() {
        return;
    }
    clear_privacy_error();
    let mut request = win.displays.privacy.request.lock().unwrap();
    let prefer_physical = !crate::quality::current().privacy_overlay();
    if win.state.get().is_some_and(|s| s.ctrl.send(Msg::SetPrivacyScreen { on, prefer_physical }).is_ok()) {
        super::invalidate_absolute_position();
        *dock = None;
        *request = Some((on, Instant::now()));
    }
}

pub fn monitors_list() -> (usize, Vec<MonitorDesc>) {
    let win = crate::window::current_instance();
    win.displays.roster.monitors.lock().unwrap().clone()
}

/// The host's displays: (streamed one, how many).
pub fn monitors() -> (usize, usize) {
    let win = crate::window::current_instance();
    let m = win.displays.roster.monitors.lock().unwrap();
    (m.0, m.1.len())
}

pub fn set_remote_windows(list: Vec<WindowDesc>) {
    let win = crate::window::current_instance();
    *win.displays.roster.remote_windows.lock().unwrap() = list;
    crate::toolbar::refresh();
}

pub fn remote_windows() -> Vec<WindowDesc> {
    let win = crate::window::current_instance();
    win.displays.roster.remote_windows.lock().unwrap().clone()
}

pub fn request_remote_windows(on: bool) {
    send_ctrl(Msg::WatchWindows { mode: if on { WIN_WATCH_LIST } else { WIN_WATCH_OFF } });
}

pub fn move_window_to_monitor(hwnd: u64, monitor: usize) {
    send_ctrl(Msg::MoveWindowToMonitor { hwnd, monitor: monitor.min(255) as u8 });
}

pub(crate) fn can_switch_private() -> bool {
    !detached()
        && input()
        && privacy_allowed()
        && pending_privacy().is_none()
        && crate::view::local().private_switch.load(Ordering::Acquire)
}

fn monitor_switch_blocked(
    privacy_physical: bool,
    current_index: usize,
    target_index: usize,
    can_switch_private: bool,
    all_virtual: bool,
) -> bool {
    privacy_physical && target_index != current_index && (!can_switch_private || !all_virtual)
}

fn tab_switch_locked(list: &[MonitorDesc]) -> impl Fn(&MonitorDesc, bool) -> bool + use<> {
    let private = privacy_physical() || pending_privacy() == Some(true);
    let switch_locked = private && !crate::quality::host_mac()
        && !(can_switch_private() && list.iter().all(|m| m.is_virtual));
    move |m, active| !active && (switch_locked || (private && !crate::view::private_target(m, active)))
}

pub(super) fn tab_monitor_labels() -> Vec<MonitorChip> {
    let win = super::current_instance();
    let (current, list) = &*win.displays.roster.monitors.lock().unwrap();
    viewer_menu::monitor_tab_labels(list, *current, detached(), &crate::view::detached_displays(), tab_switch_locked(list))
}

fn tab_screen_row(current: usize, list: &[MonitorDesc], index: usize, display_id: &str) -> Option<usize> {
    if detached() { return None; }
    let detached_ids = crate::view::detached_displays();
    if viewer_menu::remaining_display_count(list, &detached_ids) <= 1 { return None; }
    let row = viewer_menu::resolve_monitor_row(list, index, display_id)?;
    (!viewer_menu::is_display_detached(&detached_ids, &list[row])
        && !tab_switch_locked(list)(&list[row], row == current)).then_some(row)
}

pub(super) fn tab_screen_available(index: usize, display_id: &str) -> bool {
    let win = super::current_instance();
    let roster = win.displays.roster.monitors.lock().unwrap();
    tab_screen_row(roster.0, &roster.1, index, display_id).is_some()
}

pub(super) fn select_tab_screen(index: usize, display_id: &str) {
    let win = super::current_instance();
    let owner = win.host_window_id.load(Ordering::Acquire);
    let choose = |current, list: &[MonitorDesc]| {
        if !win.is_tab_visible() || win.host_window_id.load(Ordering::Acquire) != owner { return None; }
        tab_screen_row(current, list, index, display_id)
            .filter(|row| *row != crate::quality::displays::effective_monitor(current, list))
    };
    // A redundant, stale or locked chip must not release mouse capture. A valid one
    // is resolved again after release, which may synchronously reenter the UI.
    let selectable = {
        let roster = win.displays.roster.monitors.lock().unwrap();
        choose(roster.0, &roster.1).is_some()
    };
    if selectable { select_monitor(choose); }
}

pub fn select_monitor_index(index: usize) {
    if super::owned_display_window() { return; }
    let detached_ids = crate::view::detached_displays();
    select_monitor(|_, list| list.get(index)
        .filter(|m| !viewer_menu::is_display_detached(&detached_ids, m)).map(|_| index));
}

fn enqueue_monitor(current: usize, list: &[MonitorDesc], index: usize) -> bool {
    let Some(target) = list.get(index) else { return false };
    !monitor_switch_blocked(privacy_physical(), current, index, can_switch_private(), list.iter().all(|m| m.is_virtual))
        && crate::quality::displays::request_monitor(index.min(255) as u8, &target.id)
}

fn select_monitor(choose: impl FnOnce(usize, &[MonitorDesc]) -> Option<usize>) {
    let win = super::current_instance();
    game_mouse::request_stop(); // also invalidate a queued auto-start for the old screen
    let mut dock = win.displays.pending_dock.lock().unwrap();
    let roster = win.displays.roster.monitors.lock().unwrap();
    let Some(index) = choose(roster.0, &roster.1) else { return };
    if enqueue_monitor(roster.0, &roster.1, index) {
        *dock = None; // a manual choice supersedes a dock, even before its host reply
        if detached() {
            let id = roster.1[index].id.clone();
            drop(roster);
            set_detached(&id);
        }
    }
}

pub(crate) fn invalidate_dock_roster() {
    let win = super::current_instance();
    let mut pending = win.displays.pending_dock.lock().unwrap();
    win.displays.dock_roster_live.store(false, Ordering::Release);
    *pending = None;
    super::cancel_child_dock();
}

fn dock_row(current: usize, list: &[MonitorDesc], display: &str) -> Option<usize> {
    if !super::current_instance().displays.dock_roster_live.load(Ordering::Acquire) { return None; }
    list.get(current)?;
    let row = viewer_menu::resolve_monitor_bar_action(&viewer_menu::MonitorBarAction::Select(display), list, current)?;
    (row <= u8::MAX as usize && pending_privacy().is_none() && !no_display()
        && !tab_switch_locked(list)(&list[row], row == current)
        && !monitor_switch_blocked(privacy_physical(), current, row, can_switch_private(), list.iter().all(|m| m.is_virtual)))
        .then_some(row)
}

pub(super) fn can_dock_display(display: &str) -> bool {
    let win = super::current_instance();
    let roster = win.displays.roster.monitors.lock().unwrap();
    dock_row(roster.0, &roster.1, display).is_some()
}

pub(super) fn dock_chip_info(display: &str) -> Option<(bool, String)> {
    let win = super::current_instance();
    let roster = win.displays.roster.monitors.lock().unwrap();
    let row = dock_row(roster.0, &roster.1, display)?;
    let m = roster.1.get(row)?;
    Some((m.is_virtual, viewer_menu::display_number(&roster.1, row).to_string()))
}

pub(super) fn dock_display(child: DockChild) {
    let win = super::current_instance();
    game_mouse::request_stop();
    let mut pending = win.displays.pending_dock.lock().unwrap();
    let (current, list) = &*win.displays.roster.monitors.lock().unwrap();
    let Some(target) = dock_row(*current, list, &child.display) else { return };
    if !win.is_tab_visible() || !child.matches() { return; }
    *pending = None;
    let effective = crate::quality::displays::effective_monitor(*current, list);
    if target == *current && effective == *current && !crate::quality::displays::has_pending_monitor_switch() {
        child.close();
    } else if effective == target || enqueue_monitor(*current, list, target) {
        *pending = Some(child);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum DockReply { Close, Wait, Cancel }

fn dock_reply(current: usize, effective: usize, target: Option<usize>, changed: bool, age: Duration) -> DockReply {
    match target {
        None => DockReply::Cancel,
        Some(_) if age > Duration::from_secs(10) => DockReply::Cancel,
        Some(row) if row == current && row == effective => DockReply::Close,
        Some(row) if row == effective || changed => DockReply::Wait,
        _ => DockReply::Cancel,
    }
}

// An initial monitor announcement isn't a switch. It can arrive after the cursor
// reader's first (edge-triggered) hint, which must survive until first present.
fn game_mouse_display_changed(old: Option<&str>, new: Option<&str>) -> bool {
    old.is_some() && old != new
}

/// The host sent its display list (any thread, also before the window exists).
pub fn set_monitors(current: usize, list: &[MonitorDesc]) {
    let win = crate::window::current_instance();
    // Serialize the host reply with UI enqueues, manual selections and privacy transitions.
    let mut pending = win.displays.pending_dock.lock().unwrap();
    let (changed, roster_changed) = {
        let mut previous = win.displays.roster.monitors.lock().unwrap();
        let old = previous.1.get(previous.0);
        let new = list.get(current);
        // The same display ID can move on the host desktop or change size/rotation.
        if previous.0 != current || old != new {
            super::invalidate_absolute_position();
        }
        let changed = game_mouse_display_changed(old.map(|m| m.id.as_str()), new.map(|m| m.id.as_str()));
        let roster_changed = previous.1 != list;
        *previous = (current, list.to_vec());
        (changed, roster_changed)
    };
    win.displays.dock_roster_live.store(true, Ordering::Release);
    let popout = detached();
    crate::quality::current().observe_monitors(current, list, popout, roster_changed);
    if let Some(child) = pending.as_ref() {
        let target = dock_row(current, list, &child.display);
        let effective = crate::quality::displays::effective_monitor(current, list);
        let reply = dock_reply(current, effective, target, roster_changed, child.since.elapsed());
        if reply != DockReply::Wait || !win.is_tab_visible() || !child.matches() {
            if reply == DockReply::Close && win.is_tab_visible() { child.close(); }
            *pending = None;
        }
    }
    drop(pending);
    if changed {
        game_mouse::request_stop();
    }
    if !list.is_empty() {
        set_no_display(false);
        if popout && let Some(m) = list.get(current) {
            set_detached(&m.id);
        }
    }
    let h = win.window.load(Ordering::Relaxed);
    if h != 0 {
        // The UI resolves the active tab at dispatch time, even if this monitor
        // update came from a background tab or raced a window move.
        unsafe {
            use windows::Win32::{Foundation::{LPARAM, WPARAM}, UI::WindowsAndMessaging::PostMessageW};
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_APP_REFRESH_TITLE, WPARAM(0), LPARAM(0));
        }
    }
    invalidate_cursor(&win);
}

pub(super) fn current_monitor_wh() -> Option<(u32, u32)> {
    let win = crate::window::current_instance();
    let m = win.displays.roster.monitors.lock().unwrap();
    m.1.get(m.0).map(|d| (d.width, d.height))
}

/// The stream changed size (another display, or the host's resolution
/// changed): map the pointer for the new size.
pub fn set_stream(size: (u32, u32)) {
    let win = crate::window::current_instance();
    let Some(s) = win.state.get() else {
        return;
    };
    let Some(size) = super::valid_stream_size(size) else { return };
    *s.stream.lock().unwrap() = Some(size);
    s.invalidate_absolute_position();
    invalidate_cursor(&win);
}

fn display_label(list: &[MonitorDesc], index: usize) -> Option<String> {
    let cur = list.get(index)?;
    let n = viewer_menu::display_number(list, index);
    if cur.is_virtual {
        Some(if crate::i18n::is_en() { format!("Virtual {n}") } else { format!("虚拟屏 {n}") })
    } else {
        Some(if cur.primary {
            if crate::i18n::is_en() { format!("Primary {n}") } else { format!("主屏 {n}") }
        } else if crate::i18n::is_en() {
            format!("Display {n}")
        } else {
            format!("屏幕 {n}")
        })
    }
}

pub(super) fn active_display_label() -> Option<String> {
    let win = crate::window::current_instance();
    let m = win.displays.roster.monitors.lock().unwrap();
    display_label(&m.1, m.0)
}

pub(super) fn active_display_badge() -> Option<(bool, String)> {
    let win = crate::window::current_instance();
    let m = win.displays.roster.monitors.lock().unwrap();
    let cur = m.1.get(m.0)?;
    Some((cur.is_virtual, viewer_menu::display_number(&m.1, m.0).to_string()))
}

#[cfg(test)]
mod tests {
    use super::{DockReply::*, MonitorDesc, display_label, dock_reply, game_mouse_display_changed, monitor_switch_blocked};
    use std::time::Duration;

    #[test]
    fn dock_waits_for_the_host_not_the_enqueued_or_intermediate_screen() {
        let now = Duration::ZERO;
        assert_eq!(dock_reply(1, 1, Some(1), false, now), Close);
        assert_eq!(dock_reply(0, 1, Some(1), false, now), Wait);
        assert_eq!(dock_reply(0, 0, Some(1), true, now), Wait); // topology update, not rejection
        assert_eq!(dock_reply(0, 0, Some(1), false, now), Cancel); // host echoed unchanged roster
        assert_eq!(dock_reply(1, 0, Some(1), false, now), Cancel); // conflicting pending screen
        assert_eq!(dock_reply(1, 1, None, true, now), Cancel); // ID removed or ambiguous
        assert_eq!(dock_reply(1, 1, Some(1), false, Duration::from_millis(10001)), Cancel);
    }

    #[test]
    fn game_mouse_initial_monitor_does_not_cancel_early_hint() {
        assert!(!game_mouse_display_changed(None, Some("A")));
        assert!(!game_mouse_display_changed(Some("A"), Some("A")));
        assert!(game_mouse_display_changed(Some("A"), Some("B")));
        assert!(game_mouse_display_changed(Some("A"), None));
    }

    #[test]
    fn non_physical_privacy_allows_monitor_switch() {
        assert!(!monitor_switch_blocked(false, 0, 1, false, false));
        assert!(!monitor_switch_blocked(false, 0, 1, true, false));
    }

    #[test]
    fn physical_privacy_screen_blocks_physical_monitor_switch() {
        assert!(monitor_switch_blocked(true, 0, 1, false, false));
        assert!(monitor_switch_blocked(true, 0, 1, true, false));
        assert!(monitor_switch_blocked(true, 0, 1, false, true));
        assert!(!monitor_switch_blocked(true, 0, 1, true, true));
        assert!(!monitor_switch_blocked(true, 0, 0, false, false));
    }

    #[test]
    fn display_label_uses_primary_flag_when_secondary_is_first() {
        let list = vec![
            MonitorDesc {
                name: "DISPLAY1".into(),
                id: "mac-2".into(),
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
                primary: false,
                rotation: 0,
                hz: 60,
                is_virtual: false,
                kind: 0,
                slot: 0,
                dpi_percent: 0,
                dpi_min_percent: 0,
                dpi_max_percent: 0,
                dpi_two_step: false,
                protected: false,
                is_privacy_auto: false,
                physical_off: false,
                can_physical_off: false,
            },
            MonitorDesc {
                name: "DISPLAY2".into(),
                id: "mac-1".into(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                primary: true,
                rotation: 0,
                hz: 60,
                is_virtual: false,
                kind: 0,
                slot: 0,
                dpi_percent: 0,
                dpi_min_percent: 0,
                dpi_max_percent: 0,
                dpi_two_step: false,
                protected: false,
                is_privacy_auto: false,
                physical_off: false,
                can_physical_off: false,
            },
        ];
        assert_eq!(display_label(&list, 0).as_deref(), Some(crate::i18n::tr("屏幕 1", "Display 1")));
        assert_eq!(display_label(&list, 1).as_deref(), Some(crate::i18n::tr("主屏 2", "Primary 2")));
    }

    fn test_monitor(id: &str, primary: bool, is_virtual: bool) -> MonitorDesc {
        MonitorDesc {
            name: id.into(),
            id: id.into(),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            primary,
            rotation: 0,
            hz: 60,
            is_virtual,
            kind: 0,
            slot: 0,
            dpi_percent: 0,
            dpi_min_percent: 0,
            dpi_max_percent: 0,
            dpi_two_step: false,
            protected: false,
            is_privacy_auto: false,
            physical_off: false,
            can_physical_off: false,
        }
    }

    #[test]
    fn display_label_edge_cases() {
        // No monitor marked primary: physical monitors use Display N / 屏幕 N.
        let no_primary = vec![
            test_monitor("phys-1", false, false),
            test_monitor("phys-2", false, false),
        ];
        assert_eq!(display_label(&no_primary, 0).as_deref(), Some(crate::i18n::tr("屏幕 1", "Display 1")));
        assert_eq!(display_label(&no_primary, 1).as_deref(), Some(crate::i18n::tr("屏幕 2", "Display 2")));
        assert_eq!(display_label(&no_primary, 2), None);

        // Mixed virtual + physical: virtual and physical indices count independently.
        let mixed = vec![
            test_monitor("virt-1", false, true),
            test_monitor("phys-1", false, false),
            test_monitor("virt-2", false, true),
            test_monitor("phys-2", true, false),
        ];
        assert_eq!(display_label(&mixed, 0).as_deref(), Some(crate::i18n::tr("虚拟屏 1", "Virtual 1")));
        assert_eq!(display_label(&mixed, 1).as_deref(), Some(crate::i18n::tr("屏幕 1", "Display 1")));
        assert_eq!(display_label(&mixed, 2).as_deref(), Some(crate::i18n::tr("虚拟屏 2", "Virtual 2")));
        assert_eq!(display_label(&mixed, 3).as_deref(), Some(crate::i18n::tr("主屏 2", "Primary 2")));
        assert_eq!(display_label(&mixed, 4), None);

        // Empty roster out-of-bounds returns None.
        assert_eq!(display_label(&[], 0), None);
    }
}

pub(crate) struct DisplaysState {
    roster: DisplayState,
    privacy: PrivacyState,
    pending_dock: Mutex<Option<DockChild>>,
    // The UI keeps its old roster through reconnect; it must not authorize docking.
    dock_roster_live: AtomicBool,
}

impl DisplaysState {
    pub(super) fn cancel_dock(&self) {
        *self.pending_dock.lock().unwrap() = None;
    }

    pub(crate) fn new() -> Self {
        Self {
            roster: DisplayState::new(),
            privacy: PrivacyState::new(),
            pending_dock: Mutex::new(None),
            dock_roster_live: AtomicBool::new(false),
        }
    }
}
