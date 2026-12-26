use super::*;

pub(super) fn card() -> Card {
    Card {
        id: "kvm",
        version: rcy_kvm_plugin::VERSION,
        icon: ic::KEYBOARD,
        title: tr("键鼠共享 KVM", "Keyboard & Mouse Sharing"),
        description: tr(
            "在局域网内跨屏控制已配对电脑，按 F12 返回本机",
            "Share input across paired LAN computers. Press F12 to return.",
        ),
        active: rcy::manager::controls().kvm,
        edit,
    }
}

fn edit(ui: &mut egui::Ui, editor: &mut Editor, _backend: &Backend, snap: &Snap) -> bool {
    let c = &mut editor.draft;
    ui.weak(tr(
        "两端均需启用。请仅在控制端选择目标设备。",
        "Enable on both computers. Select a target on the controller.",
    ));
    peer_selector(ui, snap, tr("目标设备", "Target device"), &mut c.kvm_auto_peer);
    ui.checkbox(&mut c.kvm_enabled, tr("启用键鼠共享", "Enable KVM"));
    ui.horizontal(|ui| {
        ui.label(tr("穿越边缘", "Screen edge"));
        for (edge, text) in [
            (Edge::Left, tr("左", "Left")),
            (Edge::Right, tr("右", "Right")),
            (Edge::Top, tr("上", "Top")),
            (Edge::Bottom, tr("下", "Bottom")),
        ] {
            ui.selectable_value(&mut c.kvm_edge, edge, text);
        }
    });
    ui.add(egui::Slider::new(&mut c.kvm_rtt_ms, 0.5..=30.).text("RTT (ms)"));
    network_editor(ui, c, &mut editor.probe, &mut editor.status);
    true
}

fn network_list(ui: &mut egui::Ui, label: &str, entries: &mut Vec<String>) {
    ui.horizontal(|ui| {
        ui.add_sized([118., 22.], egui::Label::new(label));
        let mut lines = entries.join("\n");
        if ui
            .add(
                egui::TextEdit::multiline(&mut lines)
                    .hint_text(tr("每行一项，留空不限", "One per line, blank for any"))
                    .desired_rows(2)
                    .desired_width(310.),
            )
            .changed()
        {
            *entries = if lines.is_empty() {
                Vec::new()
            } else {
                lines.split('\n').map(str::to_owned).collect()
            };
        }
    });
}

fn network_editor(ui: &mut egui::Ui, c: &mut Config, probe: &mut Option<Detection>, status: &mut String) {
    ui.label(rcy::scenes::status().describe());
    let controls = rcy::manager::controls();
    if !controls.errors[0].is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, &controls.errors[0]);
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    network_list(ui, tr("受信任的 SSID", "Trusted SSIDs"), &mut c.trusted_ssids);
    network_list(ui, tr("网关 MAC", "Gateway MACs"), &mut c.trusted_gateway_macs);
    let waiting = probe.as_ref().is_some_and(|p| p.lock().unwrap().is_none());
    if ui
        .add_enabled(!waiting, egui::Button::new(tr("探测当前网络", "Detect network")))
        .clicked()
    {
        let data = Detection::default();
        let to_worker = data.clone();
        let ctx = ui.ctx().clone();
        match std::thread::Builder::new().name("rcy-network".into()).spawn(move || {
            let detected = crate::term::kvm::detect();
            *to_worker.lock().unwrap() = Some(detected);
            ctx.request_repaint();
        }) {
            Ok(_) => *probe = Some(data),
            Err(e) => *status = e.to_string(),
        }
    }
    if waiting {
        ui.spinner();
    }
    if let Some(probe) = probe
        && let Some((ssids, macs)) = probe.lock().unwrap().as_ref()
    {
        #[cfg(target_os = "macos")]
        if ssids.is_empty() {
            ui.weak(tr(
                "未读取到 Wi-Fi 名称，请检查系统定位服务权限",
                "No SSID available. Check Location Services permission.",
            ));
        }
        if macs.is_empty() {
            ui.weak(tr("邻居表中没有物理网关 MAC", "No cached physical gateway MAC"));
        }
        ui.horizontal_wrapped(|ui| {
            for (label, detected, list) in [
                ("SSID", ssids, &mut c.trusted_ssids),
                ("MAC", macs, &mut c.trusted_gateway_macs),
            ] {
                for value in detected {
                    if ui
                        .add_enabled(!list.contains(value), egui::Button::new(format!("+ {label} {value}")))
                        .clicked()
                    {
                        list.push(value.clone());
                    }
                }
            }
        });
    }
}
