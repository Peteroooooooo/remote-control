use std::sync::{OnceLock, atomic::Ordering};

use anyhow::{Result, anyhow, bail};
use iroh::endpoint::{Connection, RecvStream, SendStream};

use super::protocol::{
    ALPN, DATA, ERROR, Frame, OPEN, Open, READY, READY_V2, WAITING, What, decode_hex_32, read_frame,
    read_frame_io, write_frame, write_frame_io,
};
use crate::{
    i18n::{is_en, tr},
    net, node,
};

/// A lobby-owned route. Never look up another profile's default pipe for a managed scene.
pub(crate) type NodeQuery = std::sync::Arc<dyn Fn(&str) -> Result<String> + Send + Sync>;

#[cfg(win_mac_desktop)]
pub(crate) fn default_query() -> NodeQuery { std::sync::Arc::new(ask) }

#[cfg(win_mac_desktop)]
pub(crate) async fn paired(query: NodeQuery, id: iroh::EndpointId) -> bool {
    tokio::task::spawn_blocking(move || {
        let Ok(snapshot) = query("peek") else { return false };
        if snapshot.lines().any(|line| line.starts_with("settings\t") && line.split('\t').nth(9) == Some("1")) {
            return false;
        }
        let peer = id.to_string();
        snapshot.lines().any(|line| {
            let mut row = line.split('\t');
            row.next() == Some("dev") && row.next() == Some(peer.as_str()) && row.next() == Some("1")
                && row.nth(8) == Some("0")
        })
    }).await.unwrap_or(false)
}

/// One request to the running node; its answer without the `ok`.
fn ask(req: &str) -> Result<String> {
    #[cfg(not(win_mac_desktop))]
    let a = node::call(req).map_err(|e| anyhow!("cannot contact the local node (start remote-control host): {e:#}"))?;
    #[cfg(windows)]
    let a = node::call(req).map_err(|_| {
        anyhow!(
            "{}",
            tr(
                "remote-control 没在运行：先打开大厅窗口（或装后台服务）",
                "remote-control is not running: open the lobby window first (or install the background service)",
            )
        )
    })?;
    #[cfg(target_os = "macos")]
    let a = node::call(req).map_err(|_| {
        anyhow!(
            "{}",
            tr(
                "remote-control 没在运行：先打开大厅窗口",
                "remote-control is not running: open the lobby window first",
            )
        )
    })?;
    answer(&a)
}

fn answer(a: &str) -> Result<String> {
    match a.split_once('\t') {
        Some(("ok", rest)) => Ok(rest.to_string()),
        Some((_, e)) => bail!("{e}"),
        None => bail!("unexpected answer {a:?}"),
    }
}

/// A device the lobby shows: (id, name, status).
pub fn devices() -> Result<Vec<(iroh::EndpointId, String, String)>> {
    Ok(parse_devices(&ask("peek")?))
}

fn parse_devices(snap: &str) -> Vec<(iroh::EndpointId, String, String)> {
    snap
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.first() == Some(&"dev") && f.len() >= 10).then(|| (f[1].parse().ok(), f[9].to_string(), f[5].to_string()))
        })
        .filter_map(|(id, name, status)| Some((id?, name, status)))
        .collect()
}

/// The device `query` names: its id or the start of it, or its name (whole, else a unique part).
pub fn find(query: &str) -> Result<(iroh::EndpointId, String)> {
    find_in(query, devices()?)
}

#[cfg(win_mac_desktop)]
pub(crate) fn sync_peer(node: &NodeQuery, device: &str) -> Result<iroh::EndpointId> {
    // Resolve names and IDs against the same paired computers as the task editor.
    let snap = node("peek")?;
    let listed: Vec<_> = snap.lines().filter_map(|line| {
        let f = line.split('\t').collect::<Vec<_>>();
        if f.len() <= 11 || f[0] != "dev" || f[2] != "1" || f[11] != "0" { return None; }
        Some((f[1].parse().ok()?, f[9].to_owned(), f[5].to_owned()))
    }).collect();
    if let Ok(id) = device.trim().parse::<iroh::EndpointId>() {
        anyhow::ensure!(listed.iter().any(|d| d.0 == id), "{}",
            tr("请选择此配置中的已配对电脑", "Select a computer paired with this profile"));
        return Ok(id);
    }
    find_in(device, listed).map(|(id, _)| id)
}

pub(super) fn find_wsl(query: &str) -> Result<(iroh::EndpointId, String)> {
    match node::call("peek") {
        Ok(s) => find_in(query, parse_devices(&answer(&s)?)),
        Err(_) => {
            let path = crate::store::devices_path(&net::default_key_path());
            let devices = crate::store::Store::load(&path)?;
            let list = devices.listed().filter(|d| !d.tell && !d.phone)
                .map(|d| (d.id, d.name.clone(), String::new())).collect();
            let peer = find_in(query, list)?;
            anyhow::ensure!(devices.get(&peer.0).is_some_and(|d| !d.tell && !d.phone), "WSL requires a paired computer");
            Ok(peer)
        }
    }
}

fn find_in(query: &str, all: Vec<(iroh::EndpointId, String, String)>) -> Result<(iroh::EndpointId, String)> {
    let q = query.trim().to_lowercase();
    if let Ok(id) = q.parse::<iroh::EndpointId>()
        && !all.iter().any(|d| d.0 == id)
    {
        return Ok((id, id.fmt_short().to_string()));
    }
    let by = |f: &dyn Fn(&(iroh::EndpointId, String, String)) -> bool| -> Vec<(iroh::EndpointId, String)> {
        all.iter().filter(|d| f(d)).map(|d| (d.0, d.1.clone())).collect()
    };
    for hits in [
        by(&|d| d.0.to_string() == q),
        by(&|d| d.1.to_lowercase() == q),
        if q.len() >= 4 { by(&|d| d.0.to_string().starts_with(&q)) } else { Vec::new() },
        by(&|d| d.1.to_lowercase().contains(&q)),
    ] {
        match hits.len() {
            0 => continue,
            1 => return Ok(hits[0].clone()),
            _ => {
                if is_en() {
                    let list = hits.iter().map(|h| h.1.as_str()).collect::<Vec<_>>().join(", ");
                    bail!("\"{query}\" matched multiple devices: {list}; specify the full name or device ID");
                } else {
                    let list = hits.iter().map(|h| h.1.as_str()).collect::<Vec<_>>().join("、");
                    bail!("「{query}」对上了好几台：{list}；写全名或设备码");
                }
            }
        }
    }
    let names: Vec<&str> = all.iter().map(|d| d.1.as_str()).collect();
    if is_en() {
        let list = if names.is_empty() { "(none)".to_string() } else { names.join(", ") };
        bail!("Device \"{query}\" not found. Known devices: {list}");
    } else {
        let list = if names.is_empty() { "（没有设备）".to_string() } else { names.join("、") };
        bail!("找不到「{query}」。已知设备：{list}");
    }
}

/// A request the host has admitted over a direct QUIC connection.
pub struct Session {
    pub ep: iroh::Endpoint,
    pub conn: Connection,
    pub send: SendStream,
    pub recv: RecvStream,
    pub is_v2: bool,
    #[cfg(win_mac_desktop)]
    pub kvm_host_mac: bool,
}

/// A request routed through the local running node's pooled QUIC connection.
pub struct PooledSession {
    pub send: tokio::net::tcp::OwnedWriteHalf,
    pub recv: tokio::net::tcp::OwnedReadHalf,
    pub is_v2: bool,
}

/// Unified client transport: pooled via local node (zero cold-start handshake) or direct fallback.
pub enum Transport {
    Direct(Session),
    Pooled(PooledSession),
}

impl Transport {
    pub fn is_v2(&self) -> bool {
        match self {
            Transport::Direct(s) => s.is_v2,
            Transport::Pooled(s) => s.is_v2,
        }
    }

    pub async fn read_frame(&mut self) -> Result<Option<Frame>> {
        match self {
            Transport::Direct(s) => read_frame(&mut s.recv).await,
            Transport::Pooled(s) => read_frame_io(&mut s.recv).await,
        }
    }

    pub async fn write_frame(&mut self, kind: u8, payload: &[u8]) -> Result<()> {
        match self {
            Transport::Direct(s) => write_frame(&mut s.send, kind, payload).await,
            Transport::Pooled(s) => write_frame_io(&mut s.send, kind, payload).await,
        }
    }

    pub async fn finish_send(&mut self) {
        match self {
            Transport::Direct(s) => {
                let _ = s.send.finish();
            }
            Transport::Pooled(s) => {
                use tokio::io::AsyncWriteExt;
                let _ = s.send.shutdown().await;
            }
        }
    }

    pub async fn close(self) {
        match self {
            Transport::Direct(s) => bye(&s.conn, &s.ep).await,
            // Dropping the local TCP stream closes only this bi-stream; the node keeps the QUIC connection pooled.
            Transport::Pooled(_) => {}
        }
    }
}

fn validate_ready(what: What, payload: &[u8]) -> Result<bool> {
    use rc_proto::extensions::{KVM_READY, SYNC_READY, WSL_READY};
    match what {
        What::WslSsh if payload != WSL_READY => bail!("peer does not support WSL SSH v1"),
        What::FileSync if payload != SYNC_READY => bail!("peer does not support folder sync v1"),
        What::KvmInput if !matches!(payload, KVM_READY | rc_proto::extensions::KVM_READY_MAC | rc_proto::extensions::KVM_READY_PC) => bail!("peer does not support Dorm KVM v1"),
        _ => Ok(payload.starts_with(READY_V2)),
    }
}

/// Attempts to open a pooled stream through the local running node's loopback proxy.
/// Returns `Ok(None)` when the local node is an older version without proxy support
/// or pooling is disabled via `RC_NO_POOL=1`.
pub(super) async fn try_connect_pooled(id: iroh::EndpointId, open: &Open) -> Result<Option<Transport>> {
    if open.what == What::KvmInput
        || std::env::var("RC_NO_POOL").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        || std::env::var_os("RC_TEST_ADDR").is_some()
    {
        return Ok(None);
    }
    let Ok(info) = ask("term-proxy") else {
        return Ok(None);
    };
    let Some((addr_str, token_hex)) = info.trim().split_once('\t') else {
        return Ok(None);
    };
    let Some(token) = decode_hex_32(token_hex) else {
        return Ok(None);
    };
    let stream = match tokio::net::TcpStream::connect(addr_str).await {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    open_pooled(stream, &token, id, open).await
}

async fn open_pooled(
    stream: tokio::net::TcpStream,
    token: &[u8; 32],
    id: iroh::EndpointId,
    open: &Open,
) -> Result<Option<Transport>> {
    use tokio::io::AsyncWriteExt;
    let _ = stream.set_nodelay(true);
    let (mut recv, mut send) = stream.into_split();
    let start = async {
        send.write_all(token).await?;
        send.write_all(id.as_bytes()).await?;
        // Only the lobby's frame pump needs framing. Keep the original OPEN
        // untouched for a raw direct retry if this host lacks the capability.
        let payload = if open.what == What::WslSsh {
            let mut pooled = open.clone();
            pooled.text = super::wsl::FRAMED_SSH_TEXT.into();
            pooled.encode()
        } else {
            open.encode()
        };
        write_frame_io(&mut send, OPEN, &payload).await
    }
    .await;
    if let Err(e) = start {
        if open.what == What::WslSsh {
            return Ok(None);
        }
        return Err(e);
    }
    let mut framed_ssh = false;
    loop {
        match read_frame_io(&mut recv).await {
            Ok(Some((DATA, b))) if open.what == What::WslSsh && b == super::wsl::FRAMED_SSH => {
                framed_ssh = true;
            }
            Ok(Some((READY, payload))) => {
                let is_v2 = validate_ready(open.what, &payload)?;
                if open.what == What::WslSsh {
                    // Older hosts speak raw SSH, which the node's frame pump
                    // cannot forward. Redial directly before reading any stdin.
                    if !framed_ssh || write_frame_io(&mut send, DATA, &[]).await.is_err() {
                        return Ok(None);
                    }
                }
                return Ok(Some(Transport::Pooled(PooledSession { send, recv, is_v2 })));
            }
            // `\r`: the shell's console is raw (no carriage return at a line end).
            Ok(Some((WAITING, _))) => eprintln!(
                "{}\r",
                tr(
                    "等对方在弹窗里点【允许控制】……",
                    "Waiting for the remote user to click \"Allow Control\" in the popup...",
                )
            ),
            Ok(Some((super::protocol::PROXY_REJECTED, bytes))) => {
                let code = u32::from_be_bytes(bytes.try_into().map_err(|_| anyhow!("invalid node close code"))?);
                bail!("{}", net::close_text(code));
            }
            // The lobby reports a failed dial with ERROR before any host
            // response. An activation failure from a capable host is final.
            Ok(Some((ERROR, _))) if open.what == What::WslSsh && !framed_ssh => return Ok(None),
            Ok(Some((ERROR, b))) => bail!("{}", String::from_utf8_lossy(&b)),
            Ok(Some(_)) => {}
            Ok(None) if open.what == What::WslSsh && !framed_ssh => return Ok(None),
            Err(e) if open.what == What::WslSsh && e.is::<std::io::Error>() => return Ok(None),
            Ok(None) => bail!("{}", tr("对方结束了连接", "remote peer closed the connection")),
            Err(e) => return Err(e),
        }
    }
}

/// Connects via the local node's connection pool if available, else falls back to a direct connection.
pub async fn connect_session(id: iroh::EndpointId, open: Open) -> Result<Transport> {
    if let Some(t) = try_connect_pooled(id, &open).await? {
        return Ok(t);
    }
    Ok(Transport::Direct(connect(id, open).await?))
}

/// Ends the connection so the host learns at once, not at the idle timeout.
pub(crate) async fn bye(conn: &Connection, ep: &iroh::Endpoint) {
    conn.close(0u32.into(), b"bye");
    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), ep.close()).await;
}

/// The connection the console handler ends.
static ON_EXIT: OnceLock<(Connection, iroh::Endpoint, tokio::runtime::Handle)> = OnceLock::new();

/// Closing the terminal window (or Ctrl+C on a command, signing out) ends the
/// process without unwinding, so `bye` never runs and the host keeps the
/// session, and its bar, until the idle timeout. The handler says goodbye
/// first, then lets Windows end the process as before.
#[cfg(windows)]
fn bye_on_console_exit(conn: &Connection, ep: &iroh::Endpoint) {
    unsafe extern "system" fn on_console(_ctrl: u32) -> windows::core::BOOL {
        if let Some((conn, ep, rt)) = ON_EXIT.get() {
            rt.block_on(bye(conn, ep));
        }
        false.into()
    }
    if ON_EXIT.set((conn.clone(), ep.clone(), tokio::runtime::Handle::current())).is_ok() {
        unsafe {
            let _ = windows::Win32::System::Console::SetConsoleCtrlHandler(Some(on_console), true);
        }
    }
}

#[cfg(unix)]
static EXIT_PIPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Unix: closing the terminal window sends SIGHUP (and `kill` SIGTERM); the
/// raw terminal passes Ctrl+C to the remote shell as a key. Says goodbye, then
/// ends the process as the signal would have.
#[cfg(unix)]
fn bye_on_console_exit(conn: &Connection, ep: &iroh::Endpoint) {
    extern "C" fn on_signal(sig: libc::c_int) {
        let fd = EXIT_PIPE.load(Ordering::Relaxed);
        if fd >= 0 {
            let b = sig as u8;
            unsafe { libc::write(fd, &b as *const u8 as *const libc::c_void, 1) };
        }
    }
    if ON_EXIT.set((conn.clone(), ep.clone(), tokio::runtime::Handle::current())).is_err() {
        return;
    }
    let mut fds = [0i32; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return;
    }
    EXIT_PIPE.store(fds[1], Ordering::Relaxed);
    for sig in [libc::SIGHUP, libc::SIGTERM, libc::SIGINT] {
        unsafe { libc::signal(sig, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t) };
    }
    let read_fd = fds[0];
    std::thread::spawn(move || {
        let mut b = 0u8;
        loop {
            let n = unsafe { libc::read(read_fd, &mut b as *mut u8 as *mut libc::c_void, 1) };
            if n == 1 {
                break;
            }
            if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if let Some((conn, ep, rt)) = ON_EXIT.get() {
            rt.block_on(bye(conn, ep));
        }
        unsafe {
            libc::signal(b as i32, libc::SIG_DFL);
            libc::raise(b as i32);
        }
    });
}

/// Keep the endpoint and the device proof alive across independent OPENs.
#[derive(Clone)]
pub(super) struct DirectConnection {
    ep: iroh::Endpoint,
    pub(super) conn: Connection,
    proof: String,
}

#[cfg(win_mac_desktop)]
pub(super) async fn kvm_candidates(query: NodeQuery, id: iroh::EndpointId) -> Result<Vec<std::net::SocketAddr>> {
    tokio::task::spawn_blocking(move || {
        let mut addrs = Vec::new();
        if let Ok(hint) = query(&format!("dial-live-lan\t{id}")) && let Ok(addr) = hint.parse() {
            addrs.push(addr);
        }
        let plan = query(&format!("dial\t{id}"))?;
        for addr in plan.split('\t').next().unwrap_or_default().split(',').filter_map(|s| s.parse().ok()) {
            if !addrs.contains(&addr) { addrs.push(addr); }
        }
        Ok(addrs)
    }).await?
}

#[cfg(win_mac_desktop)]
pub(super) async fn kvm_direct(query: NodeQuery, id: iroh::EndpointId, open: Open, addrs: &[std::net::SocketAddr]) -> Result<Session> {
    anyhow::ensure!(!addrs.is_empty(), "no direct KVM route");
    let key = iroh::SecretKey::generate();
    let public = key.public();
    let proof = tokio::task::spawn_blocking(move || query(&format!("proof\t{public}"))).await??;
    // No public, device or private relay fallback for a LAN-only session.
    let ips = addrs.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
    let connection = dial_plan(id, key, proof, format!("{ips}\t\t\t0")).await?;
    open_direct(connection, open).await
}

pub(super) async fn dial(id: iroh::EndpointId) -> Result<DirectConnection> {
    let key = iroh::SecretKey::generate();
    let dial = ask(&format!("dial\t{id}"))?;
    let proof = ask(&format!("proof\t{}", key.public()))?;
    dial_plan(id, key, proof, dial).await
}

pub(super) async fn managed_direct(query: NodeQuery, id: iroh::EndpointId) -> Result<DirectConnection> {
    #[cfg(win_mac_desktop)]
    anyhow::ensure!(paired(query.clone(), id).await, "paired device unavailable");
    let key = iroh::SecretKey::generate();
    let public = key.public();
    let (proof, plan) = tokio::task::spawn_blocking(move || -> Result<_> {
        let plan = query(&format!("dial\t{id}"))?;
        Ok((query(&format!("proof\t{public}"))?, plan))
    }).await??;
    dial_plan(id, key, proof, plan).await
}

// WSL ProxyCommand may start before the lobby. Only fall back when IPC is
// unavailable, never on an explicit node response, refusal or failed OPEN.
pub(super) async fn dial_wsl(id: iroh::EndpointId) -> Result<DirectConnection> {
    let key = iroh::SecretKey::generate();
    let (proof, dial) = match node::call(&format!("dial\t{id}")) {
        Ok(response) => {
            let plan = answer(&response)?;
            (ask(&format!("proof\t{}", key.public()))?, plan)
        }
        Err(_) => offline_wsl_plan(&net::default_key_path(), id, key.public())?,
    };
    dial_plan(id, key, proof, dial).await
}

fn offline_wsl_plan(path: &std::path::Path, id: iroh::EndpointId, session: iroh::EndpointId) -> Result<(String, String)> {
    use crate::store::{self, Settings, Store};
    let devices = Store::load(&store::devices_path(path))?;
    let peer = devices.get(&id).filter(|d| !d.tell && !d.phone).ok_or_else(|| anyhow!("WSL requires a paired computer"))?;
    let settings = Settings::load_read_only(&store::settings_path(path))?;
    // Read only. A missing or unreadable identity must never be regenerated.
    let bytes = std::fs::read(path)?;
    let secret = iroh::SecretKey::from_bytes(bytes.as_slice().try_into().map_err(|_| anyhow!("invalid device key"))?);
    let addrs = peer.addrs.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
    let via = peer.relays.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
    let own = settings.relays.iter().flatten().map(ToString::to_string).collect::<Vec<_>>().join(",");
    Ok((crate::ident::issue(&secret, session), format!("{addrs}\t{via}\t{own}\t{}", u8::from(settings.public_relays))))
}

async fn dial_plan(id: iroh::EndpointId, key: iroh::SecretKey, proof: String, dial: String) -> Result<DirectConnection> {
    use std::time::Duration;
    let f: Vec<&str> = dial.split('\t').collect();
    let list = |i: usize| -> Vec<&str> { f.get(i).map_or(Vec::new(), |s| s.split(',').filter(|x| !x.is_empty()).collect()) };
    let mut addrs: Vec<std::net::SocketAddr> = list(0).iter().filter_map(|a| a.parse().ok()).collect();
    // For tests: a direct address the node does not know.
    if let Ok(a) = std::env::var("RC_TEST_ADDR")
        && let Ok(a) = a.parse()
    {
        addrs.insert(0, a);
    }
    let via: Vec<iroh::RelayUrl> = list(1).iter().filter_map(|a| a.parse().ok()).collect();
    let own: Vec<iroh::RelayUrl> = list(2).iter().filter_map(|a| a.parse().ok()).collect();
    let public = f.get(3) != Some(&"0");
    let relays = net::Relays { own: own.clone(), public, theirs: via.clone(), token: Some(proof.clone()), keep: false };
    let ep = net::viewer_endpoint(key, &relays, true, None).await?;
    let mut via = via;
    if via.is_empty() {
        via = own;
        if public && via.is_empty() {
            via.extend(net::public_relays());
        }
    }
    let outcome = net::connect_with_fallback(&ep, id, &addrs, &via, &[], ALPN, Duration::from_secs(15), || None).await;
    // This is a separate endpoint. An id-only clear could erase newer node
    // routes. connect_with_fallback already invalidated this socket's stale IPs.
    let conn = match outcome.result {
        net::DialResult::Connected(c) => c,
        net::DialResult::Failed(e) if format!("{e:#}").contains("no application protocol") || format!("{e:#}").contains("ALPN") => {
            bail!(
                "{}",
                tr(
                    "对方的 remote-control 版本太旧，没有终端功能，请对方更新",
                    "The remote peer's remote-control version is too old and lacks terminal support; ask them to update",
                )
            )
        }
        net::DialResult::Failed(e) if !format!("{e:#}").contains("timed out") => {
            bail!("{}{e:#}", tr("连不上对方：", "Could not connect to peer: "))
        }
        _ => bail!(
            "{}",
            tr(
                "连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）",
                "Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)",
            )
        ),
    };
    Ok(DirectConnection { ep, conn, proof })
}

#[cfg(win_mac_desktop)]
pub(crate) async fn connect_sync(source: NodeQuery, id: iroh::EndpointId) -> Result<Session> {
    let conn = managed_direct(source, id).await?;
    open_direct(conn, Open::basic(What::FileSync, String::new(), String::new())).await
}

pub async fn connect(id: iroh::EndpointId, open: Open) -> Result<Session> {
    let connection = if open.what == What::WslSsh { dial_wsl(id).await? } else { dial(id).await? };
    open_direct(connection, open).await
}

pub(super) async fn open_direct(connection: DirectConnection, mut open: Open) -> Result<Session> {
    let DirectConnection { ep, conn, proof } = connection;
    if !matches!(open.what, What::WslSsh | What::FileSync | What::KvmInput) {
        bye_on_console_exit(&conn, &ep);
    }
    let refused = |conn: &Connection, e: &dyn std::fmt::Display| match conn.close_reason() {
        Some(iroh::endpoint::ConnectionError::ApplicationClosed(c)) => anyhow!("{}", crate::net::close_text(c.error_code.into_inner() as u32)),
        _ => anyhow!("{}{e}", tr("连接断开：", "Connection lost: ")),
    };
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| refused(&conn, &e))?;
    open.proof = proof;
    write_frame(&mut send, OPEN, &open.encode()).await.map_err(|e| refused(&conn, &e))?;
    loop {
        match read_frame(&mut recv).await {
            Ok(Some((READY, payload))) => {
                let is_v2 = validate_ready(open.what, &payload)?;
                return Ok(Session {
                    ep, conn, send, recv, is_v2,
                    #[cfg(win_mac_desktop)]
                    kvm_host_mac: open.what == What::KvmInput && payload == rc_proto::extensions::KVM_READY_MAC,
                });
            }
            Ok(Some((ERROR, b))) => bail!("{}", String::from_utf8_lossy(&b)),
            // `\r`: the shell's console is raw (no carriage return at a line end).
            Ok(Some((WAITING, _))) => eprintln!(
                "{}\r",
                tr(
                    "等对方在弹窗里点【允许控制】……",
                    "Waiting for the remote user to click \"Allow Control\" in the popup...",
                )
            ),
            Ok(Some(_)) => {}
            Ok(None) => return Err(refused(&conn, &tr("对方结束了连接", "remote peer closed the connection"))),
            Err(e) => return Err(refused(&conn, &e)),
        }
    }
}

pub(crate) fn runtime() -> Result<tokio::runtime::Runtime> {
    crate::stats::QUIET.store(true, Ordering::Relaxed);
    Ok(tokio::runtime::Builder::new_multi_thread().enable_all().build()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsl_offline_requires_a_paired_peer_and_an_existing_identity() -> Result<()> {
        use crate::store::{Device, Store, devices_path};
        let secret = iroh::SecretKey::generate();
        let peer = iroh::SecretKey::generate().public();
        let session = iroh::SecretKey::generate().public();
        let dir = std::env::temp_dir().join(format!("rcy-wsl-{}", session.fmt_short()));
        std::fs::create_dir(&dir)?;
        let path = dir.join("device.key");
        let mut store = Store::empty(&devices_path(&path));
        store.devices.push(Device::new(peer));
        store.save()?;
        assert!(offline_wsl_plan(&path, peer, session).is_err());
        assert!(!path.exists());
        std::fs::write(&path, secret.to_bytes())?;
        let (proof, _) = offline_wsl_plan(&path, peer, session)?;
        assert_eq!(crate::ident::identify(session, &proof)?, secret.public());
        assert!(offline_wsl_plan(&path, session, session).is_err());
        store.devices[0].forgotten = true;
        store.save()?;
        assert!(offline_wsl_plan(&path, peer, session).is_err());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    use rc_proto::extensions::{KVM_READY, SYNC_READY, WSL_READY};

    #[test]
    fn extension_ready_requires_exact_version() {
        for (what, ready) in [(What::WslSsh, WSL_READY), (What::FileSync, SYNC_READY), (What::KvmInput, KVM_READY)] {
            assert!(validate_ready(what, ready).unwrap());
            assert!(validate_ready(what, READY_V2).is_err());
            assert!(validate_ready(what, &[ready, b"0"].concat()).is_err());
            assert!(validate_ready(what, &[]).is_err());
        }
        assert!(validate_ready(What::WslSsh, SYNC_READY).is_err());
        assert!(!validate_ready(What::Shell, &[]).unwrap());
    }

    #[tokio::test]
    async fn kvm_never_uses_the_pool() {
        let id = iroh::SecretKey::generate().public();
        let open = Open::basic(What::KvmInput, String::new(), String::new());
        assert!(try_connect_pooled(id, &open).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn pooled_ssh_refusal_preserves_grant_reason_without_redial() -> Result<()> {
        use tokio::{io::AsyncReadExt, net::{TcpListener, TcpStream}};
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let id = iroh::SecretKey::generate().public();
        let open = Open::basic(What::WslSsh, String::new(), String::new());
        assert_ne!(net::close_text(net::CLOSE_AUTO_ACCEPT_REQUIRED), net::close_text(net::CLOSE_LOCKED));
        for code in [net::CLOSE_AUTO_ACCEPT_REQUIRED, net::CLOSE_LOCKED, net::CLOSE_NOT_MET] {
            let stream = TcpStream::connect(listener.local_addr()?).await?;
            let (mut peer, _) = listener.accept().await?;
            let lobby = async {
                peer.read_exact(&mut [0; 64]).await?;
                assert!(matches!(read_frame_io(&mut peer).await?, Some((OPEN, _))));
                write_frame_io(&mut peer, super::super::protocol::PROXY_REJECTED, &code.to_be_bytes()).await
            };
            let (result, served) = tokio::join!(open_pooled(stream, &[1; 32], id, &open), lobby);
            served?;
            assert_eq!(result.err().unwrap().to_string(), net::close_text(code));
        }
        Ok(())
    }

    #[tokio::test]
    async fn pooled_ssh_negotiates_framing_and_rejects_wrong_ready() -> Result<()> {
        use tokio::{io::AsyncReadExt, net::{TcpListener, TcpStream}};
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let id = iroh::SecretKey::generate().public();
        let open = Open::basic(What::WslSsh, String::new(), String::new());
        for (framed, ready) in [(true, WSL_READY), (true, SYNC_READY), (false, WSL_READY)] {
            let stream = TcpStream::connect(listener.local_addr()?).await?;
            let (mut peer, _) = listener.accept().await?;
            let lobby = async {
                let mut header = [0; 64];
                peer.read_exact(&mut header).await?;
                assert_eq!(&header[..32], &[1; 32]);
                assert_eq!(&header[32..], id.as_bytes());
                let mut pooled = open.clone();
                pooled.text = super::super::wsl::FRAMED_SSH_TEXT.into();
                assert_eq!(read_frame_io(&mut peer).await?, Some((OPEN, pooled.encode())));
                if framed {
                    write_frame_io(&mut peer, DATA, super::super::wsl::FRAMED_SSH).await?;
                }
                write_frame_io(&mut peer, READY, ready).await?;
                if framed && ready == WSL_READY {
                    assert_eq!(read_frame_io(&mut peer).await?, Some((DATA, vec![])));
                }
                anyhow::Ok(())
            };
            let (result, served) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                tokio::join!(open_pooled(stream, &[1; 32], id, &open), lobby)
            }).await?;
            served?;
            assert!(open.text.is_empty(), "a direct retry must remain raw");
            if ready != WSL_READY {
                assert!(result.is_err());
            } else if framed {
                assert!(matches!(result?, Some(Transport::Pooled(_))));
            } else {
                assert!(result?.is_none());
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn direct_ssh_streams_share_one_connection_and_validate_each_open() -> Result<()> {
        use iroh::{Endpoint, RelayMode, endpoint::presets::Minimal};
        let bind = || Endpoint::builder(Minimal).relay_mode(RelayMode::Disabled)
            .clear_ip_transports().bind_addr("127.0.0.1:0").unwrap().alpns(vec![ALPN.to_vec()]).bind();
        let (ep, host) = tokio::try_join!(bind(), bind())?;
        let addr = iroh::EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
        let (conn, incoming) = tokio::join!(ep.connect(addr, ALPN), async { host.accept().await.unwrap().await });
        let incoming = incoming?;
        let connection = DirectConnection { ep, conn: conn?, proof: "device proof".into() };
        let serve = async {
            for ready in [WSL_READY, WSL_READY, SYNC_READY] {
                let (mut send, mut recv) = incoming.accept_bi().await?;
                let (kind, payload) = read_frame(&mut recv).await?.unwrap();
                assert_eq!(kind, OPEN);
                let open = Open::decode(&payload)?;
                assert_eq!(open.what, What::WslSsh);
                assert!(open.text.is_empty());
                assert_eq!(open.proof, "device proof");
                write_frame(&mut send, READY, ready).await?;
                send.write_all(b"SSH-2.0-test\r\n").await?;
                send.finish()?;
            }
            anyhow::Ok(())
        };
        let connect = || open_direct(connection.clone(), Open::basic(What::WslSsh, String::new(), String::new()));
        let client = async {
            let (a, mut b) = tokio::try_join!(connect(), connect())?;
            assert_eq!(a.conn.stable_id(), b.conn.stable_id());
            drop(a);
            assert!(connect().await.is_err());
            assert_eq!(b.recv.read_to_end(32).await?, b"SSH-2.0-test\r\n");
            anyhow::Ok(())
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::try_join!(serve, client)
        }).await??;
        Ok(())
    }
}
