//! Desktop viewer commands. Native menus own focus, presentation and dismissal.
use crate::{
    i18n::tr,
    keys::MonitorKey,
    proto::{MonitorDesc, Msg, VDISP_KIND_AUTO, VdisplaySpec},
    quality,
    viewer_menu::{HostOs, VdispSectionAction, cycle_available_monitor, is_display_detached, vdisp_action},
    window,
};

/// Hotkeys and scripts may switch displays even during a view-only session.
pub fn pick_monitor(key: MonitorKey) {
    if window::detached() { return; }
    let (current, displays) = window::monitors_list();
    let detached = super::detached_displays();
    let Some(index) = (match key {
        MonitorKey::Pick(i) => displays.get(i as usize).filter(|m| !is_display_detached(&detached, m)).map(|_| i as usize),
        MonitorKey::Prev => cycle_available_monitor(&displays, current, -1, &detached),
        MonitorKey::Next => cycle_available_monitor(&displays, current, 1, &detached),
    }) else {
        return;
    };
    crate::log!("asking for display {} of {} ({key:?})", index + 1, displays.len());
    window::select_monitor_index(index);
}

pub(crate) fn toggle_clipboard_sync() -> Option<bool> {
    let enabled = !quality::clipboard_sync();
    if !window::input() || window::detached() || !quality::set_clipboard_sync(enabled) {
        return None;
    }
    window::send_ctrl(Msg::SetClipboardSync { enabled });
    Some(enabled)
}

pub(crate) fn toggle_invert_scroll() -> Option<bool> {
    let q = quality::current();
    let enabled = !q.invert_scroll();
    (window::input() && q.set_invert_scroll(enabled)).then_some(enabled)
}

pub(crate) fn toggle_swap_ctrl_cmd() -> Option<bool> {
    let q = quality::current();
    let enabled = !q.effective_swap_ctrl_cmd();
    (window::input() && q.show_swap_ctrl_cmd() && q.set_swap_ctrl_cmd(enabled)).then_some(enabled)
}

// Recheck when a menu or sheet is submitted. The driver, permissions and display
// count can all change while the user is filling out a custom resolution.
fn current_action(displays: &[MonitorDesc]) -> VdispSectionAction {
    vdisp_action(
        HostOs::current(), window::detached(), window::input(), window::vdriver_status().0, displays,
    )
}

pub(crate) fn install_vdisplay_driver() {
    if window::is_closed() {
        return;
    }
    if matches!(current_action(&[]), VdispSectionAction::InstallDriver { enabled: true, .. }) {
        window::clear_vdisplay_error();
        window::send_ctrl(Msg::VirtualDisplayDriverInstall);
    }
}

fn display_spec(controller: VdisplaySpec, custom: Option<(u16, u16, u16)>) -> Option<VdisplaySpec> {
    let (width, height, hz) = custom.unwrap_or((controller.width, controller.height, controller.hz));
    let (width, height, hz) = crate::vdisplay::validate_spec(width, height, hz).ok()?;
    Some(VdisplaySpec { width, height, hz, dpi_percent: controller.dpi_percent })
}

// A protected temporary screen or a privacy-only automatic screen does not
// authorize creating a headless display on a later connection.
fn has_headless_display(displays: &[MonitorDesc]) -> bool {
    displays.iter().any(|m| m.is_virtual && m.kind == VDISP_KIND_AUTO && !m.is_privacy_auto)
}

/// A missing custom size follows the controller. Fixed sizes still follow its DPI.
pub(crate) fn create_vdisplay(custom: Option<(u16, u16, u16)>) -> bool {
    if window::is_closed() {
        return false;
    }
    let (_, displays) = window::monitors_list();
    if !matches!(current_action(&displays), VdispSectionAction::Create { enabled: true, .. }) {
        return false;
    }
    let Some(spec) = display_spec(quality::follow_vdisplay_spec(), custom) else { return false };
    let auto = window::no_display();
    window::clear_vdisplay_error();
    if !window::try_send_ctrl(Msg::VirtualDisplayCreate {
        width: spec.width,
        height: spec.height,
        hz: spec.hz,
        dpi_percent: spec.dpi_percent,
        auto,
    }) {
        window::set_vdisplay_error(tr("连接已断开，未发送创建请求", "Disconnected; display creation was not sent").into());
        return false;
    }
    let has_fallback = auto || has_headless_display(&displays);
    quality::current().update_display_pref(|p| {
        p.auto_mode = custom.is_none();
        p.has_auto |= has_fallback;
        if custom.is_some() {
            p.custom_w = spec.width;
            p.custom_h = spec.height;
            p.custom_hz = spec.hz;
        }
    });
    true
}

/// The viewer's choice what the remote virtual displays are for: the whole
/// desktop, with the physical displays off, or more room next to them.
pub(crate) fn set_virtual_main(main: bool) {
    if window::is_closed() {
        return;
    }
    let (_, displays) = window::monitors_list();
    let choices = crate::viewer_menu::vdisp_role_choices(&displays, window::input(), window::detached());
    if !choices.iter().any(|c| c.main == main && !c.checked) {
        return;
    }
    window::clear_vdisplay_error();
    for request in crate::viewer_menu::vdisp_role_requests(&displays, main, quality::follow_vdisplay_spec()) {
        if !window::try_send_ctrl(request) {
            window::set_vdisplay_error(tr(
                "连接已断开，未发送切换请求", "Disconnected; the display change was not sent",
            ).into());
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_and_protected_temporary_displays_do_not_enable_headless_creation() {
        let mut m = MonitorDesc {
            is_virtual: true, kind: VDISP_KIND_AUTO, is_privacy_auto: true, protected: true, ..Default::default()
        };
        assert!(!has_headless_display(std::slice::from_ref(&m)));
        m.is_privacy_auto = false;
        assert!(has_headless_display(std::slice::from_ref(&m)));
        m.kind = crate::proto::VDISP_KIND_TEMP;
        assert!(!has_headless_display(&[m]));
    }

    #[test]
    fn fixed_preset_uses_controller_dpi() {
        for dpi_percent in [100, 150] {
            let controller = VdisplaySpec { width: 2560, height: 1440, hz: 120, dpi_percent };
            assert_eq!(display_spec(controller, None), Some(controller));
            let fixed = VdisplaySpec { width: 1920, height: 1080, hz: 60, dpi_percent };
            assert_eq!(display_spec(controller, Some((1920, 1080, 60))), Some(fixed));
            assert_eq!(display_spec(controller, Some((1921, 1081, 60))), Some(fixed));
            assert!(display_spec(controller, Some((1920, 1080, 0))).is_none());
        }
    }
}
