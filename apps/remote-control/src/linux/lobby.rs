//! Linux lobby. Device state, trust and connection-code parsing belong to Node;
//! incoming desktop/audio prompts are local, single-use and default to decline.
#[path = "../lobby/ui/card_files.rs"]
mod card_files;

use crate::{
    files::api::{FileCommand, FileTransferHandle, FileUiEvent, TransferSnapshot, TransferState},
    host,
    i18n::tr,
    lobby_ui as kit,
    node::Node,
    theme::{ThemeAxes, ThemeStyle},
    view::gui::{self, Wake},
};
use egui::{Align, Color32, FontId, Frame, Layout, Margin, RichText, Stroke, TextEdit, UiBuilder, pos2, vec2};
use anyhow::{Result, ensure};
use clap::Args;
use iroh::EndpointId;
use ksni::blocking::TrayMethods;
use std::{
    collections::HashMap,
    path::PathBuf,
    process::{Child, Command},
    sync::mpsc,
    time::{Duration, Instant},
};
use winit::{event::WindowEvent, event_loop::EventLoopProxy, window::Window};

#[derive(Default, Args)]
pub struct LobbyArgs {
    #[arg(long)]
    key: Option<PathBuf>,
    #[arg(long)]
    no_lan: bool,
    /// End this lobby automatically (for graphical smoke tests).
    #[arg(long, hide = true)]
    seconds: Option<u64>,
}

struct Tray(EventLoopProxy<Wake>);
impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "remote-control".into()
    }
    fn icon_name(&self) -> String {
        "computer".into()
    }
    fn title(&self) -> String {
        tr("远程控制", "Remote Control").into()
    }
    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.0.send_event(Wake::Show);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: tr("打开远程控制", "Open Remote Control").into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.0.send_event(Wake::Show);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: tr("退出大厅", "Quit lobby").into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.0.send_event(Wake::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn run(args: LobbyArgs) -> Result<()> {
    let key = args.key.clone().unwrap_or_else(crate::net::default_key_path);
    crate::i18n::init_from_key(&key);
    let runtime = crate::runtime()?;
    let node = runtime.block_on(crate::headless::start(
        args.key.clone(),
        vec![],
        !args.no_lan,
    ))?;
    let deadline = args
        .seconds
        .and_then(|s| Instant::now().checked_add(Duration::from_secs(s)));
    let mut tray = None;
    let result = gui::run(tr("远程控制", "Remote Control").into(), [940., 624.], |proxy| {
        // GNOME may not have a StatusNotifier watcher. Never hide the only
        // available control surface on close when the tray is unavailable.
        tray = Tray(proxy.clone()).spawn().ok();
        let tray_available = tray.is_some();
        host::lobby_visible(true);
        let (tx, file_events) = mpsc::channel();
        let repaint = proxy;
        let file_worker = node.file_worker(move |event| {
            if tx.send(event).is_ok() { let _ = repaint.send_event(Wake::Repaint); }
        });
        Ok(Box::new(Lobby {
            key: args.key,
            node: node.clone(),
            deadline,
            request: None,
            code: String::new(),
            incoming: String::new(),
            message: String::new(),
            snapshot: String::new(),
            refresh: Instant::now(),
            children: Vec::new(),
            file_worker,
            file_events,
            file_picker: None,
            text_send: None,
            incoming_text: None,
            file_jobs: HashMap::new(),
            save_dir_edit: None,
            next_files: Instant::now(),
            page: Page::Devices,
            name_draft: None,
            relay_draft: String::new(),
            theme_axes_draft: None,
            skill_state: crate::term::skill_state(),
            tray_available,
        }))
    });
    host::lobby_visible(false);
    drop(tray);
    runtime.block_on(node.stop());
    runtime.shutdown_timeout(Duration::from_secs(2));
    result
}

struct Lobby {
    key: Option<PathBuf>,
    node: Node,
    deadline: Option<Instant>,
    request: Option<(host::Request, Instant)>,
    code: String,
    incoming: String,
    message: String,
    snapshot: String,
    refresh: Instant,
    children: Vec<Child>,
    file_worker: FileTransferHandle,
    file_events: mpsc::Receiver<FileUiEvent>,
    file_picker: Option<(EndpointId, card_files::PickResult)>,
    text_send: Option<card_files::TextSendModal>,
    incoming_text: Option<(String, String)>,
    file_jobs: HashMap<EndpointId, Vec<TransferSnapshot>>,
    save_dir_edit: Option<String>,
    next_files: Instant,
    page: Page,
    name_draft: Option<String>,
    relay_draft: String,
    theme_axes_draft: Option<ThemeAxes>,
    skill_state: crate::term::SkillState,
    tray_available: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Devices,
    Settings,
}

#[derive(Clone)]
struct Info {
    shown_name: String,
    set_name: String,
    public: bool,
    lan: bool,
    boot: bool,
    language: String,
    host_only: bool,
    theme: String,
    axes: ThemeAxes,
    save_dir: String,
    primary: bool,
}

impl Default for Info {
    fn default() -> Self {
        Self {
            shown_name: String::new(),
            set_name: String::new(),
            public: true,
            lan: true,
            boot: true,
            language: "auto".into(),
            host_only: false,
            theme: "auto".into(),
            axes: ThemeAxes::DEFAULT,
            save_dir: String::new(),
            primary: false,
        }
    }
}

fn parse_info(body: &str) -> Info {
    let mut i = Info::default();
    if let Some(s) = body.lines().find_map(|l| l.strip_prefix("settings\t")) {
        let f: Vec<&str> = s.split('\t').collect();
        let g = |n: usize| f.get(n).copied().unwrap_or("");
        i.shown_name = g(0).into();
        i.set_name = g(1).into();
        i.public = g(2) != "0";
        i.lan = g(3) != "0";
        i.boot = g(4) != "0";
        i.language = g(7).into();
        i.host_only = g(8) == "1";
        i.theme = g(9).into();
        i.axes = ThemeAxes::parse(g(11)).unwrap_or_default();
        i.save_dir = g(13).into();
        i.primary = g(14) == "1";
    }
    i
}

struct RelayRow {
    urls: String,
    state: String,
    _via: String,
    ms: Option<u32>,
}

fn parse_relays(body: &str) -> Vec<RelayRow> {
    body.lines()
        .filter_map(|l| l.strip_prefix("relay\t"))
        .map(|s| {
            let f: Vec<&str> = s.split('\t').collect();
            RelayRow {
                urls: f.first().copied().unwrap_or("").into(),
                state: f.get(1).copied().unwrap_or("wait").into(),
                _via: f.get(2).copied().unwrap_or("").into(),
                ms: f.get(3).and_then(|m| m.parse().ok()),
            }
        })
        .collect()
}

fn relay_host(urls: &str) -> String {
    let first = urls.split(',').next().unwrap_or("").trim();
    let rest = first.strip_prefix("https://").or_else(|| first.strip_prefix("http://")).unwrap_or(first);
    let host = rest.split('/').next().unwrap_or(rest);
    if host.is_empty() { first.chars().take(48).collect() } else { host.to_string() }
}

fn relay_status(state: &str) -> (&'static str, Color32) {
    match state {
        "home" => ("主用 · 在线", Color32::from_rgb(0x30, 0xd1, 0x58)),
        "on" => ("在线", Color32::from_rgb(0x30, 0xd1, 0x58)),
        "pdown" => ("主用不可达", Color32::from_rgb(0xff, 0xb3, 0x40)),
        "down" => ("不可达", Color32::from_rgb(0xff, 0x45, 0x3a)),
        "fail" => ("同步失败", Color32::from_rgb(0xff, 0x45, 0x3a)),
        _ => ("检测中", Color32::from_rgb(0x7d, 0x81, 0x90)),
    }
}

fn response(raw: &str) -> Result<&str> {
    let Some(text) = raw.strip_prefix("ok\t") else {
        anyhow::bail!(
            "{}",
            raw.strip_prefix("err\t").unwrap_or("Invalid node reply")
        );
    };
    Ok(text.trim_end_matches(['\r', '\n']))
}

fn host_only_field(snapshot: &str) -> Option<&str> {
    snapshot.lines().find_map(|line| line.strip_prefix("settings\t"))
        .and_then(|settings| settings.split('\t').nth(8))
}

fn host_only_enabled(snapshot: &str) -> bool {
    host_only_field(snapshot) == Some("1")
}

fn file_controls_enabled(snapshot: &str) -> bool {
    host_only_field(snapshot) == Some("0")
}

fn active_code_token<'a>(snapshot: &'a str, code: &str) -> Option<&'a str> {
    snapshot.strip_prefix("ok\t")?.lines().find_map(|line| {
        let mut row = line.strip_prefix("code\t")?.split('\t');
        let token = row.next()?;
        (row.nth(1) == Some(code)).then_some(token)
    })
}

fn lan_discovery_enabled(snapshot: &str) -> bool {
    snapshot.lines().find_map(|line| line.strip_prefix("settings\t"))
        .and_then(|settings| settings.split('\t').nth(3)) != Some("0")
}

fn text_target_online(snapshot: &str, id: EndpointId) -> Option<bool> {
    if !file_controls_enabled(snapshot) { return None; }
    let prefix = format!("dev\t{id}\t");
    let row = snapshot.lines().find_map(|line| line.strip_prefix(&prefix))?;
    let mut fields = row.split('\t');
    let listed = fields.next()? == "1";
    let auto = fields.next()? == "1";
    let online = fields.nth(1)? == "online"; // skip the "met" column
    (online || listed && auto).then_some(online)
}

#[cfg(test)]
#[test]
fn host_only_follows_linux_settings() {
    let settings = |value| format!("settings\tPC\t-\t0\t0\t0\t0\t0\tzh\t{value}\tdark\n");
    assert!(!host_only_enabled(&settings(0)));
    assert!(host_only_enabled(&settings(1)));
    assert!(!host_only_enabled("me\tPC\n"));
    assert!(!file_controls_enabled("me\tPC\n"));
}

#[cfg(test)]
#[test]
fn active_code_matches_only_successful_linux_snapshots() {
    let snapshot = "ok\tme\tPC\ncode\tfirst\t7\trc1other\ncode\tsecond\t1\trc1mine\n";
    assert_eq!(active_code_token(snapshot, "rc1mine"), Some("second"));
    assert_eq!(active_code_token(snapshot, "rc1expired"), None);
    assert_eq!(active_code_token("ok\tme\tPC\n", "rc1mine"), None);
    assert_eq!(active_code_token("err\tbusy\ncode\tsecond\t1\trc1mine\n", "rc1mine"), None);
}

#[cfg(test)]
#[test]
fn text_send_follows_linux_device_snapshot() {
    let id = iroh::SecretKey::generate().public();
    let snap = |row: &str| format!("settings\tPC\t-\t0\t0\t0\t0\t0\tzh\t0\ndev\t{id}\t{row}\n");
    assert_eq!(text_target_online(&snap("1\t0\tlan\tonline"), id), Some(true));
    assert_eq!(text_target_online(&snap("1\t0\tlan\toffline"), id), None);
    assert_eq!(text_target_online(&snap("1\t1\tlan\toffline"), id), Some(false));
    assert_eq!(text_target_online(&snap("1\t1\tlan\tonline"), id), Some(true));
    assert_eq!(text_target_online("", id), None);
}

impl Lobby {
    fn file_request(&mut self, command: FileCommand) {
        if let Err(e) = self.file_worker.request(command) {
            self.message = e.to_string();
        }
    }

    fn launch(&mut self, id: EndpointId, watch: bool) -> Result<()> {
        let raw = self.node.request(&format!("dial\t{id}"));
        let fields: Vec<_> = response(&raw)?.split('\t').collect();
        ensure!(fields.len() >= 4, "Missing dial plan");
        let mut child = Command::new(std::env::current_exe()?);
        child.arg("view").arg(id.to_string());
        for (list, flag) in fields.iter().take(3).zip(["--addr", "--via", "--relay"]) {
            for item in list.split(',').filter(|s| !s.is_empty()) {
                child.arg(format!("{flag}={item}"));
            }
        }
        if fields[3] == "0" {
            child.arg("--no-public");
        }
        if watch {
            child.arg("--view-only");
        }
        if let Some(key) = &self.key {
            child.arg("--key").arg(key);
        }
        self.children.push(child.spawn()?);
        Ok(())
    }
    fn request(&mut self, command: &str) {
        let raw = self.node.request(command);
        self.message = match response(&raw) {
            Ok(_) => tr("已更新", "Request accepted by the local node").into(),
            Err(e) => e.to_string(),
        };
        self.refresh = Instant::now();
    }
    fn answer(&mut self, allow: bool) {
        if let Some((r, _)) = self.request.take() {
            let _ = r.reply.send(allow);
        }
    }
}

impl Drop for Lobby {
    fn drop(&mut self) {
        self.answer(false);
    }
}
impl gui::App for Lobby {
    fn finished(&self) -> bool {
        self.deadline.is_some_and(|d| Instant::now() >= d)
    }
    fn event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        // With a tray icon, closing the window hides it there so the node
        // stays online; without one, close exits as before (never trap the
        // user with no way back).
        if matches!(event, WindowEvent::CloseRequested) && self.tray_available {
            window.set_visible(false);
            return true;
        }
        false
    }
    fn poll(&mut self, w: &Window) {
        if w.is_visible() == Some(false) {
            self.next_files = Instant::now();
        }
        if let Some((peer, picker)) = &self.file_picker {
            match picker.try_recv() {
                Ok(result) => {
                    let peer = *peer;
                    self.file_picker = None;
                    match result {
                        Ok(sources) if !sources.is_empty() => self.file_request(FileCommand::Send { peer, sources }),
                        Ok(_) => {}
                        Err(e) => self.message = e.to_string(),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.file_picker = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let text = if self.incoming_text.is_none() { self.node.take_text() } else { None };
        for event in self.file_events.try_iter().chain(text) {
            match event {
                FileUiEvent::Text { from, text } => self.incoming_text = Some((from, text)),
                FileUiEvent::Jobs { peer, jobs } => {
                    let previous = self.file_jobs.entry(peer).or_default();
                    if jobs.iter().any(|j| matches!(j.state, TransferState::Complete)
                        && !previous.iter().any(|old| old.id == j.id && matches!(old.state, TransferState::Complete)))
                    {
                        self.message = tr("已送达", "Delivered").into();
                    }
                    *previous = jobs;
                }
                FileUiEvent::Error { message, .. } => self.message = message,
            }
            w.request_redraw();
        }
        if self
            .request
            .as_ref()
            .is_some_and(|(q, _)| q.reply.is_closed())
        {
            self.request = None;
            w.request_redraw();
        }
        if self.request.is_none()
            && let Some(req) = host::take_request()
        {
            self.request = Some((req, Instant::now()));
            w.set_visible(true);
            w.set_minimized(false);
            w.request_user_attention(Some(winit::window::UserAttentionType::Critical));
            w.request_redraw();
        }
        if Instant::now() >= self.refresh {
            self.refresh = Instant::now() + Duration::from_millis(600);
            self.snapshot = self.node.request("snapshot");
            if !self.code.is_empty()
                && self.snapshot.starts_with("ok\t")
                && active_code_token(&self.snapshot, &self.code).is_none()
            {
                self.code.clear();
            }
            self.children
                .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
            w.request_redraw();
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, w: &Window) {
        let body = self.snapshot.strip_prefix("ok\t").unwrap_or(&self.snapshot).to_string();
        let info = parse_info(&body);
        let light = info.theme == "light";
        let p = kit::pal(light, info.axes);
        kit::apply(ui.ctx(), light, &p);
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, p.bg);
        let sidebar_w = 188.0;
        let side_rect = egui::Rect::from_min_size(full.min, vec2(sidebar_w, full.height()));
        ui.painter().rect_filled(side_rect, 0.0, p.side);
        ui.painter().vline(side_rect.right(), side_rect.y_range(), Stroke::new(1.0, p.stroke));
        let mut go_page = None;
        ui.scope_builder(UiBuilder::new().max_rect(side_rect.shrink2(vec2(14.0, 18.0))), |ui| {
            ui.label(RichText::new("Remote Control").size(17.0).strong().color(p.text));
            ui.label(RichText::new(tr("Linux 桌面端", "Linux desktop")).size(11.0).color(p.text3));
            ui.add_space(18.0);
            if kit::nav_item(ui, &p, tr("设备", "Devices"), self.page == Page::Devices) {
                go_page = Some(Page::Devices);
            }
            ui.add_space(4.0);
            if kit::nav_item(ui, &p, tr("设置", "Settings"), self.page == Page::Settings) {
                go_page = Some(Page::Settings);
            }
        });
        let footer_rect = egui::Rect::from_min_max(
            pos2(side_rect.left() + 14.0, side_rect.bottom() - 98.0),
            pos2(side_rect.right() - 14.0, side_rect.bottom() - 14.0),
        );
        let relay_count = parse_relays(&body).len();
        ui.scope_builder(UiBuilder::new().max_rect(footer_rect), |ui| {
            let n = crate::sessions::session_count();
            if n > 0 {
                ui.label(RichText::new(format!("{} {}", tr("活跃连接", "Active sessions"), n)).size(12.0).color(p.green));
            }
            ui.label(RichText::new(tr("自建中转", "Private relay")).size(11.0).color(p.text3));
            let relay_text = if relay_count == 0 {
                tr("未配置", "Not configured").to_string()
            } else if info.primary {
                tr("已启用", "Enabled").to_string()
            } else {
                format!("{} {}", relay_count, tr("个", "configured"))
            };
            ui.label(RichText::new(relay_text).size(11.5).color(p.text2));
            ui.add_space(2.0);
            ui.label(RichText::new(format!("v{}", crate::release::APP_VERSION)).size(11.0).color(p.text3));
        });
        if let Some(pg) = go_page {
            self.page = pg;
        }
        let content_rect = egui::Rect::from_min_max(pos2(side_rect.right() + 1.0, full.top()), full.max);
        let inner = content_rect.shrink2(vec2(22.0, 18.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(ui.available_width());
                match self.page {
                    Page::Devices => self.devices_page(ui, w, &body, &info, &p),
                    Page::Settings => self.settings_page(ui, &body, &info, &p),
                }
            });
        });
    }
}

impl Lobby {
    fn notice_banner(&mut self, ui: &mut egui::Ui, p: &kit::Pal) {
        if !self.message.is_empty() {
            kit::card(ui, p, |ui| {
                ui.label(RichText::new(&self.message).size(12.5).color(p.text2));
            });
        }
    }

    fn devices_page(&mut self, ui: &mut egui::Ui, w: &Window, body: &str, info: &Info, p: &kit::Pal) {
        if let Some((r, since)) = &self.request {
            kit::heading(ui, p, &tr("收到连接请求", "Incoming request"), "");
            ui.add_space(6.0);
            let enabled = since.elapsed() >= Duration::from_millis(800) && !r.reply.is_closed();
            let peer = r.peer.clone();
            let purpose = r.purpose.clone();
            let peer_id = r.peer_id;
            kit::card(ui, p, |ui| {
                ui.label(RichText::new(tr("有设备请求控制本机", "A device requests control of this computer")).size(14.0).strong());
                ui.add_space(4.0);
                ui.label(RichText::new(tr("设备", "Device")).size(12.0).color(p.text3));
                ui.label(RichText::new(&peer).font(FontId::monospace(12.5)).color(p.text));
                ui.label(RichText::new(&purpose).size(13.0).color(p.text2));
                ui.add_space(4.0);
                kit::muted(ui, p, tr(
                    "仅在确认是你的设备且预期本次连接时允许。",
                    "Allow only if you recognize this device and expected this request.",
                ));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if kit::button(ui, p, tr("拒绝", "Decline")).clicked() {
                        self.answer(false);
                    }
                    if ui.add_enabled(enabled, egui::Button::new(RichText::new(tr("允许一次", "Allow once")).color(p.on_accent)).fill(p.accent).corner_radius(8.0)).clicked() {
                        self.answer(true);
                    }
                    if let Some(id) = peer_id
                        && ui.add_enabled(enabled, egui::Button::new(RichText::new(tr("总是允许（我的设备）", "Always allow")).color(p.text)).fill(p.btn).corner_radius(8.0)).clicked()
                    {
                        let _ = self.node.request(&format!("auto\t{id}\t1"));
                        self.refresh = Instant::now();
                        self.answer(true);
                    }
                });
            });
            return;
        }
        if let Some(mut m) = self.text_send.take() {
            let online = text_target_online(&self.snapshot, m.id);
            m.offline = online != Some(true);
            let mut send = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
            let modal = egui::Modal::new(egui::Id::new("text_send")).show(ui.ctx(), |ui| {
                ui.set_width(340.);
                ui.add(egui::Label::new(format!("{} {}", tr("发给", "Send to"), m.name)).truncate());
                egui::ScrollArea::vertical().max_height(132.).show(ui, |ui| {
                    let edit = ui.add(egui::TextEdit::multiline(&mut m.body)
                        .id(egui::Id::new("text_send_input")).desired_rows(4).desired_width(f32::INFINITY));
                    if m.focus {
                        edit.request_focus();
                        m.focus = false;
                    }
                });
                let error = m.error();
                if let Some(hint) = error {
                    ui.colored_label(ui.visuals().error_fg_color, hint);
                }
                let enabled = online.is_some() && error.is_none() && !m.body.trim().is_empty();
                send &= enabled;
                ui.horizontal(|ui| {
                    if ui.button(tr("取消", "Cancel")).clicked() {
                        ui.close();
                    }
                    let label = if online.is_none() {
                        tr("不可发送", "Unavailable")
                    } else if m.offline { tr("存入待取", "Queue") } else { tr("发送", "Send") };
                    send |= ui.add_enabled(enabled, egui::Button::new(label)).clicked();
                });
            });
            let cancel = modal.should_close();
            if cancel || send {
                card_files::clear_text_input(ui.ctx());
                if !cancel {
                    self.file_request(FileCommand::SendText { peer: m.id, text: m.body });
                }
            } else {
                self.text_send = Some(m);
            }
        } else {
            card_files::text_card(ui.ctx(), &mut self.incoming_text);
        }

        kit::heading(ui, p, tr("设备", "Devices"), tr("本机与已配对设备", "This computer and paired devices"));
        if !self.message.is_empty() {
            ui.add_space(6.0);
            self.notice_banner(ui, p);
        }
        ui.add_space(10.0);
        let n = crate::sessions::session_count();
        if self.node.file_sessions_active() || n > 0 {
            kit::card(ui, p, |ui| {
                ui.horizontal(|ui| {
                    if n > 0 {
                        let active_text = if crate::i18n::is_en() {
                            format!("{n} active remote session(s)")
                        } else {
                            format!("当前有 {n} 个远程连接")
                        };
                        ui.label(RichText::new(active_text).size(13.0).color(p.green));
                    }
                    if self.node.file_sessions_active() {
                        ui.label(RichText::new(tr("文件传输进行中", "File transfer active")).size(13.0).color(p.amber));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if n > 0 && kit::button(ui, p, tr("断开全部连接", "Disconnect all")).clicked() {
                            let _ = self.node.request("disconnect");
                        }
                        if self.node.file_sessions_active() && kit::button(ui, p, tr("停止文件传输", "Stop transfers")).clicked() {
                            self.node.disconnect_files();
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }

        // This computer: device id, connection code and adding a peer.
        let me = body.lines().find_map(|line| line.strip_prefix("me\t").and_then(|s| s.split('\t').next().map(str::to_owned)));
        kit::card(ui, p, |ui| {
            kit::section_title(ui, p, tr("本机", "This computer"));
            ui.horizontal(|ui| {
                ui.label(RichText::new(&info.shown_name).size(15.0).strong().color(p.text));
                ui.add_space(4.0);
                kit::pill(ui, tr("在线", "Online"), p.green, p.green_bg);
            });
            if let Some(me) = &me {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("设备 ID", "Device ID")).size(12.0).color(p.text3));
                    ui.label(RichText::new(me).font(FontId::monospace(11.0)).color(p.text2));
                    if kit::ghost_button(ui, p, tr("复制 ID", "Copy ID")).clicked() {
                        ui.ctx().copy_text(me.clone());
                    }
                });
            }
            ui.add_space(6.0);
            kit::hairline(ui, p);
            ui.add_space(8.0);
            ui.label(RichText::new(tr("连接码", "Connection code")).size(12.5).strong().color(p.text2));
            kit::muted(ui, p, tr("仅分享给你要配对的设备。", "Share only with the intended peer."));
            ui.add_space(4.0);
            if self.code.is_empty() {
                if kit::primary_button(ui, p, tr("生成连接码", "Create connection code")).clicked() {
                    let reply = self.node.request("code");
                    match response(&reply) {
                        Ok(s) => {
                            self.code = s.into();
                            self.refresh = Instant::now();
                            self.message = tr("已生成连接码，仅分享给你要配对的设备。", "Code created; share it only with the intended peer.").into();
                        }
                        Err(e) => self.message = e.to_string(),
                    }
                }
            } else {
                Frame::new().fill(p.field).corner_radius(8.0).stroke(Stroke::new(1.0, p.stroke)).inner_margin(Margin::same(10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&self.code).font(FontId::monospace(12.5)).color(p.text));
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if kit::button(ui, p, tr("复制连接码", "Copy code")).clicked() {
                        ui.ctx().copy_text(self.code.clone());
                    }
                    if kit::button(ui, p, tr("作废连接码", "Revoke code")).clicked() {
                        let list = self.node.request("snapshot");
                        if let Err(e) = response(&list) {
                            self.message = e.to_string();
                        } else if let Some(token) = active_code_token(&list, &self.code) {
                            let reply = self.node.request(&format!("revoke\t{token}"));
                            match response(&reply) {
                                Ok(_) => {
                                    self.code.clear();
                                    self.message = tr("连接码已作废", "Code revoked").into();
                                }
                                Err(e) => self.message = e.to_string(),
                            }
                        } else {
                            self.code.clear();
                            self.message = tr("连接码已失效", "Code is no longer active").into();
                        }
                    }
                });
            }
        });
        ui.add_space(8.0);
        kit::card(ui, p, |ui| {
            kit::section_title(ui, p, tr("添加设备", "Add device"));
            ui.horizontal(|ui| {
                let edit = ui.add(
                    TextEdit::singleline(&mut self.incoming)
                        .hint_text(tr("粘贴连接码", "Paste a connection code"))
                        .password(true)
                        .desired_width(300.0),
                );
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if kit::primary_button(ui, p, tr("添加设备", "Add device")).clicked() || enter {
                    let input = std::mem::take(&mut self.incoming);
                    if !input.trim().contains(['\n', '\r', '\t']) {
                        self.request(&format!("paste\t{}", input.trim()));
                    } else {
                        self.message = tr("每次只能粘贴一个连接码", "Paste one code only").into();
                    }
                }
            });
        });
        ui.add_space(14.0);

        let host_only = host_only_enabled(body);
        let show_files = file_controls_enabled(body);
        let refresh = show_files && w.is_visible() != Some(false) && Instant::now() >= self.next_files;
        if refresh {
            self.next_files = Instant::now() + Duration::from_secs(5);
        }
        let mut count = 0;
        let mut title_count = 0;
        for row in body.lines() {
            let fields: Vec<_> = row.split('\t').collect();
            if fields.len() >= 11 && fields[0] == "dev" {
                title_count += 1;
            }
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("设备列表", "Devices")).size(16.0).strong().color(p.text));
            ui.label(RichText::new(format!("{title_count}")).size(12.0).color(p.text3));
        });
        ui.add_space(2.0);
        for row in body.lines() {
            let fields: Vec<_> = row.split('\t').collect();
            if fields.len() < 11 || fields[0] != "dev" {
                continue;
            }
            let Ok(id) = fields[1].parse::<EndpointId>() else {
                continue;
            };
            count += 1;
            let online = fields[5] == "online";
            let own = fields[2] == "1" && fields[3] == "1";
            let eligible = online || own;
            let phone = fields.get(11) == Some(&"1");
            if refresh && (eligible || self.file_jobs.get(&id).is_some_and(|jobs| jobs.iter().any(|job| {
                matches!(job.state, TransferState::Queued | TransferState::Running | TransferState::Interrupted)
            }))) {
                self.file_request(FileCommand::Refresh { peer: id });
            }
            let status_text = if online {
                tr("在线", "online").to_string()
            } else if fields[5] == "unreachable" {
                tr("无法连接", "Unreachable").to_string()
            } else if let Some(r) = fields[5].strip_prefix("refused:") {
                r.parse::<u8>().map(crate::meet::refusal_text).unwrap_or_else(|_| tr("对方拒绝了连接", "Connection refused")).to_string()
            } else {
                tr("离线", "offline").to_string()
            };
            let status_color = if online { p.green } else if fields[5] == "checking" { p.amber } else { p.text3 };
            let status_bg = if online { p.green_bg } else if fields[5] == "unreachable" || fields[5].starts_with("refused:") { p.red_bg } else { p.card_hi };
            let card = Frame::new()
                .fill(p.card)
                .corner_radius(12.0)
                .stroke(Stroke::new(1.0, p.stroke))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (dot_rect, _) = ui.allocate_exact_size(vec2(10.0, 18.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_rect.center(), 4.0, status_color);
                        ui.label(RichText::new(fields[9]).size(14.0).strong().color(if online { p.text } else { p.text2 }));
                        kit::pill(ui, &status_text, status_color, status_bg);
                        if phone {
                            kit::pill(ui, tr("手机", "Phone"), p.blue, p.blue_bg);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if fields[10] == "in" {
                                if kit::button(ui, p, tr("拒绝配对", "Decline pairing")).clicked() {
                                    self.request(&format!("refuse\t{id}"));
                                }
                                if kit::primary_button(ui, p, tr("同意配对", "Accept pairing")).clicked() {
                                    self.request(&format!("agree\t{id}"));
                                }
                            } else if fields[2] != "1" {
                                if kit::button(ui, p, tr("请求配对", "Request pairing")).clicked() {
                                    self.request(&format!("remember\t{id}"));
                                }
                            } else {
                                if !host_only && !phone {
                                    if ui.add(egui::Button::new(RichText::new(tr("控制", "Control")).color(p.on_accent)).fill(p.accent).corner_radius(8.0).min_size(egui::vec2(0.0, 28.0))).clicked() {
                                        if let Err(e) = self.launch(id, false) {
                                            self.message = e.to_string();
                                        }
                                    }
                                    if kit::button(ui, p, tr("仅查看", "View only")).clicked()
                                        && let Err(e) = self.launch(id, true)
                                    {
                                        self.message = e.to_string();
                                    }
                                }
                                let auto_label = if own { tr("免确认 ✓", "Auto-accept ✓") } else { tr("设为免确认", "Auto-accept") };
                                if kit::segment(ui, p, auto_label, own) {
                                    self.request(&format!("auto\t{id}\t{}", if own { "0" } else { "1" }));
                                }
                            }
                        });
                    });
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(fields[1]).font(FontId::monospace(11.5)).color(p.text3));
                        if show_files {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.menu_button("…", |ui| {
                                    ui.horizontal(|ui| {
                                        let can_pick = self.file_picker.is_none();
                                        let options = [
                                            (tr("文件", "Files"), eligible && can_pick),
                                            (tr("文件夹", "Folder"), online && !phone && can_pick),
                                            (tr("文字", "Text"), eligible),
                                        ];
                                        for (i, (label, enabled)) in options.into_iter().enumerate() {
                                            let tile = ui.add_enabled(enabled, egui::Button::new("").min_size(egui::vec2(62., 52.)));
                                            tile.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
                                            let color = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
                                            let center = tile.rect.center();
                                            card_files::send_icon(ui.painter(), center - egui::vec2(0., 9.), i, color);
                                            ui.painter().text(center + egui::vec2(0., 12.), egui::Align2::CENTER_CENTER,
                                                label, egui::FontId::proportional(12.), color);
                                            if tile.clicked() {
                                                if i == 2 {
                                                    self.text_send = Some(card_files::TextSendModal::new(id, fields[9].into(), online));
                                                } else {
                                                    self.file_picker = Some((id, card_files::start_picker(ui, i == 1)));
                                                }
                                                ui.close();
                                            }
                                        }
                                    });
                                });
                            });
                        }
                    });
                    if show_files && let Some(jobs) = self.file_jobs.get(&id)
                        && let Some(label) = card_files::badge(jobs, own)
                        && let Some(job) = card_files::cancel_menu(&ui.button(label), jobs, own)
                    {
                        self.file_request(FileCommand::Cancel { peer: id, job });
                    }
                });
            if show_files {
                let sources = card_files::take_drop(ui, card.response.rect);
                if !sources.is_empty() {
                    if let Some(error) = card_files::drop_error(&sources, online, phone, own) {
                        self.message = error.into();
                        ui.ctx().request_repaint();
                    } else {
                        self.file_request(FileCommand::Send { peer: id, sources });
                    }
                }
            }
            ui.add_space(8.0);
        }
        if count == 0 {
            kit::card(ui, p, |ui| {
                ui.label(RichText::new(if lan_discovery_enabled(body) {
                    tr("暂无设备。粘贴连接码配对，或等待局域网发现附近设备。",
                        "No devices yet. Pair with a code or discover a nearby device.")
                } else {
                    tr("局域网发现已关闭；请复制连接码发给对方，或贴到上方。",
                        "LAN discovery is off; copy your connection code or paste one above.")
                }).size(13.0).color(p.text3));
            });
        }
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, body: &str, info: &Info, p: &kit::Pal) {
        kit::heading(ui, p, tr("设置", "Settings"), tr("外观、连接与自建中转", "Appearance, connection and private relay"));
        if !self.message.is_empty() {
            ui.add_space(6.0);
            self.notice_banner(ui, p);
        }
        ui.add_space(10.0);

        // General: device name, language and theme.
        let mut name_save = false;
        let mut name_reset = false;
        let mut lang_pick: Option<&'static str> = None;
        let mut theme_pick: Option<&'static str> = None;
        let mut name = self.name_draft.clone().unwrap_or_else(|| info.set_name.clone());
        kit::card(ui, p, |ui| {
            kit::section_title(ui, p, tr("通用", "General"));
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(tr("设备名称", "Device name")).size(13.5).color(p.text));
                    kit::muted(ui, p, tr("显示在设备列表与中转上的名称", "Shown in device lists and on the relay"));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if kit::ghost_button(ui, p, tr("恢复默认", "Default")).clicked() {
                        name_reset = true;
                    }
                    if kit::primary_button(ui, p, tr("保存", "Save")).clicked() {
                        name_save = true;
                    }
                    let edit = ui.add(TextEdit::singleline(&mut name).hint_text(&info.shown_name).desired_width(200.0));
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        name_save = true;
                    }
                });
            });
            ui.add_space(6.0);
            kit::hairline(ui, p);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(tr("界面语言", "Language")).size(13.5).color(p.text));
                    kit::muted(ui, p, tr("自动跟随系统语言", "Follow the system language"));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (code, label) in [("en", "English"), ("zh", "中文"), ("auto", tr("跟随系统", "Auto"))] {
                        if kit::segment(ui, p, label, info.language == code) {
                            lang_pick = Some(code);
                        }
                    }
                });
            });
            ui.add_space(6.0);
            kit::hairline(ui, p);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(tr("主题", "Theme")).size(13.5).color(p.text));
                    kit::muted(ui, p, tr("深色 / 浅色，或跟随系统", "Dark, light, or follow the system"));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (code, label) in [("dark", tr("深色", "Dark")), ("light", tr("浅色", "Light")), ("auto", tr("跟随系统", "Auto"))] {
                        if kit::segment(ui, p, label, info.theme == code) {
                            theme_pick = Some(code);
                        }
                    }
                });
            });
            ui.add_space(2.0);
        });
        if name_save {
            let v = name.trim().to_string();
            self.name_draft = Some(name);
            self.request(&format!("set-name\t{v}"));
        } else if name_reset {
            self.name_draft = None;
            self.request("set-name\t");
        } else {
            self.name_draft = Some(name);
        }
        if let Some(code) = lang_pick {
            self.request(&format!("set-language\t{code}"));
        }
        if let Some(code) = theme_pick {
            self.request(&format!("set-theme\t{code}"));
        }
        ui.add_space(8.0);

        // Appearance: accent and theme axes.
        let mut axes = self.theme_axes_draft.unwrap_or(info.axes);
        let mut axes_apply = false;
        let mut axes_reset = false;
        kit::card(ui, p, |ui| {
            kit::section_title(ui, p, tr("外观", "Appearance"));
            kit::muted(ui, p, tr("调整强调色与主题色调（与 Windows 端主题轴一致）", "Accent and theme tone axes (same axes as Windows)"));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("色相", "Hue")).size(12.5).color(p.text2));
                ui.add(egui::Slider::new(&mut axes.hue, 0..=359).show_value(true));
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("鲜明度", "Vivid")).size(12.5).color(p.text2));
                ui.add(egui::Slider::new(&mut axes.vivid, 0..=100).show_value(true));
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("协调度", "Harmony")).size(12.5).color(p.text2));
                ui.add(egui::Slider::new(&mut axes.harmony, 0..=100).show_value(true));
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("光角", "Angle")).size(12.5).color(p.text2));
                ui.add(egui::Slider::new(&mut axes.angle, 0..=359).show_value(true));
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("动效强度", "Motion")).size(12.5).color(p.text2));
                ui.add(egui::Slider::new(&mut axes.motion, 0..=100).show_value(true));
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("背景风格", "Background")).size(12.5).color(p.text2));
                for style in [ThemeStyle::Glow, ThemeStyle::Aurora, ThemeStyle::Beam] {
                    if kit::segment(ui, p, kit::theme_style_name(style), axes.style == style) {
                        axes.style = style;
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if kit::primary_button(ui, p, tr("应用配色", "Apply colors")).clicked() {
                    axes_apply = true;
                }
                if kit::ghost_button(ui, p, tr("恢复默认配色", "Reset colors")).clicked() {
                    axes_reset = true;
                }
            });
        });
        self.theme_axes_draft = Some(axes);
        if axes_apply {
            self.request(&format!("set-theme-axes\t{}", axes.as_str()));
        } else if axes_reset {
            let d = ThemeAxes::DEFAULT;
            self.theme_axes_draft = Some(d);
            self.request(&format!("set-theme-axes\t{}", d.as_str()));
        }
        ui.add_space(8.0);

        // Connection switches.
        let mut switches: Vec<(&'static str, bool)> = Vec::new();
        kit::card(ui, p, |ui| {
            kit::section_title(ui, p, tr("连接", "Connection"));
            let rows: [(&str, &str, bool, &'static str); 4] = [
                (
                    tr("公网辅助连接", "Public relay assist"),
                    tr("仅辅助设备发现与打洞，不转发桌面音视频", "Discovery and hole punching only; desktop media is never relayed"),
                    info.public,
                    "public",
                ),
                (
                    tr("局域网发现", "LAN discovery"),
                    tr("自动发现同一局域网内的设备", "Discover devices on the same LAN"),
                    info.lan,
                    "lan",
                ),
                (
                    tr("仅被控模式", "Host only"),
                    tr("隐藏控制其他设备的入口", "Hide every way of controlling other computers"),
                    info.host_only,
                    "host-only",
                ),
                (
                    tr("开机自启", "Start at login"),
                    tr("按节点设置保存；需要后台服务时可能不生效", "Saved in node settings; may require a background service"),
                    info.boot,
                    "boot",
                ),
            ];
            for (i, (title, desc, on, key)) in rows.into_iter().enumerate() {
                if i > 0 {
                    ui.add_space(4.0);
                    kit::hairline(ui, p);
                    ui.add_space(4.0);
                }
                let mut flip = false;
                kit::setting_row(ui, p, title, desc, |ui| {
                    if kit::switch(ui, p, on) {
                        flip = true;
                    }
                });
                if flip {
                    switches.push((key, !on));
                }
            }
        });
        for (key, value) in switches {
            self.request(&format!("set\t{key}\t{}", value as u8));
        }
        ui.add_space(8.0);

        // AI integration: install the CLI skill for Claude Code and Codex.
        if !info.host_only {
            enum SkillAct {
                Install,
                Uninstall,
            }
            let mut skill_act: Option<SkillAct> = None;
            let state = self.skill_state;
            let skill_desc = match state {
                crate::term::SkillState::NotInstalled => tr(
                    "为 Claude Code、Codex 安装远程控制 Skill，支持通过终端操作设备",
                    "Install the remote-control Skill for Claude Code & Codex",
                ),
                crate::term::SkillState::Installed => tr("已安装 · 支持 Claude Code、Codex", "Installed · Claude Code & Codex"),
                crate::term::SkillState::Outdated => tr("已安装（当前程序路径或版本已变更）", "Installed (executable path or version changed)"),
            };
            kit::card(ui, p, |ui| {
                kit::section_title(ui, p, tr("AI 集成", "AI Integration"));
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tr("配置 AI Skills", "Configure AI Skills")).size(13.5).color(p.text));
                        kit::muted(ui, p, skill_desc);
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match state {
                        crate::term::SkillState::NotInstalled => {
                            if kit::primary_button(ui, p, tr("安装", "Install")).clicked() {
                                skill_act = Some(SkillAct::Install);
                            }
                        }
                        crate::term::SkillState::Installed => {
                            if kit::button(ui, p, tr("卸载", "Uninstall")).clicked() {
                                skill_act = Some(SkillAct::Uninstall);
                            }
                        }
                        crate::term::SkillState::Outdated => {
                            if kit::button(ui, p, tr("卸载", "Uninstall")).clicked() {
                                skill_act = Some(SkillAct::Uninstall);
                            }
                            if kit::primary_button(ui, p, tr("更新", "Update")).clicked() {
                                skill_act = Some(SkillAct::Install);
                            }
                        }
                    });
                });
            });
            if let Some(act) = skill_act {
                match act {
                    SkillAct::Install => match crate::term::install_skill() {
                        Ok(where_) => {
                            self.message = if crate::i18n::is_en() {
                                format!("Installed to {where_}; takes effect in new AI chats")
                            } else {
                                format!("已安装至 {where_}，将在新建 AI 对话中生效")
                            };
                        }
                        Err(e) => {
                            self.message = if crate::i18n::is_en() {
                                format!("Install failed: {e:#}")
                            } else {
                                format!("安装失败：{e:#}")
                            };
                        }
                    },
                    SkillAct::Uninstall => match crate::term::uninstall_skill() {
                        Ok(()) => self.message = tr("已卸载 AI Skills", "Uninstalled AI Skills").into(),
                        Err(e) => {
                            self.message = if crate::i18n::is_en() {
                                format!("Uninstall failed: {e:#}")
                            } else {
                                format!("卸载失败：{e:#}")
                            };
                        }
                    },
                }
                self.skill_state = crate::term::skill_state();
                self.refresh = Instant::now();
            }
            ui.add_space(8.0);
        }

        // Private relays.
        let relays = parse_relays(body);
        let mut relay_actions: Vec<String> = Vec::new();
        kit::card(ui, p, |ui| {
            kit::section_title(ui, p, tr("自建中转", "Private relays"));
            if relays.is_empty() {
                kit::muted(ui, p, tr(
                    "还没有配置自建中转。粘贴中转码（rcr1…）即可添加。",
                    "No private relay yet. Paste a relay code (rcr1…) to add one.",
                ));
            } else {
                for r in &relays {
                    ui.horizontal(|ui| {
                        let (label, color) = relay_status(&r.state);
                        kit::dot(ui, color);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(relay_host(&r.urls)).size(13.5).color(p.text));
                            let mut meta = label.to_string();
                            if let Some(ms) = r.ms {
                                meta.push_str(&format!(" · {ms} ms"));
                            }
                            ui.label(RichText::new(meta).size(11.5).color(p.text3));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if kit::ghost_button(ui, p, tr("移除", "Remove")).clicked() {
                                relay_actions.push(format!("relay-remove\t{}", r.urls));
                            }
                            if r.state == "home" || r.state == "pdown" {
                                if kit::ghost_button(ui, p, tr("取消主用", "Unset primary")).clicked() {
                                    relay_actions.push("relay-no-primary".into());
                                }
                            } else if kit::button(ui, p, tr("设为主用", "Use primary")).clicked() {
                                relay_actions.push(format!("relay-use\t{}", r.urls));
                            }
                        });
                    });
                    ui.add_space(4.0);
                }
                if kit::ghost_button(ui, p, tr("重新检测", "Probe now")).clicked() {
                    relay_actions.push("relay-probe".into());
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut self.relay_draft).hint_text("rcr1…").desired_width(320.0));
                if kit::primary_button(ui, p, tr("添加中转", "Add relay")).clicked() {
                    let code = self.relay_draft.trim().to_string();
                    if !code.is_empty() {
                        self.relay_draft.clear();
                        relay_actions.push(format!("relay-claim\t{code}"));
                    }
                }
            });
        });
        for action in relay_actions {
            self.request(&action);
        }
        ui.add_space(8.0);

        // Files.
        let mut dir = self.save_dir_edit.clone().unwrap_or_else(|| info.save_dir.clone());
        let mut dir_action: Option<String> = None;
        kit::card(ui, p, |ui| {
            kit::section_title(ui, p, tr("文件", "Files"));
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(tr("默认下载目录", "Default download folder")).size(13.5).color(p.text));
                    kit::muted(ui, p, tr("接收文件时的默认保存位置", "Where received files are saved by default"));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if kit::ghost_button(ui, p, tr("重置", "Reset")).clicked() {
                        dir_action = Some("set-file-save-dir\t".into());
                    }
                    if kit::primary_button(ui, p, tr("保存", "Save")).clicked() {
                        dir_action = Some(format!("set-file-save-dir\t{}", dir.trim()));
                    }
                    let edit = ui.add(TextEdit::singleline(&mut dir).hint_text("~/Downloads/RemoteControl").desired_width(240.0));
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        dir_action = Some(format!("set-file-save-dir\t{}", dir.trim()));
                    }
                });
            });
        });
        if let Some(action) = dir_action {
            self.save_dir_edit = None;
            self.request(&action);
        } else {
            self.save_dir_edit = Some(dir);
        }
        ui.add_space(8.0);

        // About.
        let me = body.lines().find_map(|line| line.strip_prefix("me\t").and_then(|s| s.split('\t').next().map(str::to_owned)));
        kit::card(ui, p, |ui| {
            kit::section_title(ui, p, tr("关于", "About"));
            ui.horizontal(|ui| {
                ui.label(RichText::new("Remote Control").size(13.5).strong().color(p.text));
                kit::pill(ui, &format!("v{}", crate::release::APP_VERSION), p.accent, p.accent_tint);
            });
            kit::muted(ui, p, "Rust + iroh · Linux desktop (X11)");
            if let Some(me) = &me {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("设备 ID", "Device ID")).size(12.0).color(p.text3));
                    ui.label(RichText::new(me).font(FontId::monospace(11.0)).color(p.text2));
                    if kit::ghost_button(ui, p, tr("复制", "Copy")).clicked() {
                        ui.ctx().copy_text(me.clone());
                    }
                });
            }
        });
    }
}
