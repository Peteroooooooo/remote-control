//! rcY preferences use the lobby's paired-device snapshot. Opening the
//! settings page never dials a peer.
use super::*;
use crate::{
    files::browser,
    rcy::{self, Config, Edge, Scene},
};
use std::path::Path;

fn peer_selector(ui: &mut egui::Ui, snap: &Snap, label: &str, current: &mut String) {
    let devices = snap.devs.iter().filter(|d| d.listed && !d.phone);
    let display = |d: &Dev| format!("{} · {}", d.name, d.id.fmt_short());
    let off = tr("停用", "Off");
    let selected = devices.clone().find(|d| d.id.to_string() == *current).map(display).unwrap_or_else(|| {
        if current.is_empty() {
            off.into()
        } else {
            format!("{} · {}", tr("设备不可用", "Unavailable"), current.chars().take(10).collect::<String>())
        }
    });
    ui.horizontal(|ui| {
        ui.add_sized([118., 22.], egui::Label::new(label));
        egui::ComboBox::from_id_salt(label)
            .width(ui.available_width().min(310.))
            .truncate()
            .selected_text(selected)
            .show_ui(ui, |ui| {
                ui.selectable_value(current, String::new(), off);
                for d in devices {
                    ui.selectable_value(current, d.id.to_string(), display(d)).on_hover_text(d.id.to_string());
                }
            });
    });
}

fn notify_viewers(_key: &Path) {
    #[cfg(target_os = "macos")]
    super::super::tray::reload_hotkeys();
    #[cfg(windows)]
    {
        use crate::hotkeys::win;
        use windows::Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::WindowsAndMessaging::PostMessageW,
        };
        let hash = win::profile_hash(_key);
        let msg = win::wm_reload_hotkeys();
        if msg != 0 {
            for hwnd in win::enum_session_windows(hash) {
                if let Err(e) = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(hash as isize)) } {
                    crate::log!("rcY: notify viewer: {e}");
                }
            }
        }
    }
}

#[cfg(windows)]
fn show_lock_warning(ctx: &egui::Context, key: &Path) {
    if backend::PREVIEW { return; }
    let path = crate::privacy::lock_warning_path(key);
    let id = egui::Id::new(("privacy-lock-warning", &path));
    let now = std::time::Instant::now();
    let (next, mut show) = ctx.data_mut(|d| d.get_temp::<(std::time::Instant, bool)>(id)).unwrap_or((now, false));
    if now >= next {
        show = path.is_file();
        ctx.data_mut(|d| d.insert_temp(id, (now + std::time::Duration::from_secs(3), show)));
    }
    if !show { return; }
    egui::Window::new(tr("隐私屏安全警告", "Privacy screen warning"))
        .collapsible(false).resizable(false).default_width(360.).show(ctx, |ui| {
            ui.colored_label(ui.visuals().error_fg_color, tr(
                "隐私屏异常恢复时未能确认 Windows 已锁定。现场人员可能看到了桌面，请立即检查本机。",
                "Windows lock was not confirmed during privacy screen recovery. Your desktop may have been visible. Check this computer now.",
            ));
            if ui.button(tr("我已知晓", "Acknowledge")).clicked() {
                if let Err(e) = std::fs::remove_file(&path) {
                    crate::log!("privacy: cannot acknowledge warning: {e}");
                }
                ctx.data_mut(|d| d.remove::<(std::time::Instant, bool)>(id));
            }
        });
}

pub(super) fn scene_menu(ui: &mut egui::Ui) {
    let summary = rcy::scene_summary();
    let controls = rcy::manager::controls();
    let title = one_line(ui, &summary, font(12.), pal().text2, (ui.available_width() - 30.).max(60.));
    ui.menu_button(title, |ui| {
        ui.label(&summary);
        if controls.listening.is_some() { ui.label(controls.ssh_detail()); }
        ui.label(rcy::scenes::status().describe());
        for message in controls.errors.iter().filter(|s| !s.is_empty()) {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        ui.separator();
        if ui.add_enabled(!backend::PREVIEW, egui::Button::new(controls.kvm_action())).clicked() {
            rcy::manager::toggle(Scene::DormKvm);
            ui.close();
        }
        if ui.add_enabled(!backend::PREVIEW && controls.has_wsl_peer, egui::Button::new(controls.ssh_action())).clicked() {
            rcy::manager::toggle(Scene::WslSsh);
            ui.close();
        }
    }).response.on_hover_text(summary);
}

type Detection = std::sync::Arc<std::sync::Mutex<Option<(Vec<String>, Vec<String>)>>>;

#[derive(Clone)]
struct Editor {
    original: Config,
    draft: Config,
    cache: rcy::ConfigCache,
    next_check: std::time::Instant,
    status: String,
    listen: String,
    probe: Option<Detection>,
}

impl Editor {
    fn load(key: &Path) -> anyhow::Result<Self> {
        let mut cache = rcy::ConfigCache::default();
        let original = cache.changed(key)?.unwrap_or_default();
        Ok(Self {
            listen: original.wsl_listen.to_string(), probe: None,
            draft: original.clone(), original, cache, status: String::new(),
            next_check: std::time::Instant::now() + std::time::Duration::from_secs(1),
        })
    }

    fn reload(&mut self, key: &Path) -> anyhow::Result<()> {
        if std::time::Instant::now() >= self.next_check {
            self.next_check = std::time::Instant::now() + std::time::Duration::from_secs(1);
            if let Some(latest) = self.cache.changed(key)? {
                if self.listen == self.original.wsl_listen.to_string() { self.listen = latest.wsl_listen.to_string(); }
                self.draft = self.draft.merge(&self.original, &latest)?;
                self.original = latest;
            }
        }
        Ok(())
    }
}

fn network_list(ui: &mut egui::Ui, label: &str, entries: &mut Vec<String>) {
    ui.horizontal(|ui| {
        ui.add_sized([118., 22.], egui::Label::new(label));
        let mut lines = entries.join("\n");
        if ui.add(egui::TextEdit::multiline(&mut lines)
            .hint_text(tr("每行一项，留空不限", "One per line, blank for any")).desired_rows(2).desired_width(310.)).changed() {
            *entries = if lines.is_empty() { Vec::new() } else { lines.split('\n').map(str::to_owned).collect() };
        }
    });
}

fn network_editor(ui: &mut egui::Ui, c: &mut Config, probe: &mut Option<Detection>, status: &mut String) {
    ui.label(rcy::scenes::status().describe());
    let controls = rcy::manager::controls();
    if controls.listening.is_some() {
        ui.label(controls.ssh_detail());
    } else if controls.wsl && !controls.errors[1].is_empty()
        && ui.button(tr("立即重试 WSL SSH 监听", "Retry WSL SSH listener now")).clicked()
    {
        rcy::manager::retry_ssh();
    }
    for message in controls.errors.iter().filter(|s| !s.is_empty()) {
        ui.colored_label(ui.visuals().error_fg_color, message);
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    network_list(ui, tr("宿舍 SSID", "Dorm SSIDs"), &mut c.dorm_ssids);
    network_list(ui, tr("网关 MAC", "Gateway MACs"), &mut c.dorm_gateway_macs);
    let waiting = probe.as_ref().is_some_and(|p| p.lock().unwrap().is_none());
    if ui.add_enabled(!waiting, egui::Button::new(tr("探测当前网络", "Detect network"))).clicked() {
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
    if waiting { ui.spinner(); }
    if let Some(probe) = probe && let Some((ssids, macs)) = probe.lock().unwrap().as_ref() {
        #[cfg(target_os = "macos")]
        if ssids.is_empty() {
            ui.weak(tr("未读取到 Wi-Fi 名称，请检查系统定位服务权限", "No SSID available. Check Location Services permission."));
        }
        if macs.is_empty() { ui.weak(tr("邻居表中没有物理网关 MAC", "No cached physical gateway MAC")); }
        ui.horizontal_wrapped(|ui| {
            for (label, detected, list) in [("SSID", ssids, &mut c.dorm_ssids), ("MAC", macs, &mut c.dorm_gateway_macs)] {
                for value in detected {
                    if ui.add_enabled(!list.contains(value), egui::Button::new(format!("+ {label} {value}"))).clicked() {
                        list.push(value.clone());
                    }
                }
            }
        });
    }
}

pub(super) fn settings(ui: &mut egui::Ui, backend: &super::super::backend::Backend, snap: &Snap) {
    let key = backend.profile_key();
    ui.add_space(8.);
    egui::CollapsingHeader::new(rcy::scene_summary()).id_salt("rcy-settings").show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.;
        let id = ui.id().with(key);
        let mut editor = match ui.data_mut(|d| d.get_temp::<Editor>(id)) {
            Some(state) => state,
            None => match Editor::load(key) {
                Ok(state) => state,
                Err(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, e.to_string());
                    return;
                }
            },
        };
        if let Err(e) = editor.reload(key) { editor.status = e.to_string(); }
        let c = &mut editor.draft;
        peer_selector(ui, snap, tr("宿舍双机 KVM", "Dorm KVM"), &mut c.kvm_auto_peer);
        peer_selector(ui, snap, tr("WSL SSH 隧道", "WSL SSH tunnel"), &mut c.wsl_tunnel_peer);
        ui.checkbox(&mut c.kvm_enabled, tr("允许宿舍双机 KVM", "Allow Dorm KVM"));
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
        ui.checkbox(&mut c.wsl_tunnel_enabled, tr("选择设备后启动 WSL 隧道", "Start WSL tunnel for selected peer"));
        ui.horizontal(|ui| {
            ui.label(tr("本机监听地址", "Local listener"));
            ui.add(egui::TextEdit::singleline(&mut editor.listen).desired_width(190.));
        });
        let listen = editor.listen.parse::<std::net::SocketAddr>().ok()
            .filter(|a| a.ip().is_loopback() && a.port() > 0);
        if let Some(addr) = listen {
            c.wsl_listen = addr;
        } else {
            ui.colored_label(ui.visuals().error_fg_color, tr("请输入回环地址和非零端口", "Enter a loopback address and nonzero port"));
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
                tr("专用发行版空闲时关停（结束所有进程）", "Stop dedicated distro when idle (ends all processes)"),
            );
            if c.wsl_dedicated {
                ui.add(
                    egui::DragValue::new(&mut c.wsl_idle_shutdown_secs)
                        .suffix(tr(" 秒（0 为永不）", " s idle (0 = never)")),
                );
            }
        }
        ui.separator();
        ui.strong(tr("远程桌面", "Remote desktop"));
        #[cfg(windows)]
        ui.checkbox(
            &mut c.capture_system_keys,
            tr("捕获系统快捷键（关闭后使用本机输入法）", "Capture system shortcuts (turn off for local IME)"),
        );
        #[cfg(target_os = "macos")]
        {
            ui.checkbox(
                &mut c.mac_local_ime,
                tr("用本机输入法组字并发送文字", "Compose and send text with the local input method"),
            );
            ui.checkbox(
                &mut c.capture_system_keys,
                tr("聚焦时捕获 ⌘Tab 和 ⌘空格（⌃⌘Esc 释放）", "Capture ⌘Tab and ⌘Space while focused (⌃⌘Esc releases input)"),
            );
            ui.checkbox(
                &mut c.smart_mac_keys,
                tr("向非 Mac 设备发送智能 ⌘ 快捷键", "Smart ⌘ shortcuts for non-Mac hosts"),
            );
            ui.checkbox(
                &mut c.smart_windows_keys,
                tr("Windows 控制本机时，终端中的 Ctrl+C 发送中断",
                    "Keep Ctrl+C as interrupt in terminals when controlled from Windows"),
            );
            if c.smart_mac_keys {
                ui.weak(tr(
                    "⌘C 发送 Ctrl+C，在终端可能中断程序。单按 ⌘ 发送 Win 键。",
                    "⌘C sends Ctrl+C and may interrupt a terminal. Tap ⌘ for Win.",
                ));
            }
        }
        ui.checkbox(
            &mut c.match_display,
            tr(
                "首次连接匹配本机缩放，虚拟屏同时匹配分辨率和刷新率",
                "Match scale on first connection, plus resolution and refresh rate on virtual displays",
            ),
        );
        ui.add(egui::Slider::new(&mut c.clipboard_mib, 1..=256).text(tr("剪贴板 (MiB)", "Clipboard (MiB)")));
        ui.separator();
        ui.strong(tr("文件与目录", "Files and folders"));
        ui.horizontal(|ui| {
            ui.label(tr("拖拽上传至", "Drop destination"));
            ui.selectable_value(&mut c.drop_target_dir, "Downloads".into(), tr("下载", "Downloads"));
            ui.selectable_value(&mut c.drop_target_dir, "Desktop".into(), tr("桌面", "Desktop"));
        });
        ui.checkbox(&mut c.drop_copy_remote_path, tr("上传成功后复制远端路径", "Copy remote path after upload"));
        if ui.checkbox(
            &mut c.sync_receive,
            tr("允许接收目录同步（立即生效）", "Receive folder sync (applies immediately)"),
        ).changed() {
            match Config::update(key, |cfg| cfg.sync_receive = c.sync_receive) {
                Ok(_) => editor.original.sync_receive = c.sync_receive,
                Err(e) => {
                    c.sync_receive = editor.original.sync_receive;
                    editor.status = e.to_string();
                }
            }
        }
        ui.add(egui::TextEdit::singleline(&mut c.sync_root_dir).desired_width(f32::INFINITY)
            .hint_text(tr("自定义同步接收目录（绝对路径，留空使用默认值）", "Sync receive folder (absolute path, blank for default)")));
        crate::files::sync::panel(ui, key, || backend.scene_query(),
            |ui, peer| peer_selector(ui, snap, tr("目标设备", "Destination"), peer),
            |peer| snap.devs.iter().find(|d| d.listed && !d.phone && d.id.to_string() == peer)
                .map(|d| d.name.clone()).filter(|name| !name.is_empty()),
            |ui| card_files::start_picker(ui, true),
        );
        ui.separator();
        let mut reload = false;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(listen.is_some(), egui::Button::new(tr("保存 rcY 设置", "Save rcY"))).clicked() {
                c.dorm_ssids.retain(|s| !s.is_empty());
                c.dorm_gateway_macs = c.dorm_gateway_macs.iter().map(|s| s.trim().to_ascii_lowercase().replace('-', ":"))
                    .filter(|s| !s.is_empty()).collect();
                editor.status = match c.save_changes(key, &editor.original) {
                    Ok(saved) => {
                        *c = saved.clone();
                        editor.listen = saved.wsl_listen.to_string();
                        editor.original = saved;
                        rcy::manager::reload();
                        notify_viewers(key);
                        tr("已保存", "Saved").into()
                    }
                    Err(e) => e.to_string(),
                };
            }
            reload = ui.button(tr("重新读取", "Reload")).clicked();
            ui.label(&editor.status);
        });
        ui.data_mut(|d| {
            if reload {
                d.remove::<Editor>(id);
            } else {
                d.insert_temp(id, editor);
            }
        });
    });
}

// The generic hosting flag also covers terminals and file transfers. Only
// report established viewer sessions as desktops from the lobby.
pub(super) fn report_desktop(backend: &Backend) {
    let active =
        backend.sessions().values().any(|(_, s)| matches!(s.state, SessionState::Connected | SessionState::Paused));
    rcy::set_scene(Scene::RemoteDesktop, active);
}

impl App {
    pub(super) fn rcy_actions(&mut self, ui: &mut egui::Ui, d: &Dev, online: bool) {
        if menu_item_enabled(
            ui,
            Some(ic::FOLDER),
            tr("浏览远端目录", "Browse remote files"),
            None,
            false,
            false,
            online,
        )
        .clicked()
        {
            ui.close();
            if backend::PREVIEW {
                self.b.preview_only();
            } else {
                self.browser = Some(browser::Browser::new(d.id, &d.name, self.b.profile_key()));
            }
        }
        if d.platform == rc_proto::proto::PLATFORM_WINDOWS
            && menu_item(ui, Some(ic::COPY), tr("复制 WSL SSH 配置", "Copy WSL SSH config"), None, false, false)
                .clicked()
        {
            ui.close();
            // Never interpolate an untrusted device name into an SSH command.
            match crate::term::wsl::ssh_config(&d.id.to_string()) {
                Ok(config) => {
                    ui.ctx().copy_text(config);
                    self.toast(Tone::Ok, tr("已复制 WSL SSH 配置", "WSL SSH config copied"));
                }
                Err(e) => self.toast(Tone::Err, format!("{e:#}")),
            }
        }
    }

    pub(super) fn rcy_panel(&mut self, ctx: &egui::Context, snap: &Snap) {
        #[cfg(windows)]
        show_lock_warning(ctx, self.b.profile_key());
        if let Some(peer) = self.b.take_browser()
            && let Some(d) = snap.devs.iter().find(|d| d.listed && !d.phone && d.id == peer)
        {
            self.browser = Some(browser::Browser::new(peer, &d.name, self.b.profile_key()));
        }
        if self.host_only
            || self.browser.as_ref().is_some_and(|b| !snap.devs.iter().any(|d| d.id == b.peer && d.listed && !d.phone))
        {
            self.browser = None;
        }
        let Some(panel) = &mut self.browser else { return };
        let backend = self.b.clone();
        if !browser::panel(ctx, panel, move || backend.request("term-proxy"), card_files::start_picker, card_files::take_drop) {
            self.browser = None;
        }
    }
}
