//! Mac-parity multi-level (up to 3-level) hover-cascading Liquid Glass menus for Windows.
//!
//! Strictly mirrors `mac/session_menu.rs` and `mac/viewer.rs`:
//! - Picture (`画面`): Resolution / Frame Rate / Max Bitrate hover submenus + Sharp Text + Relay Only
//! - Sound (`声音`): Remote Audio toggle + Quality / Channels hover submenus + Volume & Host Speakers sliders
//! - Displays (`屏幕`): Display rows with inline actions + 3-level Create Virtual Display + Scale / Pull Window
//! - More (`···`): Ctrl+Alt+Del + Send Shortcuts hover submenu + Game Mouse + Remote Terminal + 3-level Privacy Screen + Input prefs + Guide

use std::time::Instant;

use windows::Win32::Foundation::{POINT, RECT};

use super::*;
use crate::{
    audio,
    gdi::{Canvas, rect, rgb},
    i18n::tr,
    proto::{VDISP_KIND_PERSISTENT, dpi_steps_for},
    quality, theme,
    viewer_menu::{
        self, PC_SHORTCUTS, PrivacyState, VDISP_HZ_PRESETS, VDISP_RES_PRESETS, VdispSectionAction, VdispState,
    },
    window,
};

pub(super) const MAX_CASCADE_DEPTH: usize = 3;
const PILL_POS_EPS: f32 = 0.35;
const PILL_ALPHA_EPS: f32 = 0.01;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CascadeAction {
    Toolbar(Part),
    Chip(Chip),
    Mon(MonAction),
    CreateVdisplayPreset { width: u16, height: u16, hz: u16, follow: bool },
    SendPcShortcut(usize),
}

#[derive(Clone)]
pub(super) struct TrailingButton {
    pub(super) id: String,
    pub(super) icon: ActionIconKind,
    pub(super) disabled: bool,
    pub(super) danger: bool,
    pub(super) action: CascadeAction,
}

#[derive(Clone)]
pub(super) enum CascadeItem {
    Row {
        id: String,
        label: String,
        subtitle: Option<String>,
        hint: Option<String>,
        icon: Option<ActionIconKind>,
        checked: bool,
        disabled: bool,
        action: CascadeAction,
    },
    DisplayRow {
        id: String,
        label: String,
        subtitle: Option<String>,
        icon: ActionIconKind,
        checked: bool,
        disabled: bool,
        trash: Option<TrailingButton>,
        popout: Option<TrailingButton>,
        action: CascadeAction,
    },
    Submenu {
        id: String,
        label: String,
        subtitle: Option<String>,
        icon: Option<ActionIconKind>,
        disabled: bool,
        children: Vec<CascadeItem>,
    },
    Slider {
        id: SliderId,
        label: String,
        value: u8,
        disabled: bool,
    },
    Section(String),
    Separator,
    Note {
        text: String,
        tone: Option<Tone>,
    },
    ErrorBanner(String),
}

impl CascadeItem {
    fn icon(&self) -> Option<ActionIconKind> {
        match self {
            Self::Row { icon, .. } | Self::Submenu { icon, .. } => *icon,
            Self::DisplayRow { icon, .. } => Some(*icon),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(super) struct CascadeHit {
    pub(super) depth: usize,
    pub(super) id: String,
    pub(super) rect: RECT,
    pub(super) is_submenu: bool,
    pub(super) disabled: bool,
    pub(super) suppress_pill: bool,
    pub(super) action: Option<CascadeAction>,
}

#[derive(Clone, Copy)]
pub(super) struct HoverPill {
    pub(super) cur: [f32; 4],
    pub(super) target: [f32; 4],
    pub(super) alpha: f32,
    pub(super) target_alpha: f32,
}

pub(super) struct CascadeState {
    /// Currently open submenu IDs at depth 0 and depth 1 (up to 2 open -> 3 cards visible).
    pub(super) open_path: Vec<String>,
    /// Currently hovered hit index in `hits`.
    pub(super) hover: Option<usize>,
    /// Currently hovered `(depth, id)` for white-on-blue foreground styling.
    pub(super) hovered_id: Option<(usize, String)>,
    /// Currently pressed hit index in `hits`.
    pub(super) pressed: Option<usize>,
    /// Smooth gliding hover pill per card depth (in `pop_hwnd` local coordinates).
    pub(super) pills: [Option<HoverPill>; MAX_CASCADE_DEPTH],
    /// Whether `TIMER_POP_ANIM` is currently armed (prevents `WM_MOUSEMOVE` from starving it).
    pub(super) anim_running: bool,
    /// Last animation frame timestamp.
    pub(super) last_anim: Instant,
    /// Card rects in `pop_hwnd` local coordinates (1..=3 cards).
    pub(super) local_cards: Vec<RECT>,
    /// Invisible hit-test bridge rects between adjacent cards in `pop_hwnd` local coordinates.
    pub(super) local_bridges: Vec<RECT>,
    /// Card rects in screen coordinates (for D3D11 GPU Liquid Glass).
    pub(super) screen_cards: Vec<RECT>,
    /// Interactive row hit boxes in `pop_hwnd` local coordinates.
    pub(super) hits: Vec<CascadeHit>,
    /// Cached item tree built during `plan_cascade_layout` so hover/animation frames skip `pop_look()`.
    pub(super) cached_items: Vec<CascadeItem>,
    /// True after layout/items change so the next paint rebuilds `hits` and `st.sliders` once.
    pub(super) hits_dirty: bool,
    /// Set by hover-submenu relayout so `plan_cascade_layout` reuses `cached_items` without `build_active_cascade`.
    pub(super) reuse_items_once: bool,
}

impl CascadeState {
    pub(super) fn new() -> Self {
        Self {
            open_path: Vec::new(),
            hover: None,
            hovered_id: None,
            pressed: None,
            pills: [None; MAX_CASCADE_DEPTH],
            anim_running: false,
            last_anim: Instant::now(),
            local_cards: Vec::new(),
            local_bridges: Vec::new(),
            screen_cards: Vec::new(),
            hits: Vec::new(),
            cached_items: Vec::new(),
            hits_dirty: true,
            reuse_items_once: false,
        }
    }

    pub(super) fn reset(&mut self) {
        self.open_path.clear();
        self.hover = None;
        self.hovered_id = None;
        self.pressed = None;
        self.pills = [None; MAX_CASCADE_DEPTH];
        self.anim_running = false;
        self.local_cards.clear();
        self.local_bridges.clear();
        self.screen_cards.clear();
        self.hits.clear();
        self.cached_items.clear();
        self.hits_dirty = true;
        self.reuse_items_once = false;
    }

    pub(super) fn hit_at(&self, pt: POINT) -> Option<usize> {
        // A disabled inline button owns its rectangle; don't click through to its row.
        self.hits.iter().rposition(|h| crate::gdi::inside(&h.rect, pt.x, pt.y))
            .filter(|&idx| !self.hits[idx].disabled)
    }

    pub(super) fn is_animating(&self) -> bool {
        self.pills.iter().flatten().any(|p| {
            (p.alpha - p.target_alpha).abs() > PILL_ALPHA_EPS
                || (p.cur[0] - p.target[0]).abs() > PILL_POS_EPS
                || (p.cur[1] - p.target[1]).abs() > PILL_POS_EPS
                || (p.cur[2] - p.target[2]).abs() > PILL_POS_EPS
                || (p.cur[3] - p.target[3]).abs() > PILL_POS_EPS
        })
    }
}

/// Returns `true` when the currently open popup uses the Mac-parity cascading glass menu engine.
pub(super) fn is_cascade_active(st: &State) -> bool {
    st.menu
        || st.audio_menu
        || (st.monitor_menu && st.mon_view == MonView::List)
        || (st.more_menu && !st.more_guide)
}

pub(super) fn build_active_cascade(st: &State, look: &Look) -> Vec<CascadeItem> {
    if st.menu {
        build_picture_menu()
    } else if st.audio_menu {
        build_sound_menu(look)
    } else if st.monitor_menu && st.mon_view == MonView::List {
        build_displays_menu(st, look)
    } else if st.more_menu && !st.more_guide {
        build_more_menu(st, look)
    } else {
        Vec::new()
    }
}

fn build_picture_menu() -> Vec<CascadeItem> {
    let q = quality::choice();
    let auto = tr("自动", "Auto");

    let res_children = quality::RESOLUTIONS
        .iter()
        .map(|&r| CascadeItem::Row {
            id: format!("res_{r:?}"),
            label: r.label().to_string(),
            subtitle: None,
            hint: None,
            icon: None,
            checked: q.res == r,
            disabled: false,
            action: CascadeAction::Chip(Chip::Res(r)),
        })
        .collect();

    let fps_children = quality::FRAME_RATES
        .iter()
        .map(|&v| CascadeItem::Row {
            id: format!("fps_{v}"),
            label: if v == 0 { auto.into() } else { format!("{v} fps") },
            subtitle: None,
            hint: None,
            icon: None,
            checked: q.fps == v,
            disabled: false,
            action: CascadeAction::Chip(Chip::Fps(v)),
        })
        .collect();

    let mbps_children = quality::BITRATES
        .iter()
        .map(|&v| CascadeItem::Row {
            id: format!("mbps_{v}"),
            label: if v == 0 { auto.into() } else { format!("{v} Mbps") },
            subtitle: None,
            hint: None,
            icon: None,
            checked: q.mbps == v,
            disabled: false,
            action: CascadeAction::Chip(Chip::Mbps(v)),
        })
        .collect();

    let streaming = quality::streaming();
    let live = streaming.filter(|(_, s)| s.fps != 0);
    let res_sub = live.map(|((w, h), _)| format!("{w}×{h}"));
    let fps_sub = live.map(|(_, s)| format!("{} fps", s.fps));
    let mbps_sub = live.map(|(_, s)| viewer_menu::fmt_mbps(s.max_kbps));

    let mut items = vec![
        CascadeItem::Submenu {
            id: "pic_res".into(),
            label: tr("分辨率", "Resolution").into(),
            subtitle: res_sub,
            icon: Some(ActionIconKind::Display),
            disabled: false,
            children: res_children,
        },
        CascadeItem::Submenu {
            id: "pic_fps".into(),
            label: tr("帧率", "Frame Rate").into(),
            subtitle: fps_sub,
            icon: Some(ActionIconKind::Gauge),
            disabled: false,
            children: fps_children,
        },
        CascadeItem::Submenu {
            id: "pic_mbps".into(),
            label: tr("码率上限", "Max Bitrate").into(),
            subtitle: mbps_sub,
            icon: Some(ActionIconKind::Waveform),
            disabled: false,
            children: mbps_children,
        },
    ];

    let can444 = matches!(streaming, Some((_, s)) if s.can444);
    let line_offered = quality::line_offered();
    if can444 || line_offered {
        items.push(CascadeItem::Separator);
    }
    if can444 {
        items.push(CascadeItem::Row {
            id: "pic_sharp".into(),
            label: tr("文字清晰 (4:4:4)", "Sharp Text (4:4:4)").into(),
            subtitle: None,
            hint: None,
            icon: Some(ActionIconKind::TextFormat),
            checked: q.sharp,
            disabled: false,
            action: CascadeAction::Chip(Chip::Sharp(!q.sharp)),
        });
    }
    if line_offered {
        let option = |id: &str, label: &str, checked, chip| CascadeItem::Row {
            id: id.into(), label: label.into(), subtitle: None, hint: None, icon: None,
            checked, disabled: false, action: CascadeAction::Chip(chip),
        };
        items.push(CascadeItem::Submenu {
            id: "pic_relay".into(), label: tr("中转线路", "Route").into(),
            subtitle: Some(q.route_label().into()), icon: Some(ActionIconKind::Route), disabled: false,
            children: vec![
                option("relay_only", tr("只走中转", "Relay Only"), q.relay_only, Chip::RelayOnly(!q.relay_only)),
                CascadeItem::Separator,
                CascadeItem::Section(tr("中转模式", "Relay Mode").into()),
                option("relay_auto", tr("智能", "Auto"), !q.relay_tcp, Chip::RelayTcp(false)),
                option("relay_tcp", tr("强制 TCP", "Force TCP"), q.relay_tcp, Chip::RelayTcp(true)),
            ],
        });
    }
    items.push(CascadeItem::Separator);
    items.push(CascadeItem::Note { text: viewer_menu::picture_footer(streaming), tone: None });
    items
}

fn sound_footer() -> String {
    viewer_menu::sound_footer(
        audio::config::choice(),
        audio::config::active_rate_hz(),
        audio::config::host_muted(),
    )
}

fn build_sound_menu(look: &Look) -> Vec<CascadeItem> {
    let a = audio::config::choice();
    let viewer_vol = audio::config::display_volume();
    let host_vol = audio::config::display_host_volume();

    let quality_sub = if a.lossless {
        tr("无损", "Lossless")
    } else {
        tr("标准", "Standard")
    };
    let ch_sub = if a.channels == 1 {
        tr("单声道", "Mono")
    } else {
        tr("立体声", "Stereo")
    };

    vec![
        CascadeItem::Row {
            id: "snd_enabled".into(),
            label: tr("声音传回本机", "Play Remote Audio").into(),
            subtitle: None,
            hint: None,
            icon: Some(if a.enabled { ActionIconKind::Speaker } else { ActionIconKind::SpeakerSlash }),
            checked: a.enabled,
            disabled: false,
            action: CascadeAction::Chip(Chip::AudioEnabled(!a.enabled)),
        },
        CascadeItem::Separator,
        CascadeItem::Submenu {
            id: "snd_quality".into(),
            label: tr("音质", "Audio Quality").into(),
            subtitle: Some(quality_sub.into()),
            icon: Some(ActionIconKind::Sparkles),
            disabled: false,
            children: vec![
                CascadeItem::Row {
                    id: "snd_std".into(),
                    label: tr("标准", "Standard").into(),
                    subtitle: None,
                    hint: None,
                    icon: None,
                    checked: !a.lossless,
                    disabled: false,
                    action: CascadeAction::Chip(Chip::AudioLossless(false)),
                },
                CascadeItem::Row {
                    id: "snd_lossless".into(),
                    label: tr("无损", "Lossless").into(),
                    subtitle: None,
                    hint: None,
                    icon: None,
                    checked: a.lossless,
                    disabled: false,
                    action: CascadeAction::Chip(Chip::AudioLossless(true)),
                },
            ],
        },
        CascadeItem::Submenu {
            id: "snd_channels".into(),
            label: tr("声道", "Channels").into(),
            subtitle: Some(ch_sub.into()),
            icon: Some(ActionIconKind::Waveform),
            disabled: false,
            children: vec![
                CascadeItem::Row {
                    id: "snd_stereo".into(),
                    label: tr("立体声", "Stereo").into(),
                    subtitle: None,
                    hint: None,
                    icon: None,
                    checked: a.channels != 1,
                    disabled: false,
                    action: CascadeAction::Chip(Chip::AudioCh(2)),
                },
                CascadeItem::Row {
                    id: "snd_mono".into(),
                    label: tr("单声道", "Mono").into(),
                    subtitle: None,
                    hint: None,
                    icon: None,
                    checked: a.channels == 1,
                    disabled: false,
                    action: CascadeAction::Chip(Chip::AudioCh(1)),
                },
            ],
        },
        CascadeItem::Separator,
        CascadeItem::Slider {
            id: SliderId::Viewer,
            label: tr("传回音量", "Playback Volume").into(),
            value: viewer_vol,
            disabled: false,
        },
        CascadeItem::Slider {
            id: SliderId::Host,
            label: tr("对方扬声器", "Host Speakers").into(),
            value: host_vol,
            disabled: !look.input,
        },
        CascadeItem::Separator,
        CascadeItem::Note { text: sound_footer(), tone: None },
    ]
}

fn display_subtitle(m: &crate::proto::MonitorDesc) -> String {
    let mut parts = Vec::new();
    if m.width > 0 && m.height > 0 {
        parts.push(format!("{}×{}", m.width, m.height));
    }
    if m.hz > 0 {
        parts.push(format!("{} Hz", m.hz));
    }
    if m.dpi_percent > 0 {
        parts.push(format!("{}%", m.dpi_percent));
    }
    parts.join(" · ")
}

fn build_displays_menu(st: &State, look: &Look) -> Vec<CascadeItem> {
    let detached = window::detached();
    let popouts = !detached && look.monitor_list.len() > 1 && crate::view::can_detach_display();
    let (opening, failed) = if popouts {
        let mut opening = window::opening_ids();
        opening.extend(crate::view::pending_popouts());
        (opening, window::failed_ids())
    } else {
        Default::default()
    };
    let detached_ids = if detached { Default::default() } else { crate::view::detached_displays() };
    display_items(st, look, detached, popouts, &opening, &failed, &detached_ids)
}

#[cfg(test)]
pub(super) fn display_menu_items(
    st: &State, look: &Look, detached: bool, popouts: bool, opening: &[String], failed: &[String],
) -> Vec<CascadeItem> {
    display_items(st, look, detached, popouts, opening, failed, &Default::default())
}

fn display_items(
    st: &State, look: &Look, detached: bool, popouts: bool, opening: &[String], failed: &[String],
    detached_ids: &std::collections::HashSet<String>,
) -> Vec<CascadeItem> {
    let mut items = Vec::new();
    if let Some(err) = look.vdisplay_error.as_ref() {
        items.push(CascadeItem::ErrorBanner(err.clone()));
    }

    if look.monitor_list.is_empty() {
        items.push(CascadeItem::Note {
            text: tr("暂无显示器", "No Displays Available").into(),
            tone: None,
        });
    } else {
        items.push(CascadeItem::Section(tr("显示器", "Displays").into()));
        let private = (look.privacy_screen && look.privacy_physical) || look.privacy_pending == Some(true);
        let private_switch = look.private_switch && look.monitor_list.iter().all(|m| m.is_virtual);
        let private_target_blocked = |m: &crate::proto::MonitorDesc, active| private && !crate::view::private_target(m, active);
        let bar = viewer_menu::monitor_bar_state(&look.monitor_list, look.monitor_idx, detached, |m, active| {
            private_target_blocked(m, active) || (private && !look.host_mac && !private_switch)
        });
        let multi = bar.visible;
        let remaining = viewer_menu::remaining_display_count(&look.monitor_list, detached_ids);
        let pinned = detached && window::owned_display_window();
        for (i, (m, chip)) in look.monitor_list.iter().zip(bar.chips).enumerate() {
            let checked = chip.active;
            let switch_blocked = chip.locked_by_privacy;
            let separate = viewer_menu::is_display_detached(detached_ids, m);
            let is_opening = opening.contains(&m.id);
            let did_fail = !separate && !is_opening && failed.contains(&m.id);
            let closing = st.mon_closing.contains(&m.id);
            let title = chip.label;
            let spec = display_subtitle(m);
            let subtitle = [
                (!spec.is_empty()).then_some(spec.as_str()),
                is_opening.then(|| tr("正在打开…", "Opening…")),
                (separate && !is_opening).then(|| tr("已在独立窗口打开", "In separate window")),
                did_fail.then(|| tr("打开失败", "Failed to open")),
                closing.then(|| tr("正在关闭…", "Closing…")),
                (switch_blocked || m.protected).then(|| tr("隐私保护中", "Privacy protected")),
            ].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let trash = (multi && look.input && m.is_virtual && !m.id.is_empty()
                && !m.protected && m.kind != VDISP_KIND_PERSISTENT).then(|| TrailingButton {
                id: format!("vdisp_close_{}", m.id),
                icon: ActionIconKind::Trash,
                disabled: separate || closing,
                danger: true,
                action: CascadeAction::Mon(MonAction::CloseVirtual(m.id.clone())),
            });
            let popout = (multi && popouts && !m.id.is_empty()).then(|| TrailingButton {
                id: format!("popout_{}", m.id),
                icon: ActionIconKind::Popout,
                disabled: remaining <= 1 || separate || look.privacy_pending == Some(false) || is_opening || did_fail || private_target_blocked(m, checked),
                danger: false,
                action: CascadeAction::Mon(MonAction::Detach(m.id.clone(), title.clone(), private)),
            });
            items.push(CascadeItem::DisplayRow {
                id: format!("disp_{i}_{}", m.id),
                label: title,
                subtitle: Some(subtitle),
                icon: if m.is_virtual { ActionIconKind::VirtualDisplay } else { ActionIconKind::Display },
                checked,
                disabled: separate || pinned || switch_blocked,
                trash,
                popout,
                action: CascadeAction::Mon(MonAction::SelectMonitor(i, chip.display_id)),
            });
        }
    }

    let (vdisp_action, restore) = viewer_menu::vdisp_section_policy(VdispState {
        host: look.host_os(),
        detached,
        input: look.input,
        driver: look.vdriver_status,
        displays: &look.monitor_list,
        memory_supported: look.vdisplay_memory_supported,
        remember: look.remember_vdisplays,
        saved_count: look.remembered_vdisplay_count,
    });
    match vdisp_action {
        VdispSectionAction::Create { at_limit, enabled } => {
            let follow = quality::follow_vdisplay_spec();
            let mut create_children = vec![
                CascadeItem::Row {
                    id: "vdisp_follow".into(),
                    label: tr("跟随本机屏幕", "Match This Display").into(),
                    subtitle: Some(format!("{}×{} · {} Hz", follow.width, follow.height, follow.hz)),
                    hint: None,
                    icon: Some(ActionIconKind::Laptop),
                    checked: false,
                    disabled: !enabled,
                    action: CascadeAction::CreateVdisplayPreset {
                        width: follow.width,
                        height: follow.height,
                        hz: follow.hz,
                        follow: true,
                    },
                },
                CascadeItem::Separator,
            ];
            for &(w, h) in VDISP_RES_PRESETS {
                let hz_children = VDISP_HZ_PRESETS
                    .iter()
                    .map(|&hz| CascadeItem::Row {
                        id: format!("vdisp_{w}x{h}_{hz}"),
                        label: format!("{hz} Hz"),
                        subtitle: None,
                        hint: None,
                        icon: None,
                        checked: false,
                        disabled: !enabled,
                        action: CascadeAction::CreateVdisplayPreset {
                            width: w,
                            height: h,
                            hz,
                            follow: false,
                        },
                    })
                    .collect();
                create_children.push(CascadeItem::Submenu {
                    id: format!("vdisp_res_{w}x{h}"),
                    label: format!("{w}×{h}"),
                    subtitle: None,
                    icon: None,
                    disabled: !enabled,
                    children: hz_children,
                });
            }
            create_children.push(CascadeItem::Separator);
            create_children.push(CascadeItem::Row {
                id: "vdisp_custom".into(),
                label: tr("自定义…", "Custom…").into(),
                subtitle: None,
                hint: None,
                icon: None,
                checked: false,
                disabled: !enabled,
                action: CascadeAction::Mon(MonAction::OpenCreate),
            });

            items.push(CascadeItem::Submenu {
                id: "vdisp_create".into(),
                label: tr("新建虚拟显示器", "Create Virtual Display").into(),
                subtitle: at_limit.then(|| tr("已达上限", "Limit reached").into()),
                icon: Some(ActionIconKind::PlusCircle),
                disabled: !enabled,
                children: create_children,
            });
        }
        VdispSectionAction::Installing => {
            items.push(CascadeItem::Note {
                text: tr("正在安装虚拟屏驱动…", "Installing virtual display driver…").into(),
                tone: Some(Tone::Fair),
            });
        }
        VdispSectionAction::InstallDriver { retry, enabled } => {
            items.push(CascadeItem::Row {
                id: "vdisp_install".into(),
                label: if retry {
                    tr("重试安装", "Retry Install").into()
                } else {
                    tr("安装虚拟屏驱动", "Install Virtual Display Driver").into()
                },
                subtitle: (!look.vdriver_error.is_empty()).then(|| look.vdriver_error.clone()),
                hint: None,
                icon: Some(ActionIconKind::DownloadCircle),
                checked: false,
                disabled: !enabled,
                action: CascadeAction::Mon(MonAction::InstallDriver),
            });
        }
        VdispSectionAction::Unavailable(msg) => {
            items.push(CascadeItem::Note {
                text: msg.into(),
                tone: Some(Tone::Fair),
            });
        }
        VdispSectionAction::Hidden => {}
    }
    for c in viewer_menu::vdisp_role_choices(&look.monitor_list, look.input, detached) {
        items.push(CascadeItem::Row {
            id: format!("vdisp_main_{}", c.main),
            label: c.label.into(),
            subtitle: Some(c.subtitle.into()),
            hint: None,
            icon: Some(if c.main { ActionIconKind::VirtualDisplay } else { ActionIconKind::Display }),
            checked: c.checked,
            disabled: c.checked,
            action: CascadeAction::Mon(MonAction::VirtualMain(c.main)),
        });
    }
    if restore.visible {
        items.push(CascadeItem::Row {
            id: "vdisp_restore".into(),
            label: tr("自动恢复虚拟屏", "Restore Virtual Displays").into(),
            subtitle: restore.subtitle,
            hint: None,
            icon: Some(ActionIconKind::Pin),
            checked: restore.checked,
            disabled: restore.disabled,
            action: CascadeAction::Mon(MonAction::ToggleRememberVdisplays),
        });
    }

    let mut view_rows = Vec::new();
    if !look.host_mac && !look.host_linux {
        if let Some(cur) = look.monitor_list.get(look.monitor_idx)
            && !cur.id.is_empty()
        {
            let active_dpi = if look.remembered_dpi > 0 {
                look.remembered_dpi
            } else {
                cur.dpi_percent
            };
            let steps = dpi_steps_for(cur);
            if !steps.is_empty() || active_dpi != 0 || look.remember_monitor_dpi {
                let mut dpi_children = vec![CascadeItem::Row {
                    id: "dpi_0".into(),
                    label: tr("还原", "Restore").into(),
                    subtitle: None,
                    hint: None,
                    icon: None,
                    checked: active_dpi == 0,
                    disabled: !look.input,
                    action: CascadeAction::Mon(MonAction::SetMonitorDpi(cur.id.clone(), 0)),
                }];
                dpi_children.extend(steps.iter().copied().map(|d| CascadeItem::Row {
                    id: format!("dpi_{d}"),
                    label: format!("{d}%"),
                    subtitle: None,
                    hint: None,
                    icon: None,
                    checked: active_dpi == d,
                    disabled: !look.input,
                    action: CascadeAction::Mon(MonAction::SetMonitorDpi(cur.id.clone(), d)),
                }));
                dpi_children.push(CascadeItem::Separator);
                dpi_children.push(CascadeItem::Row {
                    id: "disp_remember_dpi".into(),
                    label: tr("记住缩放", "Remember Scale").into(),
                    subtitle: None,
                    hint: None,
                    icon: Some(ActionIconKind::Pin),
                    checked: look.remember_monitor_dpi,
                    disabled: !look.input,
                    action: CascadeAction::Mon(MonAction::ToggleRememberMonitorDpi),
                });
                view_rows.push(CascadeItem::Submenu {
                    id: "disp_scale".into(),
                    label: tr("显示器缩放", "Display Scale").into(),
                    subtitle: match (active_dpi, look.remember_monitor_dpi) {
                        (0, false) => None,
                        (0, true) => Some(tr("已记住", "Remembered").into()),
                        (d, false) => Some(format!("{d}%")),
                        (d, true) => Some(format!("{d}% · {}", tr("已记住", "Remembered"))),
                    },
                    icon: Some(ActionIconKind::Viewfinder),
                    disabled: !look.input,
                    children: dpi_children,
                });
            }
        }
    }

    // Pull Window to This Display submenu
    if look.monitor_list.len() > 1 && look.input {
        let mut pullable: Vec<CascadeItem> = look
            .windows
            .iter()
            .filter(|w| {
                let m = usize::from(w.monitor);
                m < look.monitor_list.len() && m != look.monitor_idx && !w.title.is_empty()
            })
            .take(6)
            .map(|w| CascadeItem::Row {
                id: format!("pull_{}", w.hwnd),
                label: w.title.clone(),
                subtitle: Some({
                    let source = viewer_menu::monitor_label(&look.monitor_list, usize::from(w.monitor));
                    if w.app_name.is_empty() { source } else { format!("{} · {source}", w.app_name) }
                }),
                hint: None,
                icon: None,
                checked: false,
                disabled: false,
                action: CascadeAction::Mon(MonAction::PullWindow(w.hwnd)),
            })
            .collect();
        if pullable.is_empty() {
            pullable.push(CascadeItem::Note {
                text: tr("暂无可移动的窗口", "No windows to move").into(),
                tone: None,
            });
        }
        view_rows.push(CascadeItem::Submenu {
            id: "disp_pull".into(),
            label: tr("拉窗口到当前屏", "Pull Window Here").into(),
            subtitle: None,
            icon: Some(ActionIconKind::PullWindow),
            disabled: false,
            children: pullable,
        });
    }
    if !view_rows.is_empty() {
        items.push(CascadeItem::Separator);
        items.extend(view_rows);
    }

    items
}

fn build_more_menu(st: &State, look: &Look) -> Vec<CascadeItem> {
    use ActionIconKind as Icon;

    let detached = window::detached();
    let mut items = Vec::new();
    let tools = [
        (Part::Badge, tr("连接详情", "Connection details"), Icon::Gauge),
        (Part::Monitor, tr("屏幕", "Displays"), Icon::Display),
        (Part::Quality, tr("画面", "Picture"), Icon::Sparkles),
        (Part::Audio, tr("声音", "Audio"), Icon::Speaker),
        (Part::Files, tr("文件传输", "File transfer"), Icon::DownloadCircle),
        (Part::Pin, tr("置顶窗口", "Keep window on top"), Icon::Pin),
        (Part::Full, if st.full { tr("退出全屏", "Exit full screen") } else { tr("全屏", "Full screen") }, Icon::Viewfinder),
    ];
    for (part, label, icon) in tools {
        if st.shows_part(part) || (detached && part == Part::Audio) || (st.full && part == Part::Pin) {
            continue;
        }
        items.push(CascadeItem::Row {
            id: format!("toolbar_{part:?}"),
            label: label.into(),
            subtitle: None,
            hint: (part == Part::Badge).then(|| look.badge.clone()),
            icon: Some(icon),
            checked: part == Part::Pin && look.pinned,
            disabled: part == Part::Badge && look.rows.is_empty(),
            action: CascadeAction::Toolbar(part),
        });
    }
    if items.len() > 2 {
        items = vec![CascadeItem::Submenu {
            id: "more_tools".into(),
            label: tr("工具", "Tools").into(),
            subtitle: None,
            icon: Some(Icon::Overlay),
            disabled: false,
            children: items,
        }];
    }
    if !items.is_empty() {
        items.push(CascadeItem::Separator);
    }
    items.extend(more_menu_items(look, detached));
    items
}

pub(super) fn more_menu_items(look: &Look, detached: bool) -> Vec<CascadeItem> {
    let mut items = Vec::new();
    if let Some(err) = look.privacy_error.as_ref() {
        items.push(CascadeItem::ErrorBanner(err.clone()));
    }

    let keys = window::viewer_hotkeys();
    let game_mouse_hint = keys.get(crate::hotkeys::Action::GameMouse).map(|h| h.to_string());

    if look.host_mac {
        let mac_children: Vec<CascadeItem> = crate::mac_keys::SHORTCUTS
            .iter()
            .enumerate()
            .map(|(i, k)| CascadeItem::Row {
                id: format!("mac_key_{i}"),
                label: k.label().into(),
                subtitle: None,
                hint: Some(k.hint_for(look.swap_ctrl_cmd, look.keymap_count > 0).into_owned()),
                icon: None,
                checked: false,
                disabled: !look.input,
                action: CascadeAction::Mon(MonAction::SendMacShortcut(i)),
            })
            .collect();
        items.push(CascadeItem::Submenu {
            id: "more_mac_keys".into(),
            label: tr("发送快捷键", "Send Shortcuts").into(),
            subtitle: None,
            icon: Some(ActionIconKind::Command),
            disabled: !look.input,
            children: mac_children,
        });
        items.push(CascadeItem::Row {
            id: "more_force_quit".into(),
            label: tr("强制退出应用", "Force Quit").into(),
            subtitle: None,
            hint: Some(mac_host::force_quit_hint(look.swap_ctrl_cmd, look.keymap_count > 0).into()),
            icon: Some(ActionIconKind::ForceQuit),
            checked: false,
            disabled: !look.input,
            action: CascadeAction::Mon(MonAction::MoreSendSas),
        });
    } else {
        if window::remote_can_unlock() {
            items.push(CascadeItem::Row {
                id: "more_unlock".into(),
                label: tr("一键解锁", "Unlock Now").into(),
                subtitle: None,
                hint: None,
                icon: Some(ActionIconKind::Unlock),
                checked: false,
                disabled: !look.input,
                action: CascadeAction::Mon(MonAction::MoreUnlock),
            });
        }
        items.push(CascadeItem::Row {
            id: "more_sas".into(),
            label: tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del").into(),
            subtitle: None,
            hint: None,
            icon: Some(ActionIconKind::Key),
            checked: false,
            disabled: !look.input,
            action: CascadeAction::Mon(MonAction::MoreSendSas),
        });
        let pc_children: Vec<CascadeItem> = PC_SHORTCUTS
            .iter()
            .enumerate()
            .map(|(i, sc)| CascadeItem::Row {
                id: format!("pc_key_{i}"),
                label: tr(sc.zh, sc.en).into(),
                subtitle: None,
                hint: Some(sc.keys.into()),
                icon: None,
                checked: false,
                disabled: !look.input,
                action: CascadeAction::SendPcShortcut(i),
            })
            .collect();
        items.push(CascadeItem::Submenu {
            id: "more_pc_keys".into(),
            label: tr("发送快捷键", "Send Shortcuts").into(),
            subtitle: None,
            icon: Some(ActionIconKind::Command),
            disabled: !look.input,
            children: pc_children,
        });
    }

    if look.input {
        items.push(CascadeItem::Row {
            id: "more_game_mouse".into(),
            label: tr("游戏鼠标", "Game Mouse").into(),
            subtitle: None,
            hint: game_mouse_hint,
            icon: Some(ActionIconKind::GameMouse),
            checked: window::game_mouse::active(),
            disabled: false,
            action: CascadeAction::Mon(MonAction::MoreGameMouse),
        });
    }
    items.push(CascadeItem::Row {
        id: "more_terminal".into(),
        label: tr("打开远程终端", "Open Remote Terminal").into(),
        subtitle: None,
        hint: None,
        icon: Some(ActionIconKind::Terminal),
        checked: false,
        disabled: !look.input,
        action: CascadeAction::Mon(MonAction::MoreTerminal),
    });

    // Privacy Screen hover submenu (Windows/Linux 3-level; Mac 2-level without mode submenu)
    let priv_view = viewer_menu::privacy_policy(PrivacyState {
        host: look.host_os(),
        detached,
        input: look.input,
        allowed: look.privacy_allowed,
        on: look.privacy_screen,
        pending: look.privacy_pending,
        privacy_physical: look.privacy_physical,
        overlay_pref: look.privacy_overlay,
    });
    if priv_view.visible {
        items.push(CascadeItem::Separator);
        let privacy_sub = if look.privacy_pending.is_some() {
            tr("切换中…", "Switching…")
        } else if look.privacy_screen {
            tr("已开启", "On")
        } else {
            tr("已关闭", "Off")
        };
        let priv_note = if !look.input {
            tr("只读会话不能更改隐私屏", "Read-only session cannot change privacy screen")
        } else if !look.privacy_allowed {
            tr("仅免确认设备（我的设备）可用", "Only available for trusted devices")
        } else if look.host_mac {
            if look.privacy_screen {
                tr("断开后先锁屏再移除遮挡", "Locks the Mac before uncovering it")
            } else {
                tr("开启后，Mac 屏幕被遮挡且本机键鼠失效", "Covers the Mac's screens and blocks its input")
            }
        } else if look.privacy_screen {
            tr("断开后自动锁屏并恢复对方显示", "Locks host & restores display on disconnect")
        } else {
            tr("遮住对方桌面并阻止本地键鼠输入", "Hides host screen & blocks local input")
        };
        let priv_can_edit = look.privacy_allowed && look.input;
        let mut priv_children = vec![
            CascadeItem::Row {
                id: "priv_toggle".into(),
                label: priv_view.title.into(),
                subtitle: Some(priv_note.into()),
                hint: None,
                icon: Some(ActionIconKind::Privacy),
                checked: look.privacy_screen,
                disabled: !priv_view.toggle_enabled,
                action: CascadeAction::Mon(MonAction::TogglePrivacy),
            },
            CascadeItem::Row {
                id: "priv_auto".into(),
                label: tr("连接时自动开启", "Auto-Enable on Connect").into(),
                subtitle: None,
                hint: None,
                icon: Some(ActionIconKind::ShieldPlus),
                checked: look.privacy_auto,
                disabled: !priv_can_edit,
                action: CascadeAction::Mon(MonAction::ToggleAutoPrivacy),
            },
            CascadeItem::Row {
                id: "priv_lock_dc".into(),
                label: if look.privacy_screen {
                    tr("断开后自动锁屏 · 已强制", "Auto-lock on disconnect · Required").into()
                } else {
                    tr("断开后自动锁屏", "Lock on Disconnect").into()
                },
                subtitle: None,
                hint: None,
                icon: Some(ActionIconKind::Lock),
                checked: look.privacy_screen || look.lock_on_disconnect,
                disabled: !priv_can_edit || look.privacy_screen,
                action: CascadeAction::Mon(MonAction::ToggleLockOnDisconnect),
            },
        ];
        if priv_view.mode_visible {
            let mode_base = if priv_view.overlay_selected {
                tr("黑屏遮罩", "Black-screen overlay")
            } else {
                tr("物理熄屏", "Physical screen off")
            };
            let mode_sub = if look.privacy_screen {
                format!("{mode_base}{}", tr(" · 关闭隐私屏后可切换", " · Turn off to switch"))
            } else {
                mode_base.to_string()
            };
            let mode_children = vec![
                CascadeItem::Row {
                    id: "priv_mode_overlay".into(),
                    label: tr("黑屏遮罩（推荐）", "Black-screen overlay (Recommended)").into(),
                    subtitle: Some(tr("兼容性强", "Best compatibility").into()),
                    hint: None,
                    icon: Some(ActionIconKind::Overlay),
                    checked: priv_view.overlay_selected,
                    disabled: !priv_view.mode_enabled,
                    action: CascadeAction::Mon(MonAction::SetPrivacyMode(true)),
                },
                CascadeItem::Row {
                    id: "priv_mode_physical".into(),
                    label: tr("物理熄屏", "Physical screen off").into(),
                    subtitle: if look.host_linux {
                        Some(tr("Linux 被控端不支持", "Unavailable on Linux host").into())
                    } else {
                        None
                    },
                    hint: None,
                    icon: Some(ActionIconKind::Moon),
                    checked: !priv_view.overlay_selected,
                    disabled: !priv_view.physical_enabled,
                    action: CascadeAction::Mon(MonAction::SetPrivacyMode(false)),
                },
            ];
            priv_children.push(CascadeItem::Separator);
            priv_children.push(CascadeItem::Submenu {
                id: "priv_mode".into(),
                label: tr("隐私方式", "Privacy Mode").into(),
                subtitle: Some(mode_sub),
                icon: Some(ActionIconKind::ShieldHalf),
                disabled: !priv_view.mode_enabled,
                children: mode_children,
            });
        }
        items.push(CascadeItem::Submenu {
            id: "more_privacy".into(),
            label: tr("隐私屏", "Privacy Screen").into(),
            subtitle: Some(privacy_sub.into()),
            icon: Some(ActionIconKind::Privacy),
            disabled: false,
            children: priv_children,
        });
    }

    // Input preferences
    items.push(CascadeItem::Separator);
    items.push(CascadeItem::Row {
        id: "more_keymap".into(),
        label: tr("按键映射…", "Key Mapping…").into(),
        subtitle: (look.keymap_count > 0).then(|| {
            if is_en() {
                format!("{} custom", look.keymap_count)
            } else {
                format!("已自定义 {} 项", look.keymap_count)
            }
        }),
        hint: None,
        icon: Some(ActionIconKind::Keyboard),
        checked: false,
        disabled: !look.input,
        action: CascadeAction::Mon(MonAction::OpenKeymap),
    });
    items.push(CascadeItem::Row {
        id: "more_invert_scroll".into(),
        label: tr("反转滚轮方向", "Invert Scroll Direction").into(),
        subtitle: Some(tr("上下和左右", "Vertical & Horizontal").into()),
        hint: None,
        icon: Some(ActionIconKind::ScrollArrows),
        checked: look.invert_scroll,
        disabled: !look.input,
        action: CascadeAction::Mon(MonAction::ToggleInvertScroll),
    });
    if !detached && look.input {
        items.push(CascadeItem::Row {
            id: "more_clipboard_sync".into(),
            label: tr("剪贴板同步", "Clipboard sync").into(),
            subtitle: None,
            hint: None,
            icon: Some(ActionIconKind::Clipboard),
            checked: look.clipboard_sync,
            disabled: false,
            action: CascadeAction::Mon(MonAction::ToggleClipboardSync),
        });
    }
    {
        let lp = look.local_passthrough;
        let configured = !lp.is_empty();
        let active = configured && !look.local_passthrough_paused;
        let pt_sub = if active { tr("已开启", "On") } else { tr("已关闭", "Off") };
        let pt_toggle_label = if active {
            tr("关闭快捷键透传", "Turn Off Hotkey Passthrough")
        } else {
            tr("开启快捷键透传", "Turn On Hotkey Passthrough")
        };
        let pt_note = if !look.input {
            tr("只读会话不能更改快捷键透传", "Read-only session cannot change passthrough")
        } else if !configured {
            tr("尚未在设置中添加透传按键", "No passthrough keys configured yet")
        } else if active {
            tr("以下按键直接交由本机处理", "Listed keys pass directly to local OS")
        } else {
            tr("本次会话已暂停，按键照常发往远端", "Paused for this session; keys go to host")
        };
        let mut pt_children = vec![
            CascadeItem::Row {
                id: "pt_toggle".into(),
                label: pt_toggle_label.into(),
                subtitle: Some(pt_note.into()),
                hint: None,
                icon: Some(ActionIconKind::Keyboard),
                checked: active,
                disabled: !look.input || !configured,
                action: CascadeAction::Mon(MonAction::ToggleLocalPassthrough),
            },
            CascadeItem::Separator,
        ];
        if configured {
            pt_children.push(CascadeItem::Section(tr("已配置按键", "Configured Keys").into()));
            for key in lp.keys() {
                pt_children.push(CascadeItem::Note { text: key.label(), tone: None });
            }
        } else {
            pt_children.push(CascadeItem::Note {
                text: tr("暂未添加透传快捷键", "No passthrough keys added").into(),
                tone: None,
            });
        }
        pt_children.push(CascadeItem::Separator);
        pt_children.push(CascadeItem::Note {
            text: tr("可在大厅「设置」中修改", "Configure in Lobby Settings").into(),
            tone: None,
        });
        items.push(CascadeItem::Submenu {
            id: "more_passthrough".into(),
            label: tr("快捷键透传", "Hotkey passthrough").into(),
            subtitle: Some(pt_sub.into()),
            icon: Some(ActionIconKind::Keyboard),
            disabled: false,
            children: pt_children,
        });
    }

    items.push(CascadeItem::Separator);
    items.push(CascadeItem::Row {
        id: "more_guide".into(),
        label: tr("快捷键指南", "Shortcut Guide").into(),
        subtitle: None,
        hint: None,
        icon: Some(ActionIconKind::HelpCircle),
        checked: false,
        disabled: false,
        action: CascadeAction::Mon(MonAction::MoreOpenGuide),
    });

    items.push(CascadeItem::Separator);
    items.push(CascadeItem::Row {
        id: "more_minimize".into(),
        label: tr("最小化", "Minimize").into(),
        subtitle: None,
        hint: None,
        icon: Some(ActionIconKind::Minimize),
        checked: false,
        disabled: false,
        action: CascadeAction::Mon(MonAction::MoreMinimize),
    });
    items.push(CascadeItem::Row {
        id: "more_disconnect".into(),
        label: disconnect_label(detached).into(),
        subtitle: None,
        hint: None,
        icon: Some(ActionIconKind::Disconnect),
        checked: false,
        disabled: false,
        action: CascadeAction::Mon(MonAction::MoreDisconnect),
    });

    items
}

#[derive(Clone, Copy)]
struct CardMetrics {
    card_radius: i32,
    pad_x: i32,
    pad_y: i32,
    row_h: i32,
    row_sub_h: i32,
    slider_h: i32,
    sec_h: i32,
    sep_h: i32,
    note_h: i32,
    err_h: i32,
}

impl CardMetrics {
    fn new(px: &dyn Fn(i32) -> i32) -> Self {
        Self {
            card_radius: px(14),
            pad_x: px(5),
            pad_y: px(6),
            row_h: px(30),
            row_sub_h: px(45),
            slider_h: px(42),
            sec_h: px(22),
            sep_h: px(11),
            note_h: px(24),
            err_h: px(32),
        }
    }
}

struct MeasuredCard {
    width: i32,
    height: i32,
    row_ys: Vec<(i32, i32)>,
}

fn is_checkable_action(action: &CascadeAction) -> bool {
    matches!(
        action,
        CascadeAction::Chip(_)
            | CascadeAction::Toolbar(Part::Pin)
            | CascadeAction::Mon(
                MonAction::SelectMonitor(..)
                    | MonAction::SetMonitorDpi(..)
                    | MonAction::ToggleRememberMonitorDpi
                    | MonAction::ToggleRememberVdisplays
                    | MonAction::VirtualMain(_)
                    | MonAction::MoreGameMouse
                    | MonAction::SetPrivacyMode(..)
                    | MonAction::TogglePrivacy
                    | MonAction::ToggleAutoPrivacy
                    | MonAction::ToggleLockOnDisconnect
                    | MonAction::ToggleInvertScroll
                    | MonAction::ToggleClipboardSync
                    | MonAction::ToggleLocalPassthrough
            )
    )
}

fn card_columns(items: &[CascadeItem], px: &dyn Fn(i32) -> i32) -> (i32, i32, i32, i32) {
    let has_any_check = items.iter().any(|it| match it {
        CascadeItem::Row { checked, action, .. } => *checked || is_checkable_action(action),
        CascadeItem::DisplayRow { .. } => true,
        _ => false,
    });
    let has_any_icon = items.iter().any(|it| it.icon().is_some());
    let lead = if has_any_check { px(4) } else { px(6) };
    let check_w = if has_any_check { px(13) } else { 0 };
    let icon_w = if has_any_icon { px(18) } else { 0 };
    let left_gutter = lead + check_w + icon_w + if has_any_check || has_any_icon { px(4) } else { px(2) };
    (lead, check_w, icon_w, left_gutter)
}

// Columns are a card property, not a row property. The rightmost slot is always pop-out.
fn trailing_columns(items: &[CascadeItem]) -> i32 {
    if items.iter().any(|it| matches!(it, CascadeItem::DisplayRow { trash: Some(_), .. })) {
        2
    } else if items.iter().any(|it| matches!(it, CascadeItem::DisplayRow { popout: Some(_), .. })) {
        1
    } else {
        0
    }
}

fn measure_card(
    c: &Canvas,
    fonts: PopupFonts,
    px: &dyn Fn(i32) -> i32,
    items: &[CascadeItem],
) -> MeasuredCard {
    let m = CardMetrics::new(px);
    let (_, _, _, left_gutter) = card_columns(items, px);
    let trailing_w = trailing_columns(items) * px(28);

    let mut max_w = px(176);
    let mut y = m.pad_y;
    let mut row_ys = Vec::with_capacity(items.len());

    for it in items {
        let top = y;
        match it {
            CascadeItem::Row { label, subtitle, .. } | CascadeItem::DisplayRow { label, subtitle, .. } => {
                let hw = match it {
                    CascadeItem::Row { hint, .. } => hint.as_deref().map_or(0, |h| c.text_width(h, fonts.tiny) + px(14)),
                    _ => trailing_w,
                };
                let lw = c.text_width(label, fonts.regular);
                let sw = subtitle.as_deref().map_or(0, |s| c.text_width(s, fonts.tiny));
                let row_w = m.pad_x * 2 + left_gutter + lw.max(sw) + hw + px(16);
                max_w = max_w.max(row_w);
                y += if subtitle.is_some() { m.row_sub_h } else { m.row_h };
            }
            CascadeItem::Submenu { label, subtitle, .. } => {
                let lw = c.text_width(label, fonts.regular);
                let sw = subtitle.as_deref().map_or(0, |s| c.text_width(s, fonts.tiny));
                let row_w = m.pad_x * 2 + left_gutter + lw.max(sw) + px(24);
                max_w = max_w.max(row_w);
                y += if subtitle.is_some() { m.row_sub_h } else { m.row_h };
            }
            CascadeItem::Slider { label, .. } => {
                let lw = c.text_width(label, fonts.small);
                max_w = max_w.max(m.pad_x * 2 + lw + px(84)).max(px(244));
                y += m.slider_h;
            }
            CascadeItem::Section(s) => {
                max_w = max_w.max(m.pad_x * 2 + px(12) + c.text_width(s, fonts.tiny) + px(12));
                y += m.sec_h;
            }
            CascadeItem::Separator => {
                y += m.sep_h;
            }
            CascadeItem::Note { text, .. } => {
                max_w = max_w.max(m.pad_x * 2 + px(20) + c.text_width(text, fonts.tiny));
                y += m.note_h;
            }
            CascadeItem::ErrorBanner(err) => {
                max_w = max_w.max(m.pad_x * 2 + px(48) + c.text_width(err, fonts.small));
                y += m.err_h;
            }
        }
        row_ys.push((top, y));
    }

    let width = max_w.min(px(336));
    let height = (y + m.pad_y).max(px(36));
    MeasuredCard { width, height, row_ys }
}

pub(super) struct CascadePlan {
    pub(super) union_screen: RECT,
}

/// Computes the screen-space layout for the active cascading menu (1 to 3 cards),
/// flipping child cards to the left when there isn't room on the right.
pub(super) fn plan_cascade_layout(
    st: &mut State,
    px: &dyn Fn(i32) -> i32,
    look: &Look,
    root_left: i32,
    root_top: i32,
    bounds: RECT,
) -> Option<CascadePlan> {
    let reuse = std::mem::take(&mut st.cascade.reuse_items_once);
    let root_items = if reuse && !st.cascade.cached_items.is_empty() {
        std::mem::take(&mut st.cascade.cached_items)
    } else {
        build_active_cascade(st, look)
    };
    if root_items.is_empty() {
        return None;
    }

    let fonts = MeasureDc::ensure(st, px, IN_BAR.font).fonts();
    let dc = st.measure_dc.as_ref()?;
    let gap = px(6);

    // Resolve active chain of item slices along `st.cascade.open_path` (up to 3 levels).
    let m0 = measure_card(&dc.canvas, fonts, px, &root_items);
    let r0_l = root_left.min(bounds.right - m0.width - px(4)).max(bounds.left + px(4));
    let r0_t = root_top.min(bounds.bottom - m0.height - px(4)).max(bounds.top + px(1));
    let r0 = rect(r0_l, r0_t, r0_l + m0.width, r0_t + m0.height);

    let mut screen_cards = vec![r0];
    let mut valid_open = Vec::new();

    if let Some(open0) = st.cascade.open_path.first()
        && let Some((idx0, CascadeItem::Submenu { children: c1, disabled: false, .. })) =
            root_items.iter().enumerate().find(|(_, it)| matches!(it, CascadeItem::Submenu { id, .. } if id == open0))
        && !c1.is_empty()
    {
        valid_open.push(open0.clone());
        let m1 = measure_card(&dc.canvas, fonts, px, c1);
        let trigger_top = r0.top + m0.row_ys[idx0].0 - px(6);
        let r1_l = if r0.right + gap + m1.width <= bounds.right - px(4) {
            r0.right + gap
        } else {
            (r0.left - gap - m1.width).max(bounds.left + px(4))
        };
        let r1_t = trigger_top.min(bounds.bottom - m1.height - px(4)).max(bounds.top + px(1));
        let r1 = rect(r1_l, r1_t, r1_l + m1.width, r1_t + m1.height);
        screen_cards.push(r1);

        if let Some(open1) = st.cascade.open_path.get(1)
            && let Some((idx1, CascadeItem::Submenu { children: c2, disabled: false, .. })) =
                c1.iter().enumerate().find(|(_, it)| matches!(it, CascadeItem::Submenu { id, .. } if id == open1))
            && !c2.is_empty()
        {
            valid_open.push(open1.clone());
            let m2 = measure_card(&dc.canvas, fonts, px, c2);
            let trigger_top2 = r1.top + m1.row_ys[idx1].0 - px(6);
            let prefer_right = r1.left >= r0.left;
            let r2_l = if prefer_right {
                if r1.right + gap + m2.width <= bounds.right - px(4) {
                    r1.right + gap
                } else {
                    // Stay on the right side so depth-2 never collides with depth-0.
                    (bounds.right - m2.width - px(4)).max(r0.right + gap)
                }
            } else if r1.left - gap - m2.width >= bounds.left + px(4) {
                r1.left - gap - m2.width
            } else {
                bounds.left + px(4)
            };
            let r2_t = trigger_top2.min(bounds.bottom - m2.height - px(4)).max(bounds.top + px(1));
            let r2 = rect(r2_l, r2_t, r2_l + m2.width, r2_t + m2.height);
            screen_cards.push(r2);
        }
    }

    st.cascade.open_path = valid_open;

    let mut union = screen_cards[0];
    for r in &screen_cards[1..] {
        union.left = union.left.min(r.left);
        union.top = union.top.min(r.top);
        union.right = union.right.max(r.right);
        union.bottom = union.bottom.max(r.bottom);
    }

    let local_cards: Vec<RECT> = screen_cards
        .iter()
        .map(|r| rect(r.left - union.left, r.top - union.top, r.right - union.left, r.bottom - union.top))
        .collect();

    let mut local_bridges = Vec::new();
    for pair in local_cards.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (bl, br) = if b.left >= a.right {
            (a.right - px(2), b.left + px(2))
        } else {
            (b.right - px(2), a.left + px(2))
        };
        let bt = a.top.min(b.top);
        let bb = a.bottom.max(b.bottom);
        if br > bl && bb > bt {
            local_bridges.push(rect(bl, bt, br, bb));
        }
    }

    st.cascade.screen_cards = screen_cards;
    st.cascade.local_cards = local_cards;
    st.cascade.local_bridges = local_bridges;
    st.cascade.cached_items = root_items;
    st.cascade.hits_dirty = true;

    Some(CascadePlan { union_screen: union })
}

pub(super) fn paint_cascade(
    c: &Canvas,
    st: &mut State,
    px: &dyn Fn(i32) -> i32,
    fonts: PopupFonts,
    look: &Look,
    pal: &Pal,
) {
    st.cascade.cached_items = build_active_cascade(st, look);
    st.cascade.hits_dirty = true;
    paint_cascade_cached(c, st, px, fonts, pal);
}

pub(super) fn paint_cascade_cached(
    c: &Canvas,
    st: &mut State,
    px: &dyn Fn(i32) -> i32,
    fonts: PopupFonts,
    pal: &Pal,
) {
    if st.cascade.cached_items.is_empty() || st.cascade.local_cards.is_empty() {
        return;
    }
    let root_items = std::mem::take(&mut st.cascade.cached_items);
    let local_cards = std::mem::take(&mut st.cascade.local_cards);

    let mut levels: [&[CascadeItem]; MAX_CASCADE_DEPTH] = [&[]; MAX_CASCADE_DEPTH];
    levels[0] = &root_items;
    let mut level_count = 1usize;
    if let Some(open0) = st.cascade.open_path.first()
        && let Some(CascadeItem::Submenu { children: c1, .. }) =
            root_items.iter().find(|it| matches!(it, CascadeItem::Submenu { id, .. } if id == open0))
    {
        levels[1] = c1;
        level_count = 2;
        if let Some(open1) = st.cascade.open_path.get(1)
            && let Some(CascadeItem::Submenu { children: c2, .. }) =
                c1.iter().find(|it| matches!(it, CascadeItem::Submenu { id, .. } if id == open1))
        {
            levels[2] = c2;
            level_count = 3;
        }
    }

    let pressed_depth = st
        .cascade
        .pressed
        .and_then(|idx| st.cascade.hits.get(idx))
        .map(|h| h.depth);

    let rebuild_hits = st.cascade.hits_dirty;
    let pressed_before = if rebuild_hits {
        st.cascade.pressed.and_then(|i| st.cascade.hits.get(i)).map(|h| (h.depth, h.id.clone()))
    } else { None };
    if rebuild_hits {
        st.cascade.hits.clear();
        st.sliders.clear();
        st.cascade.hits_dirty = false;
    }

    let m = CardMetrics::new(px);
    let light = theme::viewer_light();
    let blue_pill = if light { 0x007AFF } else { 0x0A84FF };
    let on_glass = st.pop_gpu_glass;
    // Higher-contrast secondary/section/icon inks over translucent glass so bright
    // backgrounds behind the popup never wash out subtitles or section headers.
    let glass_sub_fg = if on_glass {
        if light { 0x4a4e58 } else { 0xc2c8d2 }
    } else {
        pal.text3
    };
    let glass_sec_fg = if on_glass {
        if light { 0x525762 } else { 0xb6beca }
    } else {
        pal.text3
    };
    let glass_disabled_fg = if on_glass {
        if light { 0x6c727e } else { 0x9aa2b0 }
    } else {
        pal.text3
    };
    let glass_icon_fg = if on_glass {
        if light { 0x262930 } else { 0xd8dee9 }
    } else {
        pal.text2
    };

    for (depth, (items, card_r)) in levels[..level_count].iter().zip(local_cards.iter()).enumerate() {
        if depth > 0
            && local_cards[..depth].iter().any(|prev| {
                card_r.left < prev.right
                    && card_r.right > prev.left
                    && card_r.top < prev.bottom
                    && card_r.bottom > prev.top
            })
        {
            c.clear_rect(card_r);
        }
        // In non-GPU fallback mode, paint each card's own rounded background and glass rim.
        if !on_glass {
            c.round_alpha(
                card_r,
                m.card_radius,
                Some((rgb(pal.pop_bg), 1.0)),
                Some((rgb(pal.glass_rim_top.0), pal.glass_rim_top.1, 1)),
            );
        }

        // Paint gliding macOS system-blue hover pill behind rows for this card depth.
        let pill_here = st.cascade.pills.get(depth).copied().flatten();
        if let Some(pill) = pill_here
            && pill.alpha > PILL_ALPHA_EPS
        {
            let pr = rect(
                pill.cur[0].round() as i32,
                pill.cur[1].round() as i32,
                pill.cur[2].round() as i32,
                pill.cur[3].round() as i32,
            );
            let is_pressed = pressed_depth == Some(depth);
            let base_a = if is_pressed { 0.78 } else { 0.90 };
            let pill_r = (m.card_radius - m.pad_x).max(px(6));
            c.round_alpha(&pr, pill_r, Some((rgb(blue_pill), base_a * pill.alpha)), None);
        }

        let (lead, check_w, icon_w, left_gutter) = card_columns(items, px);
        let trailing_w = trailing_columns(items) * px(28);
        let mut y = card_r.top + m.pad_y;
        let open_id_here = st.cascade.open_path.get(depth).map(|s| s.as_str());

        for it in items.iter() {
            match it {
                CascadeItem::Row { id, label, subtitle, checked, disabled, action, .. }
                | CascadeItem::DisplayRow { id, label, subtitle, checked, disabled, action, .. } => {
                    let (hint, text_inset) = if let CascadeItem::Row { hint, .. } = it {
                        (hint.as_deref(), 0)
                    } else {
                        (None, trailing_w)
                    };
                    let h = if subtitle.is_some() { m.row_sub_h } else { m.row_h };
                    let rr = rect(card_r.left + m.pad_x, y, card_r.right - m.pad_x, y + h);
                    if rebuild_hits && !*disabled {
                        st.cascade.hits.push(CascadeHit {
                            depth,
                            id: id.clone(),
                            rect: rr,
                            is_submenu: false,
                            disabled: false,
                            suppress_pill: false,
                            action: Some(action.clone()),
                        });
                    }

                    let is_hov = !*disabled
                        && st
                            .cascade
                            .hovered_id
                            .as_ref()
                            .is_some_and(|(d, hid)| *d == depth && hid == id);
                    let danger = matches!(action, CascadeAction::Mon(MonAction::MoreDisconnect));
                    let fg = if *disabled {
                        glass_disabled_fg
                    } else if is_hov {
                        0xffffff
                    } else if danger {
                        pal.red_fg
                    } else {
                        pal.text
                    };
                    let sub_fg = if *disabled {
                        glass_disabled_fg
                    } else if is_hov {
                        0xe8f0ff
                    } else {
                        glass_sub_fg
                    };
                    let icon_fg = if *disabled {
                        glass_disabled_fg
                    } else if is_hov {
                        0xffffff
                    } else if danger {
                        pal.red_fg
                    } else {
                        glass_icon_fg
                    };
                    let cy = (rr.top + rr.bottom) / 2;

                    if *checked {
                        let check_cx = rr.left + lead + check_w / 2;
                        paint_action_icon(c, px, check_cx, cy, ActionIconKind::Checkmark, fg);
                    }
                    if let Some(ic) = it.icon() {
                        let icon_cx = rr.left + lead + check_w + icon_w / 2;
                        paint_action_icon(c, px, icon_cx, cy, ic, icon_fg);
                    }

                    let text_l = rr.left + left_gutter;
                    let mut text_r = rr.right - px(10) - text_inset;
                    if let Some(h_txt) = hint {
                        let hw = c.text_width(h_txt, fonts.tiny);
                        let hr = rect(text_r - hw, rr.top, text_r, rr.bottom);
                        c.text(&hr, h_txt, fonts.tiny, rgb(sub_fg), false);
                        text_r -= hw + px(10);
                    }

                    if let Some(sub) = subtitle.as_deref() {
                        let lr = rect(text_l, rr.top + px(6), text_r, rr.top + px(23));
                        let sr = rect(text_l, rr.top + px(24), text_r, rr.bottom - px(5));
                        c.text(&lr, label, fonts.regular, rgb(fg), false);
                        c.text(&sr, sub, fonts.tiny, rgb(sub_fg), false);
                    } else {
                        let lr = rect(text_l, rr.top, text_r, rr.bottom);
                        c.text(&lr, label, fonts.regular, rgb(fg), false);
                    }
                    if let CascadeItem::DisplayRow { trash, popout, .. } = it {
                        for (slot, button) in [(1, trash), (0, popout)] {
                            let Some(button) = button else { continue };
                            let right = rr.right - px(4) - slot * px(28);
                            let size = px(24);
                            let br = rect(right - size, cy - size / 2, right, cy - size / 2 + size);
                            if rebuild_hits {
                                st.cascade.hits.push(CascadeHit {
                                    depth, id: button.id.clone(), rect: br, is_submenu: false,
                                    disabled: button.disabled, suppress_pill: true,
                                    action: Some(button.action.clone()),
                                });
                            }
                            let hovered = !button.disabled && st.cascade.hovered_id.as_ref()
                                .is_some_and(|(d, id)| *d == depth && id == &button.id);
                            let tint = if button.danger {
                                if light { 0xFF3B30 } else { 0xFF453A }
                            } else { blue_pill };
                            if hovered {
                                let br_r = (br.right - br.left).min(br.bottom - br.top) / 2;
                                c.round_alpha(&br, br_r, Some((rgb(tint), 1.0)), None);
                            }
                            let ink = if button.disabled { glass_disabled_fg }
                                else if hovered || is_hov { 0xffffff }
                                else if button.danger { pal.red_fg }
                                else { glass_icon_fg };
                            paint_action_icon(c, px, (br.left + br.right) / 2, cy, button.icon, ink);
                        }
                    }
                    y += h;
                }
                CascadeItem::Submenu { id, label, subtitle, icon, disabled, .. } => {
                    let h = if subtitle.is_some() { m.row_sub_h } else { m.row_h };
                    let rr = rect(card_r.left + m.pad_x, y, card_r.right - m.pad_x, y + h);
                    let is_open = open_id_here == Some(id.as_str());
                    let is_hov = !*disabled
                        && st
                            .cascade
                            .hovered_id
                            .as_ref()
                            .is_some_and(|(d, hid)| *d == depth && hid == id);
                    if is_open && !is_hov {
                        // Crossfade open-parent highlight in as the blue hover pill fades out
                        // so both rounded rects never double-layer on the same row.
                        let pill_a = pill_here.map_or(0.0, |p| p.alpha);
                        let open_a = pal.glass_open.1 * (1.0 - pill_a).clamp(0.0, 1.0);
                        if open_a > 0.01 {
                            let rr_r = (rr.right - rr.left).min(rr.bottom - rr.top) / 2;
                            c.round_alpha(&rr, rr_r, Some((rgb(pal.glass_open.0), open_a)), None);
                        }
                    }
                    if rebuild_hits && !*disabled {
                        st.cascade.hits.push(CascadeHit {
                            depth,
                            id: id.clone(),
                            rect: rr,
                            is_submenu: true,
                            disabled: false,
                            suppress_pill: false,
                            action: None,
                        });
                    }

                    let fg = if *disabled {
                        glass_disabled_fg
                    } else if is_hov {
                        0xffffff
                    } else {
                        pal.text
                    };
                    let sub_fg = if *disabled {
                        glass_disabled_fg
                    } else if is_hov {
                        0xe8f0ff
                    } else {
                        glass_sub_fg
                    };
                    let icon_fg = if *disabled {
                        glass_disabled_fg
                    } else if is_hov {
                        0xffffff
                    } else {
                        glass_icon_fg
                    };
                    let cy = (rr.top + rr.bottom) / 2;

                    if let Some(ic) = *icon {
                        let icon_cx = rr.left + lead + check_w + icon_w / 2;
                        paint_action_icon(c, px, icon_cx, cy, ic, icon_fg);
                    }

                    let chev_cx = rr.right - px(12);
                    paint_action_icon(c, px, chev_cx, cy, ActionIconKind::Chevron, if is_hov { 0xffffff } else { glass_sub_fg });

                    let text_l = rr.left + left_gutter;
                    let text_r = rr.right - px(22);
                    if let Some(sub) = subtitle.as_deref() {
                        let lr = rect(text_l, rr.top + px(6), text_r, rr.top + px(23));
                        let sr = rect(text_l, rr.top + px(24), text_r, rr.bottom - px(5));
                        c.text(&lr, label, fonts.regular, rgb(fg), false);
                        c.text(&sr, sub, fonts.tiny, rgb(sub_fg), false);
                    } else {
                        let lr = rect(text_l, rr.top, text_r, rr.bottom);
                        c.text(&lr, label, fonts.regular, rgb(fg), false);
                    }
                    y += h;
                }
                CascadeItem::Slider { id, label, value, disabled } => {
                    let live_val = match id {
                        SliderId::Viewer => audio::config::display_volume(),
                        SliderId::Host => audio::config::display_host_volume(),
                    };
                    let val = if *disabled { *value } else { live_val };
                    let is_drag = !*disabled && st.slider_drag == Some(*id);
                    let grow_h = if is_drag { px(4) } else { 0 };
                    let grow_x = if is_drag { px(2) } else { 0 };
                    let pill_h = px(32) + grow_h;
                    let pill_top = y + (m.slider_h - pill_h) / 2;
                    let base_l = card_r.left + m.pad_x + px(6);
                    let base_r = card_r.right - m.pad_x - px(6);
                    let pill = rect(base_l - grow_x, pill_top, base_r + grow_x, pill_top + pill_h);
                    let pill_w = (pill.right - pill.left).max(1);
                    let pill_r = pill_h / 2;

                    let (track_bg, track_a, rim_rgb, rim_a) = if light {
                        (0x000000, 0.10, 0x000000, 0.12)
                    } else {
                        (0x000000, 0.34, 0xffffff, 0.14)
                    };
                    c.round_alpha(
                        &pill,
                        pill_r,
                        Some((rgb(track_bg), track_a)),
                        Some((rgb(rim_rgb), rim_a, 1)),
                    );

                    let frac = (val as f32 / 100.0).clamp(0.0, 1.0);
                    let fill_w = (pill_w as f32 * frac).round() as i32;
                    let fill_col = if *disabled { 0x9aa2b0 } else { 0xffffff };
                    let fill_a = if *disabled { 0.45 } else { 0.96 };
                    if fill_w >= pill_h {
                        let fill_r = rect(pill.left, pill.top, pill.left + fill_w, pill.bottom);
                        c.round_alpha(&fill_r, pill_r, Some((rgb(fill_col), fill_a)), None);
                    } else if fill_w > 0 {
                        c.with_clip_x(pill.left, pill.left + fill_w, || {
                            c.round_alpha(&pill, pill_r, Some((rgb(fill_col), fill_a)), None);
                        });
                    }

                    let val_txt = format!("{val}%");
                    let vw = c.text_width(&val_txt, fonts.tiny);
                    let icon_cx = pill.left + px(14);
                    let icon_cy = (pill.top + pill.bottom) / 2;
                    let icon_kind = if !*disabled && val > 0 {
                        ActionIconKind::Speaker
                    } else {
                        ActionIconKind::SpeakerSlash
                    };
                    let text_r = pill.right - px(12);
                    let lr = rect(pill.left + px(28), pill.top, text_r - vw - px(6), pill.bottom);
                    let vr = rect(text_r - vw, pill.top, text_r, pill.bottom);
                    let base_fg = if *disabled {
                        glass_disabled_fg
                    } else if light {
                        0x1d1d1f
                    } else {
                        0xf2f4f8
                    };
                    let draw_content = |fg: u32| {
                        paint_action_icon(c, px, icon_cx, icon_cy, icon_kind, fg);
                        c.text(&lr, label, fonts.small, rgb(fg), false);
                        c.text(&vr, &val_txt, fonts.tiny, rgb(fg), false);
                    };
                    draw_content(base_fg);
                    if !*disabled && fill_w > 0 {
                        c.with_clip_x(pill.left, pill.left + fill_w, || {
                            draw_content(0x141519);
                        });
                    }

                    let hit = rect(pill.left, pill.top - px(2), pill.right, pill.bottom + px(2));
                    if rebuild_hits && !*disabled {
                        st.sliders.push((*id, SliderRects { hit, track: pill }));
                    }
                    y += m.slider_h;
                }
                CascadeItem::Section(title) => {
                    let sr = rect(card_r.left + m.pad_x + px(10), y + px(2), card_r.right - m.pad_x - px(8), y + m.sec_h);
                    c.text(&sr, title, fonts.tiny, rgb(glass_sec_fg), false);
                    y += m.sec_h;
                }
                CascadeItem::Separator => {
                    let ly = y + m.sep_h / 2;
                    let lr = rect(card_r.left + m.pad_x + px(8), ly, card_r.right - m.pad_x - px(8), ly + 1);
                    c.fill_alpha(&lr, rgb(pal.glass_sep.0), pal.glass_sep.1);
                    y += m.sep_h;
                }
                CascadeItem::Note { text, tone } => {
                    let nr = rect(card_r.left + m.pad_x + px(10), y, card_r.right - m.pad_x - px(8), y + m.note_h);
                    let col = match tone {
                        Some(Tone::Good) => pal.green_fg,
                        Some(Tone::Fair) => pal.amber_fg,
                        Some(Tone::Bad) => pal.red_fg,
                        None => glass_sub_fg,
                    };
                    c.text(&nr, text, fonts.tiny, rgb(col), false);
                    y += m.note_h;
                }
                CascadeItem::ErrorBanner(err) => {
                    let bh = px(26);
                    let dismiss_w = px(22);
                    let br = rect(card_r.left + m.pad_x + px(4), y + px(3), card_r.right - m.pad_x - px(4), y + px(3) + bh);
                    c.round(&br, px(8), Some(rgb(pal.red_tint)), Some((rgb(pal.red), 1)));
                    let tr_r = rect(br.left + px(8), br.top, br.right - dismiss_w - px(4), br.bottom);
                    c.text(&tr_r, err, fonts.small, rgb(pal.red_fg), false);
                    let dr = rect(br.right - dismiss_w - px(2), br.top + px(2), br.right - px(2), br.bottom - px(2));
                    c.text(&dr, "×", fonts.small, rgb(pal.red_fg), true);
                    if rebuild_hits {
                        st.cascade.hits.push(CascadeHit {
                            depth,
                            id: "dismiss_err".into(),
                            rect: dr,
                            is_submenu: false,
                            disabled: false,
                            suppress_pill: false,
                            action: Some(CascadeAction::Mon(MonAction::DismissErr)),
                        });
                    }
                    y += m.err_h;
                }
            }
        }
    }

    if rebuild_hits {
        // A roster refresh between mouse-down and mouse-up must not retarget an inline action.
        st.cascade.pressed = st.cascade.pressed.filter(|&i| st.cascade.hits.get(i).is_some_and(|h|
            !h.disabled && pressed_before.as_ref().is_some_and(|(d, id)| *d == h.depth && id == &h.id)
        ));
    }
    st.cascade.cached_items = root_items;
    st.cascade.local_cards = local_cards;
}

pub(super) struct CascadeMoveResult {
    pub(super) layout_changed: bool,
    pub(super) repaint: bool,
    pub(super) start_anim: bool,
}

pub(super) fn handle_cascade_move(st: &mut State, pt: POINT) -> CascadeMoveResult {
    let hit_idx = st.cascade.hit_at(pt);

    let prev_hover = st.cascade.hover;
    st.cascade.hover = hit_idx;
    st.cascade.hovered_id = hit_idx.map(|idx| {
        let h = &st.cascade.hits[idx];
        (h.depth, h.id.clone())
    });
    st.cascade.pressed = st.cascade.pressed.filter(|p| Some(*p) == hit_idx);

    let mut layout_changed = false;

    if let Some(idx) = hit_idx {
        let h = st.cascade.hits[idx].clone();
        let target = [h.rect.left as f32, h.rect.top as f32, h.rect.right as f32, h.rect.bottom as f32];

        // Update gliding hover pill for this card depth.
        if let Some(slot) = st.cascade.pills.get_mut(h.depth) {
            match slot {
                Some(p) if h.suppress_pill => p.target_alpha = 0.0,
                None if h.suppress_pill => {},
                Some(p) if p.alpha > 0.05 => {
                    p.target = target;
                    p.target_alpha = 1.0;
                }
                _ => {
                    *slot = Some(HoverPill { cur: target, target, alpha: 0.0, target_alpha: 1.0 });
                }
            }
        }
        // Fade out pills on all other card depths (both parent and deeper cards)
        // so moving into a child submenu hands off the parent row cleanly to `glass_open`.
        for d in 0..MAX_CASCADE_DEPTH {
            if d != h.depth
                && let Some(p) = st.cascade.pills[d].as_mut()
            {
                p.target_alpha = 0.0;
            }
        }

        // Hover-cascading submenu expansion / collapse!
        if h.is_submenu {
            let need_open = st.cascade.open_path.get(h.depth).map(|s| s.as_str()) != Some(h.id.as_str())
                || st.cascade.open_path.len() > h.depth + 1;
            if need_open {
                st.cascade.open_path.truncate(h.depth);
                st.cascade.open_path.push(h.id);
                for d in (h.depth + 1)..MAX_CASCADE_DEPTH {
                    st.cascade.pills[d] = None;
                }
                layout_changed = true;
            }
        } else if st.cascade.open_path.len() > h.depth {
            // Hovered a non-submenu row at this depth -> close deeper submenus.
            st.cascade.open_path.truncate(h.depth);
            for d in (h.depth + 1)..MAX_CASCADE_DEPTH {
                st.cascade.pills[d] = None;
            }
            layout_changed = true;
        }
    } else {
        for p in st.cascade.pills.iter_mut().flatten() {
            p.target_alpha = 0.0;
        }
    }

    let start_anim = st.cascade.is_animating() && !st.cascade.anim_running;
    if start_anim {
        st.cascade.anim_running = true;
        st.cascade.last_anim = Instant::now();
    }
    CascadeMoveResult {
        layout_changed,
        repaint: hit_idx != prev_hover,
        start_anim,
    }
}

pub(super) fn handle_cascade_leave(st: &mut State) -> (bool, bool) {
    let had = st.cascade.hover.is_some() || st.cascade.pressed.is_some();
    st.cascade.hover = None;
    st.cascade.hovered_id = None;
    st.cascade.pressed = None;
    for p in st.cascade.pills.iter_mut().flatten() {
        p.target_alpha = 0.0;
    }
    let animating = st.cascade.is_animating();
    let start_anim = animating && !st.cascade.anim_running;
    if start_anim {
        st.cascade.anim_running = true;
        st.cascade.last_anim = Instant::now();
    }
    (had || animating, start_anim)
}

/// Advances 60fps gliding hover pill interpolation. Returns `(needs_repaint, keep_timer)`.
pub(super) fn step_cascade_anim(st: &mut State) -> (bool, bool) {
    let now = Instant::now();
    let dt = now.duration_since(st.cascade.last_anim).as_secs_f32().clamp(0.001, 0.05);
    st.cascade.last_anim = now;

    // Snappy macOS-like exponential ease-out (~60fps).
    let k_pos = 1.0 - (-dt * 28.0).exp();
    let k_alpha = 1.0 - (-dt * 22.0).exp();

    let mut any_moved = false;
    for slot in st.cascade.pills.iter_mut() {
        let Some(p) = slot.as_mut() else { continue };
        for i in 0..4 {
            let d = p.target[i] - p.cur[i];
            if d.abs() > PILL_POS_EPS {
                p.cur[i] += d * k_pos;
                any_moved = true;
            } else {
                p.cur[i] = p.target[i];
            }
        }
        let da = p.target_alpha - p.alpha;
        if da.abs() > PILL_ALPHA_EPS {
            p.alpha += da * k_alpha;
            any_moved = true;
        } else {
            p.alpha = p.target_alpha;
        }
        if p.alpha <= 0.005 && p.target_alpha <= 0.005 {
            *slot = None;
        }
    }

    let keep = st.cascade.is_animating();
    if !keep {
        st.cascade.anim_running = false;
    }
    (any_moved, keep)
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::super::tests::{test_look, test_state};

    fn submenu<'a>(items: &'a [CascadeItem], key: &str) -> &'a [CascadeItem] {
        items.iter().find_map(|it| match it {
            CascadeItem::Submenu { id, children, .. } if id == key => Some(children.as_slice()),
            _ => None,
        }).expect("submenu")
    }

    #[test]
    fn displays_place_create_then_scale_and_pull_under_one_divider() {
        let st = test_state();
        let mut look = test_look();
        look.remember_monitor_dpi = true;
        look.remembered_dpi = 150;
        let mut window = look.windows[0].clone();
        window.app_name.clear();
        for n in 0..7 {
            window.hwnd = 9000 + n;
            look.windows.push(window.clone());
        }
        let items = build_displays_menu(&st, &look);
        assert!(matches!(&items[..], [
            CascadeItem::Section(_), CascadeItem::DisplayRow { .. }, CascadeItem::DisplayRow { .. },
            CascadeItem::DisplayRow { .. }, CascadeItem::Submenu { id: create, .. },
            CascadeItem::Row { id: restore, .. },
            CascadeItem::Separator, CascadeItem::Submenu { id: dpi, subtitle: Some(s), .. },
            CascadeItem::Submenu { id: pull, .. },
        ] if create == "vdisp_create" && restore == "vdisp_restore" && dpi == "disp_scale" && pull == "disp_pull"
            && s == &format!("150% · {}", tr("已记住", "Remembered"))));
        let create = submenu(&items, "vdisp_create");
        assert!(matches!(&create[0], CascadeItem::Row { action: CascadeAction::CreateVdisplayPreset { follow: true, .. }, .. }));
        assert!(matches!(create.last(), Some(CascadeItem::Row { action: CascadeAction::Mon(MonAction::OpenCreate), .. })));
        for &(w, h) in VDISP_RES_PRESETS {
            let rates = submenu(create, &format!("vdisp_res_{w}x{h}"));
            assert_eq!(rates.len(), VDISP_HZ_PRESETS.len());
            for (item, &expected_hz) in rates.iter().zip(VDISP_HZ_PRESETS) {
                assert!(matches!(item, CascadeItem::Row { action: CascadeAction::CreateVdisplayPreset { width, height, hz, follow: false }, .. }
                    if (*width, *height, *hz) == (w, h, expected_hz)));
            }
        }
        let scale = submenu(&items, "disp_scale");
        assert!(matches!(scale, [CascadeItem::Row { id, .. }, .., CascadeItem::Separator,
            CascadeItem::Row { checked: true, action: CascadeAction::Mon(MonAction::ToggleRememberMonitorDpi), .. }] if id == "dpi_0"));
        let pull = submenu(&items, "disp_pull");
        assert_eq!(pull.len(), 6);
        let source = viewer_menu::monitor_label(&look.monitor_list, 1);
        for (n, it) in pull.iter().enumerate() {
            let expected = if n == 0 { format!("VS Code · {source}") } else { source.clone() };
            assert!(matches!(it, CascadeItem::Row { action: CascadeAction::Mon(MonAction::PullWindow(hwnd)), subtitle: Some(s), .. }
                if *hwnd == (if n == 0 { 0x2001 } else { 8999 + n as u64 }) && s == &expected));
        }
    }

    #[test]
    fn separate_displays_cannot_be_selected_or_deleted_and_last_display_cannot_pop_out() {
        let look = test_look();
        let ids = ["virt-1".into(), "virt-2".into()].into();
        let items = display_items(&test_state(), &look, false, true, &["virt-2".into()], &[], &ids);
        assert!(matches!(&items[1], CascadeItem::DisplayRow { disabled: false, popout: Some(p), .. } if p.disabled));
        assert!(matches!(&items[2], CascadeItem::DisplayRow { disabled: true, trash: Some(t), popout: Some(p), subtitle: Some(s), .. }
            if t.disabled && p.disabled && s.contains(tr("已在独立窗口打开", "In separate window"))));
        assert!(matches!(&items[3], CascadeItem::DisplayRow { disabled: true, popout: Some(p), subtitle: Some(s), .. }
            if p.disabled && s.contains(tr("正在打开…", "Opening…")) && !s.contains(tr("已在独立窗口打开", "In separate window"))));
    }

    #[test]
    fn display_actions_respect_privacy_capabilities_and_transient_states() {
        let mut st = test_state();
        let mut look = test_look();
        look.privacy_pending = Some(true);
        st.mon_closing.insert("virt-1".into());
        let opening = ["virt-1".into()];
        let failed = ["virt-1".into(), "virt-2".into()];
        let items = display_menu_items(&st, &look, false, true, &opening, &failed);
        assert!(matches!(&items[1], CascadeItem::DisplayRow {
            disabled: true, trash: None, subtitle: Some(s), popout: Some(b), ..
        } if b.disabled && s == &format!("1920×1080 · 60 Hz · 100% · {}", tr("隐私保护中", "Privacy protected"))));
        assert!(matches!(&items[2], CascadeItem::DisplayRow {
            trash: Some(t), popout: Some(p), subtitle: Some(s), ..
        } if t.disabled && p.disabled && s.contains(tr("正在打开…", "Opening…"))
            && s.contains(tr("正在关闭…", "Closing…")) && !s.contains(tr("打开失败", "Failed to open"))));
        assert!(matches!(&items[3], CascadeItem::DisplayRow { trash: None, popout: Some(p), subtitle: Some(s), .. }
            if p.disabled && s.contains(tr("打开失败", "Failed to open"))));

        look.monitor_list.retain(|m| m.is_virtual);
        look.privacy_pending = None;
        look.privacy_screen = true;
        look.privacy_physical = true;
        look.private_switch = true;
        let items = display_menu_items(&st, &look, false, true, &[], &[]);
        assert!(matches!(&items[2], CascadeItem::DisplayRow { disabled: false, popout: Some(p), .. } if !p.disabled));
        look.privacy_pending = Some(false);
        look.private_switch = false;
        let items = display_menu_items(&st, &look, false, true, &[], &[]);
        assert!(matches!(&items[2], CascadeItem::DisplayRow { disabled: true, popout: Some(p), .. } if p.disabled));
    }

    #[test]
    fn display_row_switch_and_popout_keep_the_painted_display() {
        let mut look = test_look();
        let items = display_menu_items(&test_state(), &look, false, true, &[], &[]);
        let CascadeItem::DisplayRow {
            action: CascadeAction::Mon(MonAction::SelectMonitor(index, id)), popout: Some(popout), ..
        } = &items[2] else { panic!("expected a selectable display with a separate popout") };
        assert!(matches!(&popout.action, CascadeAction::Mon(MonAction::Detach(other, ..)) if other == id));
        assert_eq!(look.monitor_list[*index].id, *id);
        look.monitor_list.swap(0, *index);
        assert_eq!(resolve_monitor_row(&look.monitor_list, *index, id), Some(0));
        look.monitor_list[*index].id.clone_from(id);
        assert_eq!(resolve_monitor_row(&look.monitor_list, *index, id), Some(*index));
        look.monitor_list.retain(|m| &m.id != id);
        assert_eq!(resolve_monitor_row(&look.monitor_list, *index, id), None);
    }

    #[test]
    fn display_commands_hide_on_single_or_detached_and_never_offer_protected_trash() {
        let st = test_state();
        let mut look = test_look();
        look.monitor_list[1].protected = true;
        let items = display_menu_items(&st, &look, false, true, &[], &[]);
        assert_eq!(trailing_columns(&items), 1);
        let items = display_menu_items(&st, &look, true, false, &[], &[]);
        assert_eq!(trailing_columns(&items), 0);
        assert!(!items.iter().any(|it| matches!(it, CascadeItem::Submenu { id, .. } if id == "vdisp_create")));
        look.monitor_list.remove(0);
        look.monitor_list.truncate(1);
        look.monitor_list[0].protected = false;
        let items = display_menu_items(&st, &look, false, true, &[], &[]);
        assert_eq!(trailing_columns(&items), 0);
    }

    #[test]
    fn painted_popouts_align_and_trailing_hover_never_selects_the_parent() {
        let mut look = test_look();
        for scale in [100, 125, 150] {
            let px = |v: i32| v * scale / 100;
            let mut st = test_state();
            look.monitor_list[1].protected = false;
            let mut last_popout = None;
            for with_trash in [true, false] {
                look.monitor_list[1].protected = !with_trash;
                let rows = display_menu_items(&st, &look, false, true, &[], &["virt-2".into()]);
                let mut canvas = Canvas::offscreen(px(336), px(600), rgb(PAL_DARK.pop_bg));
                let fonts = PopupFonts::from_canvas(&mut canvas, &px);
                let size = measure_card(&canvas, fonts, &px, &rows);
                st.cascade.local_cards = vec![rect(0, 0, size.width, size.height)];
                st.cascade.cached_items = rows;
                st.cascade.hits_dirty = true;
                paint_cascade_cached(&canvas, &mut st, &px, fonts, &PAL_DARK);
                if !with_trash {
                    assert!(st.cascade.pressed.is_none(), "removed trash hit must not retarget the pop-out at its old index");
                }
                let card = st.cascade.local_cards[0];
                let center = |r: RECT| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
                let find = |id: &str| st.cascade.hits.iter().find(|h| h.id == id).unwrap().rect;
                let row = find("disp_1_virt-1");
                let pop = find("popout_virt-1");
                for id in ["popout_phys-1", "popout_virt-2"] {
                    let other = find(id);
                    assert_eq!((pop.left, pop.right), (other.left, other.right));
                }
                assert_eq!(card.right - pop.right, px(5) + px(4));
                assert_eq!(st.cascade.hit_at(center(find("popout_virt-2"))), None);
                if with_trash {
                    let trash = find("vdisp_close_virt-1");
                    assert!(trash.right < pop.left);
                    let hit = st.cascade.hit_at(center(trash)).unwrap();
                    assert!(matches!(&st.cascade.hits[hit].action, Some(CascadeAction::Mon(MonAction::CloseVirtual(id))) if id == "virt-1"));
                    last_popout = Some(card.right - pop.left);
                } else {
                    assert_eq!(last_popout, Some(card.right - pop.left));
                    assert!(!st.cascade.hits.iter().any(|h| h.id.starts_with("vdisp_close_")));
                }
                handle_cascade_move(&mut st, POINT { x: row.left + px(12), y: center(row).y });
                assert_eq!(st.cascade.pills[0].unwrap().target_alpha, 1.0);
                handle_cascade_move(&mut st, center(pop));
                assert_eq!(st.cascade.pills[0].unwrap().target_alpha, 0.0);
                assert_eq!(st.cascade.hovered_id, Some((0, "popout_virt-1".into())));
                let target = &st.cascade.hits[st.cascade.hit_at(center(pop)).unwrap()].action;
                assert!(matches!(target, Some(CascadeAction::Mon(MonAction::Detach(id, _, false))) if id == "virt-1"));
                if with_trash {
                    st.cascade.pressed = st.cascade.hits.iter().position(|h| h.id == "vdisp_close_virt-1");
                    assert!(st.cascade.pressed.is_some());
                }
            }
        }
    }

    #[test]
    fn picture_and_sound_menus_use_hover_submenus() {
        let pic = build_picture_menu();
        let sub_ids: Vec<&str> = pic
            .iter()
            .filter_map(|it| match it {
                CascadeItem::Submenu { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(sub_ids, vec!["pic_res", "pic_fps", "pic_mbps"]);
    }

    #[test]
    fn cascade_hover_expands_three_levels_and_animates_pill() {
        let mut st = super::super::tests::test_state();
        st.cascade.hits = vec![
            CascadeHit {
                depth: 0,
                id: "more_privacy".into(),
                rect: rect(6, 100, 200, 130),
                is_submenu: true,
                disabled: false,
                suppress_pill: false,
                action: None,
            },
            CascadeHit {
                depth: 1,
                id: "priv_mode".into(),
                rect: rect(212, 180, 400, 210),
                is_submenu: true,
                disabled: false,
                suppress_pill: false,
                action: None,
            },
        ];
        st.cascade.local_cards = vec![rect(0, 0, 206, 260), rect(212, 94, 406, 260)];

        let r0 = handle_cascade_move(&mut st, POINT { x: 50, y: 115 });
        assert!(r0.layout_changed);
        assert!(r0.start_anim);
        assert_eq!(st.cascade.open_path, vec!["more_privacy"]);

        let r1 = handle_cascade_move(&mut st, POINT { x: 250, y: 195 });
        assert!(r1.layout_changed);
        assert_eq!(st.cascade.open_path, vec!["more_privacy", "priv_mode"]);

        let (moved, _) = step_cascade_anim(&mut st);
        assert!(moved);
    }
}
