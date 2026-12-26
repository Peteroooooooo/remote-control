//! Profile-local settings independent of the upstream settings.txt writer.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[cfg(any(test, win_mac_desktop))]
pub(crate) mod markup;
#[cfg(win_mac_desktop)]
pub(crate) mod scenes;
#[cfg(win_mac_desktop)]
pub(crate) mod manager;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, clap::ValueEnum)]
pub enum Edge {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub kvm_auto_peer: String,
    pub wsl_tunnel_peer: String,
    pub wsl_tunnel_enabled: bool,
    pub wsl_listen: std::net::SocketAddr,
    pub wsl_ssh_enabled: bool,
    pub wsl_distro: String,
    pub wsl_ssh_port: u16,
    pub wsl_idle_shutdown_secs: u32,
    pub wsl_dedicated: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wsl_host_revision: u64,
    // Existing tunnels survive idle-policy edits, but not a quick disable/enable.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wsl_target_revision: u64,
    pub clipboard_mib: usize,
    pub smart_mac_keys: bool,
    pub smart_windows_keys: bool,
    pub capture_system_keys: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub mac_local_ime: bool,
    #[serde(default = "default_drop_dir")]
    pub drop_target_dir: String,
    #[serde(default)]
    pub drop_copy_remote_path: bool,
    pub sync_receive: bool,
    // A transfer admitted before disable / re-enable cannot publish afterwards.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sync_receive_revision: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sync_root_dir: String,
    #[serde(alias = "dorm_ssids")]
    pub trusted_ssids: Vec<String>,
    #[serde(alias = "dorm_gateway_macs")]
    pub trusted_gateway_macs: Vec<String>,
    pub match_display: bool,
    pub kvm_enabled: bool,
    pub kvm_edge: Edge,
    pub kvm_rtt_ms: f64,
}
fn is_false(value: &bool) -> bool { !*value }
fn is_zero(value: &u64) -> bool { *value == 0 }

fn default_drop_dir() -> String {
    "Downloads".into()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            kvm_auto_peer: String::new(),
            wsl_tunnel_peer: String::new(),
            // Preserve auto-start for old profiles that already selected a peer.
            wsl_tunnel_enabled: true,
            wsl_listen: ([127, 0, 0, 1], 2222).into(),
            wsl_ssh_enabled: false,
            wsl_distro: "Ubuntu".into(),
            wsl_ssh_port: 2223,
            wsl_idle_shutdown_secs: 900,
            wsl_dedicated: false,
            wsl_host_revision: 0,
            wsl_target_revision: 0,
            clipboard_mib: 64,
            smart_mac_keys: false,
            smart_windows_keys: false,
            capture_system_keys: true,
            mac_local_ime: false,
            match_display: false,
            trusted_ssids: vec![],
            trusted_gateway_macs: vec![],
            drop_target_dir: default_drop_dir(),
            drop_copy_remote_path: false,
            sync_receive: false,
            sync_receive_revision: 0,
            sync_root_dir: String::new(),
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
        ensure!(self.sync_root_dir.is_empty() || Path::new(&self.sync_root_dir).is_absolute(),
            crate::i18n::tr("同步接收目录必须为绝对路径", "Sync destination must be an absolute path"));
        ensure!(
            matches!(self.drop_target_dir.as_str(), "Downloads" | "Desktop"),
            "drop target must be Downloads or Desktop"
        );
        ensure!(self.wsl_listen.ip().is_loopback() && self.wsl_listen.port() != 0,
            "local SSH forwarding requires loopback and a nonzero port");
        ensure!(self.trusted_ssids.len() <= 32 && self.trusted_ssids.iter().all(|s| !s.is_empty()
            && s.len() <= 32 && !s.chars().any(char::is_control)), "invalid SSID (expected 1–32 UTF-8 bytes)");
        ensure!(self.trusted_gateway_macs.len() <= 32 && self.trusted_gateway_macs.iter().all(|mac| {
            let mac = mac.replace('-', ":");
            mac.len() == 17 && mac != "00:00:00:00:00:00"
                && mac.split(':').all(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        }), "invalid gateway MAC (expected 01:23:45:67:89:ab)");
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
    pub(crate) fn path(key: &Path) -> std::path::PathBuf {
        crate::store::settings_path(key).with_file_name("rcy.json")
    }
    pub fn load(key: &Path) -> Result<Self> {
        let path = Self::path(key);
        let cfg: Self = match std::fs::read(path) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e.into()),
        };
        cfg.validate()?;
        Ok(cfg)
    }
    /// Serialize the read-modify-write with CLI, tray and viewer writers.
    pub(crate) fn update(key: &Path, edit: impl FnOnce(&mut Self)) -> Result<Self> {
        Self::modify(key, |latest| {
            let mut next = latest.clone();
            edit(&mut next);
            Ok(next)
        })
    }

    fn modify(key: &Path, edit: impl FnOnce(&Self) -> Result<Self>) -> Result<Self> {
        crate::store::with_file_lock(&Self::path(key), || {
            let latest = Self::load(key)?;
            let mut next = edit(&latest)?;
            // Never trust the revision from a stale settings editor. Receivers
            // take this same cross-process lock for the final atomic rename.
            let changed = next.sync_receive != latest.sync_receive || next.sync_root_dir != latest.sync_root_dir;
            next.sync_receive_revision = latest.sync_receive_revision.wrapping_add(u64::from(changed));
            let target_changed = next.wsl_ssh_enabled != latest.wsl_ssh_enabled
                || next.wsl_ssh_port != latest.wsl_ssh_port
                || next.wsl_distro != latest.wsl_distro;
            next.wsl_target_revision = latest.wsl_target_revision.wrapping_add(u64::from(target_changed));
            let wsl_changed = target_changed
                || next.wsl_dedicated != latest.wsl_dedicated
                || next.wsl_idle_shutdown_secs != latest.wsl_idle_shutdown_secs;
            next.wsl_host_revision = latest.wsl_host_revision.wrapping_add(u64::from(wsl_changed));
            next.save(key)?;
            Ok(next)
        })
    }

    #[cfg(any(test, win_mac_desktop))]
    pub(crate) fn merge(&self, original: &Self, latest: &Self) -> Result<Self> {
        let base = serde_json::to_value(original)?;
        let changes = serde_json::to_value(self)?;
        let mut merged = serde_json::to_value(latest)?;
        for (key, value) in changes.as_object().expect("rcY config is an object") {
            if value != &base[key] { merged[key] = value.clone(); }
        }
        // Defaults omitted for 1.4 readers must still be clearable in the editor.
        for key in base.as_object().unwrap().keys().filter(|k| changes.get(*k).is_none()) {
            merged.as_object_mut().unwrap().remove(key);
        }
        Ok(serde_json::from_value(merged)?)
    }

    #[cfg(any(test, win_mac_desktop))]
    pub(crate) fn save_changes(&self, key: &Path, original: &Self) -> Result<Self> {
        Self::modify(key, |latest| self.merge(original, latest))
    }

    pub(crate) fn save(&self, key: &Path) -> Result<()> {
        self.validate()?;
        let path = Self::path(key);
        std::fs::create_dir_all(path.parent().unwrap())?;
        crate::store::write_atomic(&path, &serde_json::to_vec_pretty(self)?)
    }
}

/// Cache only successfully parsed snapshots. A deletion restores defaults.
#[cfg(win_mac_desktop)]
#[derive(Default, Clone)]
pub(crate) struct ConfigCache {
    stamp: Option<Option<(std::time::SystemTime, u64)>>,
}

#[cfg(win_mac_desktop)]
impl ConfigCache {
    pub(crate) fn changed(&mut self, key: &Path) -> Result<Option<Config>> {
        // A malformed or inaccessible file may stop the managed jobs. Even
        // restoring the previous timestamp (or deleting the file) must recover.
        let previous = self.stamp.take();
        let stamp = match std::fs::metadata(Config::path(key)) {
            Ok(m) => Some((m.modified()?, m.len())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        if previous == Some(stamp) {
            self.stamp = previous;
            return Ok(None);
        }
        let config = Config::load(key)?;
        self.stamp = Some(stamp);
        Ok(Some(config))
    }
}

#[derive(clap::Subcommand)]
pub enum Kvm {
    #[cfg(win_mac_desktop)]
    Connect {
        device: String,
    },
    Status,
    #[cfg(win_mac_desktop)]
    /// Show visible SSIDs and cached physical gateway addresses without editing the allowlist.
    Detect,
    Enable,
    Disable,
    Layout {
        edge: Edge,
    },
}
pub fn kvm(action: Kvm) -> Result<()> {
    let key = crate::net::default_key_path();
    match action {
        #[cfg(win_mac_desktop)]
        Kvm::Connect { device } => return crate::term::kvm::connect(&device, Config::load(&key)?),
        #[cfg(win_mac_desktop)]
        Kvm::Detect => {
            let (ssids, gateways) = crate::term::kvm::detect();
            println!("SSID: {}\nGateway MAC: {}", ssids.join(", "), gateways.join(", "));
            #[cfg(target_os = "macos")]
            if ssids.is_empty() { eprintln!("No Wi-Fi name available. Check Location Services for Remote Control or Terminal."); }
            return Ok(());
        }
        Kvm::Status => return show(&Config::load(&key)?),
        _ => {}
    }
    let cfg = Config::update(&key, |cfg| match action {
        Kvm::Enable => cfg.kvm_enabled = true,
        Kvm::Disable => cfg.kvm_enabled = false,
        Kvm::Layout { edge } => cfg.kvm_edge = edge,
        _ => unreachable!(),
    })?;
    show(&cfg)
}

#[derive(clap::Args, Default)]
pub struct Configure {
    /// Replace the SSID allowlist. Repeat for multiple networks.
    #[arg(long = "ssid", alias = "dorm-ssid", conflicts_with = "clear_ssids")]
    ssids: Vec<String>,
    #[arg(long)]
    clear_ssids: bool,
    /// Replace the physical gateway MAC allowlist. Repeat for multiple gateways.
    #[arg(long = "gateway-mac", alias = "dorm-gateway-mac", conflicts_with = "clear_gateways")]
    gateways: Vec<String>,
    #[arg(long)]
    clear_gateways: bool,
    #[arg(long)]
    kvm_rtt_ms: Option<f64>,
    /// Full paired device ID. Use an empty string to clear the target.
    #[arg(long)]
    kvm_auto_peer: Option<String>,
    #[arg(long)]
    wsl_tunnel_peer: Option<String>,
    #[arg(long)]
    wsl_listen: Option<std::net::SocketAddr>,
    #[arg(long, action = clap::ArgAction::Set)]
    wsl_tunnel_enabled: Option<bool>,
    #[arg(long, action = clap::ArgAction::Set)]
    wsl_ssh_enabled: Option<bool>,
    #[arg(long)]
    wsl_distro: Option<String>,
    #[arg(long)]
    wsl_ssh_port: Option<u16>,
    #[arg(long, action = clap::ArgAction::Set)]
    wsl_dedicated: Option<bool>,
    #[arg(long)]
    wsl_idle_shutdown_secs: Option<u32>,
}

impl Configure {
    fn apply(self, cfg: &mut Config) {
        if self.clear_ssids || !self.ssids.is_empty() { cfg.trusted_ssids = self.ssids; }
        if self.clear_gateways || !self.gateways.is_empty() { cfg.trusted_gateway_macs = self.gateways; }
        if let Some(v) = self.kvm_rtt_ms { cfg.kvm_rtt_ms = v; }
        if let Some(v) = self.kvm_auto_peer { cfg.kvm_auto_peer = v; }
        if let Some(v) = self.wsl_tunnel_peer { cfg.wsl_tunnel_peer = v; }
        if let Some(v) = self.wsl_listen { cfg.wsl_listen = v; }
        if let Some(v) = self.wsl_tunnel_enabled { cfg.wsl_tunnel_enabled = v; }
        if let Some(v) = self.wsl_ssh_enabled { cfg.wsl_ssh_enabled = v; }
        if let Some(v) = self.wsl_distro { cfg.wsl_distro = v; }
        if let Some(v) = self.wsl_ssh_port { cfg.wsl_ssh_port = v; }
        if let Some(v) = self.wsl_dedicated { cfg.wsl_dedicated = v; }
        if let Some(v) = self.wsl_idle_shutdown_secs { cfg.wsl_idle_shutdown_secs = v; }
    }

    pub fn run(self) -> Result<()> {
        let key = crate::net::default_key_path();
        let cfg = Config::update(&key, |cfg| self.apply(cfg))?;
        show(&cfg)
    }
}

fn show(c: &Config) -> Result<()> {
    println!("KVM policy: enabled={}, edge={:?}, direct RTT < {} ms", c.kvm_enabled, c.kvm_edge, c.kvm_rtt_ms);
    println!("SSID: {}\nGateway MAC: {}", c.trusted_ssids.join(", "), c.trusted_gateway_macs.join(", "));
    println!("KVM peer: {}\nWSL listener: {} (enabled={}, peer={})", c.kvm_auto_peer,
        c.wsl_listen, c.wsl_tunnel_enabled && !c.wsl_tunnel_peer.is_empty(), c.wsl_tunnel_peer);
    println!("{} {} · {} · {} · dedicated={} · {} s", crate::i18n::tr("WSL SSH 主机", "WSL SSH host"),
        c.wsl_ssh_enabled, c.wsl_distro, c.wsl_ssh_port, c.wsl_dedicated, c.wsl_idle_shutdown_secs);
    #[cfg(win_mac_desktop)]
    match scenes::query() {
        Ok(report) => {
            println!("{}", report.kvm.describe());
            for peer in report.desktops { println!("Desktop: {peer}"); }
        }
        Err(_) => println!("KVM runtime unavailable (no compatible local node)"),
    }
    Ok(())
}

#[test]
fn wsl_host_options_and_legacy_defaults() -> Result<()> {
    let mut cfg: Config = serde_json::from_str("{}")?;
    Configure {
        wsl_ssh_enabled: Some(true), wsl_distro: Some("Alpine".into()), wsl_ssh_port: Some(2224),
        wsl_dedicated: Some(true), wsl_idle_shutdown_secs: Some(123), ..Default::default()
    }.apply(&mut cfg);
    cfg.validate()?;
    assert!(cfg.wsl_ssh_enabled && cfg.wsl_dedicated);
    assert_eq!((&*cfg.wsl_distro, cfg.wsl_ssh_port, cfg.wsl_idle_shutdown_secs), ("Alpine", 2224, 123));
    let json = serde_json::to_value(&cfg)?;
    assert!(json.get("sync_root_dir").is_none() && json.get("mac_local_ime").is_none());
    let mut original = cfg.clone();
    original.mac_local_ime = true;
    original.sync_root_dir = "relative".into();
    assert!(original.validate().is_err());
    assert_eq!(cfg.merge(&original, &original)?, cfg);
    Ok(())
}

#[test]
fn scene_options_validate_loopback_addresses_and_network_names() -> Result<()> {
    let mut c = Config::default();
    Configure {
        ssids: vec!["Office Wi-Fi".into()], gateways: vec!["12-34-56-78-9a-BC".into()],
        wsl_listen: Some("[::1]:2200".parse()?), ..Default::default()
    }.apply(&mut c);
    c.validate()?;
    for invalid in ["0.0.0.0:22", "127.0.0.1:0", "[::]:1"] {
        assert!(Config { wsl_listen: invalid.parse()?, ..c.clone() }.validate().is_err());
    }
    for invalid in ["", "00:00:00:00:00:00", "11:22:33:44:55:gg", "ab-cd"] {
        assert!(Config { trusted_gateway_macs: vec![invalid.into()], ..c.clone() }.validate().is_err());
    }
    for invalid in ["", "new\nline", &"a".repeat(33)] {
        assert!(Config { trusted_ssids: vec![invalid.into()], ..c.clone() }.validate().is_err());
    }
    Ok(())
}

#[test]
fn wsl_revision_detects_reverted_policy_but_ignores_client_and_sync_changes() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("rcy-wsl-policy-{}", getrandom::u64().unwrap()));
    let key = dir.join("device.key");
    let base = Config::load(&key)?;
    assert!(serde_json::to_value(&base)?.get("wsl_host_revision").is_none());
    Config::update(&key, |c| c.wsl_ssh_enabled = true)?;
    Config::update(&key, |c| c.wsl_ssh_enabled = false)?;
    Config::update(&key, |c| c.wsl_distro = "Debian".into())?;
    Config::update(&key, |c| c.wsl_ssh_port += 1)?;
    Config::update(&key, |c| c.wsl_dedicated = true)?;
    Config::update(&key, |c| c.wsl_idle_shutdown_secs += 10)?;
    let mut editor = base.clone();
    editor.wsl_tunnel_enabled = false;
    editor.sync_receive = true;
    let saved = editor.save_changes(&key, &base)?;
    assert_eq!(saved.wsl_host_revision, 6);
    assert_eq!(saved.wsl_target_revision, 4);
    assert_eq!(saved.sync_receive_revision, 1);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn sync_receive_revision_survives_reenable_and_stale_editor() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("rcy-policy-{}", getrandom::u64().unwrap()));
    let key = dir.join("device.key");
    let base = Config::load(&key)?;
    assert!(serde_json::to_value(&base)?.get("sync_receive_revision").is_none());
    let active = Config::update(&key, |c| c.sync_receive = true)?;
    Config::update(&key, |c| c.sync_receive = false)?;
    let resumed = Config::update(&key, |c| c.sync_receive = true)?;
    assert_eq!(resumed.sync_receive_revision, active.sync_receive_revision + 2);
    let mut editor = active.clone();
    editor.clipboard_mib += 1;
    let saved = editor.save_changes(&key, &active)?;
    assert_eq!(saved.sync_receive_revision, resumed.sync_receive_revision);
    editor.sync_root_dir = dir.to_string_lossy().into_owned();
    let moved = editor.save_changes(&key, &active)?;
    assert_eq!(moved.sync_receive_revision, resumed.sync_receive_revision + 1);
    assert_eq!(Config::load(&key)?, moved);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn editor_keeps_unrelated_cli_changes() -> Result<()> {
    let base = Config::default();
    let cli = Config { kvm_enabled: true, ..base.clone() };
    let editor = Config { clipboard_mib: 120, ..base.clone() };
    let merged = editor.merge(&base, &cli)?;
    assert!(merged.kvm_enabled);
    assert_eq!(merged.clipboard_mib, 120);
    Ok(())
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
pub const HTML: u8 = 5;

#[cfg(win_mac_desktop)]
pub fn decode_html(bytes: &[u8]) -> Result<crate::clipboard::Content> {
    let (text, html) = markup::decode(bytes, crate::clipboard::MAX_TEXT)?;
    Ok(crate::clipboard::Content::Html(text, html))
}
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
    pub done: bool,
}

#[cfg(win_mac_desktop)]
impl DropReport {
    fn progress(path: &Path, current: usize, total: usize) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.replace(['\r', '\n'], " ");
        let message = format!("{} {current}/{total} · {name}", crate::i18n::tr("正在上传", "Uploading"));
        Self { message, copy: None, done: false }
    }
}

#[cfg(win_mac_desktop)]
#[test]
fn drop_progress_does_not_publish_unconfirmed_paths() {
    let report = DropReport::progress(Path::new("private/photos/image.jpg"), 2, 3);
    assert!(report.message.ends_with("2/3 · image.jpg"));
    assert!(!report.done && report.copy.is_none());
}

#[cfg(win_mac_desktop)]
type Upload = Box<dyn FnOnce() + Send>;

/// One bounded FIFO per viewer. Dropping the viewer closes its queue.
#[cfg(win_mac_desktop)]
#[derive(Default)]
pub(crate) struct DropQueue(std::sync::Mutex<Option<std::sync::mpsc::SyncSender<Upload>>>);

#[cfg(win_mac_desktop)]
impl DropQueue {
    fn submit(&self, job: Upload) -> Result<()> {
        let mut queue = self.0.lock().unwrap();
        if queue.is_none() {
            let (tx, rx) = std::sync::mpsc::sync_channel::<Upload>(8);
            std::thread::Builder::new().name("rcy-drop".into()).spawn(move || {
                while let Ok(job) = rx.recv() { job(); }
            })?;
            *queue = Some(tx);
        }
        queue.as_ref().unwrap().try_send(job)
            .map_err(|_| anyhow::anyhow!("{}", crate::i18n::tr("上传队列已满", "Upload queue full")))
    }
}

#[cfg(win_mac_desktop)]
pub(crate) fn drop_files(
    peer: iroh::EndpointId,
    paths: Vec<std::path::PathBuf>,
    key: &Path,
    report: impl Fn(DropReport) + Send + 'static,
) -> Result<()> {
    use crate::i18n::tr;
    ensure!(!paths.is_empty() && paths.len() <= 128, "{}", tr("请拖入 1–128 项", "Drop 1–128 items"));
    let config = Config::load(key)?;
    let dir = format!("~/{}", config.drop_target_dir);
    let proxy = crate::view::viewer_proxy();
    crate::view::local().drops.submit(Box::new(crate::session_log::log_worker(move || {
        let mut saved = Vec::new();
        let mut failure = None;
        let total = paths.len();
        let run = || -> Result<()> {
            let reply = proxy()?;
            let proxy = reply.strip_prefix("ok\t").ok_or_else(|| anyhow::anyhow!("{}", tr("终端代理不可用", "Terminal proxy unavailable")))?;
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            for (i, path) in paths.into_iter().enumerate() {
                report(DropReport::progress(&path, i + 1, total));
                match rt.block_on(crate::files::browser::upload(proxy, peer, &dir, &path)) {
                    Ok(remote) => saved.push(remote),
                    Err(e) => {
                        let reason = format!("{} · {e:#}", path.display());
                        crate::log!("rcY: upload failed: {reason}");
                        failure.get_or_insert(reason);
                    }
                }
            }
            Ok(())
        };
        if let Err(e) = run() {
            crate::log!("rcY: upload failed: {e:#}");
            failure = Some(format!("{e:#}"));
        }
        let message = if saved.len() == total {
            let target = if total == 1 { &saved[0] } else { &dir };
            format!("{} {total} · {target}", tr("上传完成", "Uploaded"))
        } else {
            let reason = failure.unwrap_or_default().chars().take(256).collect::<String>();
            format!("{} {}/{total} · {reason}", tr("上传失败", "Failed uploads"), total - saved.len())
        };
        let copy = (config.drop_copy_remote_path && !saved.is_empty()
            && saved.iter().all(|path| crate::files::browser::native_path(path))).then(|| saved.join("\n"));
        report(DropReport { message, copy, done: true });
    })))
}

/// PC set-1 input, after mapping the physical Command keys to Win and Control
/// keys to Ctrl. AppKit's KeyRouter owns ordinary key-ups (including missing
/// ones at the end of a Command chord). This mapper owns the two modifiers.
#[cfg(any(test, target_os = "macos"))]
#[derive(Default)]
pub(crate) struct SmartMacMapper {
    command: u8,
    control: u8,
    other_modifiers: u8,
    used: bool,
    win_sent: bool,
    ctrl_sent: bool,
    shortcuts: Vec<u16>,
}

#[cfg(any(test, target_os = "macos"))]
impl SmartMacMapper {
    const WIN: u16 = 0xe05b;
    const CTRL: u16 = 0x1d;

    fn shortcut(scan: u16) -> bool {
        // C V X Z A F S W T R L N O P Y
        matches!(scan, 0x2e | 0x2f | 0x2d | 0x2c | 0x1e | 0x21 | 0x1f | 0x11 | 0x14 | 0x13 | 0x26 | 0x31 | 0x18 | 0x19 | 0x15)
    }

    fn ctrl(&mut self, send: &mut impl FnMut(u16, bool)) {
        let down = self.control != 0 || !self.shortcuts.is_empty();
        if down != self.ctrl_sent {
            send(Self::CTRL, down);
            self.ctrl_sent = down;
        }
    }

    /// A local AppKit or viewer shortcut must not turn into a bare Win tap.
    pub(crate) fn local_shortcut(&mut self) {
        if self.command != 0 {
            self.used = true;
        }
    }

    // A click, drag or unlisted key resolves a deferred Command as Win.
    // Keep physical Control held when ending a borrowed shortcut modifier.
    pub(crate) fn command_as_win(&mut self, mut send: impl FnMut(u16, bool)) {
        if self.command == 0 || self.win_sent {
            return;
        }
        self.used = true;
        self.shortcuts.clear();
        self.ctrl(&mut send);
        send(Self::WIN, true);
        self.win_sent = true;
    }

    pub(crate) fn reset(&mut self, mut send: impl FnMut(u16, bool)) {
        if self.win_sent {
            send(Self::WIN, false);
        }
        if self.ctrl_sent {
            send(Self::CTRL, false);
        }
        *self = Self::default();
    }

    pub(crate) fn key(&mut self, scan: u16, down: bool, mut send: impl FnMut(u16, bool)) {
        let update = |mask: &mut u8, bit: u8| {
            if down { *mask |= bit } else { *mask &= !bit }
        };
        match scan {
            Self::WIN | 0xe05c => {
                let held = self.command != 0;
                update(&mut self.command, if scan == Self::WIN { 1 } else { 2 });
                // Delay Win-down until the chord is known. A bare Win-up on
                // an unused Win would otherwise open the Start menu on ⌘C.
                if held && self.command == 0 {
                    self.shortcuts.clear();
                    self.ctrl(&mut send);
                    if !self.used {
                        send(Self::WIN, true);
                    }
                    if self.win_sent || !self.used {
                        send(Self::WIN, false);
                    }
                    self.win_sent = false;
                    self.used = false;
                }
                return;
            }
            Self::CTRL | 0xe01d => {
                update(&mut self.control, if scan == Self::CTRL { 1 } else { 2 });
                self.ctrl(&mut send);
                return;
            }
            0x2a => update(&mut self.other_modifiers, 1),
            0x36 => update(&mut self.other_modifiers, 2),
            0x38 => update(&mut self.other_modifiers, 4),
            0xe038 => update(&mut self.other_modifiers, 8),
            _ => {}
        }
        if !down {
            send(scan, false);
            self.shortcuts.retain(|&k| k != scan);
            self.ctrl(&mut send);
            return;
        }
        // Shift is part of e.g. ⌘⇧Z. Keep Command deferred until the actual key.
        if matches!(scan, 0x2a | 0x36) {
            send(scan, true);
            return;
        }
        if self.command != 0 && self.control == 0 && self.other_modifiers & 12 == 0 && Self::shortcut(scan) {
            self.used = true;
            if self.win_sent {
                send(Self::WIN, false);
                self.win_sent = false;
            }
            if !self.shortcuts.contains(&scan) {
                self.shortcuts.push(scan);
            }
            self.ctrl(&mut send);
        } else {
            self.command_as_win(&mut send);
        }
        send(scan, true);
    }
}

#[cfg(test)]
mod smart_mac_tests {
    use super::SmartMacMapper;
    const CMD: u16 = 0xe05b;
    const CTRL: u16 = 0x1d;
    const C: u16 = 0x2e;
    const D: u16 = 0x20;

    fn events(keys: &[(u16, bool)]) -> Vec<(u16, bool)> {
        let mut mapper = SmartMacMapper::default();
        let mut out = Vec::new();
        for &(key, down) in keys {
            mapper.key(key, down, |k, d| out.push((k, d)));
        }
        mapper.reset(|k, d| out.push((k, d)));
        out
    }

    #[test]
    fn command_c_and_all_listed_chords_borrow_left_control() {
        for k in [C, 0x2f, 0x2d, 0x2c, 0x1e, 0x21, 0x1f, 0x11, 0x14, 0x13, 0x26, 0x31, 0x18, 0x19, 0x15] {
            assert_eq!(
                events(&[(CMD, true), (k, true), (k, false), (CMD, false)]),
                [(CTRL, true), (k, true), (k, false), (CTRL, false)]
            );
        }
    }

    #[test]
    fn physical_control_is_native_and_survives_borrowed_control() {
        let keys = [(CTRL, true), (C, true), (C, false), (CTRL, false)];
        assert_eq!(events(&keys), keys);
        assert_eq!(
            events(&[
                (CMD, true),
                (C, true),
                (0xe01d, true),
                (C, false),
                (CMD, false),
                (D, true),
                (D, false),
                (0xe01d, false)
            ]),
            [(CTRL, true), (C, true), (C, false), (D, true), (D, false), (CTRL, false)]
        );
    }

    #[test]
    fn command_tap_and_unlisted_chords_keep_win() {
        let tap = [(CMD, true), (CMD, false)];
        assert_eq!(events(&tap), tap);
        for k in [D, 0x12, 0x0f] {
            let chord = [(CMD, true), (k, true), (k, false), (CMD, false)];
            assert_eq!(events(&chord), chord);
        }
    }

    #[test]
    fn command_shift_shortcuts_keep_shift_and_borrow_ctrl() {
        for shift in [0x2a, 0x36] {
            for k in [0x2c, 0x21, 0x14, 0x1f, 0x31, 0x19] {
                assert_eq!(
                    events(&[(CMD, true), (shift, true), (k, true), (k, false), (shift, false), (CMD, false)]),
                    [(shift, true), (CTRL, true), (k, true), (k, false), (CTRL, false), (shift, false)]
                );
            }
        }
    }

    #[test]
    fn command_click_resolves_before_the_button_and_does_not_tap_on_release() {
        let mut mapper = SmartMacMapper::default();
        let mut out = vec![];
        mapper.key(CMD, true, |k, d| out.push((k, d)));
        assert!(out.is_empty());
        mapper.command_as_win(|k, d| out.push((k, d)));
        assert_eq!(out, [(CMD, true)]);
        // A drag and its button-up must not synthesize extra Win presses.
        mapper.command_as_win(|k, d| out.push((k, d)));
        mapper.command_as_win(|k, d| out.push((k, d)));
        mapper.key(CMD, false, |k, d| out.push((k, d)));
        mapper.command_as_win(|k, d| out.push((k, d)));
        assert_eq!(out, [(CMD, true), (CMD, false)]);
    }

    #[test]
    fn command_pointer_chord_preserves_physical_control_and_resets_on_focus_loss() {
        let mut mapper = SmartMacMapper::default();
        let mut out = vec![];
        let mut send = |k, d| out.push((k, d));
        mapper.key(CMD, true, &mut send);
        mapper.key(C, true, &mut send);
        mapper.key(CTRL, true, &mut send);
        mapper.command_as_win(&mut send);
        mapper.key(C, false, &mut send);
        mapper.reset(&mut send);
        mapper.key(CMD, false, &mut send);
        assert_eq!(
            out,
            [(CTRL, true), (C, true), (CMD, true), (C, false), (CMD, false), (CTRL, false)]
        );
    }

    #[test]
    fn alternating_and_repeated_chords_balance_modifiers() {
        assert_eq!(
            events(&[
                (CMD, true),
                (C, true),
                (C, true),
                (C, false),
                (D, true),
                (D, false),
                (C, true),
                (C, false),
                (CMD, false)
            ]),
            [
                (CTRL, true),
                (C, true),
                (C, true),
                (C, false),
                (CTRL, false),
                (CMD, true),
                (D, true),
                (D, false),
                (CMD, false),
                (CTRL, true),
                (C, true),
                (C, false),
                (CTRL, false)
            ]
        );
    }

    #[test]
    fn swallowed_shortcuts_and_two_command_keys_do_not_leak_win() {
        let mut mapper = SmartMacMapper::default();
        let mut out = vec![];
        let mut send = |scan, down| out.push((scan, down));
        mapper.key(CMD, true, &mut send);
        mapper.local_shortcut();
        mapper.key(CMD, false, &mut send);
        mapper.key(CMD, true, &mut send);
        mapper.key(0xe05c, true, &mut send);
        mapper.key(CMD, false, &mut send);
        mapper.key(C, true, &mut send);
        mapper.key(C, false, &mut send);
        mapper.key(0xe05c, false, &mut send);
        mapper.reset(&mut send);
        assert_eq!(out, [(CTRL, true), (C, true), (C, false), (CTRL, false)]);
    }

    #[test]
    fn focus_reset_releases_modifiers_without_tapping_pending_win() {
        assert!(events(&[(CMD, true)]).is_empty());
        assert_eq!(events(&[(CMD, true), (C, true)]), [(CTRL, true), (C, true), (CTRL, false)]);
        assert_eq!(events(&[(CMD, true), (D, true)]), [(CMD, true), (D, true), (CMD, false)]);
        assert_eq!(events(&[(CMD, true), (C, true), (CMD, false)]), [(CTRL, true), (C, true), (CTRL, false)]);
    }
}

/// Process-local signals, reported at lifecycle edges only. A scene may have
/// several concurrent sessions as well as a long-running policy owner.
#[cfg(any(win_mac_desktop, test))]
#[derive(Clone, Copy)]
pub(crate) enum Scene {
    Kvm,
    RemoteDesktop,
    WslSsh,
    FileSync,
}

#[cfg(any(win_mac_desktop, test))]
#[derive(Default)]
struct RuntimeStatus {
    reported: u8,
    sessions: [usize; 4],
}

#[cfg(any(win_mac_desktop, test))]
impl RuntimeStatus {
    fn active(&self, scene: Scene) -> bool {
        self.reported & (1 << scene as u8) != 0 || self.sessions[scene as usize] != 0
    }

    #[cfg(win_mac_desktop)]
    fn mask(&self) -> u8 {
        self.sessions.iter().enumerate().fold(self.reported, |bits, (i, &n)| bits | (u8::from(n != 0) << i))
    }

    fn summary(&self, online: bool) -> String {
        use crate::i18n::tr;
        let mut labels = Vec::new();
        for (scene, label) in [
            (Scene::Kvm, tr("键鼠共享 KVM", "KVM")),
            (Scene::RemoteDesktop, tr("远程桌面", "Remote desktop")),
            (Scene::WslSsh, tr("WSL SSH 隧道", "WSL SSH tunnel")),
            (Scene::FileSync, tr("目录同步", "Folder sync")),
        ] {
            if self.active(scene) {
                labels.push(label);
            }
        }
        // Standby is derived: it can never coexist with another scene.
        if labels.is_empty() {
            labels.push(if online {
                tr("在线待机", "Online · Idle")
            } else {
                tr("离线 · 节点或中继不可用", "Offline · node or relay unavailable")
            });
        }
        format!("rcY · {}", labels.join(" · "))
    }
}

#[cfg(win_mac_desktop)]
static STATUS: std::sync::Mutex<RuntimeStatus> = std::sync::Mutex::new(RuntimeStatus { reported: 0, sessions: [0; 4] });
#[cfg(win_mac_desktop)]
static ON_CHANGE: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();
#[cfg(win_mac_desktop)]
pub(crate) static LOBBY: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

#[cfg(win_mac_desktop)]
pub(crate) fn on_scene_change(notify: fn()) {
    let _ = ON_CHANGE.set(notify);
}

#[cfg(win_mac_desktop)]
static ONLINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(win_mac_desktop)]
pub(crate) fn set_online(online: bool) {
    if ONLINE.swap(online, std::sync::atomic::Ordering::AcqRel) != online { notify(); }
}

#[cfg(win_mac_desktop)]
pub(crate) fn scene_summary() -> String {
    let reported = STATUS.lock().unwrap().mask() | scenes::remote_mask();
    RuntimeStatus { reported, ..Default::default() }.summary(ONLINE.load(std::sync::atomic::Ordering::Acquire))
}

#[cfg(all(test, win_mac_desktop))]
pub(crate) fn scene_active(scene: Scene) -> bool {
    STATUS.lock().unwrap().active(scene)
}

#[cfg(win_mac_desktop)]
fn update_scene(scene: Scene, change: impl FnOnce(&mut RuntimeStatus)) {
    let mut state = STATUS.lock().unwrap();
    let before = state.active(scene);
    change(&mut state);
    let changed = before != state.active(scene);
    drop(state);
    if changed {
        scenes::wake();
        notify();
    }
}

#[cfg(win_mac_desktop)]
pub(crate) fn notify() {
    if let Some(ctx) = LOBBY.get() { ctx.request_repaint(); }
    if let Some(notify) = ON_CHANGE.get() { notify(); }
}

#[cfg(win_mac_desktop)]
pub(crate) fn set_scene(scene: Scene, active: bool) {
    update_scene(scene, |state| {
        let bit = 1 << scene as u8;
        if active {
            state.reported |= bit;
        } else {
            state.reported &= !bit;
        }
    });
}

#[cfg(win_mac_desktop)]
pub(crate) struct SceneGuard(Scene);

#[cfg(win_mac_desktop)]
impl SceneGuard {
    pub(crate) fn enter(scene: Scene) -> Self {
        update_scene(scene, |state| state.sessions[scene as usize] += 1);
        Self(scene)
    }
}

#[cfg(win_mac_desktop)]
impl Drop for SceneGuard {
    fn drop(&mut self) {
        update_scene(self.0, |state| state.sessions[self.0 as usize] -= 1);
    }
}

#[test]
fn concurrent_scenes_return_to_standby_only_when_all_end() {
    let mut status = RuntimeStatus::default();
    let idle = status.summary(true);
    assert_ne!(idle, status.summary(false));
    assert!(status.summary(false).contains("离线") || status.summary(false).contains("Offline"));
    assert!(matches!(idle.as_str(), "rcY · 在线待机" | "rcY · Online · Idle"));
    status.reported = 1 << Scene::RemoteDesktop as u8;
    let desktop = status.summary(true);
    assert_ne!(desktop, idle);
    status.sessions[Scene::WslSsh as usize] = 2;
    assert_ne!(status.summary(true), desktop);
    status.sessions[Scene::WslSsh as usize] -= 1;
    status.reported = 0;
    assert_ne!(status.summary(true), idle);
    status.reported = 1 << Scene::WslSsh as u8;
    let tunnel = status.summary(true);
    status.sessions[Scene::WslSsh as usize] -= 1;
    assert_eq!(status.summary(true), tunnel);
    status.reported = 0;
    assert_eq!(status.summary(true), idle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(win_mac_desktop)]
    #[test]
    fn deleting_a_broken_config_recovers_even_if_the_previous_snapshot_was_default() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("rcy-reload-{:x}", getrandom::u64().unwrap()));
        let key = dir.join("device.key");
        std::fs::create_dir(&dir)?;
        let mut cache = ConfigCache::default();
        assert_eq!(cache.changed(&key)?, Some(Config::default()));
        assert_eq!(cache.changed(&key)?, None);
        std::fs::write(Config::path(&key), "{")?;
        assert!(cache.changed(&key).is_err());
        std::fs::remove_file(Config::path(&key))?;
        assert_eq!(cache.changed(&key)?, Some(Config::default()));
        assert_eq!(cache.changed(&key)?, None);
        std::fs::remove_dir(dir)?;
        Ok(())
    }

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
            trusted_ssids: vec!["Office".into()],
            clipboard_mib: 256,
            drop_target_dir: "Desktop".into(),
            drop_copy_remote_path: true,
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
    fn html_hash_includes_markup_and_fallback_text() -> Result<()> {
        use crate::clipboard::Content;
        let content = Content::Html("你好".into(), "<b>你好</b>".into());
        let (format, bytes) = content.encode()?;
        assert_eq!(format, HTML);
        assert_eq!(clipboard_hash(&content), clipboard_hash(&decode_html(&bytes)?));
        for changed in [Content::Html("hi".into(), "<b>你好</b>".into()),
                        Content::Html("你好".into(), "<i>你好</i>".into())] {
            assert_ne!(clipboard_hash(&content), clipboard_hash(&changed));
        }
        Ok(())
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

#[test]
fn kvm_legacy_network_rules_migrate_without_changing_access() {
    let cfg: Config = serde_json::from_str(r#"{"dorm_ssids":["Office"],"dorm_gateway_macs":["02:01:02:03:04:05"]}"#).unwrap();
    cfg.validate().unwrap();
    assert!(!cfg.kvm_enabled);
    let saved = serde_json::to_value(&cfg).unwrap();
    assert_eq!(saved["trusted_ssids"][0], "Office");
    assert_eq!(saved["trusted_gateway_macs"][0], "02:01:02:03:04:05");
    assert!(saved.get("dorm_ssids").is_none());
    assert_eq!(serde_json::from_value::<Config>(saved).unwrap(), cfg);
}
