//! Batch deployment (`deploy` subcommand & adjacent `deploy.toml` bootstrap).
//!
//! Lets an administrator export a single `deploy.toml` (or PowerShell snippet)
//! containing pre-authorized controllers (`allow`), private relay codes
//! (`relays`), and unattended host settings, then drop it next to
//! `remote-control.exe` (or pass it to `remote-control deploy --config ...`)
//! for zero-touch provisioning with manual-only update policy.

use std::path::{Path, PathBuf};
#[cfg(feature = "desktop")]
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Args;
use iroh::{EndpointId, RelayUrl};
use rc_ident::{
    batch_code::BatchCode,
    conn_code::{ConnCode, Find},
    relay_code::RelayCode,
};

#[cfg(win_mac_desktop)]
use crate::log;
use crate::{
    batch::{self, PendingEnrolls},
    net,
    store::{self, Settings, Store},
};

#[derive(Args)]
pub struct DeployArgs {
    /// Path to deploy.toml (required on Unix; Windows defaults to the file next to the executable).
    #[arg(short = 'c', long)]
    pub config: Option<PathBuf>,
    /// Override device key path (default: device.key in the current user's app data directory).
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
                    Some('r') => out.push('\r'),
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
        _ => bail!("invalid boolean for `{key}`"),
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
#[cfg(any(test, windows))]
pub fn parse_deploy_toml(text: &str) -> Result<DeployConfig> {
    parse_config(text, DeployConfig::default())
}

fn parse_config(text: &str, mut cfg: DeployConfig) -> Result<DeployConfig> {
    let mut lines = text.trim_start_matches('\u{feff}').lines().peekable();
    while let Some(raw_line) = lines.next() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let Some((k, v_first)) = line.split_once('=') else {
            bail!("invalid deploy.toml: expected key = value");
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

#[cfg(any(test, feature = "desktop"))]
fn quote(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"")
        .replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t");
    format!("\"{escaped}\"")
}

/// Renders a clean, human-readable `deploy.toml` file for batch provisioning.
#[cfg(any(test, feature = "desktop"))]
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

/// The export belongs to the controller, not its next startup's bootstrap.
#[cfg(feature = "desktop")]
pub fn export_config(cfg: &DeployConfig) -> Result<PathBuf> {
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")
        .context("cannot locate the current user's local app data")?).join("remote-control");
    #[cfg(unix)]
    let base = crate::service::user_data_dir();
    let path = base.join("deploy-export").join("deploy.toml");
    let exe = live_exe()?;
    if exe.parent().and_then(|p| p.canonicalize().ok()).zip(path.parent().and_then(|p| p.canonicalize().ok()))
        .is_some_and(|(a, b)| a == b)
    {
        bail!("export directory contains the running controller; cannot place a bootstrap config there");
    }
    store::write_atomic(&path, render_deploy_toml(cfg).as_bytes())?;
    Ok(path)
}

#[cfg(any(test, feature = "desktop"))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DeployTarget { Windows, MacOs, LinuxDesktop, LinuxHeadless }

#[cfg(any(test, feature = "desktop"))]
impl DeployTarget {
    #[cfg(feature = "desktop")]
    pub fn current_host() -> Self {
        if cfg!(windows) { Self::Windows }
        else if cfg!(target_os = "macos") { Self::MacOs }
        else if cfg!(feature = "desktop") { Self::LinuxDesktop }
        else { Self::LinuxHeadless }
    }
}

// The payload is TOML data, never PowerShell source.
#[cfg(any(test, feature = "desktop"))]
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let [a, b, c] = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        out.push(ALPHABET[(a >> 2) as usize] as char);
        out.push(ALPHABET[((a & 3) << 4 | b >> 4) as usize] as char);
        out.push(if chunk.len() > 1 { ALPHABET[((b & 15) << 2 | c >> 6) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHABET[(c & 63) as usize] as char } else { '=' });
    }
    out
}

/// Render an explicit local CLI invocation; an export must never bootstrap the controller.
#[cfg(any(test, feature = "desktop"))]
pub fn render_powershell_command(cfg: &DeployConfig) -> String {
    let payload = base64(render_deploy_toml(cfg).as_bytes());
    // Piping the GUI-subsystem executable makes even an interactive PowerShell wait.
    format!(r#"& {{ $ErrorActionPreference = 'Stop'; $p = New-TemporaryFile; try {{ $acl = [Security.AccessControl.FileSecurity]::new(); $acl.SetAccessRuleProtection($true, $false); $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.WindowsIdentity]::GetCurrent().User, 'FullControl', 'Allow')); Set-Acl -LiteralPath $p.FullName -AclObject $acl; [IO.File]::WriteAllBytes($p.FullName, [Convert]::FromBase64String('{payload}')); & '.\remote-control.exe' deploy --config $p.FullName | Out-Host; if ($LASTEXITCODE -ne 0) {{ throw "Deployment failed ($LASTEXITCODE)" }} }} finally {{ Remove-Item -LiteralPath $p.FullName -Force }} }}"#)
}

#[cfg(any(test, feature = "desktop"))]
pub fn render_posix_command(cfg: &DeployConfig, target: DeployTarget) -> String {
    let bin = if target == DeployTarget::MacOs { r#""/Applications/Remote Control.app/Contents/MacOS/remote-control""# } else { "remote-control" };
    let lines = render_deploy_toml(cfg).lines()
        .map(|line| format!("'{}'", line.replace('\'', "'\\''")))
        .collect::<Vec<_>>().join(" ");
    // Keep the trap local to this invocation, not the operator's interactive shell.
    format!(r#"(f=$(mktemp "${{TMPDIR:-/tmp}}/rc.XXXXXX") && trap 'rm -f "$f"' EXIT && chmod 600 "$f" && printf '%s\n' {lines} > "$f" && {bin} deploy --config "$f")"#)
}

#[cfg(any(test, feature = "desktop"))]
pub fn render_command(cfg: &DeployConfig, target: DeployTarget) -> String {
    match target {
        DeployTarget::Windows => render_powershell_command(cfg),
        _ => render_posix_command(cfg, target),
    }
}

#[cfg(any(windows, feature = "desktop"))]
fn live_exe() -> Result<PathBuf> {
    #[cfg(win_mac_desktop)]
    let exe = crate::install::live_exe();
    #[cfg(not(win_mac_desktop))]
    let exe = std::env::current_exe();
    exe.context("locate current executable")
}

fn find_to_relays(find: Find) -> Vec<RelayUrl> {
    match find {
        Find::Relay(urls) => urls,
        Find::Public(n) => net::public_relay(n).into_iter().collect(),
        Find::Nowhere => Vec::new(),
    }
}

type AllowEntry = (EndpointId, Vec<RelayUrl>, Vec<std::net::SocketAddr>, Option<BatchCode>);
fn parse_allow_entry(raw: &str) -> Result<AllowEntry> {
    let s = raw.trim();
    if let Ok(id) = s.parse::<EndpointId>() {
        return Ok((id, Vec::new(), Vec::new(), None));
    }
    if s.contains("rcb1") {
        let code = BatchCode::decode(s).map_err(|_| anyhow::anyhow!("invalid rcb1 batch enrollment code in allow"))?;
        return Ok((code.controller, Vec::new(), Vec::new(), Some(code)));
    }
    if let Some((code, _)) = ConnCode::find(s) {
        return Ok((code.device, find_to_relays(code.find), code.addrs, None));
    }
    bail!("invalid allow entry: expected a device ID, rc1... connection code, or rcb1... batch code")
}

fn parse_relay_entry(raw: &str) -> Result<Vec<RelayUrl>> {
    let s = raw.trim();
    if s.starts_with("rcr1") || s.contains("rcr1") {
        let code = RelayCode::decode(s).map_err(|_| anyhow::anyhow!("invalid relay code in deploy.toml"))?;
        let urls = code.urls;
        if urls.is_empty() {
            bail!("relay code has no valid URLs");
        }
        return Ok(urls);
    }
    let mut urls = Vec::new();
    for part in s.split([',', ' ']).filter(|part| !part.is_empty()) {
        let url = part.parse::<RelayUrl>().map_err(|_| anyhow::anyhow!("invalid relay URL in deploy.toml"))?;
        if !urls.contains(&url) { urls.push(url); }
    }
    if urls.is_empty() {
        bail!("empty relay entry in deploy.toml");
    }
    Ok(urls)
}

const ACTIVE_NODE_HINT: &str = "close the active lobby/host before file deployment, or use online set allow";

/// Only the service holding this identity may be paused, and only if its local protocol matches.
#[cfg(any(windows, test))]
fn check_deploy_service(id: EndpointId, mut request: impl FnMut(&str) -> Result<String>) -> Result<()> {
    let reply = request("peek").context(ACTIVE_NODE_HINT)?;
    if !reply.starts_with(&format!("ok\tme\t{id}\t1\t")) {
        bail!(ACTIVE_NODE_HINT);
    }
    crate::node::Node::check_local_ipc_version(request)
}

/// Applies `cfg` to `settings.txt` and `devices.txt` next to `key_path`.
pub fn apply_config(cfg: &DeployConfig, key_path: &Path) -> Result<ApplySummary> {
    // Validate every entry before creating the identity or changing any local settings.
    let entries = cfg.allow.iter().map(|s| parse_allow_entry(s)).collect::<Result<Vec<_>>>()?;
    let mut modes = std::collections::BTreeMap::new();
    for (id, _, _, batch) in &entries {
        let token = batch.as_ref().map(|code| code.token);
        if modes.insert(*id, token).is_some_and(|old| old != token) {
            bail!("conflicting allow entries for the same controller");
        }
    }
    let relay_groups = cfg.relays.iter().map(|s| parse_relay_entry(s)).collect::<Result<Vec<_>>>()?;
    if let Some(parent) = key_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let apply = || -> Result<ApplySummary> {
        let device_id = net::load_key(key_path)?.public();
        if entries.iter().any(|e| e.0 == device_id) {
            bail!("refusing to deploy this controller's own configuration onto itself");
        }
        persist_config(cfg, key_path, device_id, entries, relay_groups)
    };
    match net::IdLock::acquire(key_path, Duration::ZERO) {
        Ok(_lock) => apply(),
        #[cfg(not(windows))]
        Err(lock_error) => Err(lock_error.context(ACTIVE_NODE_HINT)),
        #[cfg(windows)]
        Err(lock_error) => {
            // Never interrupt an active lobby or an unrelated service. Only
            // pause the service pipe that advertises this exact device ID.
            let key_id = std::fs::read(key_path).ok()
                .and_then(|v| <[u8; 32]>::try_from(v).ok())
                .map(|bytes| iroh::SecretKey::from_bytes(&bytes).public())
                .filter(|id| !modes.contains_key(id));
            let Some(id) = key_id.filter(|_| crate::install::can_control_service()) else {
                return Err(lock_error.context(ACTIVE_NODE_HINT));
            };
            check_deploy_service(id, |cmd| crate::pipe::call(crate::node::PIPE, cmd, Duration::from_secs(1)))
                .map_err(|e| lock_error.context(e))?;

            // Even a failed stop may already have signaled the service. Always
            // attempt to restart it, including failed configuration writes.
            let applied = (|| {
                crate::install::stop_service_now()?;
                let _lock = net::IdLock::acquire(key_path, Duration::from_secs(3))?;
                apply()
            })();
            let restart = crate::install::start_service().and_then(|_| ensure_running());
            match (applied, restart) {
                (Ok(summary), Ok(())) => Ok(summary),
                (Err(e), Ok(())) => Err(e),
                (Ok(_), Err(e)) => Err(e.context("deployment written, but the previous service did not restart")),
                (Err(e), Err(r)) => Err(anyhow::anyhow!("deployment failed: {e:#}; restoring the previous service also failed: {r:#}")),
            }
        }
    }
}

#[cfg(windows)]
pub(super) fn ensure_running() -> Result<()> {
    for _ in 0..25 {
        if crate::install::service_running() == Some(true) { return Ok(()); }
        std::thread::sleep(Duration::from_millis(200));
    }
    bail!("service is not running")
}

fn persist_config(cfg: &DeployConfig, key_path: &Path, device_id: EndpointId, entries: Vec<AllowEntry>, relay_groups: Vec<Vec<RelayUrl>>) -> Result<ApplySummary> {
    let settings_path = store::settings_path(key_path);
    let mut settings = Settings::load(&settings_path);
    if let Some(name) = &cfg.name {
        settings.name = store::clean(name);
    }
    if !cfg.relays.is_empty() {
        let mut next_relays: Vec<rc_node::peer_book::RelayGroup> = Vec::new();
        for urls in relay_groups {
            rc_relay::tls::learn_all(&urls);
            if !next_relays.iter().flat_map(|g| &g.urls).any(|u| urls.contains(u)) {
                next_relays.push(rc_node::peer_book::RelayGroup::new(urls));
            }
        }
        settings.relays = next_relays;
    }
    if let Some(v) = cfg.relay_primary {
        settings.primary = v;
    }
    settings.primary &= settings.relays.first().is_some_and(|r| r.enabled);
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
    let devices_path = store::devices_path(key_path);
    let mut store = Store::load(&devices_path)?;
    let pending_path = batch::pending_path(key_path);
    let mut pending_enrolls = PendingEnrolls::load(&pending_path);
    let mut pending_dirty = false;
    let mut entries_changed = false;
    let mut allowed_ids = Vec::new();
    for (id, mut relays, addrs, pending_tok) in entries {
        if !settings.public_relays {
            relays.retain(|relay| net::public_index(relay).is_none());
        }
        if !allowed_ids.contains(&id) { allowed_ids.push(id); }
        if let Some(code) = pending_tok {
            // The controller may be offline. Save only the route and credential;
            // node creates the device permission after an authenticated ACK.
            pending_enrolls.insert_code(code);
            pending_dirty = true;
            continue;
        }
        pending_dirty |= pending_enrolls.remove(&id);
        entries_changed = true;
        let dev = store.add(id);
        dev.auto_accept = true;
        dev.tell = true;
        if !relays.is_empty() {
            dev.relays = relays;
        }
        if !addrs.is_empty() {
            dev.addrs = addrs;
        }
    }
    // Publish new credentials last: after a failed settings/device save the
    // service must not pick up an enrollment this deployment did not finish.
    settings.save(&settings_path)?;
    if entries_changed { store.save()?; }
    if pending_dirty { pending_enrolls.save(&pending_path)?; }

    Ok(ApplySummary {
        device_id,
        allowed_ids,
        relay_count: settings.active_relays().len(),
    })
}

pub fn run_cli(args: DeployArgs) -> Result<()> {
    let config_path = match args.config {
        Some(p) => p,
        #[cfg(windows)]
        None => live_exe()?.with_file_name("deploy.toml"),
        #[cfg(not(windows))]
        None => bail!("explicit local deployment requires --config PATH"),
    };
    let text = std::fs::read_to_string(&config_path)
        .with_context(|| format!("read {}", config_path.display()))?;
    #[cfg(windows)]
    let mut cfg = parse_deploy_toml(&text)?;
    // An omitted Unix lifecycle option is not a request to change the user's login items.
    #[cfg(not(windows))]
    let mut cfg = parse_config(&text, DeployConfig { install_service: false, boot_online: None, lock_control: None, stay_awake: None, ..DeployConfig::default() })?;
    cfg.install_service &= !args.no_service;
    #[cfg(feature = "desktop")]
    let default_identity = args.key.is_none();
    #[cfg(target_os = "macos")]
    let mac_boot = default_identity.then(|| {
        if cfg.install_service || cfg.boot_online == Some(true) { Some(true) }
        else if cfg.boot_online == Some(false) { Some(false) }
        else { None }
    }).flatten();
    let key_path = args.key.unwrap_or_else(net::default_key_path);
    let summary = apply_config(&cfg, &key_path)?;

    println!("Device ID: {}", summary.device_id);
    println!(
        "Deployment configured: {} controller(s), {} private relay(s). Batch enrollment completes when the controller acknowledges.",
        summary.allowed_ids.len(),
        summary.relay_count
    );

    #[cfg(windows)]
    if cfg.install_service {
        println!("Installing background service...");
        crate::install::install(&[], Some(&key_path), None)?;
        ensure_running().context("deployment configured, but service startup failed")?;
    }

    #[cfg(target_os = "macos")]
    if let Some(on) = mac_boot {
        crate::install::set_auto_start(on)?;
    }
    #[cfg(linux_desktop)]
    {
        if cfg.install_service {
            println!("No system service was installed; Linux desktop uses per-user login autostart.");
        }
        if default_identity && let Some(on) = cfg.boot_online {
            crate::install::set_auto_start(on)?;
        }
    }
    #[cfg(all(target_os = "linux", not(feature = "desktop")))]
    println!("For a systemd-managed headless host, configure StateDirectory= and RuntimeDirectory= in your unit; no service was installed.");

    #[cfg(feature = "desktop")]
    if default_identity && cfg.open_lobby {
        let exe = live_exe()?;
        Command::new(&exe).spawn().context("launch lobby")?;
    }
    Ok(())
}

/// Bind acknowledgment to the configuration read before a possibly long UAC prompt.
#[cfg(any(win_mac_desktop, test))]
pub struct DeployReceipt {
    path: PathBuf,
    input: String,
}

#[cfg(any(win_mac_desktop, test))]
impl DeployReceipt {
    #[cfg(not(windows))]
    pub fn finish(self) -> Result<()> {
        let current = std::fs::read_to_string(&self.path)?;
        if current != self.input {
            bail!("deploy.toml changed during installation; leaving the new configuration for the next run");
        }
        // The receipt is not a reusable config: never archive an enrollment credential.
        store::write_atomic(&self.path.with_extension("toml.applied"), b"# Local deployment setup completed. No enrollment credentials are retained here.\n")?;
        std::fs::remove_file(&self.path).context("consume the applied deploy.toml")
    }

    #[cfg(windows)]
    pub fn finish(self) -> Result<()> {
        use std::{io::Read, os::windows::{fs::OpenOptionsExt, io::AsRawHandle}};
        use windows::Win32::{
            Foundation::{GENERIC_READ, HANDLE},
            Storage::FileSystem::{DELETE, FILE_DISPOSITION_INFO, FILE_SHARE_READ, FileDispositionInfo, SetFileInformationByHandle},
        };

        // Deny concurrent writes/replacements from the comparison until we mark
        // this exact handle for deletion. A new bootstrap belongs to the next run.
        let mut input = std::fs::OpenOptions::new()
            .access_mode(GENERIC_READ.0 | DELETE.0)
            .share_mode(FILE_SHARE_READ.0)
            .open(&self.path)?;
        let mut current = String::new();
        input.read_to_string(&mut current)?;
        if current != self.input {
            bail!("deploy.toml changed during installation; leaving the new configuration for the next run");
        }
        // The receipt is not a reusable config: never archive an enrollment credential.
        store::write_atomic(&self.path.with_extension("toml.applied"), b"# Local deployment setup completed. No enrollment credentials are retained here.\n")?;
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        unsafe {
            SetFileInformationByHandle(
                HANDLE(input.as_raw_handle()),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }.context("consume the applied deploy.toml")

    }
}

#[cfg(win_mac_desktop)]
pub struct AdjacentDeployOutcome {
    pub after_elevation: Option<DeployReceipt>,
    pub open_lobby: bool,
}

/// Consume an adjacent bootstrap only once requested local setup succeeds.
/// Enrollment itself may remain pending while the controller is offline.
#[cfg(win_mac_desktop)]
pub fn maybe_apply_adjacent_deploy_toml(key: &Path) -> Option<AdjacentDeployOutcome> {
    let path = crate::install::live_exe().ok()?.with_file_name("deploy.toml");
    if !path.exists() { return None; }
    let run = || -> Result<AdjacentDeployOutcome> {
        let input = std::fs::read_to_string(&path)?;
        #[cfg(windows)]
        let cfg = parse_deploy_toml(&input)?;
        #[cfg(not(windows))]
        let cfg = parse_config(&input, DeployConfig { install_service: false, boot_online: None, lock_control: None, stay_awake: None, ..DeployConfig::default() })?;
        let summary = apply_config(&cfg, key)?;
        let receipt = DeployReceipt { path, input };
        #[cfg(windows)]
        if cfg.install_service {
            let is_admin = unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool();
            if !is_admin {
                return Ok(AdjacentDeployOutcome { after_elevation: Some(receipt), open_lobby: cfg.open_lobby });
            }
            crate::install::install(&[], Some(key), None)?;
            ensure_running().context("installed service did not start")?;
        }
        #[cfg(target_os = "macos")]
        if cfg.install_service || cfg.boot_online == Some(true) {
            crate::install::set_auto_start(true)?;
        }
        receipt.finish()?;
        log!("Deployment configured ({} controller(s), {} relay(s)); batch enrollment is acknowledged separately",
            summary.allowed_ids.len(), summary.relay_count);
        Ok(AdjacentDeployOutcome { after_elevation: None, open_lobby: cfg.open_lobby })
    };
    match run() {
        Ok(outcome) => Some(outcome),
        Err(e) => { log!("deploy.toml was not consumed: {e:#}"); None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[test]
    fn running_service_requires_matching_identity_and_ipc_version() {
        let id = SecretKey::from_bytes(&[7; 32]).public();
        let other = SecretKey::from_bytes(&[8; 32]).public();
        let expected = crate::node::Node::LOCAL_IPC_VERSION;
        for (owner, service, version, should_probe, success) in [
            (other, 1, expected, false, false),
            (id, 0, expected, false, false),
            (id, 1, expected + 1, true, false),
            (id, 1, expected, true, true),
        ] {
            let mut calls = Vec::new();
            let result = check_deploy_service(id, |cmd| {
                calls.push(cmd.to_owned());
                match cmd {
                    "peek" => Ok(format!("ok\tme\t{owner}\t{service}\tpc\n")),
                    "ipc-version" => Ok(format!("ok\t{version}")),
                    _ => panic!("unexpected request: {cmd}"),
                }
            });
            assert_eq!(result.is_ok(), success);
            assert_eq!(calls, if should_probe { vec!["peek", "ipc-version"] } else { vec!["peek"] });
            if should_probe && !success {
                assert!(result.unwrap_err().to_string().contains("local IPC version mismatch"));
            }
        }
    }

    fn quoting_fixture() -> DeployConfig {
        DeployConfig { name: Some("中文 A's \"B\" \\path\tand\nline\r$(x)".into()), ..DeployConfig::default() }
    }

    #[test]
    fn command_renderers_quote_data_and_dispatch() {
        let cfg = quoting_fixture();
        let toml = render_deploy_toml(&cfg);
        assert_eq!(parse_deploy_toml(&toml).unwrap(), cfg);
        for (input, encoded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("中文", "5Lit5paH")] {
            assert_eq!(base64(input.as_bytes()), encoded);
        }
        let ps = render_powershell_command(&cfg);
        assert!(ps.contains(&format!("FromBase64String('{}')", base64(toml.as_bytes()))));
        assert!(ps.contains("deploy --config $p.FullName | Out-Host") && ps.contains("$LASTEXITCODE"));
        assert!(ps.contains("finally { Remove-Item -LiteralPath $p.FullName -Force }"));
        assert!(!ps.contains(['\r', '\n']) && !ps.contains("$(x)"));
        assert_eq!(render_command(&cfg, DeployTarget::Windows), ps);
        for target in [DeployTarget::MacOs, DeployTarget::LinuxDesktop, DeployTarget::LinuxHeadless] {
            let cmd = render_posix_command(&cfg, target);
            assert!(!cmd.contains(['\r', '\n']) && cmd.contains("'\\''") && cmd.contains("chmod 600"));
            assert_eq!(cmd.contains("\"/Applications/Remote Control.app/Contents/MacOS/remote-control\""), target == DeployTarget::MacOs);
            assert_eq!(render_command(&cfg, target), cmd);
        }
    }

    #[cfg(unix)]
    #[test]
    fn generated_sh_preserves_exact_utf8_and_cleans_on_error() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("rc-render-sh-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let exe = dir.join("remote-control");
        std::fs::write(&exe, b"#!/bin/sh\n[ \"$#\" = 3 ] && [ \"$1\" = deploy ] && [ \"$2\" = --config ] || exit 55\ncat \"$3\" && printf '%s' \"$3\" >&2 && exit \"$RC_TEST_EXIT\"\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut paths = vec![dir.clone()];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        let path = std::env::join_paths(paths).unwrap();
        let cfg = quoting_fixture();
        for code in [0, 23] {
            let out = std::process::Command::new("sh").args(["-c", &render_command(&cfg, DeployTarget::LinuxDesktop)])
                .env("PATH", &path).env("TMPDIR", &dir).env("RC_TEST_EXIT", code.to_string()).output().unwrap();
            assert_eq!(out.status.code(), Some(code));
            assert_eq!(out.stdout, render_deploy_toml(&cfg).as_bytes());
            let temp = PathBuf::from(String::from_utf8(out.stderr).unwrap());
            assert_eq!(temp.parent(), Some(dir.as_path()));
            assert!(!temp.exists());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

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
        let parsed = parse_deploy_toml(&format!("\u{feff}{text}")).expect("PowerShell 5 UTF-8 BOM");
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

    #[cfg(all(target_os = "linux", not(feature = "desktop")))]
    #[test]
    fn headless_cli_requires_explicit_config_and_never_opens_a_lobby() {
        let dir = std::env::temp_dir().join(format!("rc-deploy-cli-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let key = dir.join("device.key");
        let args = |config| DeployArgs { config, key: Some(key.clone()), no_service: false };
        assert!(run_cli(args(None)).unwrap_err().to_string().contains("--config PATH"));
        assert!(!key.exists());
        let before = Settings { boot_online: false, ..Settings::default() };
        before.save(&store::settings_path(&key)).unwrap();
        let file = dir.join("explicit.toml");
        std::fs::write(&file, "name = \"Fixture\"\nopen_lobby = true\ninstall_service = true\n").unwrap();
        run_cli(args(Some(file.clone()))).unwrap();
        let after = Settings::load(&store::settings_path(&key));
        assert_eq!(after.name, "Fixture");
        assert!(!after.boot_online, "omitted boot_online must not reverse the existing choice");
        assert!(file.exists(), "explicit CLI input is not a one-time startup file");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn occupied_identity_refuses_disk_changes() {
        let dir = std::env::temp_dir().join(format!("rc-deploy-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let key = dir.join("device.key");
        let lock = net::IdLock::acquire(&key, Duration::ZERO).unwrap();
        let err = apply_config(&DeployConfig::default(), &key).unwrap_err();
        assert!(err.to_string().contains(ACTIVE_NODE_HINT));
        assert!(!key.exists() && !store::settings_path(&key).exists() && !store::devices_path(&key).exists());
        drop(lock);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_allow_does_not_apply_settings_or_echo_credentials() {
        let dir = std::env::temp_dir().join(format!("rc-deploy-invalid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let key = dir.join("device.key");
        let invalid = "broken-enrollment-value";
        let cfg = DeployConfig { host_only: Some(true), allow: vec![invalid.into()], ..DeployConfig::default() };
        let err = apply_config(&cfg, &key).unwrap_err();
        assert!(!err.to_string().contains(invalid));
        assert!(!store::settings_path(&key).exists());
        assert!(!key.exists());
    }

    #[test]
    fn batch_code_allow_persists_pending_and_scrubs_deploy_toml() {
        let dir = std::env::temp_dir().join(format!("rc-deploy-batch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("device.key");

        let ctrl = SecretKey::from_bytes(&[77u8; 32]).public();
        let token = [0x5Au8; 16];
        let code = BatchCode {
            controller: ctrl,
            token,
            find: Find::Relay(vec!["https://relay.example.com/".parse().unwrap()]),
            addrs: vec!["192.168.1.50:5555".parse().unwrap()],
        }
        .encode();
        let cfg = DeployConfig {
            allow: vec![code.clone()],
            ..DeployConfig::default()
        };

        let summary = apply_config(&cfg, &key_path).expect("apply config with rcb1");
        assert_eq!(summary.allowed_ids, vec![ctrl]);

        let store = Store::load(&store::devices_path(&key_path)).unwrap();
        assert!(store.get(&ctrl).is_none(), "an offline controller has not acknowledged this host");

        let pending = PendingEnrolls::load(&batch::pending_path(&key_path));
        assert_eq!(pending.get(&ctrl), Some(token));

        let input = render_deploy_toml(&cfg);
        let path = dir.join("deploy.toml");
        std::fs::write(&path, &input).unwrap();
        let modified = DeployReceipt { path: path.clone(), input: "older config".into() };
        assert!(modified.finish().is_err());
        assert!(!path.with_extension("toml.applied").exists());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), input);
        DeployReceipt { path: path.clone(), input }.finish().unwrap();
        assert!(!path.exists());
        assert!(!std::fs::read_to_string(path.with_extension("toml.applied")).unwrap().contains(&code));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
