use super::*;

pub(super) fn card() -> Card {
    Card {
        id: "ssh",
        version: rcy_ssh_plugin::VERSION,
        icon: ic::TERM,
        title: tr("远程 SSH", "Remote SSH"),
        description: tr(
            "通过已配对的 Windows 设备访问 WSL，支持 OpenSSH 与 VS Code",
            "Connect to WSL on a paired Windows PC with OpenSSH or VS Code.",
        ),
        active: {
            let state = rcy::manager::controls();
            state.wsl || state.ssh_host
        },
        edit,
    }
}

fn edit(ui: &mut egui::Ui, editor: &mut Editor, _backend: &Backend, snap: &Snap) -> bool {
    let c = &mut editor.draft;
    ui.label(tr(
        "在 Windows 被控端启用 WSL SSH，并为可信的控制端开启「连入免确认」。仍需使用 SSH 密钥登录。",
        "On the Windows host, enable WSL SSH and Auto-accept for the trusted controller. SSH key authentication still applies.",
    ));
    let controls = rcy::manager::controls();
    if controls.listening.is_some() {
        ui.label(controls.ssh_detail());
    } else if controls.wsl
        && !controls.errors[1].is_empty()
        && ui.button(tr("立即重试监听", "Retry listener")).clicked()
    {
        rcy::manager::retry_ssh();
    }
    if !controls.errors[1].is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, &controls.errors[1]);
    }
    select_peer(
        ui,
        snap,
        |d| d.platform == rc_proto::proto::PLATFORM_WINDOWS,
        tr("WSL SSH 隧道", "WSL SSH tunnel"),
        &mut c.wsl_tunnel_peer,
    );
    ui.checkbox(
        &mut c.wsl_tunnel_enabled,
        tr("选择设备后启动 WSL 隧道", "Start WSL tunnel for selected peer"),
    );
    ui.horizontal(|ui| {
        ui.label(tr("本机监听地址", "Local listener"));
        ui.add(egui::TextEdit::singleline(&mut editor.listen).desired_width(190.));
    });
    let listen = editor
        .listen
        .parse::<std::net::SocketAddr>()
        .ok()
        .filter(|a| a.ip().is_loopback() && a.port() > 0);
    if let Some(addr) = listen {
        c.wsl_listen = addr;
    } else {
        ui.colored_label(
            ui.visuals().error_fg_color,
            tr("请输入回环地址和非零端口", "Enter a loopback address and nonzero port"),
        );
    }
    #[cfg(windows)]
    {
        ui.checkbox(&mut c.wsl_ssh_enabled, tr("允许 WSL SSH 连接", "Allow WSL SSH"));
        ui.horizontal(|ui| {
            ui.label(tr("发行版与端口", "Distro and port"));
            ui.add(egui::TextEdit::singleline(&mut c.wsl_distro).desired_width(150.));
            ui.add(egui::DragValue::new(&mut c.wsl_ssh_port).range(1..=65535));
        });
        ui.checkbox(
            &mut c.wsl_dedicated,
            tr(
                "专用发行版空闲时关停（结束所有进程）",
                "Stop dedicated distro when idle (ends all processes)",
            ),
        );
        if c.wsl_dedicated {
            ui.add(
                egui::DragValue::new(&mut c.wsl_idle_shutdown_secs)
                    .suffix(tr(" 秒（0 为永不）", " s idle (0 = never)")),
            );
        }
    }
    if let Some(d) = snap
        .devs
        .iter()
        .find(|d| d.listed && d.id.to_string() == c.wsl_tunnel_peer)
        && ui.button(tr("复制 SSH 配置", "Copy SSH configuration")).clicked()
    {
        match crate::term::wsl::ssh_config(&d.id.to_string()) {
            Ok(text) => {
                ui.ctx().copy_text(text);
                editor.status = tr("已复制 SSH 配置", "SSH configuration copied").into();
            }
            Err(e) => editor.status = e.to_string(),
        }
    }
    listen.is_some()
}
