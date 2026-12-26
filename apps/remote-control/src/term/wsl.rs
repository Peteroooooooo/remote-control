//! Each SSH stream goes through terminal admission and exact WSL version
//! negotiation. Direct streams carry raw SSH. The lobby forwards frames only.
use super::{
    client::{self, Transport},
    protocol::{CHUNK, DATA, Open, What, read_frame_io, write_frame_io},
};
use anyhow::{Context, Result, ensure};
use iroh::endpoint::{RecvStream, SendStream};
use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{self, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

pub fn config(device: &str) -> Result<()> {
    println!("{}", ssh_config(device)?);
    Ok(())
}

pub(crate) fn ssh_config(device: &str) -> Result<String> {
    let exe = std::env::current_exe()?;
    ensure!(exe.is_absolute(), "the SSH proxy executable path must be absolute");
    format_ssh_config(device, exe.to_str().context("SSH proxy path is not Unicode")?)
}

fn format_ssh_config(device: &str, path: &str) -> Result<String> {
    ensure!(
        !device.is_empty()
            && device.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
            && !device.starts_with('-'),
        "use a device ID or a simple alias"
    );
    // OpenSSH expands percent tokens before passing ProxyCommand to the
    // platform shell. Keep the executable a single double-quoted argument.
    ensure!(!path.contains(['\r', '\n', '\0']), "invalid SSH proxy path");
    let mut quoted = String::new();
    for ch in path.chars() {
        if ch == '%' {
            quoted.push('%');
        } else if ch == '"' || (cfg!(unix) && matches!(ch, '$' | '`' | '\\')) {
            quoted.push('\\');
        }
        quoted.push(ch);
    }
    Ok(format!(
        r#"# Client: ~/.ssh/config
Host rcy-{device}
    HostName rcy-{device}
    ProxyCommand "{quoted}" wsl-proxy {device}
    StrictHostKeyChecking ask

# Windows: %UserProfile%\.wslconfig
# [wsl2]
# localhostForwarding=true
# vmIdleTimeout=60000

# WSL: /etc/ssh/sshd_config
# Port 2223
# ListenAddress 127.0.0.1
# PasswordAuthentication no
# PermitRootLogin no
# Ubuntu 24.04: prevent ssh.socket from overriding the configured port:
# sudo systemctl disable --now ssh.socket
# sudo systemctl enable --now ssh.service && sudo systemctl restart ssh.service"#
    ))
}

static ACTIVE_TUNNELS: AtomicUsize = AtomicUsize::new(0);

#[cfg(any(test, win_mac_desktop))]
pub(crate) fn active_tunnel_count() -> usize {
    ACTIVE_TUNNELS.load(Ordering::Relaxed)
}

#[cfg(win_mac_desktop)]
fn report_scene() {
    // A concurrent disconnect must not publish an older count after a new tunnel opens.
    static REPORT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _report = REPORT.lock().unwrap();
    crate::rcy::set_scene(crate::rcy::Scene::WslSsh, active_tunnel_count() > 0);
}

struct ActiveTunnel;

impl ActiveTunnel {
    fn enter() -> Self {
        ACTIVE_TUNNELS.fetch_add(1, Ordering::Relaxed);
        #[cfg(win_mac_desktop)]
        report_scene();
        Self
    }
}

impl Drop for ActiveTunnel {
    fn drop(&mut self) {
        ACTIVE_TUNNELS.fetch_sub(1, Ordering::Relaxed);
        #[cfg(win_mac_desktop)]
        report_scene();
    }
}

pub fn run(device: &str, listen: Option<SocketAddr>) -> Result<()> {
    let (id, _) = client::find_wsl(device)?;
    let key = crate::net::default_key_path();
    let rt = if listen.is_some() {
        crate::runtime()?
    } else {
        client::runtime()?
    };
    let result = rt.block_on(async {
        match listen {
            Some(addr) => listener(id, addr, None, &key).await,
            None => proxy(id, None, io::stdin(), io::stdout(), &key).await,
        }
    });
    // A blocked stdin read cannot be cancelled by dropping the copy future.
    rt.shutdown_background();
    result
}

pub(crate) async fn listener(
    id: iroh::EndpointId, addr: SocketAddr, source: Option<client::NodeQuery>, key: &std::path::Path,
) -> Result<()> {
    ensure!(addr.ip().is_loopback() && addr.port() != 0, "expected loopback and a nonzero port");
    let listener = TcpListener::bind(addr).await.with_context(|| format!("{} {addr}",
        crate::i18n::tr("WSL SSH 无法监听", "WSL SSH cannot listen on")))?;
    eprintln!("{} {}", crate::i18n::tr("WSL SSH 正在监听", "WSL SSH listening on"), listener.local_addr()?);
    #[cfg(win_mac_desktop)]
    let _listening = source.as_ref().map(|_| crate::rcy::manager::Listening::enter(addr));
    let tunnel = Arc::new(Tunnel { source, ..Default::default() });
    // The JoinSet owns all bridges. A stop or reconfiguration drops the
    // listener, every accepted socket, and the old transport pool together.
    let mut bridges = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = bridges.join_next() => {}
            incoming = listener.accept(), if bridges.len() < 16 => {
                let (socket, _) = incoming?;
                socket.set_nodelay(true)?;
                let tunnel = tunnel.clone();
                let key = key.to_owned();
                bridges.spawn(async move {
                    let (read, write) = socket.into_split();
                    if let Err(e) = proxy(id, Some(&tunnel), read, write, &key).await {
                        eprintln!("WSL SSH: {e:#}");
                    }
                });
            }
        }
    }
}

#[derive(Default)]
struct Tunnel {
    source: Option<client::NodeQuery>,
    direct: tokio::sync::Mutex<Option<client::DirectConnection>>,
}

impl Tunnel {
    async fn connection(&self, id: iroh::EndpointId) -> Result<client::DirectConnection> {
        // Serialize only dialing, never admission or forwarding.
        let mut cached = self.direct.lock().await;
        if let Some(connection) = cached.as_ref().filter(|c| c.conn.close_reason().is_none()) {
            return Ok(connection.clone());
        }
        let connection = match &self.source {
            Some(query) => client::managed_direct(query.clone(), id).await?,
            None => client::dial_wsl(id).await?,
        };
        *cached = Some(connection.clone());
        Ok(connection)
    }

    async fn connect(&self, id: iroh::EndpointId, open: Open) -> Result<Transport> {
        use iroh::endpoint::ConnectionError;
        let cached = self
            .direct
            .lock()
            .await
            .clone()
            .filter(|c| c.conn.close_reason().is_none());
        if let Some(connection) = cached {
            let conn = connection.conn.clone();
            let result = client::open_direct(connection, open.clone()).await;
            // A cached transport can expire between the check and OPEN.
            // Never replay an admission denial or a version mismatch.
            let stale = match conn.close_reason() {
                Some(ConnectionError::TimedOut | ConnectionError::Reset | ConnectionError::LocallyClosed
                    | ConnectionError::ConnectionClosed(_) | ConnectionError::TransportError(_)) => true,
                Some(ConnectionError::ApplicationClosed(c)) => c.error_code.into_inner() == 0,
                _ => false,
            };
            if result.is_ok() || !stale {
                return result.map(Transport::Direct);
            }
            let mut cached = self.direct.lock().await;
            if cached.as_ref().is_some_and(|c| c.conn.stable_id() == conn.stable_id()) {
                *cached = None;
            }
        } else if self.source.is_none() && let Some(session) = client::try_connect_pooled(id, &open).await? {
            return Ok(session);
        }
        client::open_direct(self.connection(id).await?, open)
            .await
            .map(Transport::Direct)
    }
}

async fn proxy(
    id: iroh::EndpointId,
    tunnel: Option<&Tunnel>,
    read: impl AsyncRead + Unpin,
    write: impl AsyncWrite + Unpin,
    _key: &std::path::Path,
) -> Result<()> {
    let open = Open::basic(What::WslSsh, String::new(), String::new());
    let mut session = timeout(Duration::from_secs(60), async {
        match tunnel {
            Some(tunnel) => tunnel.connect(id, open).await,
            None => client::connect_session(id, open).await,
        }
    })
    .await
    .context("WSL SSH connection timed out")??;
    // Publish an IPC heartbeat only while bytes can actually be forwarded.
    #[cfg(win_mac_desktop)]
    let _link = crate::rcy::scenes::Link::start(_key);
    let result = match &mut session {
        Transport::Direct(s) => bridge(read, write, &mut s.send, &mut s.recv, false).await,
        Transport::Pooled(s) => bridge(read, write, &mut s.send, &mut s.recv, true).await,
    };
    // Closing a shared connection here would tear down every sibling stream.
    if tunnel.is_none() {
        session.close().await;
    }
    result
}

// Pooled OPEN requests this format. Echo the capability before READY so
// clients can retry a raw direct connection to hosts without frame support.
pub(super) const FRAMED_SSH_TEXT: &str = "rcy/wsl-frames/1";
pub(super) const FRAMED_SSH: &[u8] = FRAMED_SSH_TEXT.as_bytes();

// A peer can finish its own half just before the final shutdown syscall.
// Only tolerate this after a successful copy, never on an actual data write.
async fn finish_half(write: &mut (impl AsyncWrite + Unpin)) -> Result<()> {
    match write.shutdown().await {
        Ok(()) => Ok(()),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotConnected | std::io::ErrorKind::BrokenPipe) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

async fn to_peer(mut read: impl AsyncRead + Unpin, mut send: impl AsyncWrite + Unpin, framed: bool) -> Result<()> {
    if framed {
        let mut buf = vec![0; CHUNK];
        loop {
            let n = read.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            write_frame_io(&mut send, DATA, &buf[..n]).await?;
        }
    } else {
        io::copy(&mut read, &mut send).await?;
    }
    finish_half(&mut send).await
}

async fn from_peer(mut recv: impl AsyncRead + Unpin, mut write: impl AsyncWrite + Unpin, framed: bool) -> Result<()> {
    if framed {
        while let Some((kind, payload)) = read_frame_io(&mut recv).await? {
            ensure!(kind == DATA, "unexpected WSL SSH frame {kind}");
            write.write_all(&payload).await?;
        }
    } else {
        io::copy(&mut recv, &mut write).await?;
    }
    finish_half(&mut write).await
}

async fn bridge(
    read: impl AsyncRead + Unpin,
    write: impl AsyncWrite + Unpin,
    send: impl AsyncWrite + Unpin,
    recv: impl AsyncRead + Unpin,
    framed: bool,
) -> Result<()> {
    let _active = ActiveTunnel::enter();
    // Preserve half-close on upload EOF, but never wait for stdin after server EOF.
    let download = from_peer(recv, write, framed);
    tokio::pin!(download);
    tokio::select! {
        r = to_peer(read, send, framed) => { r?; download.await }
        r = &mut download => r,
    }
}

#[cfg(not(windows))]
pub async fn serve(_: SendStream, _: RecvStream, _: bool, _: &std::path::Path, _: bool) -> Result<()> {
    anyhow::bail!("WSL SSH requires a Windows host")
}

#[cfg(any(windows, test))]
fn parse_wsl_running_list(bytes: &[u8]) -> Vec<String> {
    // WSL_UTF8=1 is inherited from either the user or the service logon.
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.contains(&0) {
        let units: Vec<_> = bytes.chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text
        .trim_start_matches('\u{feff}')
        .replace('\0', "")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(windows)]
fn wsl_command() -> Result<std::process::Command> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot missing")?)
        .join(r"System32\wsl.exe");
    let mut cmd = std::process::Command::new(exe);
    cmd.creation_flags(CREATE_NO_WINDOW.0)
        .stdin(std::process::Stdio::null());
    Ok(cmd)
}

#[cfg(windows)]
pub fn activate(distro: &str) -> Result<()> {
    crate::rcy::validate_distro(distro)?;
    const START_SSH: &str = "mkdir -p /run/sshd && \
        (systemctl start ssh 2>/dev/null || systemctl start sshd 2>/dev/null || \
         service ssh start 2>/dev/null || service sshd start 2>/dev/null || /usr/sbin/sshd) >/dev/null 2>&1";
    let result = wsl_command()?
        .args(["-d", distro, "-u", "root", "--exec", "/bin/sh", "-c", START_SSH])
        .output()
        .context("launch wsl.exe")?;
    ensure!(
        result.status.success(),
        "unable to start sshd in {distro} ({}): {}",
        result.status,
        String::from_utf8_lossy(&result.stderr).trim()
    );
    Ok(())
}

#[cfg(windows)]
async fn connect_sshd(cfg: &crate::rcy::Config, service: bool) -> Result<tokio::net::TcpStream> {
    use tokio::net::TcpStream;
    let addr = (std::net::Ipv4Addr::LOCALHOST, cfg.wsl_ssh_port);
    match TcpStream::connect(addr).await {
        Ok(s) => return Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => (),
        Err(e) => return Err(e.into()),
    }
    let distro = cfg.wsl_distro.clone();
    let launch = tokio::task::spawn_blocking(move || {
        if service {
            crate::term_proc::self_as_user_checked(&["wsl-activate", &distro], Duration::from_secs(30))
                .context("start WSL SSH as the signed-in console user")?;
            Ok(())
        } else {
            activate(&distro)
        }
    });
    let poll = async {
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if let Ok(socket) = TcpStream::connect(addr).await {
                return Ok(socket);
            }
        }
    };
    tokio::pin!(poll);
    tokio::select! {
        biased;
        result = launch => { result??; poll.await }
        socket = &mut poll => socket,
    }
}

#[cfg(any(windows, test))]
async fn reserve_stream<'a>(
    slots: &'a tokio::sync::Semaphore, send: &mut (impl AsyncWrite + Unpin),
) -> Result<tokio::sync::SemaphorePermit<'a>> {
    if let Ok(slot) = slots.try_acquire() { return Ok(slot); }
    let message = crate::i18n::tr("WSL SSH 已达到 16 个并发连接上限，请稍后重试",
        "WSL SSH has reached its 16-connection limit. Try again later.");
    write_frame_io(send, super::protocol::ERROR, message.as_bytes()).await?;
    anyhow::bail!(message)
}

#[cfg(windows)]
pub async fn serve(
    mut send: SendStream,
    mut recv: RecvStream,
    service: bool,
    key: &std::path::Path,
    framed: bool,
) -> Result<()> {
    use super::protocol::{ERROR, READY, write_frame};
    static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);
    if framed {
        write_frame(&mut send, DATA, FRAMED_SSH).await?;
    }
    let _slot = reserve_stream(&LIMIT, &mut send).await?;
    let start = async {
        let cfg = crate::rcy::Config::load(key)?;
        ensure!(cfg.wsl_ssh_enabled, "WSL SSH disabled");
        crate::rcy::validate_distro(&cfg.wsl_distro)?;
        // Serialize connect + arming against Reclaim's final check. A failed
        // connection never schedules shutdown or invalidates a previous lease.
        let _guard = START.lock().await;
        ensure!(!TERMINATING.load(Ordering::Acquire),
            crate::i18n::tr("WSL 正在回收，请稍后重试", "WSL is shutting down. Try again shortly."));
        let socket = connect_sshd(&cfg, service).await?;
        socket.set_nodelay(true)?;
        let lease = IdleLease::acquire(key, &cfg, service);
        anyhow::Ok((lease, socket))
    };
    let (_lease, mut socket) = match timeout(Duration::from_secs(35), start)
        .await
        .context("WSL SSH not listening after 35 seconds")
        .and_then(|r| r)
    {
        Ok(pair) => pair,
        Err(e) => {
            let _ = write_frame(&mut send, ERROR, format!("{e:#}").as_bytes()).await;
            return Err(e);
        }
    };
    write_frame(&mut send, READY, rc_proto::extensions::WSL_READY).await?;
    confirm_ssh_framing(&mut recv, framed, Duration::from_secs(30)).await?;
    let _active = ActiveTunnel::enter();
    if framed {
        let (read, write) = socket.into_split();
        tokio::try_join!(to_peer(read, send, true), from_peer(recv, write, true))?;
    } else {
        let mut quic = io::join(recv, send);
        io::copy_bidirectional(&mut socket, &mut quic).await?;
    }
    Ok(())
}

// OPEN fixes the wire format. Never read ahead on direct SSH, where the
// client may be waiting for the server banner. A missing pooled confirmation
// ends the stream instead of passing a frame header to sshd.
#[cfg(any(windows, test))]
async fn confirm_ssh_framing(reader: &mut (impl AsyncRead + Unpin), framed: bool, wait: Duration) -> Result<()> {
    if framed {
        let request = timeout(wait, read_frame_io(reader))
            .await
            .context("WSL SSH framing confirmation timed out")??;
        ensure!(request == Some((DATA, Vec::new())), "invalid WSL SSH framing request");
    }
    Ok(())
}

#[cfg(windows)]
static START: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
#[cfg(windows)]
static TERMINATING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(windows)]
static ACTIVE: std::sync::Mutex<(usize, u64)> = std::sync::Mutex::new((0, 0));

#[cfg(windows)]
struct IdleLease(Option<Reclaim>);

#[cfg(windows)]
struct Reclaim {
    key: std::path::PathBuf,
    cfg: crate::rcy::Config,
    logon: Option<crate::term_proc::ConsoleLogon>,
}

#[cfg(windows)]
impl IdleLease {
    fn acquire(key: &std::path::Path, cfg: &crate::rcy::Config, service: bool) -> Self {
        let mut state = ACTIVE.lock().unwrap();
        state.0 += 1;
        state.1 = state.1.wrapping_add(1);
        drop(state);
        if !cfg.wsl_dedicated || cfg.wsl_idle_shutdown_secs == 0 {
            return Self(None);
        }
        let logon = if service {
            let Ok(logon) = crate::term_proc::console_logon() else {
                return Self(None);
            };
            Some(logon)
        } else {
            None
        };
        Self(Some(Reclaim {
            key: key.to_owned(),
            cfg: cfg.clone(),
            logon,
        }))
    }
}

#[cfg(windows)]
impl Drop for IdleLease {
    fn drop(&mut self) {
        let epoch = {
            let mut state = ACTIVE.lock().unwrap();
            state.0 -= 1;
            if state.0 != 0 {
                return;
            }
            state.1
        };
        let Some(reclaim) = self.0.take() else { return };
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(reclaim.cfg.wsl_idle_shutdown_secs.into())).await;
            let _ = tokio::task::spawn_blocking(move || {
                if let Err(e) = reclaim.run(epoch) {
                    crate::log!("WSL idle shutdown skipped: {e:#}");
                }
            })
            .await;
        });
    }
}

#[cfg(any(windows, test))]
fn no_interactive_ttys(output: &[u8]) -> bool {
    let Ok(output) = std::str::from_utf8(output) else { return false };
    let mut evidence = false;
    for row in output.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let mut fields = row.split_ascii_whitespace();
        match (fields.next(), fields.next()) {
            (Some("TTY"), Some("COMMAND" | "COMM")) => continue, // BusyBox header
            (Some("?"), _) => evidence = true,
            // Ignore the console login prompt, never a user shell on tty1.
            (Some("tty1"), Some("agetty" | "getty" | "systemd")) => {}
            _ => return false,
        }
    }
    evidence
}

#[cfg(any(windows, test))]
fn same_reclaim_policy(a: &crate::rcy::Config, b: &crate::rcy::Config) -> bool {
    a.wsl_ssh_enabled == b.wsl_ssh_enabled
        && a.wsl_distro == b.wsl_distro
        && a.wsl_dedicated == b.wsl_dedicated
        && a.wsl_idle_shutdown_secs == b.wsl_idle_shutdown_secs
}

#[cfg(windows)]
impl Reclaim {
    fn wsl(&self, args: &[&str]) -> Result<Vec<u8>> {
        crate::term_proc::wsl_checked(self.logon, args)
    }

    fn still_idle(&self, epoch: u64) -> Result<bool> {
        if *ACTIVE.lock().unwrap() != (0, epoch) {
            return Ok(false);
        }
        if let Some(logon) = self.logon
            && crate::term_proc::console_logon()? != logon
        {
            return Ok(false);
        }
        let current = crate::rcy::Config::load(&self.key)?;
        Ok(same_reclaim_policy(&current, &self.cfg))
    }

    fn run(self, epoch: u64) -> Result<()> {
        if !self.still_idle(epoch)? {
            crate::log!("WSL: {}", crate::i18n::tr("会话或回收策略已变更，跳过回收", "Session or policy changed, skipping shutdown"));
            return Ok(());
        }
        let distro = &self.cfg.wsl_distro;
        let running = self.wsl(&["--list", "--running", "--quiet"])?;
        if !parse_wsl_running_list(&running).contains(distro) {
            crate::log!("WSL: {distro} {}", crate::i18n::tr("未在运行，跳过回收", "is not running, skipping shutdown"));
            return Ok(());
        }
        let ps = |path: &str, opt: &str, columns: &str| self.wsl(&["-d", distro, "--exec", path, opt, columns]);
        let ttys = ps("/usr/bin/ps", "-eo", "tty=,comm=")
            .or_else(|_| ps("/bin/ps", "-eo", "tty=,comm="))
            .or_else(|_| ps("/bin/ps", "-o", "tty,comm"))
            .context(crate::i18n::tr("无法核实 WSL 终端状态", "Cannot verify WSL terminal state"))?;
        if !no_interactive_ttys(&ttys) {
            crate::log!("WSL: {}", crate::i18n::tr("检测到活动终端或无法确认空闲，跳过回收",
                "Active terminal or inconclusive ps output, skipping shutdown"));
            return Ok(());
        }
        // Reserve the transition atomically with the final lease check. A new
        // opener can fail fast while the bounded process runs outside START.
        {
            let _guard = START.blocking_lock();
            if !self.still_idle(epoch)? || TERMINATING.swap(true, Ordering::AcqRel) {
                return Ok(());
            }
        }
        let result = self.wsl(&["--terminate", distro]);
        TERMINATING.store(false, Ordering::Release);
        result?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::protocol::{READY, frame};

    fn utf16le(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[tokio::test]
    async fn ssh_over_capacity_returns_an_error_frame_and_releases_slots() -> Result<()> {
        let slots = tokio::sync::Semaphore::new(16);
        let permits = slots.try_acquire_many(16)?;
        let mut out = Vec::new();
        assert!(reserve_stream(&slots, &mut out).await.is_err());
        let (kind, reason) = read_frame_io(&mut out.as_slice()).await?.unwrap();
        assert_eq!(kind, crate::term::protocol::ERROR);
        assert!(std::str::from_utf8(&reason)?.contains("16"));
        drop(permits);
        let permit = reserve_stream(&slots, &mut out).await?;
        assert_eq!(slots.available_permits(), 15);
        drop(permit);
        assert_eq!(slots.available_permits(), 16);
        Ok(())
    }

    #[tokio::test]
    async fn ssh_bind_failure_reports_address_and_can_retry() -> Result<()> {
        let busy = TcpListener::bind("127.0.0.1:0").await?;
        let addr = busy.local_addr()?;
        let id = iroh::SecretKey::generate().public();
        let key = std::path::Path::new("custom/device.key");
        let error = listener(id, addr, None, key).await.unwrap_err();
        assert!(error.to_string().contains(&addr.to_string()));
        drop(busy);
        assert!(timeout(Duration::from_millis(30), listener(id, addr, None, key)).await.is_err());
        Ok(())
    }

    #[test]
    fn wsl_utf8_list_and_busybox_terminals() {
        for names in ["Ubuntu\r\nDebian\n", "\u{feff}Ubuntu\nDebian\n"] {
            assert_eq!(parse_wsl_running_list(names.as_bytes()), ["Ubuntu", "Debian"]);
        }
        assert!(no_interactive_ttys(b"TTY COMMAND\n? init\ntty1 agetty\n"));
        assert!(!no_interactive_ttys(b"? init\ntty1 bash\n"));
        assert!(!no_interactive_ttys(b"TTY COMM\n"));
        assert!(!no_interactive_ttys(b"? init\npts/0 ssh\n"));
    }

    #[test]
    fn parse_running_distros_strips_utf16_bom() {
        assert_eq!(
            parse_wsl_running_list(&utf16le("\u{feff} Ubuntu \0\r\n\r\n Debian\r\n\0")),
            ["Ubuntu", "Debian"]
        );
    }

    #[test]
    fn parse_running_distros_without_bom_preserves_first_name() {
        assert_eq!(
            parse_wsl_running_list(&utf16le("Ubuntu-24.04\n测试\n")),
            ["Ubuntu-24.04", "测试"]
        );
        assert!(parse_wsl_running_list(&utf16le("\u{feff}\0\r\n")).is_empty());
        assert!(parse_wsl_running_list(&[]).is_empty());
    }

    #[test]
    fn reclaim_ignores_unrelated_settings_and_honors_all_policy_fields() {
        let original = crate::rcy::Config::default();
        let mut next = original.clone();
        next.clipboard_mib = 128;
        next.kvm_enabled = true;
        next.wsl_ssh_port = 2224;
        assert!(same_reclaim_policy(&original, &next));
        for change in [
            |c: &mut crate::rcy::Config| c.wsl_dedicated = true,
            |c: &mut crate::rcy::Config| c.wsl_distro = "Debian".into(),
            |c: &mut crate::rcy::Config| c.wsl_ssh_enabled = true,
            |c: &mut crate::rcy::Config| c.wsl_idle_shutdown_secs += 1,
        ] {
            let mut changed = next.clone();
            change(&mut changed);
            assert!(!same_reclaim_policy(&original, &changed));
        }
    }

    #[test]
    fn ssh_config_uses_one_quoted_executable_and_includes_host_templates() {
        let cfg = format_ssh_config("pc", "/Apps/rc 100%/client").unwrap();
        assert!(cfg.contains(r#"ProxyCommand "/Apps/rc 100%%/client" wsl-proxy pc"#));
        assert!(cfg.contains(".wslconfig") && cfg.contains("sshd_config"));
        assert!(format_ssh_config("pc", "/client\nHost *").is_err());
    }

    #[test]
    fn idle_shutdown_requires_positive_evidence_of_no_tty() {
        assert!(no_interactive_ttys(b"?  \n  ?\r\n"));
        for output in [b"".as_slice(), b"\n", b"?\npts/0\n", b"tty1\n", b"\xff"] {
            assert!(!no_interactive_ttys(output));
        }
    }

    #[test]
    fn wsl_config_uses_quoted_exe_path() {
        let config = format_ssh_config("pc-1", "/Applications/Remote Control/100%/rc").unwrap();
        assert!(config.contains(r#"ProxyCommand "/Applications/Remote Control/100%%/rc" wsl-proxy pc-1"#));
        assert!(config.contains("vmIdleTimeout=60000") && config.contains("disable --now ssh.socket"));
        assert!(
            format_ssh_config("pc", "remote-control")
                .unwrap()
                .contains(r#"ProxyCommand "remote-control" wsl-proxy pc"#)
        );
        assert!(ssh_config("pc\nHost *").is_err());
        assert!(ssh_config("-oProxyCommand").is_err());
    }

    #[tokio::test]
    async fn ssh_framing_preserves_raw_banner_and_requires_empty_opt_in() -> Result<()> {
        let wait = Duration::from_secs(1);
        let banner = b"SSH-2.0-OpenSSH_9.9\r\n";
        let mut raw = &banner[..];
        confirm_ssh_framing(&mut raw, false, wait).await?;
        assert_eq!(raw, banner);
        let opt_in = [frame(DATA, &[]), frame(DATA, banner)].concat();
        let mut framed = opt_in.as_slice();
        confirm_ssh_framing(&mut framed, true, wait).await?;
        assert_eq!(read_frame_io(&mut framed).await?, Some((DATA, banner.to_vec())));
        for invalid in [vec![], vec![DATA, 0], frame(DATA, b"bad"), frame(READY, &[])] {
            assert!(confirm_ssh_framing(&mut invalid.as_slice(), true, wait).await.is_err());
        }
        Ok(())
    }

    #[tokio::test]
    async fn ssh_framing_waits_for_late_confirmation_and_never_switches_to_raw() -> Result<()> {
        let (mut recv, mut send) = io::duplex(64);
        let wait = Duration::from_secs(10);
        // A silent direct client must be able to receive the SSH server's banner immediately.
        timeout(Duration::from_secs(1), confirm_ssh_framing(&mut recv, false, wait)).await??;
        let err = confirm_ssh_framing(&mut recv, true, Duration::from_millis(10))
            .await
            .unwrap_err();
        assert!(err.is::<tokio::time::error::Elapsed>());

        // The old three-second probe would switch to raw before this DATA arrived.
        let delayed = async {
            tokio::time::sleep(Duration::from_millis(3100)).await;
            write_frame_io(&mut send, DATA, &[]).await?;
            write_frame_io(&mut send, DATA, b"SSH-2.0-test\r\n").await
        };
        tokio::try_join!(confirm_ssh_framing(&mut recv, true, wait), delayed)?;
        assert_eq!(
            read_frame_io(&mut recv).await?,
            Some((DATA, b"SSH-2.0-test\r\n".to_vec()))
        );
        Ok(())
    }

    #[tokio::test]
    async fn bridge_preserves_binary_data_half_close_and_remote_eof() -> Result<()> {
        #[cfg(win_mac_desktop)]
        use crate::rcy::{Scene, scene_active};
        for framed in [false, true] {
            let bytes = (0..CHUNK + 5).map(|i| i as u8).collect::<Vec<_>>();
            let (client, host) = io::duplex(1024);
            let (recv, send) = io::split(client);
            let (input, output) = io::split(host);
            let mut reply = Vec::new();
            let server = async {
                let mut request = Vec::new();
                from_peer(input, &mut request, framed).await?;
                assert_eq!(request, bytes);
                assert_eq!(active_tunnel_count(), 1);
                let other = ActiveTunnel::enter();
                assert_eq!(active_tunnel_count(), 2);
                drop(other);
                #[cfg(win_mac_desktop)]
                assert!(scene_active(Scene::WslSsh));
                to_peer(request.as_slice(), output, framed).await
            };
            timeout(Duration::from_secs(5), async {
                tokio::try_join!(bridge(bytes.as_slice(), &mut reply, send, recv, framed), server)
            })
            .await??;
            assert_eq!(reply, bytes);
            assert_eq!(active_tunnel_count(), 0);
            #[cfg(win_mac_desktop)]
            assert!(!scene_active(Scene::WslSsh));

            let (blocked, _open) = io::duplex(1);
            timeout(
                Duration::from_secs(1),
                bridge(blocked, io::sink(), io::sink(), io::empty(), framed),
            )
            .await??;
            assert_eq!(active_tunnel_count(), 0);
            #[cfg(win_mac_desktop)]
            assert!(!scene_active(Scene::WslSsh));
        }
        Ok(())
    }

    #[test]
    fn ssh_config_accepts_simple_device_aliases() {
        for alias in ["laptop", "PC01", "dev_box-2.local"] {
            assert!(ssh_config(alias).is_ok(), "{alias:?}");
        }
    }

    #[test]
    fn ssh_config_rejects_options_whitespace_and_shell_or_ssh_metacharacters() {
        for alias in [
            "",
            "-oProxyCommand",
            "a b",
            "a\tb",
            "a\nHost *",
            "a;b",
            "a|b",
            "$(id)",
            "a&b",
            "a/b",
            "a\"b",
            "a'b",
            "%h",
            "a#b",
            "*",
            "a?b",
            "a\\b",
        ] {
            assert!(ssh_config(alias).is_err(), "{alias:?}");
        }
    }
}
