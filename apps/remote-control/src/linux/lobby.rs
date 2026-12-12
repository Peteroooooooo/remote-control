//! Linux lobby. Device state, trust and connection-code parsing belong to Node;
//! incoming desktop/audio prompts are local, single-use and default to decline.
use crate::{
    host,
    node::Node,
    view::gui::{self, Wake},
};
use anyhow::{Result, ensure};
use clap::Args;
use iroh::EndpointId;
use ksni::blocking::TrayMethods;
use std::{
    path::PathBuf,
    process::{Child, Command},
    time::{Duration, Instant},
};
use winit::{event_loop::EventLoopProxy, window::Window};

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
        "Remote Control".into()
    }
    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.0.send_event(Wake::Show);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "Open Remote Control".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.0.send_event(Wake::Show);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit lobby".into(),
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
    let result = gui::run("Remote Control".into(), [820., 580.], |proxy| {
        // GNOME may not have a StatusNotifier watcher. Never hide the only
        // available control surface on close when the tray is unavailable.
        tray = Tray(proxy).spawn().ok();
        host::lobby_visible(true);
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

impl Lobby {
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
            Ok(_) => "Request accepted by the local node".into(),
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
    fn poll(&mut self, w: &Window) {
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
            self.children
                .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
            w.request_redraw();
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &Window) {
        ui.add_space(10.);
        ui.heading("Remote Control");
        ui.add_space(8.);
        if let Some((r, since)) = &self.request {
            ui.heading("Incoming request");
            ui.label("Device");
            ui.monospace(&r.peer);
            ui.strong(r.purpose);
            ui.label("Allow only if you recognize this device and expected this request.");
            let enabled = since.elapsed() >= Duration::from_millis(800) && !r.reply.is_closed();
            ui.horizontal(|ui| {
                if ui.button("Decline").clicked() {
                    self.answer(false);
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Allow once"))
                    .clicked()
                {
                    self.answer(true);
                }
            });
            return;
        }
        let n = crate::sessions::session_count();
        if n > 0 {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    egui::Color32::YELLOW,
                    format!("{n} active remote session(s)"),
                );
                if ui.button("Disconnect all sessions").clicked() {
                    crate::sessions::close_sessions(crate::net::CLOSE_DISCONNECTED);
                }
            });
        }
        if host::can_share_text()
            && ui
                .button("Share clipboard text once with the connected viewer…")
                .clicked()
        {
            self.message = if host::share_text_once() {
                "Confirm sharing on this computer."
            } else {
                "Clipboard sharing unavailable"
            }
            .into();
        }
        let snapshot = self.snapshot.clone();
        let body = snapshot.strip_prefix("ok\t").unwrap_or(&snapshot);
        if let Some(me) = body
            .lines()
            .find_map(|line| line.strip_prefix("me\t").and_then(|s| s.split('\t').next()))
        {
            ui.horizontal_wrapped(|ui| {
                ui.label("This device");
                ui.monospace(me);
                if ui.button("Copy ID").clicked() {
                    ui.ctx().copy_text(me.into());
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.code.is_empty(),
                    egui::Button::new("Create connection code"),
                )
                .clicked()
            {
                let reply = self.node.request("code");
                match response(&reply) {
                    Ok(s) => {
                        self.code = s.into();
                        self.message = "Share only with the intended peer.".into();
                    }
                    Err(e) => self.message = e.to_string(),
                }
            }
            if !self.code.is_empty() {
                if ui.button("Copy code").clicked() {
                    ui.ctx().copy_text(self.code.clone());
                }
                if ui.button("Revoke code").clicked() {
                    let list = self.node.request("snapshot");
                    let token = list.lines().find_map(|line| {
                        let mut row = line.split('\t');
                        if row.next() != Some("code") {
                            return None;
                        }
                        let token = row.next()?;
                        (row.nth(1) == Some(self.code.as_str())).then_some(token)
                    });
                    if let Some(token) = token {
                        let reply = self.node.request(&format!("revoke\t{token}"));
                        match response(&reply) {
                            Ok(_) => {
                                self.code.clear();
                                self.message = "Code revoked".into();
                            }
                            Err(e) => self.message = e.to_string(),
                        }
                    } else {
                        self.code.clear();
                        self.message = "Code is no longer active".into();
                    }
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.incoming)
                    .hint_text("Paste a connection code")
                    .password(true),
            );
            if ui.button("Add device").clicked() {
                let input = std::mem::take(&mut self.incoming);
                if !input.trim().contains(['\n', '\r', '\t']) {
                    self.request(&format!("paste\t{}", input.trim()));
                } else {
                    self.message = "Paste one code only".into();
                }
            }
        });
        ui.label(&self.message);
        ui.separator();
        ui.heading("Devices");
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut count = 0;
            for row in body.lines() {
                let fields: Vec<_> = row.split('\t').collect();
                if fields.len() < 11 || fields[0] != "dev" {
                    continue;
                }
                let Ok(id) = fields[1].parse::<EndpointId>() else {
                    continue;
                };
                count += 1;
                ui.push_id(id.to_string(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(fields[9]);
                        ui.weak(fields[5]);
                        if fields[10] == "in" {
                            if ui.button("Decline pairing").clicked() {
                                self.request(&format!("refuse\t{id}"));
                            }
                            if ui.button("Accept pairing").clicked() {
                                self.request(&format!("agree\t{id}"));
                            }
                        } else if fields[2] != "1" {
                            if ui.button("Request pairing").clicked() {
                                self.request(&format!("remember\t{id}"));
                            }
                        } else {
                            for (name, watch) in [("View only", true), ("Control", false)] {
                                if ui.button(name).clicked()
                                    && let Err(e) = self.launch(id, watch)
                                {
                                    self.message = e.to_string();
                                }
                            }
                        }
                    });
                    ui.monospace(fields[1]);
                    ui.separator();
                });
            }
            if count == 0 {
                ui.weak("No devices yet. Pair with a code or discover a nearby device.");
            }
        });
    }
}
