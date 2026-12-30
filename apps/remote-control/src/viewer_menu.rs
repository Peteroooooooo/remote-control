//! Desktop viewer menu presentation only. No commands, settings writes or host authorization.
use std::collections::HashSet;
use crate::i18n::tr;
use crate::proto::{AudioCfg, MonitorDesc, Msg, Streaming, VDISP_KIND_AUTO, VDISP_KIND_PERSISTENT,
    VDRIVER_FAILED, VDRIVER_INSTALLED, VDRIVER_INSTALLING, VDRIVER_NOT_INSTALLED, VdisplaySpec};

pub(crate) const HOST_VDISPLAY_LIMIT: usize = crate::vdisplay::MAX_VIRTUAL_DISPLAYS;
pub(crate) const VDISP_RES_PRESETS: &[(u16, u16)] = &[
    (1280, 720), (1920, 1080), (2560, 1440), (2560, 1600), (3840, 2160),
];
pub(crate) const VDISP_HZ_PRESETS: &[u16] = &[60, 120, 144, 165, 240];

pub(crate) fn parse_display_draft(
    follow: bool, width: &str, height: &str, hz: &str,
) -> Result<Option<(u16, u16, u16)>, &'static str> {
    if follow {
        return Ok(None);
    }
    let size = width.trim().parse().ok().zip(height.trim().parse().ok());
    let Some((w, h)) = size.filter(|&(w, h)| crate::vdisplay_spec::valid_resolution(w, h)) else {
        return Err(tr(
            "分辨率范围：1280×720 到 3840×2160（横竖都可以）",
            "Resolution: 1280×720 to 3840×2160 (landscape or portrait)",
        ));
    };
    let range = crate::vdisplay::MIN_HZ..=crate::vdisplay::MAX_HZ;
    let Some(hz) = hz.trim().parse().ok().filter(|v| range.contains(v)) else {
        return Err(tr("刷新率范围：60 到 240 Hz", "Refresh rate: 60 to 240 Hz"));
    };
    Ok(Some((w, h, hz)))
}

pub(crate) fn fmt_mbps(kbps: u32) -> String {
    if kbps.is_multiple_of(1000) { format!("{} Mbps", kbps / 1000) }
    else { format!("{:.1} Mbps", f64::from(kbps) / 1000.0) }
}

pub(crate) fn monitor_label(displays: &[MonitorDesc], index: usize) -> String {
    display_label(displays, index, false)
}

pub(crate) fn display_number(displays: &[MonitorDesc], index: usize) -> usize {
    let Some(m) = displays.get(index) else { return 0 };
    if m.is_virtual && m.slot > 0 {
        usize::from(m.slot)
    } else {
        displays[..=index].iter().filter(|d| d.is_virtual == m.is_virtual).count()
    }
}

fn display_label(displays: &[MonitorDesc], index: usize, compact: bool) -> String {
    let Some(m) = displays.get(index) else { return String::new() };
    let n = display_number(displays, index);
    if !m.is_virtual {
        if compact && m.primary { return tr("主屏", "Primary").into(); }
        let name = if m.primary { tr("主屏", "Primary Display") } else { tr("屏幕", "Display") };
        return format!("{name} {n}");
    }
    if compact { return format!("{} {n}", tr("虚拟屏", "Virtual")); }
    let kind = if m.kind == VDISP_KIND_PERSISTENT { tr("常驻", "Pinned") }
        else if m.kind == VDISP_KIND_AUTO || m.protected { tr("兜底", "Fallback") }
        else { tr("临时", "Temp") };
    format!("{} {n} · {kind}", tr("虚拟屏", "Virtual Display"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MonitorChip {
    pub(crate) index: usize,
    pub(crate) display_id: String,
    pub(crate) label: String,
    pub(crate) short_number: String,
    pub(crate) is_virtual: bool,
    pub(crate) active: bool,
    pub(crate) locked_by_privacy: bool,
}

pub(crate) struct MonitorBarState {
    pub(crate) visible: bool,
    pub(crate) chips: Vec<MonitorChip>,
}

pub(crate) enum MonitorBarAction<'a> { Select(&'a str), Prev, Next }

/// An unchanged row also handles older hosts with empty or repeated IDs.
/// A moved display must still be identifiable in the live roster.
pub(crate) fn resolve_monitor_row(list: &[MonitorDesc], old_index: usize, id: &str) -> Option<usize> {
    if list.get(old_index).is_some_and(|m| m.id == id) {
        return Some(old_index);
    }
    resolve_monitor_bar_action(&MonitorBarAction::Select(id), list, old_index)
}

/// Use the owning session's existing per-display switch policy for the lock indicator.
pub(crate) fn monitor_bar_state(
    displays: &[MonitorDesc], current_index: usize, is_detached_window: bool,
    privacy_locks_switch: impl Fn(&MonitorDesc, bool) -> bool,
) -> MonitorBarState {
    let chips = monitor_chips(displays, current_index, false, privacy_locks_switch);
    MonitorBarState { visible: displays.len() > 1 && !is_detached_window, chips }
}

pub(crate) fn is_display_detached(detached_ids: &HashSet<String>, display: &MonitorDesc) -> bool {
    !display.id.is_empty() && detached_ids.contains(&display.id)
}

pub(crate) fn remaining_display_count(displays: &[MonitorDesc], detached_ids: &HashSet<String>) -> usize {
    displays.iter().filter(|m| !is_display_detached(detached_ids, m)).count()
}

pub(crate) fn monitor_tab_labels(
    displays: &[MonitorDesc], current: usize, detached: bool, detached_ids: &HashSet<String>,
    locked: impl Fn(&MonitorDesc, bool) -> bool,
) -> Vec<MonitorChip> {
    if detached || displays.len() <= 1 { return Vec::new(); }
    let mut chips = monitor_chips(displays, current, true, locked);
    chips.retain(|chip| !is_display_detached(detached_ids, &displays[chip.index]));
    chips
}

pub(crate) fn fallback_display_after_detach(
    displays: &[MonitorDesc], current_index: usize, detaching_id: &str, detached_ids: &HashSet<String>,
    privacy_locks_switch: impl Fn(&MonitorDesc, bool) -> bool,
) -> Option<usize> {
    displays.get(current_index)?;
    (current_index + 1..displays.len()).chain((0..current_index).rev()).find(|&i| {
        let m = &displays[i];
        m.id != detaching_id && !is_display_detached(detached_ids, m) && !privacy_locks_switch(m, false)
    })
}

pub(crate) fn cycle_available_monitor(
    displays: &[MonitorDesc], current_index: usize, step: isize, detached_ids: &HashSet<String>,
) -> Option<usize> {
    let available: Vec<_> = displays.iter().enumerate()
        .filter(|(_, m)| !is_display_detached(detached_ids, m)).map(|(i, _)| i).collect();
    if available.len() <= 1 { return None; }
    let at = available.iter().position(|&i| i == current_index)?;
    Some(available[(at as isize + step).rem_euclid(available.len() as isize) as usize])
}

fn monitor_chips(
    displays: &[MonitorDesc], current: usize, compact: bool,
    locked: impl Fn(&MonitorDesc, bool) -> bool,
) -> Vec<MonitorChip> {
    displays.iter().enumerate().map(|(i, display)| {
        let active = i == current;
        MonitorChip {
            index: i,
            display_id: display.id.clone(),
            label: display_label(displays, i, compact),
            short_number: display_number(displays, i).to_string(),
            is_virtual: display.is_virtual,
            active,
            locked_by_privacy: locked(display, active),
        }
    }).collect()
}

/// Resolves identity only. Dispatch still requires the owning session's live switch policy.
pub(crate) fn resolve_monitor_bar_action(
    action: &MonitorBarAction<'_>, displays: &[MonitorDesc], current_index: usize,
) -> Option<usize> {
    let step = match action {
        MonitorBarAction::Select(id) => {
            if id.is_empty() { return None; }
            let mut matches = displays.iter().enumerate().filter(|(_, m)| m.id == *id);
            let (index, _) = matches.next()?;
            return matches.next().is_none().then_some(index);
        }
        MonitorBarAction::Prev => -1,
        MonitorBarAction::Next => 1,
    };
    displays.get(current_index)?;
    Some(crate::monitors::cycle(current_index, displays.len(), step))
}

pub(crate) fn picture_footer(live: Option<((u32, u32), Streaming)>) -> String {
    let Some(((w, h), s)) = live.filter(|(_, s)| s.fps != 0) else {
        return tr("等待画面…", "Waiting…").into();
    };
    let unit = tr("帧/秒 · 最高", "fps · max");
    let sharp = if s.yuv444 { " · 4:4:4" } else { "" };
    let encoder = if s.software_encoder { tr(" · 软编", " · Software") } else { "" };
    format!("{w}×{h} · {} {unit} {}{sharp}{encoder}", s.fps, fmt_mbps(s.max_kbps))
}

pub(crate) fn sound_footer(cfg: AudioCfg, rate_hz: u32, host_muted: bool) -> String {
    let muted = if host_muted { tr(" · 对方已静音", " · Host muted") } else { "" };
    if !cfg.enabled { return format!("{}{muted}", tr("未传回本机", "Remote audio off")); }
    let codec = if cfg.lossless { "PCM" } else { "Opus" };
    let channels = if cfg.channels == 1 { tr("单声道", "Mono") } else { tr("立体声", "Stereo") };
    format!("{codec} · {channels} · {:.1} kHz{muted}", f64::from(rate_hz) / 1000.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostOs { Windows, Mac, Linux }

pub(crate) struct PcShortcut {
    pub(crate) zh: &'static str,
    pub(crate) en: &'static str,
    pub(crate) keys: &'static str,
    pub(crate) scans: &'static [u16],
}

pub(crate) const PC_SHORTCUTS: &[PcShortcut] = &[
    PcShortcut { zh: "切换窗口", en: "Switch Window", keys: "Alt+Tab", scans: &[0x38, 0x0F] },
    PcShortcut { zh: "任务视图", en: "Task View", keys: "Win+Tab", scans: &[0xE05B, 0x0F] },
    PcShortcut { zh: "切换输入法", en: "Switch Input Language", keys: "Win+Space", scans: &[0xE05B, 0x39] },
    PcShortcut { zh: "显示桌面", en: "Show Desktop", keys: "Win+D", scans: &[0xE05B, 0x20] },
];

impl HostOs {
    pub(crate) fn from_flags(mac: bool, linux: bool) -> Self {
        if mac { Self::Mac } else if linux { Self::Linux } else { Self::Windows }
    }

    pub(crate) fn current() -> Self {
        Self::from_flags(crate::quality::host_mac(), crate::quality::host_linux())
    }
}

pub(crate) struct PrivacyState {
    pub host: HostOs,
    pub detached: bool,
    pub input: bool,
    pub allowed: bool,
    pub on: bool,
    pub pending: Option<bool>,
    pub privacy_physical: bool,
    pub overlay_pref: bool,
}

pub(crate) struct PrivacyView {
    pub visible: bool,
    pub title: &'static str,
    pub toggle_enabled: bool,
    pub mode_visible: bool,
    pub mode_enabled: bool,
    pub physical_enabled: bool,
    pub overlay_selected: bool,
}

pub(crate) fn privacy_policy(s: PrivacyState) -> PrivacyView {
    let visible = !s.detached;
    let toggle_enabled = visible && s.allowed && s.input && s.pending.is_none();
    let mode_visible = visible && s.host != HostOs::Mac;
    let mode_enabled = mode_visible && toggle_enabled && !s.on;
    let title = match s.pending {
        Some(true) => tr("正在开启…", "Turning on…"),
        Some(false) => tr("正在关闭…", "Turning off…"),
        None => tr("隐私屏", "Privacy Screen"),
    };
    PrivacyView {
        visible, title, toggle_enabled, mode_visible, mode_enabled,
        physical_enabled: mode_enabled && s.host == HostOs::Windows,
        overlay_selected: if s.on { !s.privacy_physical } else { s.host == HostOs::Linux || s.overlay_pref },
    }
}

pub(crate) struct VdispState<'a> {
    pub host: HostOs,
    pub detached: bool,
    pub input: bool,
    pub driver: u8,
    pub displays: &'a [MonitorDesc],
    pub memory_supported: bool,
    pub remember: bool,
    pub saved_count: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum VdispSectionAction {
    Create { at_limit: bool, enabled: bool },
    Installing,
    InstallDriver { retry: bool, enabled: bool },
    Unavailable(&'static str),
    Hidden,
}

pub(crate) struct RestoreVdispState {
    pub visible: bool,
    pub checked: bool,
    pub disabled: bool,
    pub subtitle: Option<String>,
}

pub(crate) fn vdisp_action(
    host: HostOs, detached: bool, input: bool, driver: u8, displays: &[MonitorDesc],
) -> VdispSectionAction {
    use VdispSectionAction::*;
    match (host, driver) {
        _ if detached || host == HostOs::Linux => Hidden,
        (_, VDRIVER_INSTALLED) => {
            let count = displays.iter().filter(|m| m.is_virtual && !m.is_privacy_auto).count();
            let at_limit = count >= HOST_VDISPLAY_LIMIT;
            Create { at_limit, enabled: input && !at_limit }
        }
        (HostOs::Windows, VDRIVER_INSTALLING) => Installing,
        (HostOs::Windows, VDRIVER_NOT_INSTALLED | VDRIVER_FAILED) =>
            InstallDriver { retry: driver == VDRIVER_FAILED, enabled: input },
        (HostOs::Mac, VDRIVER_FAILED) =>
            Unavailable(tr("对方 Mac 虚拟屏不可用", "Virtual displays unavailable on this Mac")),
        _ => Hidden,
    }
}

pub(crate) fn vdisp_section_policy(s: VdispState<'_>) -> (VdispSectionAction, RestoreVdispState) {
    use VdispSectionAction::Create;
    let action = vdisp_action(s.host, s.detached, s.input, s.driver, s.displays);
    let visible = s.input && matches!(action, Create { .. });
    let subtitle = if visible && !s.memory_supported {
        Some(tr("对方尚未确认支持", "Host support unconfirmed").into())
    } else if visible && s.remember && s.saved_count > 0 {
        Some(tr("已记住 {n} 块", "{n} saved").replace("{n}", &s.saved_count.to_string()))
    } else { None };
    let restore = RestoreVdispState { visible, checked: s.remember, subtitle,
        disabled: !visible || (!s.memory_supported && !s.remember) };
    (action, restore)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoDisplayButton {
    Create,
    Install,
    Retry,
}

impl NoDisplayButton {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Create => tr("新建虚拟屏", "New virtual display"),
            Self::Install => tr("远程安装", "Install driver"),
            Self::Retry => tr("重试安装", "Retry install"),
        }
    }
}

pub(crate) struct NoDisplayCard<'a> {
    pub title: &'static str,
    pub detail: &'a str,
    pub button: Option<NoDisplayButton>,
}

/// Native cards and sheets offer the same actions as the display menu.
pub(crate) fn no_display_card<'a>(
    host: HostOs, detached: bool, input: bool, driver: u8, displays: &[MonitorDesc], error: &'a str,
) -> NoDisplayCard<'a> {
    use NoDisplayButton::*;
    let title = if host == HostOs::Mac {
        tr("对方 Mac 没有可用显示器", "No display available on the Mac")
    } else {
        tr("对方没有可用显示器", "No display available on remote PC")
    };
    let wake = tr("唤醒 Mac 或接上显示器后即可远程查看", "Wake the Mac or connect a display to continue");
    let (title, detail, button) = match vdisp_action(host, detached, input, driver, displays) {
        VdispSectionAction::Create { enabled: true, .. } => (
            title, tr("新建一块虚拟屏即可远程查看", "Create a virtual display to continue"), Some(Create),
        ),
        VdispSectionAction::Create { at_limit: true, .. } => (
            title, tr("已达到虚拟屏数量上限", "Virtual display limit reached"), None,
        ),
        VdispSectionAction::InstallDriver { retry: false, enabled: true } => (
            title, tr("安装虚拟屏驱动后即可远程查看", "Install the virtual display driver to continue"), Some(Install),
        ),
        VdispSectionAction::InstallDriver { retry: true, enabled: true } => (
            tr("虚拟屏驱动安装失败", "Virtual display driver install failed"),
            if error.is_empty() { tr("请重试安装虚拟屏驱动", "Please retry installing the driver") } else { error },
            Some(Retry),
        ),
        VdispSectionAction::Installing => (
            tr("正在远程安装虚拟屏驱动…", "Installing virtual display driver…"),
            tr("对方电脑上不会弹窗", "No prompt on remote PC"), None,
        ),
        VdispSectionAction::Unavailable(reason) => (reason, if error.is_empty() { wake } else { error }, None),
        _ if host == HostOs::Mac => (title, wake, None),
        _ if detached || host == HostOs::Linux => (
            title, tr("请在对方电脑上接入显示器", "Connect a display to the remote computer"), None,
        ),
        _ => (title, tr("仅观看模式下无法创建虚拟屏", "Read-only mode: cannot create a virtual display"), None),
    };
    NoDisplayCard { title, detail, button }
}

/// One of the two uses of the remote virtual displays: next to the physical
/// ones, or instead of them (`Msg::SetVirtualMain`).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct VdispRoleChoice {
    pub main: bool,
    pub label: &'static str,
    pub subtitle: &'static str,
    pub checked: bool,
}

/// Nothing when the host cannot switch its physical displays off, or this
/// session may not ask it to.
pub(crate) fn vdisp_role_choices(displays: &[MonitorDesc], input: bool, detached: bool) -> Vec<VdispRoleChoice> {
    if !input || detached || !displays.iter().any(|m| m.can_physical_off) { return Vec::new(); }
    let main = displays.iter().any(|m| m.physical_off);
    vec![
        VdispRoleChoice {
            main: false, checked: !main,
            label: tr("虚拟屏作为副屏", "Virtual Display as Second Screen"),
            subtitle: tr("对方实体屏照常显示", "Remote physical displays stay on"),
        },
        VdispRoleChoice {
            main: true, checked: main,
            label: tr("虚拟屏作为主屏", "Virtual Display as Main Screen"),
            subtitle: if main { tr("对方实体屏已关闭，断开后自动恢复", "Remote physical displays are off until you disconnect") }
                else { tr("关闭对方实体屏，窗口都移到虚拟屏", "Turns the remote physical displays off and moves all windows over") },
        },
    ]
}

/// What to send for a choice. Without a virtual display one like this screen comes first.
pub(crate) fn vdisp_role_requests(displays: &[MonitorDesc], main: bool, follow: VdisplaySpec) -> Vec<Msg> {
    let mut requests = Vec::new();
    if main && !displays.iter().any(|m| m.is_virtual) {
        let VdisplaySpec { width, height, hz, dpi_percent } = follow;
        requests.push(Msg::VirtualDisplayCreate { width, height, hz, dpi_percent, auto: false });
    }
    requests.push(Msg::SetVirtualMain { on: main });
    requests
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FilesCaps {
    pub can_send: bool,
    pub can_drop: bool,
    pub can_open_remote_dir: bool,
}

pub(crate) fn files_caps(input: bool, has_file_peer: bool) -> FilesCaps {
    let transfer = input && has_file_peer;
    // Opening the directory uses the control stream, not the file peer.
    FilesCaps { can_send: transfer, can_drop: transfer, can_open_remote_dir: input }
}

/// Returns a canonical 3-digit latency sample (e.g. `"直连 · 888 ms"` or `"888 ms"`)
/// so toolbar badge width stays stable across `"<1 ms"` and 1/2/3-digit RTTs.
pub(crate) fn badge_width_sample(text: &str) -> Option<String> {
    let before_ms = text.strip_suffix(" ms")?;
    let without_digits = before_ms.trim_end_matches(|ch: char| ch.is_ascii_digit());
    if without_digits.len() == before_ms.len() {
        return None;
    }
    let prefix = without_digits.strip_suffix('<').unwrap_or(without_digits);
    Some(format!("{prefix}888 ms"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use HostOs::*;
    use VdispSectionAction::*;

    fn display(id: &str) -> MonitorDesc {
        MonitorDesc { id: id.into(), ..Default::default() }
    }

    #[test]
    fn monitor_bar_uses_existing_labels_and_session_privacy_for_each_chip() {
        let list = [
            MonitorDesc { primary: true, ..display("a") },
            MonitorDesc { is_virtual: true, slot: 4, ..display("b") },
            display("c"), MonitorDesc { is_virtual: true, ..display("d") },
        ];
        let labels = [tr("主屏", "Primary"), tr("虚拟屏 4", "Virtual 4"),
            tr("屏幕 2", "Display 2"), tr("虚拟屏 2", "Virtual 2")];
        for count in 0..=list.len() {
            for detached in [false, true] {
                let state = monitor_bar_state(&list[..count], 0, detached, |m, active| !active && !m.is_virtual);
                assert_eq!(state.visible, count > 1 && !detached);
                assert_eq!(state.chips.len(), count);
                for (i, chip) in state.chips.iter().enumerate() {
                    assert_eq!(chip.display_id, list[i].id);
                    assert_eq!(chip.label, monitor_label(&list, i));
                    assert_eq!(chip.active, i == 0);
                    assert_eq!(chip.locked_by_privacy, i == 2);
                }
                let expected: Vec<_> = if state.visible {
                    state.chips.iter().zip(labels).map(|(chip, label)| MonitorChip {
                        label: label.into(), ..chip.clone()
                    }).collect()
                } else { Vec::new() };
                assert_eq!(monitor_tab_labels(&list[..count], 0, detached, &HashSet::new(), |m, active| !active && !m.is_virtual), expected);
            }
        }
    }

    #[test]
    fn detached_chips_keep_source_rows_and_labels_while_multi_display() {
        let list = [display("a"), display("b"), display(""), display("d")];
        let mut detached = HashSet::from(["b".to_owned(), String::new()]);
        let labels = |ids: &HashSet<String>| monitor_tab_labels(&list, 2, false, ids, |_, _| false);
        let chips = labels(&detached);
        assert_eq!(chips.iter().map(|c| c.index).collect::<Vec<_>>(), [0, 2, 3]);
        assert!(chips[1].active);
        assert_eq!(chips[1].label, tr("屏幕 3", "Display 3"));
        assert_eq!(chips[1].short_number, "3");
        assert!(!chips[1].is_virtual);
        assert_eq!(remaining_display_count(&list, &detached), 3);
        // When a multi-display host has only 1 remaining display in the parent, keep its chip visible
        // so the parent capsule stays stable when docking detached displays back.
        detached.extend(["a".to_owned(), "d".to_owned()]);
        assert_eq!(remaining_display_count(&list, &detached), 1);
        let last = labels(&detached);
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].index, 2);
        assert!(last[0].active);
        // A true single-display host still hides screen chips.
        assert!(monitor_tab_labels(&list[..1], 0, false, &HashSet::new(), |_, _| false).is_empty());
        assert_eq!(monitor_bar_state(&list, 2, false, |_, _| false).chips.len(), 4);
    }

    #[test]
    fn detach_fallback_skips_children_and_privacy_locked_rows_before_looking_left() {
        let list = [display("a"), display("b"), display("c"), display("d"), display("e")];
        let detached = HashSet::from(["c".to_owned()]);
        let fallback = |locked: &[&str]| fallback_display_after_detach(&list, 1, "b", &detached,
            |m, active| { assert!(!active); locked.contains(&m.id.as_str()) });
        assert_eq!(fallback(&[]), Some(3));
        assert_eq!(fallback(&["d"]), Some(4));
        assert_eq!(fallback(&["d", "e"]), Some(0));
        assert_eq!(fallback(&["a", "d", "e"]), None);
    }

    #[test]
    fn cycle_wraps_live_rows_only_and_needs_two() {
        let list = [display("a"), display("b"), display("c"), display("d")];
        let mut detached = HashSet::from(["b".to_owned()]);
        let cycle = |i, step, ids: &_| cycle_available_monitor(&list, i, step, ids);
        assert_eq!(cycle(0, 1, &detached), Some(2));
        assert_eq!(cycle(0, -1, &detached), Some(3));
        assert_eq!(cycle(3, 1, &detached), Some(0));
        assert_eq!(cycle(1, -1, &detached), None);
        detached.extend(["a".to_owned(), "d".to_owned()]);
        assert_eq!(cycle(2, 1, &detached), None);
        detached.insert("c".to_owned());
        assert_eq!(cycle(2, -1, &detached), None);
    }

    #[test]
    fn monitor_row_keeps_legacy_positions_but_relocates_only_unique_ids() {
        let live = [display("dup"), display(""), display("dup"), display("unique")];
        assert_eq!(resolve_monitor_row(&live, 2, "dup"), Some(2));
        assert_eq!(resolve_monitor_row(&live, 1, ""), Some(1));
        assert_eq!(resolve_monitor_row(&live, 1, "dup"), None);
        assert_eq!(resolve_monitor_row(&live, 2, ""), None);
        assert_eq!(resolve_monitor_row(&live, 0, "unique"), Some(3));
        assert_eq!(resolve_monitor_row(&live, 0, "gone"), None);
    }

    #[test]
    fn monitor_actions_resolve_live_display_ids_and_wrap_only_from_a_live_index() {
        use MonitorBarAction::*;
        let mut live = vec![display("a"), display("b"), display("")];
        let click = Select("b");
        live.swap(0, 1);
        assert_eq!(resolve_monitor_bar_action(&click, &live, 2), Some(0));
        assert_eq!(resolve_monitor_bar_action(&Prev, &live, 0), Some(2));
        assert_eq!(resolve_monitor_bar_action(&Next, &live, 2), Some(0));
        live.remove(0);
        assert_eq!(resolve_monitor_bar_action(&click, &live, 0), None);
        assert_eq!(resolve_monitor_bar_action(&Select(""), &live, 0), None);
        assert_eq!(resolve_monitor_bar_action(&Prev, &live, 2), None);
        assert_eq!(resolve_monitor_bar_action(&Next, &[], 0), None);
    }

    fn flags<const N: usize>() -> impl Iterator<Item = [bool; N]> {
        (0..1_usize << N).map(|bits| std::array::from_fn(|i| bits & (1 << i) != 0))
    }

    #[test]
    fn parse_display_draft_uses_shared_validation() {
        assert_eq!(
            parse_display_draft(true, "", "", ""),
            Ok(None),
        );
        assert_eq!(
            parse_display_draft(false, "1921", "1081", "120"),
            Ok(Some((1921, 1081, 120))),
        );
        assert!(parse_display_draft(false, "", "1080", "60").is_err());
        assert!(parse_display_draft(false, "1279", "720", "60").is_err());
        assert!(parse_display_draft(false, "1920", "1080", "59").is_err());
        assert!(parse_display_draft(false, "1920", "1080", "241").is_err());
    }

    #[test]
    fn no_display_mac_create_requires_an_interactive_main_window_with_capacity() {
        use NoDisplayButton::*;
        let full = vec![MonitorDesc { is_virtual: true, ..Default::default() }; HOST_VDISPLAY_LIMIT];
        let button = |host, detached, input, driver, displays: &[MonitorDesc]| {
            no_display_card(host, detached, input, driver, displays, "").button
        };
        assert_eq!(button(Mac, false, true, VDRIVER_INSTALLED, &[]), Some(Create));
        assert_eq!(button(Mac, true, true, VDRIVER_INSTALLED, &[]), None);
        assert_eq!(button(Mac, false, false, VDRIVER_INSTALLED, &[]), None);
        assert_eq!(button(Mac, false, true, VDRIVER_INSTALLED, &full), None);
        for host in [Mac, Linux] {
            assert_eq!(button(host, false, true, VDRIVER_NOT_INSTALLED, &[]), None);
            assert_eq!(button(host, false, true, VDRIVER_FAILED, &[]), None);
        }
        assert_eq!(button(Windows, false, true, VDRIVER_FAILED, &[]), Some(Retry));
        assert_eq!(button(Windows, false, true, VDRIVER_NOT_INSTALLED, &[]), Some(Install));
        assert_eq!(no_display_card(Mac, false, true, VDRIVER_FAILED, &[], "error").detail, "error");
    }

    #[test]
    fn presets_and_limit_match_the_host() {
        assert_eq!(HOST_VDISPLAY_LIMIT, 4);
        assert_eq!(HOST_VDISPLAY_LIMIT, crate::vdisplay::MAX_VIRTUAL_DISPLAYS);
        assert_eq!(VDISP_RES_PRESETS, [(1280, 720), (1920, 1080), (2560, 1440), (2560, 1600), (3840, 2160)]);
        assert_eq!(VDISP_HZ_PRESETS, [60, 120, 144, 165, 240]);
    }

    #[test]
    fn picture_uses_the_live_format_not_capability_or_cap_settings() {
        assert_eq!(fmt_mbps(0), "0 Mbps");
        assert_eq!(fmt_mbps(500), "0.5 Mbps");
        assert_eq!(fmt_mbps(25_000), "25 Mbps");
        assert_eq!(fmt_mbps(12_680), "12.7 Mbps");
        assert_eq!(picture_footer(None), tr("等待画面…", "Waiting…"));
        let placeholder = Streaming { host_mac: true, ..Default::default() };
        assert_eq!(picture_footer(Some(((2560, 1440), placeholder))), picture_footer(None));
        for (yuv444, sharp) in [(true, " · 4:4:4"), (false, "")] {
            for (software_encoder, encoder) in [(true, tr(" · 软编", " · Software")), (false, "")] {
                let live = Streaming { fps: 144, max_kbps: 5500, yuv444, can444: true, software_encoder, ..Default::default() };
                assert_eq!(picture_footer(Some(((2560, 1440), live))),
                    format!("{}{sharp}{encoder}", tr("2560×1440 · 144 帧/秒 · 最高 5.5 Mbps", "2560×1440 · 144 fps · max 5.5 Mbps")));
            }
        }
    }

    #[test]
    fn sound_covers_stream_off_mute_codecs_channels_and_live_rate() {
        for [enabled, muted, lossless, mono] in flags() {
            let channels = if mono { 1 } else { 2 };
            let cfg = AudioCfg { enabled, channels, lossless, max_rate_hz: 96000, ..Default::default() };
            let prefix = match (enabled, lossless, channels) {
                (false, _, _) => tr("未传回本机", "Remote audio off"),
                (true, true, 1) => tr("PCM · 单声道 · 44.1 kHz", "PCM · Mono · 44.1 kHz"),
                (true, true, _) => tr("PCM · 立体声 · 44.1 kHz", "PCM · Stereo · 44.1 kHz"),
                (true, false, 1) => tr("Opus · 单声道 · 44.1 kHz", "Opus · Mono · 44.1 kHz"),
                (true, false, _) => tr("Opus · 立体声 · 44.1 kHz", "Opus · Stereo · 44.1 kHz"),
            };
            let tail = if muted { tr(" · 对方已静音", " · Host muted") } else { "" };
            assert_eq!(sound_footer(cfg, 44100, muted), format!("{prefix}{tail}"));
        }
    }

    #[test]
    fn monitor_labels_keep_physical_ordinals_and_virtual_slots_separate() {
        let list = [
            MonitorDesc { is_virtual: true, slot: 4, kind: VDISP_KIND_PERSISTENT, ..Default::default() },
            MonitorDesc { primary: true, ..Default::default() },
            MonitorDesc { is_virtual: true, kind: VDISP_KIND_AUTO, ..Default::default() },
            MonitorDesc::default(),
            MonitorDesc { is_virtual: true, protected: true, ..Default::default() },
            MonitorDesc { is_virtual: true, ..Default::default() },
        ];
        let labels = [
            tr("虚拟屏 4 · 常驻", "Virtual Display 4 · Pinned"), tr("主屏 1", "Primary Display 1"),
            tr("虚拟屏 2 · 兜底", "Virtual Display 2 · Fallback"), tr("屏幕 2", "Display 2"),
            tr("虚拟屏 3 · 兜底", "Virtual Display 3 · Fallback"), tr("虚拟屏 4 · 临时", "Virtual Display 4 · Temp"), "",
        ];
        for (i, label) in labels.iter().enumerate() { assert_eq!(monitor_label(&list, i), *label); }
    }

    #[test]
    fn privacy_toggle_and_mode_matrix() {
        for host in [Windows, Mac, Linux] {
            for (pending, title) in [
                (None, tr("隐私屏", "Privacy Screen")), (Some(true), tr("正在开启…", "Turning on…")),
                (Some(false), tr("正在关闭…", "Turning off…")),
            ] {
                for [detached, input, allowed, on, privacy_physical, overlay_pref] in flags() {
                    let v = privacy_policy(PrivacyState { host, detached, input, allowed, on, pending, privacy_physical, overlay_pref });
                    assert_eq!(v.title, title);
                    assert_eq!(v.visible, !detached);
                    assert_eq!(v.mode_visible, !detached && host != Mac);
                    let blocked = detached || !allowed || !input || pending.is_some();
                    assert_eq!(v.toggle_enabled, !blocked);
                    assert_eq!(v.mode_enabled, !blocked && !on && host != Mac);
                    assert_eq!(v.physical_enabled, !blocked && !on && host == Windows);
                    if on { assert_ne!(v.overlay_selected, privacy_physical); }
                    else if host == Linux { assert!(v.overlay_selected); }
                    else { assert_eq!(v.overlay_selected, overlay_pref); }
                }
            }
        }
    }

    #[test]
    fn vdisplay_host_driver_input_limits_and_restore_matrix() {
        for host in [Windows, Mac, Linux] {
            for driver in [VDRIVER_NOT_INSTALLED, VDRIVER_INSTALLING, VDRIVER_INSTALLED, VDRIVER_FAILED, u8::MAX] {
                for n in [3, 4, 5] {
                    let mut displays = vec![MonitorDesc { is_virtual: true, ..Default::default() }; n];
                    displays.extend([MonitorDesc::default(), MonitorDesc { is_virtual: true, is_privacy_auto: true, ..Default::default() }]);
                    for [detached, input, memory_supported, remember, saved] in flags() {
                        let saved_count = if saved { 2 } else { 0 };
                        let (action, restore) = vdisp_section_policy(VdispState {
                            host, detached, input, driver, displays: &displays, memory_supported, remember, saved_count,
                        });
                        let expected = match (detached, host, driver) {
                            (true, _, _) | (_, Linux, _) => Hidden,
                            (_, _, VDRIVER_INSTALLED) => Create { at_limit: n >= 4, enabled: n < 4 && input },
                            (_, Windows, VDRIVER_NOT_INSTALLED) => InstallDriver { retry: false, enabled: input },
                            (_, Windows, VDRIVER_FAILED) => InstallDriver { retry: true, enabled: input },
                            (_, Windows, VDRIVER_INSTALLING) => Installing,
                            (_, Mac, VDRIVER_FAILED) => Unavailable(tr("对方 Mac 虚拟屏不可用", "Virtual displays unavailable on this Mac")),
                            _ => Hidden,
                        };
                        assert_eq!(action, expected);
                        let visible = !detached && host != Linux && input && driver == VDRIVER_INSTALLED;
                        assert_eq!(restore.visible, visible);
                        assert_eq!(restore.checked, remember);
                        assert_eq!(!restore.disabled, visible && (remember || memory_supported));
                        assert_eq!(restore.subtitle.as_deref(), match (visible, memory_supported, remember, saved_count) {
                            (true, false, _, _) => Some(tr("对方尚未确认支持", "Host support unconfirmed")),
                            (true, true, true, 2) => Some(tr("已记住 2 块", "2 saved")),
                            _ => None,
                        });
                    }
                }
            }
        }
    }

    #[test]
    fn virtual_display_role_needs_a_capable_host_and_a_display_to_be_main() {
        let physical = MonitorDesc { can_physical_off: true, ..Default::default() };
        let virt = MonitorDesc { is_virtual: true, ..physical.clone() };
        let checked = |list: &[MonitorDesc]| vdisp_role_choices(list, true, false).iter().map(|c| (c.main, c.checked)).collect::<Vec<_>>();
        assert_eq!(checked(std::slice::from_ref(&physical)), [(false, true), (true, false)]);
        assert_eq!(checked(&[MonitorDesc { physical_off: true, ..virt.clone() }]), [(false, false), (true, true)]);
        // An older or incapable host, a viewer that only watches, a pop-out window.
        assert!(checked(&[MonitorDesc::default()]).is_empty());
        assert!(checked(&[]).is_empty());
        assert!(vdisp_role_choices(std::slice::from_ref(&physical), false, false).is_empty());
        assert!(vdisp_role_choices(std::slice::from_ref(&physical), true, true).is_empty());

        let follow = VdisplaySpec { width: 3000, height: 2000, hz: 120, dpi_percent: 200 };
        assert!(matches!(vdisp_role_requests(std::slice::from_ref(&physical), true, follow)[..], [
            Msg::VirtualDisplayCreate { width: 3000, height: 2000, hz: 120, dpi_percent: 200, auto: false },
            Msg::SetVirtualMain { on: true },
        ]));
        assert!(matches!(vdisp_role_requests(&[physical.clone(), virt], true, follow)[..], [Msg::SetVirtualMain { on: true }]));
        assert!(matches!(vdisp_role_requests(&[physical], false, follow)[..], [Msg::SetVirtualMain { on: false }]));
    }

    #[test]
    fn file_controls_use_their_own_transport_and_require_input() {
        for (input, peer, send, drop, dir) in [
            (false, false, false, false, false), (false, true, false, false, false),
            (true, false, false, false, true), (true, true, true, true, true),
        ] {
            assert_eq!(files_caps(input, peer), FilesCaps { can_send: send, can_drop: drop, can_open_remote_dir: dir });
        }
    }

    #[test]
    fn badge_width_sample_normalizes_sub_ms_and_digits() {
        for text in ["<1 ms", "1 ms", "9 ms", "99 ms", "100 ms", "1200 ms"] {
            assert_eq!(badge_width_sample(text).as_deref(), Some("888 ms"));
        }
        for text in ["直连 · <1 ms", "直连 · 1 ms", "直连 · 99 ms", "直连 · 100 ms"] {
            assert_eq!(badge_width_sample(text).as_deref(), Some("直连 · 888 ms"));
        }
        assert_eq!(badge_width_sample("Direct · <1 ms").as_deref(), Some("Direct · 888 ms"));
        for text in ["", "正在连接…", "无通路", "直连", " ms", "< ms"] {
            assert_eq!(badge_width_sample(text), None);
        }
    }
}
