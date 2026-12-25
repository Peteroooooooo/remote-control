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
#[cfg_attr(test, derive(PartialEq))]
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
    pub sync_receive: bool,
    pub dorm_ssids: Vec<String>,
    pub dorm_gateway_macs: Vec<String>,
    pub match_display: bool,
    pub kvm_enabled: bool,
    pub kvm_edge: Edge,
    pub kvm_rtt_ms: f64,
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
            self.wsl_listen.ip().is_loopback(),
            "local SSH forwarding requires loopback"
        );
        for id in [&self.kvm_auto_peer, &self.wsl_tunnel_peer] {
            ensure!(
                id.is_empty() || id.parse::<iroh::EndpointId>().is_ok(),
                "use the full paired device ID"
            );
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
    fn save(&self, key: &Path) -> Result<()> {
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
    println!(
        "KVM policy: enabled={}, edge={:?}, direct RTT < {} ms",
        c.kvm_enabled, c.kvm_edge, c.kvm_rtt_ms
    );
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
    ensure!(
        n <= crate::clipboard::MAX_TEXT && n <= bytes.len() - 4,
        "bad text length"
    );
    let (text, rtf) = bytes[4..].split_at(n);
    ensure!(
        rtf.len() <= crate::clipboard::MAX_TEXT && rtf.starts_with(br"{\rtf"),
        "invalid RTF"
    );
    Ok(crate::clipboard::Content::Rich(
        String::from_utf8(text.to_vec())?,
        rtf.to_vec(),
    ))
}

/// The cp CLI uses its own process-wide signal and console handlers. Keep
/// them out of the viewer and use a unique destination per dropped item.
#[cfg(win_mac_desktop)]
pub fn drop_files(peer: iroh::EndpointId, paths: Vec<std::path::PathBuf>) -> Result<()> {
    use std::process::{Command, Stdio};
    ensure!(!paths.is_empty() && paths.len() <= 128, "invalid drop count");
    let exe = std::env::current_exe()?;
    std::thread::Builder::new().name("rcy-drop".into()).spawn(move || {
        for path in paths {
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let mut nonce = [0u8; 8];
            if getrandom::fill(&mut nonce).is_err() {
                return;
            }
            let target = format!("{peer}:~/Downloads/rcY-{:016x}-{name}", u64::from_le_bytes(nonce));
            let mut cmd = Command::new(&exe);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            let result = cmd
                .arg("cp")
                .arg("--")
                .arg(&path)
                .arg(&target)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .status();
            if !result.is_ok_and(|s| s.success()) {
                crate::log!("viewer: drop failed for {name}");
            }
        }
    })?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_loads_defaults_round_trips_settings_and_rejects_unknown_fields() {
        let dir = std::env::temp_dir().join(format!("rcy-config-{:x}", getrandom::u64().unwrap()));
        std::fs::create_dir(&dir).unwrap();
        let key = dir.join("device.key");
        assert_eq!(Config::load(&key).unwrap(), Config::default());

        let saved = Config {
            kvm_auto_peer: iroh::SecretKey::generate().public().to_string(),
            kvm_edge: Edge::Left,
            wsl_listen: "[::1]:2200".parse().unwrap(),
            wsl_distro: "Ubuntu_24.04-LTS".into(),
            dorm_ssids: vec!["宿舍".into()],
            clipboard_mib: 256,
            kvm_rtt_ms: 30.0,
            ..Config::default()
        };
        saved.save(&key).unwrap();
        assert_eq!(Config::load(&key).unwrap(), saved);

        let path = dir.join("rcy.json");
        std::fs::write(&path, br#"{"kvm_enable":true}"#).unwrap();
        let error = Config::load(&key).unwrap_err();
        assert!(error.to_string().contains("unknown field"), "{error}");
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn config_accepts_only_valid_wsl_distro_names_up_to_eighty_bytes() {
        for name in ["A", "Ubuntu_24.04-LTS", &"x".repeat(80)] {
            let cfg = Config {
                wsl_distro: name.into(),
                ..Config::default()
            };
            assert!(cfg.validate().is_ok(), "{name:?}");
        }
        for name in ["", &"x".repeat(81), "-Ubuntu", "a b", "a;b", "a/b"] {
            let cfg = Config {
                wsl_distro: name.into(),
                ..Config::default()
            };
            assert!(cfg.validate().is_err(), "{name:?}");
        }
    }

    #[test]
    fn config_rejects_non_loopback_listeners_and_invalid_peer_ids() {
        for addr in ["0.0.0.0:2222", "[::]:2222", "192.168.1.1:2222"] {
            let cfg = Config {
                wsl_listen: addr.parse().unwrap(),
                ..Config::default()
            };
            assert!(cfg.validate().is_err(), "{addr}");
        }
        let mut cfg = Config {
            kvm_auto_peer: "laptop".into(),
            ..Config::default()
        };
        assert!(cfg.validate().is_err());
        cfg.kvm_auto_peer.clear();
        cfg.wsl_tunnel_peer = "invalid-id".into();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn config_enforces_ssh_port_clipboard_size_and_rtt_limits() {
        let mut cfg = Config {
            clipboard_mib: 1,
            kvm_rtt_ms: 0.1,
            ..Config::default()
        };
        assert!(cfg.validate().is_ok());
        cfg.wsl_ssh_port = 0;
        assert!(cfg.validate().is_err());
        for clipboard_mib in [0, 257] {
            let cfg = Config {
                clipboard_mib,
                ..Config::default()
            };
            assert!(cfg.validate().is_err(), "{clipboard_mib}");
        }
        for kvm_rtt_ms in [0.0, -1.0, 30.1, f64::NAN] {
            let cfg = Config {
                kvm_rtt_ms,
                ..Config::default()
            };
            assert!(cfg.validate().is_err(), "{kvm_rtt_ms}");
        }
    }

    #[cfg(win_mac_desktop)]
    #[test]
    fn rich_clipboard_round_trips_utf8_and_hashes_both_representations() {
        use crate::clipboard::Content;

        let text = "hello 世界";
        let rtf = br"{\rtf1 hello}";
        let (kind, bytes) = rich(text, rtf);
        assert_eq!(kind, RTF);
        let decoded = decode_rich(&bytes).unwrap();
        let original = Content::Rich(text.into(), rtf.to_vec());
        assert_eq!(decoded, original);
        assert_eq!(clipboard_hash(&decoded), clipboard_hash(&original));
        assert_ne!(
            clipboard_hash(&decoded),
            clipboard_hash(&Content::Rich(text.into(), br"{\rtf1 hi}".to_vec()))
        );
        assert_ne!(
            clipboard_hash(&decoded),
            clipboard_hash(&Content::Rich("hi".into(), rtf.to_vec()))
        );
    }

    #[cfg(win_mac_desktop)]
    #[test]
    fn rich_clipboard_rejects_bad_lengths_missing_rtf_and_invalid_utf8() {
        assert!(decode_rich(&[0; 3]).is_err());
        assert!(decode_rich(&[0, 0, 0, 2, b'a']).is_err());
        assert!(decode_rich(&rich("hello", b"plain").1).is_err());
        assert!(decode_rich(b"\0\0\0\x01\xff{\\rtf1}").is_err());

        let (_, mut oversized) = rich("", br"{\rtf1}");
        oversized.resize(4 + crate::clipboard::MAX_TEXT + 1, 0);
        assert!(decode_rich(&oversized).is_err());
    }
}
