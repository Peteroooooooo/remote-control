//! Profile-local settings independent of the upstream settings.txt writer.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, clap::ValueEnum)]
pub enum Edge {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub kvm_auto_peer: String,
    pub wsl_tunnel_peer: String,
    pub wsl_listen: std::net::SocketAddr,
    pub wsl_ssh_enabled: bool,
    pub wsl_distro: String,
    pub wsl_ssh_port: u16,
    pub wsl_idle_shutdown_secs: u32,
    pub wsl_dedicated: bool,
    pub clipboard_mib: usize,
    pub smart_mac_keys: bool,
    pub capture_system_keys: bool,
    #[serde(default = "default_drop_dir")]
    pub drop_target_dir: String,
    #[serde(default)]
    pub drop_copy_remote_path: bool,
    pub sync_receive: bool,
    pub dorm_ssids: Vec<String>,
    pub dorm_gateway_macs: Vec<String>,
    pub match_display: bool,
    pub kvm_enabled: bool,
    pub kvm_edge: Edge,
    pub kvm_rtt_ms: f64,
}
fn default_drop_dir() -> String {
    "Downloads".into()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            kvm_auto_peer: String::new(),
            wsl_tunnel_peer: String::new(),
            wsl_listen: ([127, 0, 0, 1], 2222).into(),
            wsl_ssh_enabled: false,
            wsl_distro: "Ubuntu".into(),
            wsl_ssh_port: 2223,
            wsl_idle_shutdown_secs: 900,
            wsl_dedicated: false,
            clipboard_mib: 64,
            smart_mac_keys: false,
            capture_system_keys: true,
            match_display: false,
            dorm_ssids: vec![],
            dorm_gateway_macs: vec![],
            drop_target_dir: default_drop_dir(),
            drop_copy_remote_path: false,
            sync_receive: false,
            kvm_enabled: false,
            kvm_edge: Edge::Right,
            kvm_rtt_ms: 3.0,
        }
    }
}
pub fn validate_distro(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 80
            && !name.starts_with('-')
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)),
        "invalid WSL distribution name"
    );
    Ok(())
}
impl Config {
    fn validate(&self) -> Result<()> {
        validate_distro(&self.wsl_distro)?;
        ensure!(
            matches!(self.drop_target_dir.as_str(), "Downloads" | "Desktop"),
            "drop target must be Downloads or Desktop"
        );
        ensure!(self.wsl_listen.ip().is_loopback(), "local SSH forwarding requires loopback");
        for id in [&self.kvm_auto_peer, &self.wsl_tunnel_peer] {
            ensure!(id.is_empty() || id.parse::<iroh::EndpointId>().is_ok(), "use the full paired device ID");
        }
        ensure!(
            self.wsl_ssh_port != 0
                && (1..=256).contains(&self.clipboard_mib)
                && self.kvm_rtt_ms > 0.
                && self.kvm_rtt_ms <= 30.,
            "invalid port, clipboard size or RTT"
        );
        Ok(())
    }
    pub fn load(key: &Path) -> Result<Self> {
        let path = crate::store::settings_path(key).with_file_name("rcy.json");
        let cfg: Self = match std::fs::read(path) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e.into()),
        };
        cfg.validate()?;
        Ok(cfg)
    }
    pub(crate) fn save(&self, key: &Path) -> Result<()> {
        self.validate()?;
        let path = crate::store::settings_path(key).with_file_name("rcy.json");
        std::fs::create_dir_all(path.parent().unwrap())?;
        crate::store::write_atomic(&path, &serde_json::to_vec_pretty(self)?)
    }
}

#[derive(clap::Subcommand)]
pub enum Kvm {
    #[cfg(win_mac_desktop)]
    Connect {
        device: String,
    },
    Status,
    Enable,
    Disable,
    Layout {
        edge: Edge,
    },
}
pub fn kvm(action: Kvm) -> Result<()> {
    let key = crate::net::default_key_path();
    let mut cfg = Config::load(&key)?;
    match action {
        #[cfg(win_mac_desktop)]
        Kvm::Connect { device } => return crate::term::kvm::connect(&device, cfg),
        Kvm::Enable => cfg.kvm_enabled = true,
        Kvm::Disable => cfg.kvm_enabled = false,
        Kvm::Layout { edge } => cfg.kvm_edge = edge,
        Kvm::Status => return show(&cfg),
    }
    cfg.save(&key)?;
    show(&cfg)
}
fn show(c: &Config) -> Result<()> {
    println!("KVM policy: enabled={}, edge={:?}, direct RTT < {} ms", c.kvm_enabled, c.kvm_edge, c.kvm_rtt_ms);
    Ok(())
}

#[cfg(win_mac_desktop)]
pub fn settings(ui: &mut egui::Ui, key: &Path) {
    ui.collapsing("rcY", |ui| {
        let id = ui.id().with(key);
        let mut state = ui.data_mut(|d| d.get_temp::<(Config, String)>(id));
        if state.is_none() {
            match Config::load(key) {
                Ok(c) => state = Some((c, String::new())),
                Err(e) => {
                    ui.label(e.to_string());
                    return;
                }
            }
        }
        let (mut c, mut status) = state.unwrap();
        #[cfg(windows)]
        {
            ui.checkbox(&mut c.wsl_ssh_enabled, "WSL SSH");
            ui.horizontal(|ui| {
                ui.label("WSL");
                ui.text_edit_singleline(&mut c.wsl_distro);
                ui.add(egui::DragValue::new(&mut c.wsl_ssh_port).range(1..=65535));
            });
            ui.checkbox(
                &mut c.wsl_dedicated,
                "Dedicated WSL distro: allow termination after idle (stops all processes)",
            );
            if c.wsl_dedicated {
                ui.add(egui::DragValue::new(&mut c.wsl_idle_shutdown_secs).suffix(" s idle (0 = never)"));
            }
            ui.checkbox(&mut c.capture_system_keys, "Capture Windows shortcuts");
        }
        #[cfg(target_os = "macos")]
        ui.checkbox(&mut c.smart_mac_keys, "Map Command shortcuts to Ctrl on Windows");
        ui.checkbox(
            &mut c.match_display,
            "Use local display size, DPI and refresh rate on first connection",
        );
        ui.checkbox(&mut c.sync_receive, "Allow sync into Downloads/RemoteControl/Sync");
        crate::files::sync::panel(ui);
        ui.checkbox(&mut c.kvm_enabled, "Allow Dorm KVM");
        ui.label("Start with the lobby (full paired device ID, blank disables)");
        ui.horizontal(|ui| {
            ui.label("KVM");
            ui.text_edit_singleline(&mut c.kvm_auto_peer);
        });
        ui.horizontal(|ui| {
            ui.label("WSL tunnel");
            ui.text_edit_singleline(&mut c.wsl_tunnel_peer);
        });
        ui.horizontal(|ui| {
            for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
                ui.selectable_value(&mut c.kvm_edge, edge, format!("{edge:?}"));
            }
        });
        ui.add(egui::Slider::new(&mut c.kvm_rtt_ms, 0.5..=30.).text("RTT (ms)"));
        ui.add(egui::Slider::new(&mut c.clipboard_mib, 1..=256).text("Clipboard (MiB)"));
        if ui.button("Save rcY").clicked() {
            status = match c.save(key) {
                Ok(()) => "Saved".into(),
                Err(e) => e.to_string(),
            };
        }
        if ui.button("Reload").clicked() {
            ui.data_mut(|d| d.remove::<(Config, String)>(id));
            return;
        }
        ui.label(&status);
        ui.data_mut(|d| d.insert_temp(id, (c, status)));
    });
}

#[test]
fn drop_config_is_backward_compatible_and_restricted() -> Result<()> {
    let mut cfg: Config = serde_json::from_str(r#"{"smart_mac_keys":true}"#)?;
    cfg.validate()?;
    assert_eq!(cfg.drop_target_dir, "Downloads");
    assert!(!cfg.drop_copy_remote_path);
    cfg.drop_target_dir = "Desktop".into();
    cfg.drop_copy_remote_path = true;
    cfg.validate()?;
    let saved: Config = serde_json::from_slice(&serde_json::to_vec(&cfg)?)?;
    assert!(saved.drop_copy_remote_path);
    assert_eq!(saved.drop_target_dir, "Desktop");
    for invalid in ["", "desktop", "Documents", "../Desktop", "Downloads/foo", "/tmp"] {
        cfg.drop_target_dir = invalid.into();
        assert!(cfg.validate().is_err());
    }
    Ok(())
}

#[cfg(win_mac_desktop)]
pub fn clipboard_hash(content: &impl std::hash::Hash) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    #[derive(Default)]
    struct HashWriter(Sha256);
    impl std::hash::Hasher for HashWriter {
        fn write(&mut self, bytes: &[u8]) {
            self.0.update(bytes);
        }
        fn finish(&self) -> u64 {
            u64::from_be_bytes(self.0.clone().finalize()[..8].try_into().unwrap())
        }
    }
    let mut writer = HashWriter::default();
    content.hash(&mut writer);
    writer.0.finalize().into()
}

#[cfg(win_mac_desktop)]
pub const RTF: u8 = 4;
#[cfg(win_mac_desktop)]
pub fn rich(text: &str, rtf: &[u8]) -> (u8, Vec<u8>) {
    let mut data = (text.len() as u32).to_be_bytes().to_vec();
    data.extend_from_slice(text.as_bytes());
    data.extend_from_slice(rtf);
    (RTF, data)
}
#[cfg(win_mac_desktop)]
pub fn decode_rich(bytes: &[u8]) -> Result<crate::clipboard::Content> {
    ensure!(bytes.len() >= 4, "short rich clipboard");
    let n = u32::from_be_bytes(bytes[..4].try_into()?) as usize;
    ensure!(n <= crate::clipboard::MAX_TEXT && n <= bytes.len() - 4, "bad text length");
    let (text, rtf) = bytes[4..].split_at(n);
    ensure!(rtf.len() <= crate::clipboard::MAX_TEXT && rtf.starts_with(br"{\rtf"), "invalid RTF");
    Ok(crate::clipboard::Content::Rich(String::from_utf8(text.to_vec())?, rtf.to_vec()))
}

#[cfg(win_mac_desktop)]
pub(crate) struct DropReport {
    pub message: String,
    pub copy: Option<String>,
}

#[cfg(win_mac_desktop)]
pub(crate) fn drop_files(
    peer: iroh::EndpointId,
    paths: Vec<std::path::PathBuf>,
    key: &Path,
    complete: impl FnOnce(DropReport) + Send + 'static,
) -> Result<()> {
    use crate::i18n::tr;
    ensure!(!paths.is_empty() && paths.len() <= 128, "invalid drop count");
    let config = Config::load(key)?;
    let dir = format!("~/{}", config.drop_target_dir);
    std::thread::Builder::new().name("rcy-drop".into()).spawn(crate::session_log::log_worker(move || {
        let mut saved = Vec::new();
        let total = paths.len();
        let run = || -> Result<()> {
            let reply = crate::node::call("term-proxy")?;
            let proxy = reply.strip_prefix("ok\t").ok_or_else(|| anyhow::anyhow!("terminal proxy unavailable"))?;
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            for path in paths {
                match rt.block_on(crate::files::browser::upload(proxy, peer, &dir, &path)) {
                    Ok(remote) => saved.push(remote),
                    Err(e) => crate::log!("rcY: upload {} failed: {e:#}", path.display()),
                }
            }
            Ok(())
        };
        if let Err(e) = run() {
            crate::log!("rcY: upload failed: {e:#}");
        }
        let message = if saved.len() == total {
            let target = if total == 1 { &saved[0] } else { &dir };
            format!("{} {total} · {target}", tr("上传完成", "Uploaded"))
        } else {
            format!("{} {}/{total} · {dir}", tr("上传失败", "Failed uploads"), total - saved.len())
        };
        let copy = (config.drop_copy_remote_path && !saved.is_empty()).then(|| saved.join("\n"));
        complete(DropReport { message, copy });
    }))?;
    Ok(())
}

#[cfg(win_mac_desktop)]
pub fn autostart(key: &Path) {
    if key != crate::net::default_key_path() {
        return;
    }
    let Ok(c) = Config::load(key) else { return };
    for (kvm, device) in [(true, c.kvm_auto_peer.clone()), (false, c.wsl_tunnel_peer.clone())] {
        if device.is_empty() || (kvm && !c.kvm_enabled) {
            continue;
        }
        let cfg = c.clone();
        std::thread::spawn(move || {
            // The lobby starts the node asynchronously. Retry only discovery,
            // never an authorization decision or a failed remote connection.
            for _ in 0..20 {
                if crate::term::client::devices().is_ok_and(|peers| peers.iter().any(|p| p.0.to_string() == device)) {
                    let result = if kvm {
                        crate::term::kvm::connect(&device, cfg)
                    } else {
                        crate::term::wsl::run(&device, Some(cfg.wsl_listen))
                    };
                    if let Err(e) = result {
                        crate::log!("rcY startup: {e:#}");
                    }
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            crate::log!("rcY startup: paired device unavailable");
        });
    }
}
