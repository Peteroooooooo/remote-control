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

#[derive(Clone)]
struct Editor {
    original: Config,
    draft: Config,
    cache: rcy::ConfigCache,
    next_check: std::time::Instant,
    status: String,
}

impl Editor {
    fn load(key: &Path) -> anyhow::Result<Self> {
        let mut cache = rcy::ConfigCache::default();
        let original = cache.changed(key)?.unwrap_or_default();
        Ok(Self {
            draft: original.clone(), original, cache, status: String::new(),
            next_check: std::time::Instant::now() + std::time::Duration::from_secs(1),
        })
    }

    fn reload(&mut self, key: &Path) -> anyhow::Result<()> {
        if std::time::Instant::now() >= self.next_check {
            self.next_check = std::time::Instant::now() + std::time::Duration::from_secs(1);
            if let Some(latest) = self.cache.changed(key)? {
                self.draft = self.draft.merge(&self.original, &latest)?;
                self.original = latest;
            }
        }
        Ok(())
    }
}

pub(super) fn settings(ui: &mut egui::Ui, key: &Path, snap: &Snap) {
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
                &mut c.smart_mac_keys,
                tr("向非 Mac 设备发送智能 ⌘ 快捷键", "Smart ⌘ shortcuts for non-Mac hosts"),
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
                "首次连接时匹配本机分辨率、DPI 和刷新率",
                "Match local display size, DPI and refresh rate on first connection",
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
        crate::files::sync::panel(ui, key,
            |ui, peer| peer_selector(ui, snap, tr("目标设备", "Destination"), peer),
            |ui| card_files::start_picker(ui, true),
        );
        ui.separator();
        let mut reload = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("保存 rcY 设置", "Save rcY")).clicked() {
                editor.status = match c.save_changes(key, &editor.original) {
                    Ok(saved) => {
                        *c = saved.clone();
                        editor.original = saved;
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
