use std::{collections::HashSet, time::Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};

use super::actions::{MonEffect, run_mon_action, slider_at, slider_vol};
use super::*;
use crate::{
    gdi::{self, Canvas, rect, rgb},
    i18n::tr,
    proto::{MonitorDesc, WindowDesc},
};

pub(super) fn test_state() -> State {
    let now = Instant::now();
    State {
        owner: HWND::default(),
        full: false,
        started: now,
        t: 1.0,
        open: true,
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
        monitor_menu: true,
        more_menu: false,
        more_guide: false,
        mon_view: MonView::List,
        no_disp_create_open: false,
        mon_preset: MonPreset::Custom,
        mon_w_buf: "1920".into(),
        mon_h_buf: "1080".into(),
        mon_hz_buf: "60".into(),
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
        pop_hwnd: HWND::default(),
        tip_hwnd: HWND::default(),
        tab_hwnd: HWND::default(),
        proxy_hwnd: HWND::default(),
        bar_gpu_glass: false,
        pop_gpu_glass: false,
        tip_gpu_glass: false,
        last_light: false,
        last_trans: true,
        parts: Vec::new(),
        bar_hits: Vec::new(),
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
    }
}

#[test]
fn first_show_and_hold_release_get_distinct_autohide_deadlines() {
    use super::actions::autohide_deadline;
    let mut st = test_state();
    let now = st.started;
    assert_eq!(autohide_deadline(&mut st, false, now), None);
    st.full = true;
    assert_eq!(autohide_deadline(&mut st, false, now), Some(now + FIRST_SHOW));
    let later = now + FIRST_SHOW + LINGER;
    assert_eq!(autohide_deadline(&mut st, true, later), None);
    assert_eq!(autohide_deadline(&mut st, false, later), Some(later + LINGER));
    st.open = false;
    assert_eq!(autohide_deadline(&mut st, false, later), None);
}

#[test]
fn anchored_left_centers_and_clamps_to_edges() {
    assert_eq!(anchored_left(0, 1920, 400, 0.5, 12), 760);
    assert_eq!(anchored_left(100, 1920, 400, 0.0, 12), 112);
    assert_eq!(anchored_left(100, 1920, 400, 1.0, 12), 100 + 1920 - 12 - 400);
    assert_eq!(anchored_left(0, 1920, 400, 0.25, 12), 280);
}

#[test]
fn dragged_tab_ratio_moves_linearly_and_clamps_within_margins() {
    let r = dragged_tab_ratio(0.5, 192, 1920, 68, 16);
    assert!((r - 0.6).abs() < 1e-4, "expected ~0.6, got {r}");
    let left_clamped = dragged_tab_ratio(0.5, -5000, 1920, 68, 16);
    let expected_min = (16.0 + 34.0) / 1920.0;
    assert!((left_clamped - expected_min).abs() < 1e-4);
    let right_clamped = dragged_tab_ratio(0.5, 5000, 1920, 68, 16);
    let expected_max = (1920.0 - 16.0 - 34.0) / 1920.0;
    assert!((right_clamped - expected_max).abs() < 1e-4);
}

#[test]
fn mon_closing_clears_on_removal_error_and_dismiss() {
    let mut st = test_state();
    let mut look = test_look();
    st.mon_closing.insert("virt-1".into());
    st.mon_closing.insert("virt-2".into());

    // Still present with no error: both remain in-flight.
    prune_mon_closing(&mut st, &look);
    assert!(st.mon_closing.contains("virt-1"));
    assert!(st.mon_closing.contains("virt-2"));

    // Removing virt-1 from monitor_list clears only virt-1.
    look.monitor_list.retain(|m| m.id != "virt-1");
    prune_mon_closing(&mut st, &look);
    assert!(!st.mon_closing.contains("virt-1"));
    assert!(st.mon_closing.contains("virt-2"));

    // Error clears all remaining in-flight close states so user can retry.
    look.vdisplay_error = Some("close failed".into());
    prune_mon_closing(&mut st, &look);
    assert!(st.mon_closing.is_empty());

    // Dismissing the monitor menu clears in-flight close states.
    st.monitor_menu = true;
    st.mon_closing.insert("virt-2".into());
    assert!(dismiss_popup_state(&mut st));
    assert!(!st.monitor_menu);
    assert!(st.mon_closing.is_empty());
}

#[test]
fn monitor_row_follows_its_display_across_hotplug() {
    let mut list = test_look().monitor_list;
    list.swap(0, 1);
    assert_eq!(resolve_monitor_row(&list, 0, "phys-1"), Some(1));
    list.remove(1);
    assert_eq!(resolve_monitor_row(&list, 0, "phys-1"), None);
    list[0].id.clear();
    assert_eq!(resolve_monitor_row(&list, 0, ""), Some(0));
    assert_eq!(resolve_monitor_row(&list, 1, ""), None);
}

pub(super) fn test_look() -> Look {
    Look {
        tone: Tone::Good,
        badge: "局域网直连 · 3 ms".into(),
        rows: Vec::new(),
        file_active: false,
        has_file_peer: true,
        file_jobs: Vec::new(),
        hold: false,
        input: true,
        released: false,
        full: false,
        pinned: false,
        monitor_idx: 0,
        remembered_dpi: 0,
        remember_monitor_dpi: false,
        monitor_list: vec![
            MonitorDesc {
                name: "DISPLAY1".into(),
                id: "phys-1".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                primary: true,
                rotation: 0,
                hz: 60,
                is_virtual: false,
                kind: 0,
                slot: 0,
                dpi_percent: 100, dpi_min_percent: 100, dpi_max_percent: 300, dpi_two_step: false,
                protected: false,
                is_privacy_auto: false,
                physical_off: false,
                can_physical_off: false,
            },
            MonitorDesc {
                name: "DISPLAY2".into(),
                id: "virt-1".into(),
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
                primary: false,
                rotation: 0,
                hz: 60,
                is_virtual: true,
                kind: crate::proto::VDISP_KIND_TEMP,
                slot: 1,
                dpi_percent: 100, dpi_min_percent: 100, dpi_max_percent: 300, dpi_two_step: false,
                protected: false,
                is_privacy_auto: false,
                physical_off: false,
                can_physical_off: false,
            },
            MonitorDesc {
                name: "DISPLAY3".into(),
                id: "virt-2".into(),
                x: 3840,
                y: 0,
                width: 2560,
                height: 1440,
                primary: false,
                rotation: 0,
                hz: 144,
                is_virtual: true,
                kind: crate::proto::VDISP_KIND_PERSISTENT,
                slot: 2,
                dpi_percent: 100, dpi_min_percent: 100, dpi_max_percent: 300, dpi_two_step: false,
                protected: false,
                is_privacy_auto: false,
                physical_off: false,
                can_physical_off: false,
            },
        ],
        windows: vec![
            WindowDesc {
                hwnd: 0x2001,
                app_key: "code".into(),
                app_name: "VS Code".into(),
                title: "main.rs".into(),
                monitor: 1,
                ..Default::default()
            },
            WindowDesc {
                hwnd: 0x2002,
                app_key: "msedge".into(),
                app_name: "Edge".into(),
                title: "Docs".into(),
                monitor: 0,
                ..Default::default()
            },
        ],
        vdriver_status: crate::proto::VDRIVER_INSTALLED,
        vdriver_error: String::new(),
        vdisplay_error: None,
        privacy_screen: false,
        privacy_physical: false,
        private_switch: false,
        privacy_allowed: true,
        privacy_auto: false,
        lock_on_disconnect: false,
        privacy_overlay: true,
        remember_vdisplays: false,
        remembered_vdisplay_count: 0,
        vdisplay_memory_supported: true,
        privacy_pending: None,
        privacy_error: None,
        no_display: false,
        audio_enabled: true,
        audio_mute_host: false,
        host_mac: false,
        host_linux: false,
        invert_scroll: false,
        clipboard_sync: true,
        swap_ctrl_cmd: true,
        keymap_count: 0,
        local_passthrough: crate::hotkeys::LocalPassthrough::EMPTY,
        local_passthrough_paused: false,
    }
}

fn paint_hits(layout: &MonLayout, st: &State) -> Vec<(MonAction, RECT)> {
    let px = |v: i32| v;
    let mut c = Canvas::offscreen(layout.size.0 + 16, layout.size.1 + 16, rgb(PAL_DARK.pop_bg));
    let fonts = PopupFonts::from_canvas(&mut c, &px);
    let mut hits = Vec::new();
    paint_mon_layout_with_fonts(&c, layout, POINT { x: 8, y: 8 }, &px, fonts, st, &PAL_DARK, &mut hits);
    hits
}

fn guide_layout_for_test(look: &Look) -> MonLayout {
    let px = |v: i32| v;
    let mut c = Canvas::offscreen(1, 1, rgb(PAL_DARK.pop_bg));
    let fonts = PopupFonts::from_canvas(&mut c, &px);
    more_guide_layout_with_dc(&c, fonts, &px, look, &PAL_DARK)
}

fn no_display_layout_for_test(st: &State, look: &Look) -> MonLayout {
    let px = |v: i32| v;
    let mut c = Canvas::offscreen(1, 1, rgb(PAL_DARK.pop_bg));
    let fonts = PopupFonts::from_canvas(&mut c, &px);
    no_display_card_layout_with_dc(&c, fonts, &px, st, look, &PAL_DARK)
}

fn create_layout_for_test(st: &State, look: &Look) -> MonLayout {
    let px = |v: i32| v;
    let mut c = Canvas::offscreen(1, 1, rgb(PAL_DARK.pop_bg));
    let fonts = PopupFonts::from_canvas(&mut c, &px);
    monitor_create_layout_with_dc(&c, fonts, &px, st, look, &PAL_DARK)
}

#[test]
fn more_menu_opens_and_closes_user_guide_subview() {
    let mut st = test_state();
    let look = test_look();

    assert_eq!(run_mon_action(&mut st, MonAction::MoreOpenGuide), MonEffect::Refresh);
    assert!(st.more_guide);
    let guide = guide_layout_for_test(&look);
    assert!(guide.size.0 >= 324 && guide.size.1 > 160);
    let hits = paint_hits(&guide, &st);
    assert!(hits.iter().any(|(a, _)| matches!(a, MonAction::MoreBackFromGuide)));
    let texts = texts(&guide);
    assert!(texts.iter().any(|t| t == "Ctrl+Alt+Shift+Z"));
    assert!(texts.iter().any(|t| t == "Ctrl+Alt+Shift+G"));
    assert!(texts.iter().any(|t| t == tr("长按 Esc", "Hold Esc")));
    assert!(texts.iter().any(|t| t == "Ctrl+Alt+Shift+Q"));
    assert!(texts.iter().any(|t| t == "Ctrl+Alt+End"));

    assert_eq!(run_mon_action(&mut st, MonAction::MoreBackFromGuide), MonEffect::Refresh);
    assert!(!st.more_guide);
}

fn texts(layout: &MonLayout) -> Vec<String> {
    layout
        .elems
        .iter()
        .filter_map(|e| match e {
            MonElem::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn displays_cascade_supports_restore_vdisplays_on_windows_and_mac() {
    let st = test_state();
    let mut look = test_look();

    // Windows host: restore row is enabled when memory_supported, disabled when unsupported & off,
    // still clickable to turn off when unsupported & on, and shows saved count when on.
    let items = display_menu_items(&st, &look, false, true, &[], &[]);
    assert!(items.iter().any(|it| matches!(
        it,
        CascadeItem::Row {
            id,
            checked: false,
            disabled: false,
            subtitle: None,
            action: CascadeAction::Mon(MonAction::ToggleRememberVdisplays),
            ..
        } if id == "vdisp_restore"
    )));

    look.remember_vdisplays = true;
    look.remembered_vdisplay_count = 2;
    let items = display_menu_items(&st, &look, false, true, &[], &[]);
    assert!(items.iter().any(|it| matches!(
        it,
        CascadeItem::Row {
            id,
            checked: true,
            disabled: false,
            subtitle: Some(sub),
            action: CascadeAction::Mon(MonAction::ToggleRememberVdisplays),
            ..
        } if id == "vdisp_restore" && sub == &tr("已记住 2 块", "2 saved")
    )));

    look.vdisplay_memory_supported = false;
    look.remember_vdisplays = false;
    let items = display_menu_items(&st, &look, false, true, &[], &[]);
    assert!(items.iter().any(|it| matches!(
        it,
        CascadeItem::Row {
            id,
            checked: false,
            disabled: true,
            subtitle: Some(sub),
            ..
        } if id == "vdisp_restore" && sub == tr("对方尚未确认支持", "Host support unconfirmed")
    )));

    look.remember_vdisplays = true;
    let items = display_menu_items(&st, &look, false, true, &[], &[]);
    assert!(items.iter().any(|it| matches!(
        it,
        CascadeItem::Row { id, checked: true, disabled: false, .. } if id == "vdisp_restore"
    )));

    // Mac host: supports Create + Restore when installed, Unavailable note on FAILED, never InstallDriver.
    look.host_mac = true;
    look.vdisplay_memory_supported = true;
    let mac_items = display_menu_items(&st, &look, false, false, &[], &[]);
    assert!(mac_items.iter().any(|it| matches!(it, CascadeItem::Submenu { id, disabled: false, .. } if id == "vdisp_create")));
    assert!(mac_items.iter().any(|it| matches!(it, CascadeItem::Row { id, .. } if id == "vdisp_restore")));
    assert!(!mac_items.iter().any(|it| matches!(it, CascadeItem::Row { id, .. } if id == "vdisp_install")));

    look.vdriver_status = crate::proto::VDRIVER_FAILED;
    let mac_failed = display_menu_items(&st, &look, false, false, &[], &[]);
    assert!(mac_failed.iter().any(|it| matches!(it, CascadeItem::Note { text, .. } if text == tr("对方 Mac 虚拟屏不可用", "Virtual displays unavailable on this Mac"))));
    assert!(!mac_failed.iter().any(|it| matches!(it, CascadeItem::Row { id, .. } if id == "vdisp_install")));

    // Detached and Linux host hide virtual display creation and restore.
    look.vdriver_status = crate::proto::VDRIVER_INSTALLED;
    let detached_items = display_menu_items(&st, &look, true, false, &[], &[]);
    assert!(!detached_items.iter().any(|it| matches!(it, CascadeItem::Submenu { id, .. } if id == "vdisp_create")));
    assert!(!detached_items.iter().any(|it| matches!(it, CascadeItem::Row { id, .. } if id == "vdisp_restore")));

    look.host_mac = false;
    look.host_linux = true;
    let linux_items = display_menu_items(&st, &look, false, false, &[], &[]);
    assert!(!linux_items.iter().any(|it| matches!(it, CascadeItem::Submenu { id, .. } if id == "vdisp_create")));
    assert!(!linux_items.iter().any(|it| matches!(it, CascadeItem::Row { id, .. } if id == "vdisp_restore")));
}

#[test]
fn clipboard_sync_row_tracks_saved_state_only_in_interactive_main_window() {
    let mut look = test_look();
    for input in [false, true] {
        look.input = input;
        for detached in [false, true] {
            for enabled in [false, true] {
                look.clipboard_sync = enabled;
                let states: Vec<_> = more_menu_items(&look, detached).iter().filter_map(|it| match it {
                    CascadeItem::Row { action: CascadeAction::Mon(MonAction::ToggleClipboardSync), icon, disabled, checked, .. } => {
                        assert!(matches!(icon, Some(ActionIconKind::Clipboard)) && !disabled);
                        Some(*checked)
                    }
                    _ => None,
                }).collect();
                assert_eq!(states, (input && !detached).then_some(enabled).as_slice());
            }
        }
    }
}

#[test]
fn more_menu_passthrough_submenu_matches_privacy_pattern() {
    use crate::hotkeys::{Hotkeys, LocalPassthrough};
    let find_sub = |look: &Look| {
        more_menu_items(look, false).into_iter().find_map(|it| match it {
            CascadeItem::Submenu { id, subtitle, disabled, children, .. } if id == "more_passthrough" => {
                Some((subtitle, disabled, children))
            }
            _ => None,
        }).expect("more_passthrough submenu")
    };

    // Unconfigured: parent shows Off, toggle is disabled, settings hint is shown at bottom.
    let empty = test_look();
    let (sub, disabled, children) = find_sub(&empty);
    assert_eq!(sub.as_deref(), Some(tr("已关闭", "Off")));
    assert!(!disabled);
    assert!(matches!(
        children.first(),
        Some(CascadeItem::Row { action: CascadeAction::Mon(MonAction::ToggleLocalPassthrough), checked: false, disabled: true, .. })
    ));
    assert!(matches!(children.last(), Some(CascadeItem::Note { text, .. }) if text == tr("可在大厅「设置」中修改", "Configure in Lobby Settings")));

    // Configured & active: parent shows On, toggle is checked & enabled, configured keys are listed.
    let lp = LocalPassthrough::EMPTY.add(0x7b, 0, Hotkeys::default()).unwrap();
    let mut active = test_look();
    active.local_passthrough = lp;
    let (sub, _, children) = find_sub(&active);
    assert_eq!(sub.as_deref(), Some(tr("已开启", "On")));
    assert!(matches!(
        children.first(),
        Some(CascadeItem::Row { action: CascadeAction::Mon(MonAction::ToggleLocalPassthrough), checked: true, disabled: false, .. })
    ));
    assert!(children.iter().any(|it| matches!(it, CascadeItem::Note { text, .. } if text == "F12")));

    // Configured & paused: parent shows Off, toggle is unchecked & enabled, configured keys remain listed.
    active.local_passthrough_paused = true;
    let (sub, _, children) = find_sub(&active);
    assert_eq!(sub.as_deref(), Some(tr("已关闭", "Off")));
    assert!(matches!(
        children.first(),
        Some(CascadeItem::Row { action: CascadeAction::Mon(MonAction::ToggleLocalPassthrough), checked: false, disabled: false, .. })
    ));
    assert!(children.iter().any(|it| matches!(it, CascadeItem::Note { text, .. } if text == "F12")));
}

#[test]
fn more_cascade_mac_host_exposes_force_quit_and_privacy_without_mode() {
    let mut st = test_state();
    let mut look = test_look();
    look.host_mac = true;

    let items = more_menu_items(&look, false);
    assert!(items.iter().any(|it| matches!(
        it,
        CascadeItem::Row {
            id,
            icon: Some(ActionIconKind::ForceQuit),
            hint: Some(h),
            disabled: false,
            action: CascadeAction::Mon(MonAction::MoreSendSas),
            ..
        } if id == "more_force_quit" && h == crate::mac_keys::FORCE_QUIT_PC
    )));
    let priv_children = items.iter().find_map(|it| match it {
        CascadeItem::Submenu { id, children, .. } if id == "more_privacy" => Some(children),
        _ => None,
    }).expect("Mac host exposes Privacy Screen submenu");
    assert!(priv_children.iter().any(|it| matches!(it, CascadeItem::Row { id, disabled: false, .. } if id == "priv_toggle")));
    assert!(!priv_children.iter().any(|it| matches!(it, CascadeItem::Submenu { id, .. } if id == "priv_mode")));

    // Detached window hides Privacy Screen on Mac.
    let detached = more_menu_items(&look, true);
    assert!(!detached.iter().any(|it| matches!(it, CascadeItem::Submenu { id, .. } if id == "more_privacy")));

    // Key Mapping entry appears in More menu (Ctrl/Win swap lives inside it, not as a separate menu row).
    assert!(!items.iter().any(|it| matches!(it, CascadeItem::Row { id, .. } if id == "more_swap_ctrl")));
    assert!(items.iter().any(|it| matches!(
        it,
        CascadeItem::Row {
            id,
            subtitle: None,
            disabled: false,
            action: CascadeAction::Mon(MonAction::OpenKeymap),
            ..
        } if id == "more_keymap"
    )));
    look.keymap_count = 2;
    let custom_items = more_menu_items(&look, false);
    assert!(custom_items.iter().any(|it| matches!(
        it,
        CascadeItem::Row { id, subtitle: Some(s), .. } if id == "more_keymap" && s.contains('2')
    )));
    assert!(custom_items.iter().any(|it| matches!(
        it,
        CascadeItem::Row { id, hint: Some(h), .. } if id == "more_force_quit" && h == "Cmd+Opt+Esc"
    )));
    let custom_guide = texts(&guide_layout_for_test(&look));
    assert!(custom_guide.iter().any(|t| t.starts_with("Cmd+Opt+Esc")));
    assert!(!custom_guide.iter().any(|t| t.contains("Ctrl+C / Ctrl+V") || t.contains("Win+C / Win+V")));
    look.keymap_count = 0;

    // Unswapped Ctrl/Win updates Force Quit hint and Mac guide.
    look.swap_ctrl_cmd = false;
    let unswapped = more_menu_items(&look, false);
    assert!(unswapped.iter().any(|it| matches!(
        it,
        CascadeItem::Row { id, hint: Some(h), .. } if id == "more_force_quit" && h == "Win+Alt+Esc"
    )));
    let guide = texts(&guide_layout_for_test(&look));
    assert!(guide.iter().any(|t| t == "Command"));
    assert!(guide.iter().any(|t| t.contains("Win+C / Win+V")));
    assert!(guide.iter().any(|t| t.starts_with("Win+Alt+Esc") && t.ends_with("End")));
    assert!(!guide.iter().any(|t| t.contains(['⌘', '⌥', '⌃', '⇧'])));

    // Headless Mac card & create view never offer Windows driver install when unavailable.
    let no_disp = no_display_layout_for_test(&st, &look);
    assert!(paint_hits(&no_disp, &st).iter().any(|(a, _)| *a == MonAction::OpenNoDisplayCreate));
    look.vdriver_status = crate::proto::VDRIVER_NOT_INSTALLED;
    assert!(!paint_hits(&no_display_layout_for_test(&st, &look), &st).iter().any(|(a, _)| *a == MonAction::InstallDriver));
    st.mon_view = MonView::Create;
    assert!(!paint_hits(&create_layout_for_test(&st, &look), &st).iter().any(|(a, _)| *a == MonAction::InstallDriver));

    // Windows host keeps priv_mode submenu with physical screen off enabled; Linux disables physical.
    look.host_mac = false;
    let win_items = more_menu_items(&look, false);
    let win_priv = win_items.iter().find_map(|it| match it {
        CascadeItem::Submenu { id, children, .. } if id == "more_privacy" => Some(children),
        _ => None,
    }).expect("Windows privacy");
    assert!(win_priv.iter().any(|it| matches!(it, CascadeItem::Submenu { id, .. } if id == "priv_mode")));

    look.host_linux = true;
    let linux_items = more_menu_items(&look, false);
    let linux_mode = linux_items.iter().find_map(|it| match it {
        CascadeItem::Submenu { id, children, .. } if id == "more_privacy" => {
            children.iter().find_map(|c| match c {
                CascadeItem::Submenu { id, children, .. } if id == "priv_mode" => Some(children),
                _ => None,
            })
        }
        _ => None,
    }).expect("Linux privacy mode");
    assert!(linux_mode.iter().any(|it| matches!(it, CascadeItem::Row { id, disabled: true, .. } if id == "priv_mode_physical")));
    assert!(linux_mode.iter().any(|it| matches!(it, CascadeItem::Row { id, disabled: false, checked: true, .. } if id == "priv_mode_overlay")));
}

#[test]
fn files_panel_gates_actions_by_input_and_file_peer() {
    let st = test_state();
    let px = |v: i32| v;
    let paint_file_hits = |input: bool, has_peer: bool| {
        let mut look = test_look();
        look.input = input;
        look.has_file_peer = has_peer;
        let r = rect(0, 0, 244, 140);
        let mut c = Canvas::offscreen(244, 140, rgb(PAL_DARK.pop_bg));
        let fonts = PopupFonts::from_canvas(&mut c, &px);
        let mut hits = Vec::new();
        paint_files_panel(&c, &r, &px, fonts, &st, &look, &PAL_DARK, &mut hits);
        hits
    };

    let full_hits = paint_file_hits(true, true);
    assert!(full_hits.iter().any(|(a, _)| *a == MonAction::FilesPick));
    assert!(full_hits.iter().any(|(a, _)| *a == MonAction::FilesOpenDefaultDir));

    let no_peer_hits = paint_file_hits(true, false);
    assert!(!no_peer_hits.iter().any(|(a, _)| *a == MonAction::FilesPick));
    assert!(no_peer_hits.iter().any(|(a, _)| *a == MonAction::FilesOpenDefaultDir));

    for peer in [false, true] {
        let view_only_hits = paint_file_hits(false, peer);
        assert!(!view_only_hits.iter().any(|(a, _)| *a == MonAction::FilesPick));
        assert!(!view_only_hits.iter().any(|(a, _)| *a == MonAction::FilesOpenDefaultDir));
    }
}

#[test]
fn files_wheel_pages_mixed_jobs_and_clamps_after_removal() {
    use crate::files::{Direction, Phase, TransferJobSnapshot};

    let mut look = test_look();
    look.file_jobs = (0..9).map(|i| {
        let phase = match i { 6 => Phase::Transferring, 7 => Phase::Failed, _ => Phase::Completed };
        TransferJobSnapshot {
            direction: Direction::Receive, phase, job_id: i.to_string(), peer_id: String::new(),
            title: i.to_string(), files_done: 0, files_total: 1, bytes_done: 0, bytes_total: 1,
            speed_bps: 0.0, eta_secs: None, primary_saved_path: Some(i.to_string().into()), saved_file_paths: None,
            saved_dir: None, error_message: None, can_retry: i == 7, can_cancel: i == 6, updated_at_ms: 0,
        }
    }).collect();
    let mut st = test_state();
    st.files_menu = true;
    let paint = |st: &State, look: &Look| {
        let (w, h) = files_panel_size(&|v| v, look, st.files_scroll);
        let r = rect(0, 0, w, h);
        let mut c = Canvas::offscreen(w, h, rgb(PAL_DARK.pop_bg));
        let fonts = PopupFonts::from_canvas(&mut c, &|v| v);
        let mut hits = Vec::new();
        paint_files_panel(&c, &r, &|v| v, fonts, st, look, &PAL_DARK, &mut hits);
        assert!(hits.iter().all(|(_, r)| r.bottom <= h));
        (h, hits.into_iter().skip(2).map(|(a, _)| a).collect::<Vec<_>>())
    };
    let (first_h, first) = paint(&st, &look);
    assert_eq!(first, (0..6).map(|i| MonAction::FilesOpenFolder(i.to_string().into())).collect::<Vec<_>>());
    st.mon_pressed = Some(2);
    assert!(!scroll_files(&mut st, 9, -60));
    assert!(scroll_files(&mut st, 9, -60));
    assert_eq!(st.files_scroll, 1);
    assert_eq!(st.mon_pressed, None);
    assert!(scroll_files(&mut st, 9, -720));
    assert!(!scroll_files(&mut st, 9, -120));
    let (last_h, last) = paint(&st, &look);
    assert_eq!(last_h - first_h, 32);
    assert_eq!(last, [
        MonAction::FilesOpenFolder("3".into()), MonAction::FilesOpenFolder("4".into()),
        MonAction::FilesOpenFolder("5".into()), MonAction::FilesCancel("6".into()),
        MonAction::FilesRetry("7".into()), MonAction::FilesOpenFolder("8".into()),
    ]);
    assert!(scroll_files(&mut st, 9, 1200));
    assert_eq!(st.files_scroll, 0);
    assert!(scroll_files(&mut st, 9, -360));
    look.file_jobs.truncate(2);
    assert_eq!(paint(&st, &look).1, first[..2]);
    assert!(scroll_files(&mut st, 2, 0));
    assert_eq!(st.files_scroll, 0);
    assert!(scroll_files(&mut st, 9, -120));
    assert!(dismiss_popup_state(&mut st));
    assert_eq!(st.files_scroll, 0);
}


#[cfg(not(feature = "preview"))]
#[test]
fn input_preference_actions_refresh_only_after_a_successful_save() {
    let _ui_guard = window::test_ui_host_lock();
    use crate::{audio::config::AudioSession, proto::Streaming, quality::QualitySession, view::CtrlTx};
    let dir = std::env::temp_dir().join(format!("rc-toolbar-input-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let quality = QualitySession::at(dir.join("quality.txt"), "peer", None, None);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let state = window::WindowState::new(CtrlTx::new(tx, Instant::now()), (320, 240), true, false);
    let mut clipboard_messages = || std::iter::from_fn(|| rx.try_recv().ok()).filter_map(|m| match m.msg {
        crate::proto::Msg::SetClipboardSync { enabled } => Some(enabled),
        _ => None,
    }).collect::<Vec<_>>();
    let viewer = window::create_instance(state, quality.clone(), AudioSession::at(dir.join("audio.txt"), "peer"),
        "input preferences", (320, 240), false, || {}).unwrap();
    viewer.ready().unwrap();
    viewer.with(|| {
        let mut st = test_state();
        st.more_menu = true;
        assert!(crate::view::actions::toggle_swap_ctrl_cmd().is_none());
        quality.set_streaming((320, 240), Streaming { host_mac: true, ..Default::default() });
        assert!(run_mon_action(&mut st, MonAction::ToggleInvertScroll).dispatch());
        assert!(crate::view::actions::toggle_swap_ctrl_cmd().is_some());
        let effect = run_mon_action(&mut st, MonAction::ToggleClipboardSync);
        assert!(quality.clipboard_sync() && clipboard_messages().is_empty(), "preparation must not send or save");
        assert!(effect.dispatch());
        assert_eq!(clipboard_messages(), [false]);
        let saved = QualitySession::at(dir.join("quality.txt"), "peer", None, None);
        assert!(!saved.clipboard_sync());
        assert!(saved.invert_scroll() && !saved.effective_swap_ctrl_cmd() && st.more_menu);
        std::fs::write(dir.join("vdisplay-view.txt"), [0xff]).unwrap();
        assert!(!run_mon_action(&mut st, MonAction::ToggleInvertScroll).dispatch());
        assert!(crate::view::actions::toggle_swap_ctrl_cmd().is_none());
        assert!(!run_mon_action(&mut st, MonAction::ToggleClipboardSync).dispatch());
        assert!(clipboard_messages().is_empty() && !quality.clipboard_sync());
        assert!(quality.invert_scroll() && !quality.effective_swap_ctrl_cmd());
    });
    viewer.close();
    viewer.wait_closed();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn badge_width_stays_stable_across_1_2_3_digit_latency() {
    let mut c = Canvas::offscreen(1, 1, rgb(PAL_DARK.bar_bg));
    for dpi in [96, 120, 144, 192] {
        let f = c.font(crate::gdi::scale_dpi(dpi)(IN_CAPTION.font), false);

        let d0 = stable_badge_width(&c, "直连 · <1 ms", f);
        let d1 = stable_badge_width(&c, "直连 · 1 ms", f);
        let d2 = stable_badge_width(&c, "直连 · 99 ms", f);
        let d3 = stable_badge_width(&c, "直连 · 100 ms", f);
        assert_eq!(d0, d1);
        assert_eq!(d1, d2);
        assert_eq!(d2, d3);

        let w1 = stable_badge_width(&c, "中转 · 9 ms", f);
        let w2 = stable_badge_width(&c, "中转 · 99 ms", f);
        let w3 = stable_badge_width(&c, "中转 · 100 ms", f);
        assert_eq!(w1, w2);
        assert_eq!(w2, w3);

        assert_eq!(
            stable_badge_width(&c, "Direct · <1 ms", f),
            stable_badge_width(&c, "Direct · 100 ms", f),
        );

        let f0 = stable_badge_width(&c, "<1 ms", f);
        let f1 = stable_badge_width(&c, "8 ms", f);
        let f2 = stable_badge_width(&c, "99 ms", f);
        let f3 = stable_badge_width(&c, "100 ms", f);
        assert_eq!(f0, f1);
        assert_eq!(f1, f2);
        assert_eq!(f2, f3);

        let wide = "1200 ms";
        assert!(stable_badge_width(&c, wide, f) >= c.text_width(wide, f));
    }
}

#[test]
fn validate_mon_draft_accepts_portrait_and_rejects_out_of_range() {
    let mut st = test_state();
    assert!(validate_mon_draft(&st).is_ok());
    st.mon_w_buf = "1080".into();
    st.mon_h_buf = "1920".into();
    st.mon_hz_buf = "120".into();
    assert_eq!(validate_mon_draft(&st), Ok(Some((1080, 1920, 120))));
    st.mon_w_buf = "900".into();
    st.mon_h_buf = "720".into();
    assert!(validate_mon_draft(&st).is_err());
    st.mon_w_buf = "1920".into();
    st.mon_h_buf = "1080".into();
    st.mon_hz_buf = "300".into();
    assert!(validate_mon_draft(&st).is_err());
}

#[test]
fn more_disconnect_and_minimize_defer_window_effects() {
    let mut st = test_state();
    st.more_menu = true;
    st.more_guide = true;
    st.hover = Some((Hot::Part(Part::More), Instant::now()));
    assert_eq!(run_mon_action(&mut st, MonAction::MoreMinimize), MonEffect::Minimize);
    assert!(st.more_menu && st.more_guide && st.hover.is_none());

    assert_eq!(run_mon_action(&mut st, MonAction::MoreDisconnect), MonEffect::Disconnect);
    assert!(st.more_menu && st.more_guide);

    st.monitor_menu = true;
    assert_eq!(
        run_mon_action(&mut st, MonAction::Detach("d1".into(), "Display 1".into(), false)),
        MonEffect::Detach("d1".into(), "Display 1".into(), false),
    );
    assert!(!st.monitor_menu);

    let folder = std::path::PathBuf::from(r"C:\Downloads\demo.zip");
    assert_eq!(
        run_mon_action(&mut st, MonAction::FilesOpenFolder(folder.clone())),
        MonEffect::FilesOpenFolder(folder),
    );
}

#[test]
fn drop_caption_rejects_reentrant_hit_while_toolbar_state_is_borrowed() {
    let ui = window::ui_ctx();
    let mut st = test_state();
    st.full = true;
    let previous = ui.toolbar.state.replace(Some(st));
    let pt = POINT::default();
    assert!(drop_caption_accepts(pt));
    assert_eq!(with(|_| drop_caption_accepts(pt)), Some(false));
    assert!(drop_caption_accepts(pt));
    ui.toolbar.state.replace(previous);
}

#[test]
fn cascade_shortcut_dismisses_before_dispatching_the_chord() {
    let mut st = test_state();
    st.more_menu = true;
    let effect = super::actions::run_cascade_action(&mut st, CascadeAction::SendPcShortcut(0));
    assert!(!st.more_menu);
    assert_eq!(effect, MonEffect::SendChord(crate::viewer_menu::PC_SHORTCUTS[0].scans));
}

fn paint_test_cascade(st: &mut State, px: &dyn Fn(i32) -> i32) {
    let bounds = rect(0, 0, px(1100), px(800));
    let plan = plan_cascade_layout(st, px, &test_look(), 18, 36, bounds).unwrap();
    let r = plan.union_screen;
    let c = Canvas::offscreen(r.right - r.left, r.bottom - r.top, rgb(PAL_DARK.pop_bg));
    let fonts = st.measure_dc.as_ref().unwrap().fonts();
    paint_cascade_cached(&c, st, px, fonts, &PAL_DARK);
}

// Read the actual premultiplied ARGB, not a screenshot (which discards alpha).
fn dib_pixel(c: &Canvas, x: i32, y: i32) -> u32 {
    use windows::Win32::Graphics::Gdi::{BITMAP, GdiFlush, GetCurrentObject, GetObjectW, OBJ_BITMAP};

    let mut bm = BITMAP::default();
    unsafe {
        let _ = GdiFlush();
        let bmp = GetCurrentObject(c.dc, OBJ_BITMAP);
        let size = size_of::<BITMAP>() as i32;
        assert_eq!(GetObjectW(bmp, size, Some((&raw mut bm).cast())), size);
        assert_eq!(bm.bmBitsPixel, 32);
        assert!(!bm.bmBits.is_null() && (0..bm.bmWidth).contains(&x) && (0..bm.bmHeight).contains(&y));
        *bm.bmBits.cast::<u32>().add((y * (bm.bmWidthBytes / 4) + x) as usize)
    }
}

#[test]
fn solid_cascade_keeps_child_air_clear_and_only_the_bridge_hittable() {
    let mut st = test_state();
    st.menu = true;
    st.cascade.open_path.push("pic_mbps".into());
    let look = test_look();
    let px = crate::gdi::scale(st.owner);
    let radius = px(14) as f32;
    let r = plan_cascade_layout(&mut st, &px, &look, px(18), px(36), rect(0, 0, px(1100), px(800)))
        .unwrap().union_screen;
    let [root, child] = st.cascade.local_cards[..] else { panic!("expected two cards") };
    let [bridge] = st.cascade.local_bridges[..] else { panic!("expected one bridge") };
    let mx = |r: RECT| (r.left + r.right) / 2;
    assert!(child.top > root.top && child.left > root.right);

    for snapshot in [Some(&look), None] { // First paint and cached hover redraw.
        let c = Canvas::offscreen_glass(r.right - r.left, r.bottom - r.top);
        paint_pop_contents(&c, &mut st, snapshot, &PAL_DARK, radius);
        assert_eq!(dib_pixel(&c, mx(child), root.top), 0, "no union fill before clipping");
        // Submit to a hidden private HWND and verify Windows took the bounds as well as the DIB.
        unsafe {
            use windows::{core::w, Win32::UI::WindowsAndMessaging::*};
            let hwnd = CreateWindowExW(WS_EX_LAYERED, w!("STATIC"), None, WS_POPUP,
                0, 0, 1, 1, None, None, None, None).unwrap();
            present_pop(&c, &st, hwnd, r, radius);
            let mut bounds = RECT::default();
            GetWindowRect(hwnd, &mut bounds).unwrap();
            DestroyWindow(hwnd).unwrap();
            assert_eq!(bounds, r);
        }
        for card in [root, child] {
            assert_eq!(dib_pixel(&c, mx(card), card.top + px(2)), 0xff00_0000 | PAL_DARK.pop_bg);
        }
        assert_eq!(dib_pixel(&c, mx(child), root.top), 0);
        assert_eq!(dib_pixel(&c, mx(bridge), child.top + px(2)), 0x0100_0000);
    }
}

#[test]
fn single_popup_backplate_is_solid_only_without_gpu_glass() {
    let mut st = test_state();
    st.monitor_menu = false;
    st.files_menu = true;
    let look = test_look();
    for gpu in [false, true] {
        st.pop_gpu_glass = gpu;
        let c = Canvas::offscreen_glass(244, 140);
        paint_pop_contents(&c, &mut st, Some(&look), &PAL_DARK, 14.0);
        assert_eq!(dib_pixel(&c, 122, 3), if gpu { 0 } else { 0xff00_0000 | PAL_DARK.pop_bg });
        assert_eq!(dib_pixel(&c, 0, 0), 0);
    }
}

#[test]
fn picture_menu_fits_all_bitrate_cap_presets() {
    for scale in [100, 150] {
        let mut st = test_state();
        st.menu = true;
        st.cascade.open_path.push("pic_mbps".into());
        paint_test_cascade(&mut st, &|v| v * scale / 100);
        let card = st.cascade.local_cards[1];
        let mut bottom = card.top;
        let mut rates = Vec::new();
        for hit in &st.cascade.hits {
            if let Some(CascadeAction::Chip(Chip::Mbps(rate))) = &hit.action {
                let r = hit.rect;
                assert_eq!(hit.depth, 1);
                assert!(!hit.disabled);
                assert!(r.left >= card.left && r.right <= card.right && r.right > r.left);
                assert!(r.top >= bottom && r.bottom > r.top && r.bottom <= card.bottom);
                bottom = r.bottom;
                rates.push(*rate);
            }
        }
        assert_eq!(rates, [0, 2, 5, 10, 20, 40, 80]);
    }
}

#[test]
fn audio_menu_sliders_hit_test() {
    let mut st = test_state();
    st.audio_menu = true;
    paint_test_cascade(&mut st, &|v| v);
    assert_eq!(st.sliders.iter().map(|s| s.0).collect::<Vec<_>>(), [SliderId::Viewer, SliderId::Host]);
    let items = &st.cascade.cached_items;
    assert!(items.iter().any(|it| matches!(it, CascadeItem::Row { action: CascadeAction::Chip(Chip::AudioEnabled(_)), .. })));
    for (id, choices) in [("snd_quality", 2), ("snd_channels", 2)] {
        assert!(items.iter().any(|it| matches!(it, CascadeItem::Submenu { id: key, children, .. } if key == id && children.len() == choices)));
    }

    for (expected_id, sr) in &st.sliders {
        let cx = (sr.track.left + sr.track.right) / 2;
        let cy = (sr.hit.top + sr.hit.bottom) / 2;
        let lp = LPARAM(((cy & 0xffff) << 16) as isize | (cx & 0xffff) as isize);
        let (hit_id, hit_track) = slider_at(&st, lp).expect("slider hit");
        assert_eq!(hit_id, *expected_id);
        assert_eq!(hit_track.left, sr.track.left);
        assert_eq!(hit_track.right, sr.track.right);
        assert_eq!(slider_vol(&hit_track, hit_track.left), 0);
        assert_eq!(slider_vol(&hit_track, hit_track.right), 100);
    }
}

#[test]
fn fullscreen_badge_text_compacts_when_healthy() {
    let mut look = test_look();
    assert_eq!(badge_text(&look), "局域网直连 · 3 ms");
    look.full = true;
    assert_eq!(badge_text(&look), "3 ms");
    look.tone = Tone::Fair;
    assert_eq!(badge_text(&look), "局域网直连 · 3 ms");
}

#[test]
fn plan_window_op_avoids_redundant_zorder_and_repaint() {
    let r = rect(100, 40, 400, 240);

    // Visible window with unchanged bounds and no dirty content: total no-op.
    assert_eq!(
        plan_window_op(true, Some(r), r, false),
        WindowOp { show_top: false, move_only: false, paint: false }
    );

    // Visible window with unchanged bounds and dirty content: repaint only, no SetWindowPos.
    assert_eq!(
        plan_window_op(true, Some(r), r, true),
        WindowOp { show_top: false, move_only: false, paint: true }
    );

    // Visible window translated only: move without repainting or touching Z-order.
    let moved = rect(120, 40, 420, 240);
    assert_eq!(
        plan_window_op(true, Some(r), moved, false),
        WindowOp { show_top: false, move_only: true, paint: false }
    );

    // Resizing repaints at the target bounds via UpdateLayeredWindow; no extra SetWindowPos.
    let resized = rect(100, 40, 420, 280);
    assert_eq!(
        plan_window_op(true, Some(r), resized, false),
        WindowOp { show_top: false, move_only: false, paint: true }
    );

    // Hidden window becoming visible with new size: paint at final bounds while hidden, then show once.
    assert_eq!(
        plan_window_op(false, Some(r), resized, false),
        WindowOp { show_top: true, move_only: false, paint: true }
    );

    // Hidden window becoming visible at same bounds: paint and show once, without a separate move.
    assert_eq!(
        plan_window_op(false, Some(r), r, false),
        WindowOp { show_top: true, move_only: false, paint: true }
    );
}

#[test]
fn drop_index_from_slots_splits_at_tab_midpoints() {
    use super::actions::drop_index_from_slots;
    use crate::tabs::SessionId;

    let slots = vec![
        (0, SessionId(1), rect(10, 0, 110, 32)),
        (1, SessionId(2), rect(114, 0, 214, 32)),
        (2, SessionId(3), rect(218, 0, 318, 32)),
    ];
    assert_eq!(drop_index_from_slots(&slots, 0), 0);
    assert_eq!(drop_index_from_slots(&slots, 59), 0);
    assert_eq!(drop_index_from_slots(&slots, 60), 1);
    assert_eq!(drop_index_from_slots(&slots, 163), 1);
    assert_eq!(drop_index_from_slots(&slots, 164), 2);
    assert_eq!(drop_index_from_slots(&slots, 267), 2);
    assert_eq!(drop_index_from_slots(&slots, 268), 3);
    assert_eq!(drop_index_from_slots(&[], 50), 0);
}

#[test]
fn tab_drag_detaches_when_pointer_leaves_caption_horizontally_or_vertically() {
    let bounds = RECT { left: 0, top: 0, right: 320, bottom: 200 };
    assert!(!super::actions::pointer_outside_caption(POINT { x: 120, y: 18 }, bounds, 36, 12));
    assert!(super::actions::pointer_outside_caption(POINT { x: -13, y: 18 }, bounds, 36, 12));
    assert!(super::actions::pointer_outside_caption(POINT { x: 120, y: 50 }, bounds, 36, 12));
}


fn test_strip(n: u64) -> TabStrip {
    use crate::tabs::SessionId;
    TabStrip {
        active: SessionId(1),
        tabs: (1..=n).map(|i| TabItem {
            id: SessionId(i),
            title: format!("Host {i}"),
            screens: Vec::new(),
        }).collect(),
    }
}

#[test]
fn tab_viewport_preserves_manual_scroll_until_selection_changes() {
    use crate::tabs::SessionId;

    let mut strip = test_strip(16);
    let mut viewport = TabViewport::default();
    assert_eq!(viewport.start(&strip, 13), 0);
    for _ in 0..4 {
        viewport.scroll(-120);
    }
    assert_eq!(viewport.start(&strip, 13), 3);
    assert_eq!(viewport.start(&strip, 13), 3);
    strip.active = SessionId(2);
    assert_eq!(viewport.start(&strip, 13), 1);
    strip.active = SessionId(16);
    assert_eq!(viewport.start(&strip, 4), 12);
    viewport.scroll(120);
    assert_eq!(viewport.start(&strip, 4), 11);
    assert_eq!(viewport.start(&strip, 1), 15);
}

#[test]
fn screen_click_requires_the_same_device_and_display_after_hotplug() {
    use crate::tabs::SessionId;

    let mut st = test_state();
    let screen = Hot::Screen(SessionId(1), 1);
    let other = Hot::Screen(SessionId(2), 1);
    st.screen_keys = vec![(screen, "virt-1".into()), (other, "virt-1".into())];
    st.press_hot(Some(screen));
    assert_eq!(st.take_click(Some(other)), None);
    st.press_hot(Some(screen));
    st.screen_keys[0].1 = "virt-2".into();
    assert_eq!(st.take_click(Some(screen)), None);
    st.press_hot(Some(screen));
    assert_eq!(st.take_click(Some(screen)), Some((screen, Some("virt-2".into()))));
}

fn assert_caption_hits(hits: &[(Hot, RECT)], width: i32, height: i32) {
    for (i, &(key, r)) in hits.iter().enumerate() {
        assert!(0 <= r.left && r.left < r.right && r.right <= width, "{key:?} {r:?} in {width}px");
        assert!(0 <= r.top && r.top < r.bottom && r.bottom <= height, "{key:?} {r:?} in {height}px");

        // The device's drag target may surround its close button and screen chips.
        for &(other, s) in &hits[..i] {
            if matches!((key, other),
                (Hot::Tab(a), Hot::TabClose(b) | Hot::Screen(b, _)) |
                (Hot::TabClose(b) | Hot::Screen(b, _), Hot::Tab(a)) if a == b
            ) {
                continue;
            }
            assert!(r.right <= s.left || s.right <= r.left || r.bottom <= s.top || s.bottom <= r.top,
                "{key:?} {r:?} overlaps {other:?} {s:?} in {width}px");
        }

        // Check the same first-hit priority as caption_mouse.
        if !matches!(key, Hot::Tab(_)) {
            let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            let first = hits.iter().find(|(_, rect)| gdi::inside(rect, x, y));
            assert_eq!(first.map(|(k, _)| *k), Some(key), "at {x},{y} in {width}px");
        }
    }
}

#[test]
fn single_row_caption_keeps_devices_screens_and_controls_clickable() {
    assert_eq!(CAPTION, 36);
    let look = test_look();
    let mut st = test_state();
    st.monitor_menu = false;
    st.more_menu = true;
    for (devices, dpi) in [(1, 96), (2, 96), (2, 144)] {
        let px = gdi::scale_dpi(dpi);
        let pf = |value: f32| value * dpi as f32 / 96.0;
        let mut strip = test_strip(devices);
        for (index, tab) in strip.tabs.iter_mut().enumerate() {
            tab.screens = crate::viewer_menu::monitor_bar_state(&look.monitor_list, index, false, |_, _| false).chips;
        }
        for width in [190, 480, 800, 2560] {
            let (w, h) = (px(width), px(CAPTION));
            let mut c = Canvas::offscreen(w, h, rgb(PAL_DARK.bar_bg));
            let (hits, slots) = draw_tabbed_caption(HWND::default(), &mut c, &px, &pf, &PAL_DARK, &look, Some(&strip));
            st.caption = hits;
            let hits = &st.caption;
            assert_caption_hits(hits, w, h);
            let target = |key| hits.iter().find(|(k, _)| *k == key)
                .unwrap_or_else(|| panic!("missing {key:?} in {width}dp")).1;
            assert_eq!(target(Hot::Min).right, target(Hot::Max).left);
            assert_eq!(target(Hot::Max).right, target(Hot::Close).left);
            assert_eq!(target(Hot::Close).right, w);
            target(Hot::Part(Part::More));

            let more = build_active_cascade(&st, &look);
            for part in [Part::Monitor, Part::Quality, Part::Audio, Part::Files, Part::Full, Part::Pin] {
                let visible = hits.iter().any(|(key, _)| *key == Hot::Part(part));
                let folded = more.iter().flat_map(|item| match item {
                    CascadeItem::Submenu { children, .. } => children.as_slice(),
                    _ => std::slice::from_ref(item),
                }).any(|item| matches!(item,
                    CascadeItem::Row { action: CascadeAction::Toolbar(p), disabled: false, .. } if *p == part
                ));
                assert_ne!(visible, folded, "{part:?} in {width}dp");
            }
            if width < 2560 {
                continue;
            }
            assert_eq!(slots.len(), strip.tabs.len());
            assert!(slots.windows(2).all(|pair| pair[0].2.right <= pair[1].2.left));
            for (index, tab) in strip.tabs.iter().enumerate() {
                let (slot_index, id, slot) = slots[index];
                assert_eq!((slot_index, id), (index, tab.id));
                let body = target(Hot::Tab(id));
                let (x, y) = (body.left + px(8), (body.top + body.bottom) / 2);
                let first = hits.iter().find(|(_, r)| gdi::inside(r, x, y));
                assert_eq!(first.map(|(k, _)| *k), Some(Hot::Tab(id)));
                let close = target(Hot::TabClose(id));
                assert!(slot.left <= close.left && close.right <= slot.right);
                for screen in 0..look.monitor_list.len() {
                    let chip = target(Hot::Screen(id, screen));
                    assert!(slot.left <= chip.left && chip.right <= slot.right);
                }
            }
            let add = target(Hot::TabAdd);
            assert!(slots.last().unwrap().2.right <= add.left);
            target(Hot::Part(Part::Pin));
            let badge = target(Hot::Part(Part::Badge));
            let full = target(Hot::Part(Part::Full));
            assert!(add.right <= badge.left);
            assert!((badge.left + full.right - w).abs() <= 2);
        }
    }
}

#[test]
fn merge_preview_anim_ease_out_cubic_and_120ms_open_100ms_collapse() {
    use std::time::Duration;

    assert!((eased(0.0) - 0.0).abs() < 1e-6);
    assert!((eased(0.5) - 0.875).abs() < 1e-6);
    assert!((eased(1.0) - 1.0).abs() < 1e-6);

    let t0 = Instant::now();
    let mut anim = MergePreviewAnim::open(
        MergePreviewKind::Tab { insert_idx: 1, title: "Host B".into(), screen_numbers: Vec::new() },
        t0,
    );
    assert!(anim.is_opening());
    assert!(!anim.is_settled());

    // Halfway through 120ms open: ease_out_cubic(0.5) == 0.875.
    assert!(anim.advance(t0 + Duration::from_millis(60)));
    assert!((anim.progress - 0.875).abs() < 1e-4, "got {}", anim.progress);

    // At 120ms: settled at 1.0.
    assert!(!anim.advance(t0 + MERGE_OPEN_DURATION));
    assert!((anim.progress - 1.0).abs() < 1e-6);
    assert!(anim.is_settled());

    // Collapse over 100ms: halfway (50ms) -> 1.0 - 0.875 = 0.125, settled at 100ms.
    let t1 = t0 + Duration::from_millis(200);
    anim.collapse(t1);
    assert!(!anim.is_opening());
    assert!(anim.advance(t1 + Duration::from_millis(50)));
    assert!((anim.progress - 0.125).abs() < 1e-4, "got {}", anim.progress);
    assert!(!anim.advance(t1 + MERGE_CLOSE_DURATION));
    assert!((anim.progress - 0.0).abs() < 1e-6);

    // Mid-flight reversal from collapsing back to opening preserves current progress.
    let t2 = t1 + Duration::from_millis(200);
    let mut rev = MergePreviewAnim::open(
        MergePreviewKind::Tab { insert_idx: 0, title: "Host C".into(), screen_numbers: Vec::new() },
        t2,
    );
    assert!(!rev.advance(t2 + MERGE_OPEN_DURATION));
    rev.collapse(t2 + Duration::from_millis(150));
    rev.advance(t2 + Duration::from_millis(170));
    let mid_p = rev.progress;
    assert!(mid_p > 0.1 && mid_p < 0.9);
    rev.set_target(
        MergePreviewKind::Tab { insert_idx: 2, title: "Host C".into(), screen_numbers: Vec::new() },
        t2 + Duration::from_millis(170),
    );
    assert!(matches!(rev.kind, MergePreviewKind::Tab { insert_idx: 2, .. }));
    assert!(rev.is_opening());
    assert!((rev.progress - mid_p).abs() < 1e-4);
    assert!(!rev.advance(t2 + Duration::from_millis(170) + MERGE_OPEN_DURATION));
    assert!((rev.progress - 1.0).abs() < 1e-6);
}

#[test]
fn drop_index_hysteresis_prevents_midpoint_oscillation() {
    use super::actions::drop_index_from_slots_with_hysteresis;
    use crate::tabs::SessionId;

    // Midpoints at 60, 164, 268.
    let slots = vec![
        (0, SessionId(1), rect(10, 4, 110, 32)),
        (1, SessionId(2), rect(114, 4, 214, 32)),
        (2, SessionId(3), rect(218, 4, 318, 32)),
    ];
    let hyst = MERGE_HYSTERESIS_DP;

    // Active preview at index 1 holds across [60 - 6, 164 + 6).
    assert_eq!(drop_index_from_slots_with_hysteresis(&slots, 53, Some(1), hyst), 0);
    assert_eq!(drop_index_from_slots_with_hysteresis(&slots, 54, Some(1), hyst), 1);
    assert_eq!(drop_index_from_slots_with_hysteresis(&slots, 60, Some(1), hyst), 1);
    assert_eq!(drop_index_from_slots_with_hysteresis(&slots, 164, Some(1), hyst), 1);
    assert_eq!(drop_index_from_slots_with_hysteresis(&slots, 169, Some(1), hyst), 1);
    assert_eq!(drop_index_from_slots_with_hysteresis(&slots, 170, Some(1), hyst), 2);

    // Active preview at index 0 holds up to 60 + 6 - 1 = 65.
    assert_eq!(drop_index_from_slots_with_hysteresis(&slots, 65, Some(0), hyst), 0);
    assert_eq!(drop_index_from_slots_with_hysteresis(&slots, 66, Some(0), hyst), 1);

    // Active preview at trailing index 3 holds down to 268 - 6 = 262.
    assert_eq!(drop_index_from_slots_with_hysteresis(&slots, 261, Some(3), hyst), 2);
    assert_eq!(drop_index_from_slots_with_hysteresis(&slots, 262, Some(3), hyst), 3);
}

#[test]
fn merge_ghost_layout_matches_committed_slot_at_full_progress() {
    use crate::tabs::SessionId;

    let px = |v: i32| v;
    let mut c = Canvas::offscreen(800, CAPTION, rgb(PAL_DARK.bar_bg));
    let font = c.font(px(IN_CAPTION.font), false);

    let dragged = TabItem { id: SessionId(9), title: "Workstation".into(), screens: Vec::new() };
    let real_w = group_width(&c, &px, font, &dragged, true);
    let ghost_w = ghost_group_width(&c, &px, font, &dragged.title, &[], true);
    assert_eq!(ghost_w, real_w);

    let gap = px(4);
    let top = px(4);
    let bottom = px(CAPTION) - top;
    let slots = vec![
        (0, SessionId(1), rect(6, top, 106, bottom)),
        (1, SessionId(2), rect(110, top, 210, bottom)),
    ];
    let end_x = 214;
    let right_limit = 600;

    let g0 = compute_merge_ghost_layout(&slots, end_x, top, bottom, gap, right_limit, 1, ghost_w, 0.0);
    assert_eq!(g0.shift_px, 0);
    assert_eq!(g0.ghost_rect.left, 110);
    assert_eq!(g0.ghost_rect.right, 110);

    let g_mid = compute_merge_ghost_layout(&slots, end_x, top, bottom, gap, right_limit, 1, ghost_w, 0.5);
    assert!(g_mid.shift_px > 0 && g_mid.shift_px < ghost_w + gap);

    let g1 = compute_merge_ghost_layout(&slots, end_x, top, bottom, gap, right_limit, 1, ghost_w, 1.0);
    assert_eq!(g1.ghost_rect, rect(110, top, 110 + real_w, bottom));
    // Neighbor at index 1 slides right to land immediately after ghost + gap.
    assert_eq!(slots[1].2.left + g1.shift_px, g1.ghost_rect.right + gap);
}

#[test]
fn screen_dock_preview_expands_only_owning_capsule() {
    use crate::tabs::SessionId;

    let px = |v: i32| v;
    let mut c = Canvas::offscreen(800, CAPTION, rgb(PAL_DARK.bar_bg));
    let font = c.font(px(IN_CAPTION.font), false);

    let chip_w = screen_chip_width(&c, &px, font, "1");
    assert!(chip_w >= px(32));

    let t0 = Instant::now();
    let kind = MergePreviewKind::Screen {
        session_id: SessionId(1),
        display_id: "vdisp-1".into(),
        is_virtual: true,
        short_number: "1".into(),
    };
    let mut anim = MergePreviewAnim::open(kind.clone(), t0);
    assert!(anim.is_opening());
    assert!(!anim.advance(t0 + MERGE_OPEN_DURATION));
    assert!((anim.progress - 1.0).abs() < 1e-6);
    assert_eq!(anim.kind, kind);

    // Same target while opening is a no-op; collapse settles to 0 in 100ms.
    let t1 = t0 + std::time::Duration::from_millis(150);
    anim.collapse(t1);
    assert!(!anim.is_opening());
    assert!(!anim.advance(t1 + MERGE_CLOSE_DURATION));
    assert!((anim.progress - 0.0).abs() < 1e-6);
}
