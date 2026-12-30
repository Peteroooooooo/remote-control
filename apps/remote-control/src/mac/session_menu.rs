//! Platform-independent rows for the macOS session menus. No command is sent while building a menu.
use crate::{
    i18n::tr,
    proto::{AudioCfg, MonitorDesc, Streaming, VDISP_KIND_PERSISTENT, VdisplaySpec, WindowDesc, dpi_steps_for},
    quality::{self, Choice, Res},
    viewer_menu::{self, HostOs, VdispSectionAction, VdispState},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Res(Res),
    Fps(u8),
    Rate(u16),
    Sharp(bool),
    Relay(bool),
    RelayTcp(bool),
    Sound(bool),
    Lossless(bool),
    Channels(u8),
    Display(usize, String),
    PopOut(String, String),
    Dpi(String, u16),
    RememberDpi,
    RememberVdisplays,
    DismissVdisplayError,
    DismissPrivacyError,
    TogglePassthrough,
    Move(u64, String, u64),
    Create(VdisplaySpec, bool),
    CustomVdisplay,
    Close(String),
    /// The remote virtual displays as the whole desktop, or next to the physical ones.
    VirtualMain(bool),
    /// Install (or retry) the virtual display driver on a Windows host.
    InstallDriver,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SliderKind {
    Viewer,
    Host,
}

#[derive(Debug)]
pub(super) enum Row {
    Option {
        title: String,
        subtitle: Option<String>,
        icon: Option<&'static str>,
        action: Action,
        checked: bool,
        enabled: bool,
    },
    Slider {
        title: String,
        kind: SliderKind,
        value: u8,
        enabled: bool,
        muted: bool,
    },
    Group {
        title: String,
        subtitle: Option<String>,
        icon: Option<&'static str>,
        children: Vec<Row>,
    },
    Section(String),
    Separator,
    Note(String),
    Pull,
}

fn opt(title: impl Into<String>, action: Action, checked: bool, enabled: bool) -> Row {
    Row::Option { title: title.into(), subtitle: None, icon: None, action, checked, enabled }
}

fn opt_rich(
    title: impl Into<String>,
    subtitle: Option<String>,
    icon: Option<&'static str>,
    action: Action,
    checked: bool,
    enabled: bool,
) -> Row {
    Row::Option { title: title.into(), subtitle, icon, action, checked, enabled }
}

fn group(title: impl Into<String>, choices: impl IntoIterator<Item = Row>) -> Row {
    Row::Group { title: title.into(), subtitle: None, icon: None, children: choices.into_iter().collect() }
}

fn group_rich(
    title: impl Into<String>,
    subtitle: Option<String>,
    icon: Option<&'static str>,
    choices: impl IntoIterator<Item = Row>,
) -> Row {
    Row::Group { title: title.into(), subtitle, icon, children: choices.into_iter().collect() }
}

fn auto(v: u16, unit: &str) -> String {
    if v == 0 {
        tr("自动", "Auto").into()
    } else {
        format!("{v} {unit}")
    }
}

pub(super) fn picture(c: Choice, sharp: bool, route: bool, live: Option<((u32, u32), Streaming)>) -> Vec<Row> {
    use Action::*;
    let mut rows = vec![
        group_rich(
            tr("分辨率", "Resolution"),
            None,
            Some("aspectratio"),
            quality::RESOLUTIONS.map(|r| opt(r.label(), Res(r), c.res == r, true)),
        ),
        group_rich(
            tr("帧率", "Frame Rate"),
            None,
            Some("gauge.with.needle"),
            quality::FRAME_RATES.map(|v| opt(auto(v.into(), "fps"), Fps(v), c.fps == v, true)),
        ),
        group_rich(
            tr("码率上限", "Max Bitrate"),
            None,
            Some("waveform.path.ecg"),
            quality::BITRATES.map(|v| opt(auto(v, "Mbps"), Rate(v), c.mbps == v, true)),
        ),
    ];
    if sharp || route {
        rows.push(Row::Separator);
    }
    if sharp {
        rows.push(opt_rich(
            tr("文字清晰 (4:4:4)", "Sharp Text (4:4:4)"),
            None,
            Some("textformat"),
            Sharp(!c.sharp),
            c.sharp,
            true,
        ));
    }
    if route {
        rows.push(group_rich(
            tr("中转线路", "Route"),
            Some(c.route_label().into()),
            Some("arrow.triangle.branch"),
            [
                opt(tr("只走中转", "Relay Only"), Relay(!c.relay_only), c.relay_only, true),
                Row::Separator,
                Row::Section(tr("中转模式", "Relay Mode").into()),
                opt(tr("智能", "Auto"), RelayTcp(false), !c.relay_tcp, true),
                opt(tr("强制 TCP", "Force TCP"), RelayTcp(true), c.relay_tcp, true),
            ],
        ));
    }
    rows.push(Row::Separator);
    rows.push(Row::Note(viewer_menu::picture_footer(live)));
    rows
}

pub(super) fn sound(
    c: AudioCfg,
    vol: u8,
    host_vol: u8,
    host_muted: bool,
    interactive: bool,
    rate_hz: u32,
) -> Vec<Row> {
    let quality_sub = if c.lossless { tr("无损", "Lossless") } else { tr("标准", "Standard") };
    let ch_sub = if c.channels == 1 { tr("单声道", "Mono") } else { tr("立体声", "Stereo") };
    vec![
        opt_rich(
            tr("声音传回本机", "Play Remote Audio"),
            None,
            Some(if c.enabled { "speaker.wave.2" } else { "speaker.slash" }),
            Action::Sound(!c.enabled),
            c.enabled,
            true,
        ),
        Row::Separator,
        group_rich(
            tr("音质", "Audio Quality"),
            Some(quality_sub.into()),
            Some("hifispeaker"),
            [
                opt(tr("标准", "Standard"), Action::Lossless(false), !c.lossless, true),
                opt(tr("无损", "Lossless"), Action::Lossless(true), c.lossless, true),
            ],
        ),
        group_rich(
            tr("声道", "Channels"),
            Some(ch_sub.into()),
            Some("waveform"),
            [
                opt(tr("立体声", "Stereo"), Action::Channels(2), c.channels == 2, true),
                opt(tr("单声道", "Mono"), Action::Channels(1), c.channels == 1, true),
            ],
        ),
        Row::Separator,
        Row::Slider {
            title: tr("传回音量", "Playback Volume").into(),
            kind: SliderKind::Viewer,
            value: vol,
            enabled: true,
            muted: !c.enabled || vol == 0,
        },
        Row::Slider {
            title: tr("对方扬声器", "Host Speakers").into(),
            kind: SliderKind::Host,
            value: host_vol,
            enabled: interactive,
            muted: host_muted || host_vol == 0,
        },
        Row::Separator,
        Row::Note(viewer_menu::sound_footer(c, rate_hz, host_muted)),
    ]
}

pub(super) struct DisplayState<'a> {
    pub host: HostOs,
    pub input: bool,
    pub current: usize,
    pub list: &'a [MonitorDesc],
    pub scale: u16,
    pub remember: bool,
    pub vdisp_mem_supported: bool,
    pub remember_vdisplays: bool,
    pub remembered_vdisplay_count: usize,
    pub privacy: bool,
    pub privacy_physical: bool,
    pub can_switch: bool,
    pub closing: &'a std::collections::HashSet<String>,
    pub driver: u8,
    pub follow: VdisplaySpec,
    pub detached: bool,
    pub detached_ids: &'a std::collections::HashSet<String>,
    pub can_popout: bool,
    pub opening: &'a [String],
    pub failed: &'a [String],
}

pub(super) fn displays(s: &DisplayState<'_>) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut closes = Vec::new();
    if !s.list.is_empty() {
        rows.push(Row::Section(tr("显示器", "Displays").into()));
    }
    let bar = viewer_menu::monitor_bar_state(s.list, s.current, s.detached, |_, active| !active && !s.can_switch);
    for (idx, (m, chip)) in s.list.iter().zip(bar.chips).enumerate() {
        let name = chip.label;
        let icon = if m.is_virtual { "rectangle.dashed" } else { "display" };
        let scale = if m.dpi_percent == 0 { String::new() } else { format!(" · {}%", m.dpi_percent) };
        let separate = !s.detached && viewer_menu::is_display_detached(s.detached_ids, m);
        let mut spec = format!("{}×{} · {} Hz{scale}", m.width, m.height, m.hz);
        if separate {
            spec.push_str(if s.opening.contains(&m.id) { tr(" · 正在打开…", " · Opening…") }
                else { tr(" · 已在独立窗口打开", " · In separate window") });
        }
        rows.push(opt_rich(
            name.clone(),
            Some(spec),
            Some(icon),
            Action::Display(idx, chip.display_id),
            chip.active,
            !separate && !chip.locked_by_privacy && !chip.active,
        ));
        if m.is_virtual && m.kind != VDISP_KIND_PERSISTENT && !m.id.is_empty() {
            let pending = s.closing.contains(&m.id);
            let title = if pending { format!("{name} · {}", tr("正在关闭…", "Closing…")) } else { name };
            closes.push(opt(
                title,
                Action::Close(m.id.clone()),
                false,
                s.input && !pending && (!s.privacy || (s.can_switch && idx != s.current)),
            ));
        }
    }
    if s.list.is_empty() {
        rows.push(Row::Note(tr("暂无显示器", "No Displays Available").into()));
    }

    let mut view_rows = Vec::new();
    if !s.detached && s.can_popout && viewer_menu::remaining_display_count(s.list, s.detached_ids) > 1 {
        let mut popouts = Vec::new();
        for (idx, m) in s.list.iter().enumerate() {
            let is_opening = s.opening.contains(&m.id);
            if m.id.is_empty() || (!is_opening && viewer_menu::is_display_detached(s.detached_ids, m)) {
                continue;
            }
            if s.host != HostOs::Mac && s.privacy_physical && !crate::view::private_target(m, idx == s.current) {
                continue;
            }
            let label = viewer_menu::monitor_label(s.list, idx);
            let is_failed = s.failed.iter().any(|id| id == &m.id);
            let sub = if is_opening {
                tr("正在打开…", "Opening…").into()
            } else if is_failed {
                tr("打开失败", "Failed to open").into()
            } else {
                format!("{}×{}", m.width, m.height)
            };
            popouts.push(opt_rich(
                label.clone(),
                Some(sub),
                Some(if m.is_virtual { "rectangle.dashed" } else { "display" }),
                Action::PopOut(m.id.clone(), label),
                false,
                !is_opening && (s.can_switch || idx != s.current),
            ));
        }
        if !popouts.is_empty() {
            view_rows.push(group_rich(tr("独立窗口打开", "Pop Out Display"), None, Some("macwindow.on.rectangle"), popouts));
        }
    }
    if let Some(m) = s.list.get(s.current).filter(|m| !m.id.is_empty()) {
        let steps = dpi_steps_for(m);
        if !steps.is_empty() || s.scale != 0 {
            let mut options = vec![opt(tr("还原", "Restore"), Action::Dpi(m.id.clone(), 0), s.scale == 0, s.input)];
            options.extend(steps.iter().copied().map(|d| opt(format!("{d}%"), Action::Dpi(m.id.clone(), d), d == s.scale, s.input)));
            let scale_sub = if s.scale > 0 { Some(format!("{}%", s.scale)) } else { None };
            view_rows.push(group_rich(tr("显示器缩放", "Display Scale"), scale_sub, Some("viewfinder"), options));
            if !steps.is_empty() {
                view_rows.push(opt_rich(tr("记住缩放", "Remember Scale"), None, Some("pin"), Action::RememberDpi, s.remember, s.input));
            }
        }
    }
    if !view_rows.is_empty() {
        rows.push(Row::Separator);
        rows.extend(view_rows);
    }

    if s.input {
        let (action, restore) = viewer_menu::vdisp_section_policy(VdispState {
            host: s.host,
            detached: s.detached,
            input: s.input,
            driver: s.driver,
            displays: s.list,
            memory_supported: s.vdisp_mem_supported,
            remember: s.remember_vdisplays,
            saved_count: s.remembered_vdisplay_count,
        });
        let mut vdisp_rows = Vec::new();
        match action {
            VdispSectionAction::Create { at_limit: true, .. } => {
                vdisp_rows.push(Row::Note(tr("新建虚拟显示器：已达到数量上限", "Create Virtual Display: limit reached").into()));
            }
            VdispSectionAction::Create { at_limit: false, enabled: true } => {
                let f = s.follow;
                let mut choices = vec![opt_rich(
                    tr("跟随本机屏幕", "Match This Display"),
                    Some(format!("{}×{} · {} Hz", f.width, f.height, f.hz)),
                    Some("laptopcomputer"),
                    Action::Create(f, true),
                    false,
                    true,
                )];
                choices.push(Row::Separator);
                for &(w, h) in viewer_menu::VDISP_RES_PRESETS {
                    let mut hz = viewer_menu::VDISP_HZ_PRESETS.to_vec();
                    if !hz.contains(&f.hz) && (60..=240).contains(&f.hz) {
                        hz.push(f.hz);
                        hz.sort_unstable();
                    }
                    choices.push(group(
                        format!("{w}×{h}"),
                        hz.into_iter().map(|hz| {
                            opt(
                                format!("{hz} Hz"),
                                Action::Create(VdisplaySpec { width: w, height: h, hz, dpi_percent: f.dpi_percent }, false),
                                false,
                                true,
                            )
                        }),
                    ));
                }
                choices.push(Row::Separator);
                choices.push(opt(tr("自定义…", "Custom…"), Action::CustomVdisplay, false, true));
                vdisp_rows.push(group_rich(tr("新建虚拟显示器", "Create Virtual Display"), None, Some("plus.rectangle"), choices));
            }
            VdispSectionAction::Installing => {
                vdisp_rows.push(Row::Note(tr("对方正在安装虚拟屏驱动…", "Installing the virtual display driver…").into()));
            }
            VdispSectionAction::InstallDriver { retry, enabled: true } => {
                vdisp_rows.push(Row::Note(if retry {
                    tr("虚拟屏驱动安装失败", "Virtual display driver install failed")
                } else {
                    tr("对方未安装虚拟屏驱动", "Virtual display driver not installed")
                }.into()));
                let title = if retry {
                    tr("重试安装", "Retry Install")
                } else {
                    tr("安装虚拟屏驱动", "Install Virtual Display Driver")
                };
                vdisp_rows.push(opt_rich(title, None, Some("arrow.down.circle"), Action::InstallDriver, false, true));
            }
            VdispSectionAction::Unavailable(msg) => {
                vdisp_rows.push(Row::Note(msg.into()));
            }
            VdispSectionAction::Create { .. } | VdispSectionAction::InstallDriver { .. } | VdispSectionAction::Hidden => {}
        }
        for c in viewer_menu::vdisp_role_choices(s.list, s.input, s.detached) {
            vdisp_rows.push(opt_rich(
                c.label,
                Some(c.subtitle.into()),
                Some(if c.main { "display.and.arrow.down" } else { "rectangle.on.rectangle" }),
                Action::VirtualMain(c.main),
                c.checked,
                !c.checked,
            ));
        }
        if restore.visible {
            vdisp_rows.push(opt_rich(
                tr("恢复虚拟屏", "Restore Virtual Displays"),
                restore.subtitle,
                Some("clock.arrow.circlepath"),
                Action::RememberVdisplays,
                restore.checked,
                !restore.disabled,
            ));
        }
        if !closes.is_empty() {
            vdisp_rows.push(group_rich(tr("关闭虚拟显示器", "Close Virtual Display"), None, Some("xmark.rectangle"), closes));
        }
        if !vdisp_rows.is_empty() {
            rows.push(Row::Separator);
            rows.push(Row::Section(tr("虚拟显示器", "Virtual Displays").into()));
            rows.extend(vdisp_rows);
        }
    }
    if s.input && s.list.len() > 1 {
        rows.push(Row::Separator);
        rows.push(Row::Pull);
    }
    rows
}

pub(super) fn pull(current: usize, displays: &[MonitorDesc], list: &[WindowDesc], revision: u64) -> Vec<Row> {
    let Some(to) = displays.get(current).filter(|m| !m.id.is_empty()) else {
        return vec![];
    };
    list.iter()
        .filter(|w| {
            w.hwnd != 0
                && usize::from(w.monitor) != current
                && usize::from(w.monitor) < displays.len()
                && (!w.title.trim().is_empty() || !w.app_name.trim().is_empty())
        })
        .take(6)
        .map(|w| {
            let app = w.app_name.trim();
            let title = w.title.trim();
            let body = if !app.is_empty() && !title.is_empty() && app != title {
                format!("{app} — {title}")
            } else if !app.is_empty() {
                app.to_owned()
            } else {
                title.to_owned()
            };
            let src = viewer_menu::monitor_label(displays, usize::from(w.monitor));
            let label = if src.is_empty() { body } else { format!("{body} ({src})") };
            opt(label, Action::Move(w.hwnd, to.id.clone(), revision), false, true)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{VDRIVER_FAILED, VDRIVER_INSTALLED, VDRIVER_INSTALLING, VDRIVER_NOT_INSTALLED};

    fn has(rows: &[Row], f: &impl Fn(&Action, bool, bool) -> bool) -> bool {
        rows.iter().any(|r| match r {
            Row::Option { action, checked, enabled, .. } => f(action, *checked, *enabled),
            Row::Group { children, .. } => has(children, f),
            _ => false,
        })
    }

    #[test]
    fn picture_tracks_choice_and_capabilities() {
        let c = Choice { fps: 120, mbps: 2, ..Default::default() };
        let items = picture(c, false, false, None);
        assert!(has(&items, &|a, on, _| *a == Action::Fps(120) && on));
        assert!(has(&items, &|a, on, enabled| *a == Action::Rate(2) && on && enabled));
        assert!(!has(&items, &|a, _, _| matches!(a, Action::Sharp(_) | Action::Relay(_) | Action::RelayTcp(_))));
        let yes = picture(c, true, true, None);
        assert!(has(&yes, &|a, _, _| matches!(a, Action::Sharp(true))));
        assert!(has(&yes, &|a, _, _| matches!(a, Action::Relay(true))));
        for (relay_only, relay_tcp) in [(false, false), (true, false), (false, true), (true, true)] {
            let rows = picture(Choice { relay_only, relay_tcp, ..c }, false, true, None);
            assert!(has(&rows, &|a, on, enabled| *a == Action::Relay(!relay_only) && on == relay_only && enabled));
            for tcp in [true, false] {
                assert!(has(&rows, &|a, on, enabled| *a == Action::RelayTcp(tcp) && on == (tcp == relay_tcp) && enabled));
            }
        }
        let live = Some(((1920, 1080), Streaming { fps: 60, max_kbps: 20_000, yuv444: true, can444: true, ..Default::default() }));
        let live_rows = picture(Choice { sharp: false, ..c }, true, false, live);
        assert!(has(&live_rows, &|a, on, _| matches!(a, Action::Sharp(true)) && !on));
        assert!(live_rows.iter().any(|r| matches!(r, Row::Note(s) if *s == viewer_menu::picture_footer(live))));
    }

    #[test]
    fn display_host_range_and_read_only_gates() {
        let list = [MonitorDesc {
            id: "screen".into(),
            is_virtual: true,
            dpi_percent: 150,
            dpi_min_percent: 125,
            dpi_max_percent: 150,
            ..Default::default()
        }];
        let mut s = DisplayState {
            host: HostOs::Windows,
            input: true,
            current: 0,
            list: &list,
            scale: 150,
            remember: true,
            vdisp_mem_supported: true,
            remember_vdisplays: false,
            remembered_vdisplay_count: 0,
            privacy: true,
            privacy_physical: true,
            can_switch: false,
            closing: &Default::default(),
            driver: VDRIVER_INSTALLED,
            follow: Default::default(),
            detached: false,
            detached_ids: &Default::default(),
            can_popout: false,
            opening: &[],
            failed: &[],
        };
        let rows = displays(&s);
        assert!(has(&rows, &|a, on, _| matches!(a, Action::Dpi(_, 150)) && on));
        assert!(!has(&rows, &|a, _, _| matches!(a, Action::Dpi(_, 100))));
        assert!(has(&rows, &|a, _, enabled| matches!(a, Action::Close(_)) && !enabled));
        let mac_virt = [MonitorDesc {
            id: "mac-vd".into(),
            is_virtual: true,
            dpi_percent: 100,
            dpi_min_percent: 100,
            dpi_max_percent: 200,
            dpi_two_step: true,
            ..Default::default()
        }];
        s.host = HostOs::Mac;
        s.list = &mac_virt;
        let mac_rows = displays(&s);
        assert!(has(&mac_rows, &|a, _, enabled| matches!(a, Action::Dpi(_, 100)) && enabled));
        assert!(has(&mac_rows, &|a, _, enabled| matches!(a, Action::Dpi(_, 200)) && enabled));
        assert!(!has(&mac_rows, &|a, _, _| matches!(a, Action::Dpi(_, 125 | 150 | 175))));
        assert!(has(&mac_rows, &|a, _, enabled| matches!(a, Action::Create(..)) && enabled));
        assert!(has(&mac_rows, &|a, _, _| matches!(a, Action::Close(_))));
        s.host = HostOs::Windows;
        s.list = &list;
        s.input = false;
        assert!(!has(&displays(&s), &|a, _, enabled| matches!(a, Action::Create(..) | Action::Dpi(..)) && enabled));
    }

    #[test]
    fn mirror_restores_only_and_keeps_pending_close_disabled() {
        let mut monitor = MonitorDesc { id: "mirror".into(), is_virtual: true, ..Default::default() };
        monitor.dpi_min_percent = 0;
        let state = DisplayState {
            host: HostOs::Windows, input: true, current: 0, list: std::slice::from_ref(&monitor),
            scale: 150, remember: true, vdisp_mem_supported: false, remember_vdisplays: false, remembered_vdisplay_count: 0,
            privacy: false, privacy_physical: false, can_switch: true,
            closing: &["mirror".to_string()].into_iter().collect(), driver: VDRIVER_INSTALLED, follow: Default::default(),
            detached: false, detached_ids: &Default::default(), can_popout: false, opening: &[], failed: &[],
        };
        let rows = displays(&state);
        assert!(has(&rows, &|a, _, en| matches!(a, Action::Dpi(_, 0)) && en));
        assert!(!has(&rows, &|a, _, _| matches!(a, Action::Dpi(_, n) if *n != 0)));
        assert!(has(&rows, &|a, _, en| matches!(a, Action::Close(_)) && !en));
    }

    #[test]
    fn full_virtual_display_list_has_no_create_action() {
        let list: Vec<_> = (0..viewer_menu::HOST_VDISPLAY_LIMIT)
            .map(|n| MonitorDesc { id: n.to_string(), is_virtual: true, ..Default::default() })
            .collect();
        let state = DisplayState {
            host: HostOs::Windows, input: true, current: 0, list: &list, scale: 0, remember: false,
            vdisp_mem_supported: false, remember_vdisplays: false, remembered_vdisplay_count: 0,
            privacy: true, privacy_physical: true, can_switch: false, closing: &Default::default(),
            driver: VDRIVER_INSTALLED, follow: Default::default(),
            detached: false, detached_ids: &Default::default(), can_popout: false, opening: &[], failed: &[],
        };
        let rows = displays(&state);
        assert!(!has(&rows, &|a, _, en| matches!(a, Action::Create(..)) && en));
        assert!(!has(&rows, &|a, _, en| matches!(a, Action::Display(i, _) if *i != 0) && en));
    }

    #[test]
    fn virtual_display_role_shows_the_state_and_offers_the_other_one() {
        let mut m = MonitorDesc { id: "vd".into(), is_virtual: true, can_physical_off: true, ..Default::default() };
        let rows = |m: &MonitorDesc| displays(&DisplayState {
            host: HostOs::Mac, input: true, current: 0, list: std::slice::from_ref(m), scale: 0, remember: false,
            vdisp_mem_supported: true, remember_vdisplays: false, remembered_vdisplay_count: 0,
            privacy: false, privacy_physical: false, can_switch: true, closing: &Default::default(),
            driver: VDRIVER_INSTALLED, follow: Default::default(),
            detached: false, detached_ids: &Default::default(), can_popout: false, opening: &[], failed: &[],
        });
        for main in [false, true] {
            m.physical_off = main;
            assert!(has(&rows(&m), &|a, on, enabled| *a == Action::VirtualMain(main) && on && !enabled));
            assert!(has(&rows(&m), &|a, on, enabled| *a == Action::VirtualMain(!main) && !on && enabled));
        }
        m.can_physical_off = false;
        assert!(!has(&rows(&m), &|a, _, _| matches!(a, Action::VirtualMain(_))));
    }

    #[test]
    fn a_missing_driver_can_be_installed_from_here_unless_it_is_installing() {
        let mut state = DisplayState {
            host: HostOs::Windows,
            input: true,
            current: 0,
            list: &[],
            scale: 0,
            remember: false,
            vdisp_mem_supported: false,
            remember_vdisplays: false,
            remembered_vdisplay_count: 0,
            privacy: false,
            privacy_physical: false,
            can_switch: true,
            closing: &Default::default(),
            driver: VDRIVER_NOT_INSTALLED,
            follow: Default::default(),
            detached: false,
            detached_ids: &Default::default(),
            can_popout: false,
            opening: &[],
            failed: &[],
        };
        for (driver, install) in
            [(VDRIVER_NOT_INSTALLED, true), (VDRIVER_INSTALLING, false), (VDRIVER_FAILED, true)]
        {
            state.driver = driver;
            let rows = displays(&state);
            assert!(rows.iter().any(|row| matches!(row, Row::Note(_))));
            assert_eq!(has(&rows, &|a, _, enabled| *a == Action::InstallDriver && enabled), install);
            assert!(!has(&rows, &|a, _, enabled| *a != Action::InstallDriver && enabled));
        }
        // Not for a Mac or Linux host, nor when only watching.
        state.driver = VDRIVER_NOT_INSTALLED;
        state.host = HostOs::Mac;
        assert!(!has(&displays(&state), &|a, _, _| *a == Action::InstallDriver));
        state.host = HostOs::Linux;
        assert!(!has(&displays(&state), &|a, _, _| *a == Action::InstallDriver));
        state.host = HostOs::Windows;
        state.input = false;
        assert!(!has(&displays(&state), &|a, _, _| *a == Action::InstallDriver));
    }

    #[test]
    fn playback_does_not_require_host_input() {
        let rows = sound(Default::default(), 50, 75, false, false, 48_000);
        assert!(rows.iter().any(|r| matches!(
            r,
            Row::Slider { kind: SliderKind::Viewer, value: 50, enabled: true, muted: false, .. }
        )));
        assert!(rows.iter().any(|r| matches!(
            r,
            Row::Slider { kind: SliderKind::Host, value: 75, enabled: false, muted: false, .. }
        )));
    }

    #[test]
    fn popout_submenu_tracks_opening_failed_detached_and_privacy_filter() {
        let list = [
            MonitorDesc { id: "p1".into(), primary: true, width: 1920, height: 1080, ..Default::default() },
            MonitorDesc { id: "v1".into(), is_virtual: true, slot: 1, width: 2560, height: 1440, ..Default::default() },
        ];
        let opening = vec!["p1".to_string()];
        let failed = vec!["v1".to_string()];
        let mut s = DisplayState {
            host: HostOs::Windows,
            input: true,
            current: 0,
            list: &list,
            scale: 0,
            remember: false,
            vdisp_mem_supported: true,
            remember_vdisplays: false,
            remembered_vdisplay_count: 0,
            privacy: false,
            privacy_physical: false,
            can_switch: true,
            closing: &Default::default(),
            driver: VDRIVER_INSTALLED,
            follow: Default::default(),
            detached: false,
            detached_ids: &Default::default(),
            can_popout: true,
            opening: &opening,
            failed: &failed,
        };
        let rows = displays(&s);
        assert!(has(&rows, &|a, _, en| matches!(a, Action::PopOut(id, _) if id == "p1") && !en));
        assert!(has(&rows, &|a, _, en| matches!(a, Action::PopOut(id, _) if id == "v1") && en));
        assert!(has(&rows, &|a, _, en| *a == Action::CustomVdisplay && en));

        // Windows black-overlay privacy keeps physical displays popout-eligible.
        s.privacy = true;
        let overlay_rows = displays(&s);
        assert!(has(&overlay_rows, &|a, _, _| matches!(a, Action::PopOut(id, _) if id == "p1")));
        assert!(has(&overlay_rows, &|a, _, _| matches!(a, Action::PopOut(id, _) if id == "v1")));

        // Windows physical screen-off privacy filters to non-current virtual displays only.
        s.privacy_physical = true;
        let priv_rows = displays(&s);
        assert!(!has(&priv_rows, &|a, _, _| matches!(a, Action::PopOut(id, _) if id == "p1")));
        assert!(has(&priv_rows, &|a, _, _| matches!(a, Action::PopOut(id, _) if id == "v1")));

        // Detached windows hide Pop Out Display.
        s.privacy = false;
        s.privacy_physical = false;
        s.detached = true;
        assert!(!has(&displays(&s), &|a, _, _| matches!(a, Action::PopOut(..))));
    }

    #[test]
    fn detached_rows_stay_listed_but_cannot_switch_or_pop_out_twice() {
        let list = ["A", "B", "C", "D"].map(|id| MonitorDesc { id: id.into(), ..Default::default() });
        let taken = ["B".to_string(), "C".to_string()].into_iter().collect();
        let opening = ["C".to_string()];
        let mut s = DisplayState {
            host: HostOs::Mac, input: true, current: 0, list: &list, scale: 0, remember: false,
            vdisp_mem_supported: false, remember_vdisplays: false, remembered_vdisplay_count: 0,
            privacy: false, privacy_physical: false, can_switch: true, closing: &Default::default(),
            driver: VDRIVER_INSTALLED, follow: Default::default(), detached: false, detached_ids: &taken,
            can_popout: true, opening: &opening, failed: &[],
        };
        let rows = displays(&s);
        assert!(rows.iter().any(|r| matches!(r, Row::Option {
            action: Action::Display(1, id), subtitle: Some(sub), enabled: false, ..
        } if id == "B" && sub.ends_with(tr("已在独立窗口打开", "In separate window")))));
        assert!(!has(&rows, &|a, _, _| matches!(a, Action::PopOut(id, _) if id == "B")));
        assert!(has(&rows, &|a, _, en| matches!(a, Action::PopOut(id, _) if id == "C") && !en));
        assert!(has(&rows, &|a, _, en| matches!(a, Action::Display(3, id) if id == "D") && en));
        assert!(has(&rows, &|a, _, en| matches!(a, Action::PopOut(id, _) if id == "D") && en));
        s.can_switch = false; // A cannot be handed off if the parent is not allowed to leave it.
        let locked = displays(&s);
        assert!(has(&locked, &|a, _, en| matches!(a, Action::PopOut(id, _) if id == "A") && !en));
        assert!(has(&locked, &|a, _, en| matches!(a, Action::PopOut(id, _) if id == "D") && en));
        s.list = &list[..3]; // A is the only screen left in the parent.
        assert!(!has(&displays(&s), &|a, _, _| matches!(a, Action::PopOut(..))));
    }

    #[test]
    fn window_menu_filters_its_own_screen_and_empty_titles() {
        let ds = [MonitorDesc { id: "here".into(), ..Default::default() }, MonitorDesc::default()];
        let w = |id, mon, t: &str| WindowDesc { hwnd: id, monitor: mon, title: t.into(), ..Default::default() };
        let rows = pull(0, &ds, &[w(3, 0, "same"), w(4, 1, ""), w(5, 3, "gone"), w(6, 1, "other")], 42);
        assert_eq!(rows.len(), 1);
        assert!(has(&rows, &|a, _, en| matches!(a, Action::Move(6, to, 42) if to == "here") && en));
    }
}
