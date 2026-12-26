//! rcY preferences use the lobby's paired-device snapshot. Opening the
//! settings page never dials a peer.
use super::*;
use crate::rcy::{self, Config, Edge, Scene};
use std::{path::Path, sync::mpsc::{self, TryRecvError}};

fn peer_selector(ui: &mut egui::Ui, snap: &Snap, label: &str, current: &mut String) {
    select_peer(ui, snap, |_| true, label, current);
}

fn select_peer(ui: &mut egui::Ui, snap: &Snap, accepts: impl Fn(&Dev) -> bool + Clone, label: &str, current: &mut String) {
    let devices = snap.devs.iter().filter(|d| d.listed && !d.phone && accepts(d));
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
pub(super) fn show_lock_warning(ctx: &egui::Context, key: &Path) {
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
            rcy::manager::toggle(Scene::Kvm);
            ui.close();
        }
        if ui.add_enabled(!backend::PREVIEW && controls.has_wsl_peer, egui::Button::new(controls.ssh_action())).clicked() {
            rcy::manager::toggle(Scene::WslSsh);
            ui.close();
        }
    }).response.on_hover_text(summary);
}

type Detection = std::sync::Arc<std::sync::Mutex<Option<(Vec<String>, Vec<String>)>>>;

type Reply<T> = Arc<Mutex<mpsc::Receiver<anyhow::Result<T>>>>;

#[derive(Clone, Default)]
struct Editor {
    original: Config,
    draft: Config,
    loaded: bool,
    cache: rcy::ConfigCache,
    next_check: Option<Instant>,
    reading: Option<Reply<(rcy::ConfigCache, Option<Config>)>>,
    pending: Option<Reply<Config>>,
    status: String,
    listen: String,
    probe: Option<Detection>,
}

impl Editor {
    fn merge(&mut self, latest: Config) -> anyhow::Result<()> {
        if !self.loaded || self.listen == self.original.wsl_listen.to_string() {
            self.listen = latest.wsl_listen.to_string();
        }
        self.draft = self.draft.merge(&self.original, &latest)?;
        self.original = latest;
        self.loaded = true;
        Ok(())
    }

    // A profile can live on a network volume. Even metadata and initial
    // reads belong on the backend queue. Keep unsaved fields during refresh.
    fn refresh(&mut self, backend: &Backend, ctx: &egui::Context) -> anyhow::Result<()> {
        if let Some(rx) = &self.reading {
            let result = rx.lock().unwrap().try_recv();
            if matches!(result, Err(TryRecvError::Empty)) {
                ctx.request_repaint_after(Duration::from_millis(100));
                return Ok(());
            }
            self.reading = None;
            let (cache, latest) = result??;
            if let Some(latest) = latest {
                self.merge(latest)?;
            }
            self.cache = cache;
        }
        let now = Instant::now();
        if self.next_check.is_none_or(|next| now >= next) {
            self.next_check = Some(now + Duration::from_secs(1));
            let (tx, rx) = mpsc::channel();
            let mut cache = self.cache.clone();
            let repaint = ctx.clone();
            if backend.enqueue(move |b| {
                let result = cache.changed(b.profile_key()).map(|cfg| (cache, cfg));
                let _ = tx.send(result);
                repaint.request_repaint();
            }) {
                self.reading = Some(Arc::new(Mutex::new(rx)));
            }
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        Ok(())
    }

    fn save(&mut self, backend: &Backend, ctx: &egui::Context, panel: &str) {
        let mut draft = self.draft.clone();
        if panel == "kvm" {
            draft.trusted_ssids.retain(|s| !s.is_empty());
            draft.trusted_gateway_macs = draft.trusted_gateway_macs.iter()
                .map(|s| s.trim().to_ascii_lowercase().replace('-', ":")).filter(|s| !s.is_empty()).collect();
        }
        let (tx, rx) = mpsc::channel();
        let original = self.original.clone();
        let ctx = ctx.clone();
        if backend.enqueue(move |b| {
            let key = b.profile_key();
            let result = draft.save_changes(key, &original);
            if result.is_ok() {
                rcy::manager::reload();
                notify_viewers(key);
            }
            let _ = tx.send(result);
            ctx.request_repaint();
        }) {
            self.reading = None; // A queued read predates this write.
            self.pending = Some(Arc::new(Mutex::new(rx)));
            self.status = tr("正在保存…", "Saving…").into();
        }
    }
}

// Plugins keep their own draft. Each save merges only changed fields into
// the latest profile, including updates made by another plugin or the tray.
#[path = "../../../../../plugins/kvm/host/settings.rs"]
mod kvm;
#[path = "../../../../../plugins/ssh/host/settings.rs"]
mod ssh;
#[path = "../../../../../plugins/files/host/settings.rs"]
mod files;

struct Card {
    id: &'static str,
    version: &'static str,
    icon: char,
    title: &'static str,
    description: &'static str,
    active: bool,
    edit: fn(&mut egui::Ui, &mut Editor, &Backend, &Snap) -> bool,
}

pub(super) fn extensions(ui: &mut egui::Ui, backend: &Backend, snap: &Snap) {
    for card in [kvm::card(), ssh::card(), files::card()] {
        ui.add_space(12.);
        let id = Id::new(("rcy-plugin", backend.profile_key(), card.id));
        let mut expanded = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_default();
        group(ui, |ui| {
            let c = pal();
            let item = Item::new(Lead::Icon(card.icon), card.title)
                .first(true).desc(card.description).right_width(104.);
            let item = if card.active {
                item.title_badge(tr("已启用", "Enabled"), c.green_tint, c.green)
            } else {
                item.title_badge(tr("已内置", "Built in"), c.fill, c.text2)
            };
            item.show(ui, |ui| {
                if super::plugins::expand_pill_btn(ui, expanded).clicked() {
                    expanded = !expanded;
                    ui.data_mut(|d| d.insert_temp(id, expanded));
                }
            });
            reveal(ui, id.with("drawer"), expanded, 0., |ui| {
                super::plugins::drawer_section(ui, Margin { left: 48, right: 16, top: 10, bottom: 14 }, |ui| {
                    ui.push_id(card.id, |ui| {
                        ui.weak(format!("{} v{}", card.title, card.version));
                        editor(ui, backend, snap, card.id, card.edit);
                    });
                });
            });
        });
    }
}

pub(super) fn settings(ui: &mut egui::Ui, backend: &Backend, snap: &Snap) {
    ui.add_space(8.);
    egui::CollapsingHeader::new(tr("远程桌面与剪贴板", "Remote desktop & clipboard"))
        .id_salt("rcy-settings").show(ui, |ui| editor(ui, backend, snap, "desktop", desktop));
}

fn desktop(ui: &mut egui::Ui, editor: &mut Editor, _: &Backend, _: &Snap) -> bool {
    let c = &mut editor.draft;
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
    true
}

fn editor(
    ui: &mut egui::Ui, backend: &Backend, snap: &Snap, panel: &str,
    render: fn(&mut egui::Ui, &mut Editor, &Backend, &Snap) -> bool,
) {
    let key = backend.profile_key();
    let id = Id::new(("rcy-editor", key, panel));
    ui.spacing_mut().item_spacing.y = 6.;
    if backend::PREVIEW {
        ui.weak(tr("预览模式下无法修改配置", "Settings are read-only in preview."));
        return;
    }
    let mut editor = ui.data(|d| d.get_temp::<Editor>(id)).unwrap_or_default();
    if let Some(pending) = &editor.pending {
        let result = pending.lock().unwrap().try_recv();
        match result {
            Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(100)),
            result => {
                editor.pending = None;
                editor.status = match result {
                    Ok(Ok(saved)) => {
                        editor.listen = saved.wsl_listen.to_string();
                        editor.draft = saved.clone();
                        editor.original = saved;
                        tr("已保存", "Saved").into()
                    }
                    Ok(Err(e)) => e.to_string(),
                    Err(_) => tr("保存任务已停止", "Save worker stopped").into(),
                };
            }
        }
    } else if let Err(e) = editor.refresh(backend, ui.ctx()) {
        editor.status = e.to_string();
    }
    if !editor.loaded {
        if editor.reading.is_some() {
            ui.spinner();
        } else {
            ui.colored_label(ui.visuals().error_fg_color, &editor.status);
        }
        ui.data_mut(|d| d.insert_temp(id, editor));
        return;
    }
    let mut reload = false;
    ui.add_enabled_ui(editor.pending.is_none(), |ui| {
        let valid = render(ui, &mut editor, backend, snap);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if Btn::new(tr("保存设置", "Save settings")).look(Look::Primary).enabled(valid).show(ui).clicked() {
                editor.save(backend, ui.ctx(), panel);
            }
            reload = Btn::new(tr("重新读取", "Reload")).show(ui).clicked();
            ui.label(&editor.status);
        });
    });
    ui.data_mut(|d| {
        if reload { d.remove::<Editor>(id); } else { d.insert_temp(id, editor); }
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
            self.b.open_browser(d);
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
}

#[test]
fn plugin_refresh_preserves_only_unsaved_edits() -> anyhow::Result<()> {
    let mut editor = Editor::default();
    let mut updated = Config::default();
    updated.wsl_listen = "127.0.0.1:2201".parse()?;
    editor.merge(updated.clone())?;
    assert_eq!(editor.listen, "127.0.0.1:2201");
    editor.listen = "127.0.0.".into();
    editor.draft.wsl_tunnel_enabled = !updated.wsl_tunnel_enabled;
    updated.kvm_enabled = true;
    updated.wsl_listen = "127.0.0.1:2202".parse()?;
    editor.merge(updated.clone())?;
    assert_eq!(editor.listen, "127.0.0.");
    assert_eq!(editor.original, updated);
    assert!(editor.draft.kvm_enabled);
    assert_ne!(editor.draft.wsl_tunnel_enabled, updated.wsl_tunnel_enabled);
    Ok(())
}
