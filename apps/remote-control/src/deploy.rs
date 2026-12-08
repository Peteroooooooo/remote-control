//! Batch deployment (`deploy` subcommand & adjacent `deploy.toml` bootstrap).
//!
//! Lets an administrator export a single `deploy.toml` (or PowerShell snippet)
//! containing pre-authorized controllers (`allow`), private relay codes
//! (`relays`), and unattended host settings, then drop it next to
//! `remote-control.exe` (or pass it to `remote-control deploy --config ...`)
//! for zero-touch provisioning with manual-only update policy.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Args;
use iroh::{EndpointId, RelayUrl};
use rc_ident::{
    conn_code::{ConnCode, Find},
    relay_code::RelayCode,
};

use crate::{
    log, net,
    store::{self, Settings, Store},
};

#[derive(Args)]
pub struct DeployArgs {
    /// Path to deploy.toml (default: deploy.toml next to remote-control.exe).
    #[arg(short = 'c', long)]
    pub config: Option<PathBuf>,
    /// Override device key path (default: %APPDATA%\remote-control\device.key).
    #[arg(long)]
    pub key: Option<PathBuf>,
    /// Skip installing the Windows background service even if install_service = true.
    #[arg(long)]
    pub no_service: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeployConfig {
    pub name: Option<String>,
    pub allow: Vec<String>,
    pub relays: Vec<String>,
    pub relay_primary: Option<bool>,
    pub public_relays: Option<bool>,
    pub lan_visible: Option<bool>,
    pub boot_online: Option<bool>,
    pub lock_control: Option<bool>,
    pub stay_awake: Option<bool>,
    pub host_only: Option<bool>,
    pub ai_admin: Option<bool>,
    pub install_service: bool,
    pub open_lobby: bool,
}

impl Default for DeployConfig {
    fn default() -> Self {
        Self {
            name: None,
            allow: Vec::new(),
            relays: Vec::new(),
            relay_primary: None,
            public_relays: None,
            lan_visible: None,
            boot_online: Some(true),
            lock_control: Some(true),
            stay_awake: Some(true),
            host_only: None,
            ai_admin: None,
            install_service: true,
            open_lobby: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ApplySummary {
    pub device_id: EndpointId,
    pub allowed_ids: Vec<EndpointId>,
    pub relay_count: usize,
}

fn strip_comment(line: &str) -> &str {
    let mut in_quote = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quote => escaped = true,
            '"' => in_quote = !in_quote,
            '#' if !in_quote => return &line[..i],
            _ => {}
        }
    }
    line
}

fn unquote(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out
    } else if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn parse_bool(raw: &str, key: &str) -> Result<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "on" | "yes" => Ok(true),
        "false" | "0" | "off" | "no" => Ok(false),
        other => bail!("invalid boolean for `{key}`: {other}"),
    }
}

fn parse_string_list(raw: &str) -> Result<Vec<String>> {
    let s = raw.trim();
    if !s.starts_with('[') || !s.ends_with(']') {
        let single = unquote(s);
        return Ok(if single.is_empty() { Vec::new() } else { vec![single] });
    }
    let inner = &s[1..s.len() - 1];
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quote => {
                cur.push(ch);
                escaped = true;
            }
            '"' => {
                cur.push(ch);
                in_quote = !in_quote;
            }
            ',' if !in_quote => {
                let v = unquote(&cur);
                if !v.is_empty() {
                    items.push(v);
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let v = unquote(&cur);
    if !v.is_empty() {
        items.push(v);
    }
    Ok(items)
}

/// Parses a `deploy.toml` document (subset of TOML: strings, booleans, string arrays, `#` comments).
pub fn parse_deploy_toml(text: &str) -> Result<DeployConfig> {
    let mut cfg = DeployConfig::default();
    let mut lines = text.lines().peekable();
    while let Some(raw_line) = lines.next() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let Some((k, v_first)) = line.split_once('=') else {
            bail!("invalid line in deploy.toml: {line}");
        };
        let key = k.trim();
        let mut val = v_first.trim().to_string();
        // Support multi-line arrays `[ ... ]`.
        if val.starts_with('[') && !val.ends_with(']') {
            for next_line in lines.by_ref() {
                let part = strip_comment(next_line).trim();
                if !part.is_empty() {
                    val.push(' ');
                    val.push_str(part);
                }
                if part.ends_with(']') {
                    break;
                }
            }
        }
        match key {
            "name" => cfg.name = Some(unquote(&val)),
            "allow" => cfg.allow = parse_string_list(&val)?,
            "relays" | "relay" => cfg.relays = parse_string_list(&val)?,
            "relay_primary" => cfg.relay_primary = Some(parse_bool(&val, key)?),
            "public_relays" => cfg.public_relays = Some(parse_bool(&val, key)?),
            "lan_visible" => cfg.lan_visible = Some(parse_bool(&val, key)?),
            "boot_online" => cfg.boot_online = Some(parse_bool(&val, key)?),
            "lock_control" => cfg.lock_control = Some(parse_bool(&val, key)?),
            "stay_awake" => cfg.stay_awake = Some(parse_bool(&val, key)?),
            "host_only" => cfg.host_only = Some(parse_bool(&val, key)?),
            "ai_admin" => cfg.ai_admin = Some(parse_bool(&val, key)?),
            "install_service" => cfg.install_service = parse_bool(&val, key)?,
            "open_lobby" => cfg.open_lobby = parse_bool(&val, key)?,
            _ => {}
        }
    }
    Ok(cfg)
}

fn quote(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// Renders a clean, human-readable `deploy.toml` file for batch provisioning.
pub fn render_deploy_toml(cfg: &DeployConfig) -> String {
    let mut out = String::new();
    out.push_str("# Remote Control batch deployment config (manual-only updates)\n");
    out.push_str("# Place next to remote-control.exe or run: remote-control.exe deploy --config deploy.toml\n\n");
    if let Some(name) = &cfg.name
        && !name.is_empty()
    {
        out.push_str(&format!("name = {}\n", quote(name)));
    }
    let allow_list: Vec<String> = cfg.allow.iter().map(|s| quote(s)).collect();
    out.push_str(&format!("allow = [{}]\n", allow_list.join(", ")));
    let relay_list: Vec<String> = cfg.relays.iter().map(|s| quote(s)).collect();
    out.push_str(&format!("relays = [{}]\n", relay_list.join(", ")));
    if let Some(v) = cfg.relay_primary {
        out.push_str(&format!("relay_primary = {v}\n"));
    }
    if let Some(v) = cfg.public_relays {
        out.push_str(&format!("public_relays = {v}\n"));
    }
    if let Some(v) = cfg.lan_visible {
        out.push_str(&format!("lan_visible = {v}\n"));
    }
    if let Some(v) = cfg.boot_online {
        out.push_str(&format!("boot_online = {v}\n"));
    }
    if let Some(v) = cfg.lock_control {
        out.push_str(&format!("lock_control = {v}\n"));
    }
    if let Some(v) = cfg.stay_awake {
        out.push_str(&format!("stay_awake = {v}\n"));
    }
    if let Some(v) = cfg.host_only {
        out.push_str(&format!("host_only = {v}\n"));
    }
    if let Some(v) = cfg.ai_admin {
        out.push_str(&format!("ai_admin = {v}\n"));
    }
    out.push_str(&format!("install_service = {}\n", cfg.install_service));
    out.push_str(&format!("open_lobby = {}\n", cfg.open_lobby));
    out
}

/// Renders a single copy-paste PowerShell deployment snippet that writes
/// `deploy.toml` next to `remote-control.exe` and runs `deploy`.
pub fn render_powershell_command(cfg: &DeployConfig) -> String {
    let toml = render_deploy_toml(cfg);
    format!(
        "$cfg = @'\n{toml}'@\nSet-Content -Encoding UTF8 -Path .\\deploy.toml -Value $cfg\n.\\remote-control.exe deploy --config .\\deploy.toml"
    )
}

fn parse_allow_entry(raw: &str) -> Result<(EndpointId, Vec<RelayUrl>, Vec<std::net::SocketAddr>)> {
    let s = raw.trim();
    if let Ok(id) = s.parse::<EndpointId>() {
        return Ok((id, Vec::new(), Vec::new()));
    }
    if let Some((code, _)) = ConnCode::find(s) {
        let relays = match code.find {
            Find::Relay(urls) => urls,
            Find::Public(n) => net::public_relay(n).into_iter().collect(),
            Find::Nowhere => Vec::new(),
        };
        return Ok((code.device, relays, code.addrs));
    }
    bail!("invalid allow entry `{s}`: expected 64-char device ID or rc1... connection code")
}

fn parse_relay_entry(raw: &str) -> Result<Vec<RelayUrl>> {
    let s = raw.trim();
    if s.starts_with("rcr1") || s.contains("rcr1") {
        let code = RelayCode::decode(s).with_context(|| format!("decode relay code `{s}`"))?;
        let urls = code.urls;
        if urls.is_empty() {
            bail!("relay code `{s}` has no valid URLs");
        }
        rc_relay::tls::learn_all(&urls);
        return Ok(urls);
    }
    let urls = store::relay_urls(s);
    if urls.is_empty() {
        bail!("invalid relay entry `{s}`");
    }
    Ok(urls)
}

/// Applies `cfg` to `settings.txt` and `devices.txt` next to `key_path`.
pub fn apply_config(cfg: &DeployConfig, key_path: &Path) -> Result<ApplySummary> {
    let device_id = net::load_key(key_path)
        .with_context(|| format!("load or create key {}", key_path.display()))?
        .public();

    let settings_path = store::settings_path(key_path);
    let mut settings = Settings::load(&settings_path);
    if let Some(name) = &cfg.name {
        settings.name = store::clean(name);
    }
    if !cfg.relays.is_empty() {
        let mut next_relays: Vec<Vec<RelayUrl>> = Vec::new();
        for entry in &cfg.relays {
            let urls = parse_relay_entry(entry)?;
            if !next_relays.iter().flatten().any(|u| urls.contains(u)) {
                next_relays.push(urls);
            }
        }
        settings.relays = next_relays;
    }
    if let Some(v) = cfg.relay_primary {
        settings.primary = v;
    }
    if let Some(v) = cfg.public_relays {
        settings.public_relays = v;
    }
    if let Some(v) = cfg.lan_visible {
        settings.lan_visible = v;
    }
    if let Some(v) = cfg.boot_online {
        settings.boot_online = v;
    }
    if let Some(v) = cfg.lock_control {
        settings.lock_control = v;
    }
    if let Some(v) = cfg.stay_awake {
        settings.stay_awake = v;
    }
    if let Some(v) = cfg.host_only {
        settings.host_only = v;
    }
    if let Some(v) = cfg.ai_admin {
        settings.ai_admin = v;
    }
    settings.save(&settings_path)?;

    let devices_path = store::devices_path(key_path);
    let mut store = Store::load(&devices_path)?;
    let mut allowed_ids = Vec::new();
    for entry in &cfg.allow {
        let (id, relays, addrs) = parse_allow_entry(entry)?;
        if id == device_id {
            continue;
        }
        let dev = store.add(id);
        dev.auto_accept = true;
        dev.tell = true;
        if !relays.is_empty() {
            dev.relays = relays;
        }
        if !addrs.is_empty() {
            dev.addrs = addrs;
        }
        if !allowed_ids.contains(&id) {
            allowed_ids.push(id);
        }
    }
    store.save()?;

    Ok(ApplySummary {
        device_id,
        allowed_ids,
        relay_count: settings.relays.len(),
    })
}

pub fn run_cli(args: DeployArgs) -> Result<()> {
    let config_path = match args.config {
        Some(p) => p,
        None => {
            let exe = crate::install::live_exe().context("locate current executable")?;
            exe.with_file_name("deploy.toml")
        }
    };
    let text = std::fs::read_to_string(&config_path)
        .with_context(|| format!("read {}", config_path.display()))?;
    let cfg = parse_deploy_toml(&text)?;
    let key_path = args.key.unwrap_or_else(net::default_key_path);
    let summary = apply_config(&cfg, &key_path)?;

    println!("Device ID: {}", summary.device_id);
    println!(
        "Applied deploy config: {} authorized controller(s), {} private relay(s).",
        summary.allowed_ids.len(),
        summary.relay_count
    );

    if cfg.install_service && !args.no_service {
        println!("Installing background service...");
        crate::install::install(&summary.allowed_ids, Some(&key_path), None)?;
    }

    if cfg.open_lobby {
        let exe = crate::install::live_exe().context("locate current executable")?;
        Command::new(&exe).spawn().context("launch lobby")?;
    }
    Ok(())
}

/// Outcome of applying an adjacent `deploy.toml` during lobby startup.
#[derive(Clone, Debug, Default)]
pub struct AdjacentDeployOutcome {
    /// `deploy.toml` requested `install_service = true`, but the lobby was
    /// launched without administrator privileges so it should trigger a UAC
    /// `install-service` flow once the lobby backend is ready.
    pub need_elevated_service: bool,
    /// Whether `deploy.toml` requested opening the lobby window (`open_lobby`).
    pub open_lobby: bool,
}

/// Checks for an adjacent `deploy.toml` next to `remote-control.exe` on startup.
/// If present, applies it once and renames it to `deploy.toml.applied`.
pub fn maybe_apply_adjacent_deploy_toml() -> Option<AdjacentDeployOutcome> {
    let exe = crate::install::live_exe().ok()?;
    let cfg_path = exe.with_file_name("deploy.toml");
    if !cfg_path.exists() {
        return None;
    }
    let text = match std::fs::read_to_string(&cfg_path) {
        Ok(t) => t,
        Err(e) => {
            log!("deploy.toml read failed: {e:#}");
            return None;
        }
    };
    let cfg = match parse_deploy_toml(&text) {
        Ok(c) => c,
        Err(e) => {
            log!("deploy.toml parse failed: {e:#}");
            return None;
        }
    };
    let key_path = net::default_key_path();
    match apply_config(&cfg, &key_path) {
        Ok(summary) => {
            let applied = exe.with_file_name("deploy.toml.applied");
            let _ = std::fs::remove_file(&applied);
            if let Err(e) = std::fs::rename(&cfg_path, &applied) {
                log!("rename deploy.toml -> deploy.toml.applied failed: {e:#}");
            }
            let svc_state = crate::install::service_running();
            #[cfg(windows)]
            let is_admin = unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool();
            #[cfg(not(windows))]
            let is_admin = unsafe { libc::geteuid() } == 0;
            let mut need_elevated_service = false;
            if cfg.install_service {
                if is_admin {
                    if let Err(e) = crate::install::install(&summary.allowed_ids, Some(&key_path), None) {
                        log!("deploy.toml auto install_service failed: {e:#}");
                        if svc_state == Some(true) && crate::install::can_control_service() {
                            let _ = crate::install::stop_service_now();
                            if let Err(re) = crate::install::start_service() {
                                log!("deploy.toml service restart failed: {re:#}");
                            }
                        }
                    }
                } else {
                    log!("deploy.toml requests install_service without admin privileges; scheduling UAC install in lobby");
                    need_elevated_service = true;
                }
            } else if svc_state == Some(true) && crate::install::can_control_service() {
                let _ = crate::install::stop_service_now();
                if let Err(re) = crate::install::start_service() {
                    log!("deploy.toml service reload restart failed: {re:#}");
                }
            }
            log!(
                "Applied deploy.toml ({} controller(s), {} relay(s), need_elevated_service={need_elevated_service}, open_lobby={})",
                summary.allowed_ids.len(),
                summary.relay_count,
                cfg.open_lobby
            );
            Some(AdjacentDeployOutcome {
                need_elevated_service,
                open_lobby: cfg.open_lobby,
            })
        }
        Err(e) => {
            log!("deploy.toml apply failed: {e:#}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[test]
    fn deploy_toml_round_trips() {
        let ctrl = SecretKey::from_bytes(&[7u8; 32]).public().to_string();
        let cfg = DeployConfig {
            name: Some("Lab-PC-01".into()),
            allow: vec![ctrl.clone()],
            relays: vec!["https://relay.example.com/".into()],
            relay_primary: Some(true),
            public_relays: Some(false),
            lan_visible: Some(true),
            boot_online: Some(true),
            lock_control: Some(true),
            stay_awake: Some(false),
            host_only: Some(true),
            ai_admin: Some(false),
            install_service: true,
            open_lobby: false,
        };
        let text = render_deploy_toml(&cfg);
        let parsed = parse_deploy_toml(&text).expect("parse rendered toml");
        assert_eq!(parsed, cfg);
    }

    #[test]
    fn apply_config_writes_settings_and_authorized_controller() {
        let dir = std::env::temp_dir().join(format!("rc-deploy-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("device.key");

        let ctrl = SecretKey::from_bytes(&[42u8; 32]).public();
        let cfg = DeployConfig {
            name: Some("Office-01".into()),
            allow: vec![ctrl.to_string()],
            relays: vec!["https://relay.example.com/".into()],
            relay_primary: Some(true),
            public_relays: Some(false),
            lan_visible: Some(true),
            boot_online: Some(true),
            lock_control: Some(false),
            stay_awake: Some(true),
            host_only: Some(true),
            ai_admin: Some(false),
            install_service: false,
            open_lobby: false,
        };
        let summary = apply_config(&cfg, &key_path).expect("apply config");
        assert_eq!(summary.allowed_ids, vec![ctrl]);
        assert_eq!(summary.relay_count, 1);

        let settings = Settings::load(&store::settings_path(&key_path));
        assert_eq!(settings.name, "Office-01");
        assert!(!settings.public_relays);
        assert!(settings.host_only);
        assert!(!settings.ai_admin);
        assert!(!settings.lock_control);
        assert!(settings.primary);

        let store = Store::load(&store::devices_path(&key_path)).unwrap();
        let dev = store.get(&ctrl).expect("controller stored");
        assert!(dev.auto_accept);
        assert!(dev.tell);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
