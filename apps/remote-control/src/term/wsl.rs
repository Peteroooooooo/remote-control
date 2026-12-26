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
    let mut bridges = tokio::task::JoinSet::<Result<()>>::new();
    loop {
        tokio::select! {
            Some(done) = bridges.join_next() => {
                let result = done.unwrap_or_else(|e| Err(e.into()));
                if let Err(e) = &result {
                    eprintln!("WSL SSH: {e:#}");
                }
                #[cfg(win_mac_desktop)]
                if let Some(listening) = &_listening {
                    listening.report(&result);
                }
            }
            incoming = listener.accept(), if bridges.len() < 16 => {
                let (socket, _) = incoming?;
                socket.set_nodelay(true)?;
                let tunnel = tunnel.clone();
                let key = key.to_owned();
                bridges.spawn(async move {
                    let (read, write) = socket.into_split();
                    proxy(id, Some(&tunnel), read, write, &key).await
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
fn parse_wsl_running_list(bytes: &[u8]) -> Option<Vec<String>> {
    // WSL_UTF8=1 is inherited from either the user or the service logon.
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.contains(&0) {
        if bytes.len() % 2 != 0 { return None; }
        let units: Vec<_> = bytes.chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        String::from_utf16(&units).ok()?
    } else {
        std::str::from_utf8(bytes).ok()?.to_owned()
    };
    text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(|line| line.trim_matches(|c: char| c == '\0' || c.is_whitespace()))
        .filter(|line| !line.is_empty())
        .map(|line| (!line.chars().any(char::is_control)).then(|| line.to_owned()))
        .collect()
}

#[cfg(any(windows, test))]
fn was_stopped(distro: &str, registered: &[u8], running: &[u8]) -> bool {
    let (Some(all), Some(running)) = (parse_wsl_running_list(registered), parse_wsl_running_list(running))
        else { return false };
    all.iter().any(|name| name == distro)
        && running.iter().all(|name| all.contains(name) && !name.eq_ignore_ascii_case(distro))
}

// A WSL VM can outlive a single distribution. Match both the kernel boot
// and PID 1's start time (/proc/1/stat field 22) before retiring a lease.
#[cfg(any(windows, test))]
#[derive(Clone, Debug, Eq, PartialEq)]
struct Instance {
    boot: String,
    init_ticks: u64,
}

#[cfg(any(windows, test))]
fn instance(output: &[u8]) -> Option<Instance> {
    let mut lines = std::str::from_utf8(output).ok()?.lines();
    let boot = lines.next()?;
    if boot.len() != 36 || !boot.bytes().enumerate().all(|(i, c)| match i {
        8 | 13 | 18 | 23 => c == b'-',
        _ => c.is_ascii_hexdigit(),
    }) { return None; }
    let (_, fields) = lines.next()?.strip_prefix("1 (")?.rsplit_once(") ")?;
    let init_ticks = fields.split_ascii_whitespace().nth(19)?.parse().ok()?;
    if lines.next().is_some() { return None; }
    Some(Instance { boot: boot.to_owned(), init_ticks })
}

#[cfg(windows)]
#[derive(Clone)]
struct Host {
    key: std::path::PathBuf,
    cfg: crate::rcy::Config,
    logon: Option<crate::term_proc::ConsoleLogon>,
}

#[cfg(windows)]
impl Host {
    fn new(key: &std::path::Path, service: bool) -> Result<Self> {
        let cfg = crate::rcy::Config::load(key)?;
        ensure!(cfg.wsl_ssh_enabled, crate::i18n::tr(
            "被控端未启用 WSL SSH，请在被控端允许 WSL SSH 连接",
            "WSL SSH is disabled. Enable incoming WSL SSH connections on the remote PC.",
        ));
        let logon = service.then(crate::term_proc::console_logon).transpose()?;
        Ok(Self { key: key.to_owned(), cfg, logon })
    }

    fn check(&self) -> Result<()> {
        if let Some(logon) = self.logon {
            ensure!(crate::term_proc::console_logon()? == logon, "WSL console user changed");
        }
        let current = crate::rcy::Config::load(&self.key)?;
        ensure!(same_reclaim_policy(&self.cfg, &current), "WSL SSH settings changed");
        Ok(())
    }

    async fn watch(self) -> Result<()> {
        // Share a short-lived snapshot across multiplexed SSH streams. Read
        // the actual settings even on filesystems with coarse timestamps.
        static RECENT: std::sync::Mutex<Option<(std::time::Instant, Host)>> = std::sync::Mutex::new(None);
        let host = Arc::new(self);
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let host = host.clone();
            tokio::task::spawn_blocking(move || {
                let mut recent = RECENT.lock().unwrap();
                if !recent.as_ref().is_some_and(|(time, h)| {
                    time.elapsed() < Duration::from_millis(500)
                        && h.key == host.key && h.logon.is_some() == host.logon.is_some()
                }) {
                    *recent = Some((std::time::Instant::now(), Host::new(&host.key, host.logon.is_some())?));
                }
                let current = &recent.as_ref().unwrap().1;
                ensure!(host.logon == current.logon && same_ssh_target(&host.cfg, &current.cfg),
                    "WSL SSH authorization or endpoint changed");
                anyhow::Ok(())
            }).await??;
        }
    }

    fn wsl(&self, args: &[&str]) -> Result<Vec<u8>> {
        crate::term_proc::wsl_checked(self.logon, args)
    }

    fn activate(&self) -> Result<Option<Instance>> {
        let distro = &self.cfg.wsl_distro;
        // A refused TCP connection says nothing about the distribution's
        // previous state. Inconclusive probes allow SSH, never termination.
        let cold = self.cfg.wsl_dedicated && self.cfg.wsl_idle_shutdown_secs != 0
            && self.wsl(&["--list", "--quiet"]).is_ok_and(|all| {
                self.wsl(&["--list", "--running", "--quiet"])
                    .is_ok_and(|running| was_stopped(distro, &all, &running))
            });
        self.check()?;
        const START_SSH: &str = "mkdir -p /run/sshd && \
            (systemctl start ssh 2>/dev/null || systemctl start sshd 2>/dev/null || \
             service ssh start 2>/dev/null || service sshd start 2>/dev/null || /usr/sbin/sshd) >/dev/null 2>&1 && \
            (cat /proc/sys/kernel/random/boot_id /proc/1/stat || true)";
        let output = crate::term_proc::wsl_start_checked(self.logon,
            &["-d", distro, "-u", "root", "--exec", "/bin/sh", "-c", START_SSH])
            .with_context(|| format!("unable to start sshd in {distro}"))?;
        Ok(if cold { instance(&output) } else { None })
    }

    async fn connect(&self) -> Result<(IdleLease, tokio::net::TcpStream)> {
        use tokio::net::TcpStream;
        let guard = START.lock().await;
        ensure!(!TERMINATING.load(Ordering::Acquire),
            crate::i18n::tr("WSL 正在回收，请稍后重试", "WSL is shutting down. Try again shortly."));
        self.check()?;
        let addr = (std::net::Ipv4Addr::LOCALHOST, self.cfg.wsl_ssh_port);
        let (_guard, socket, cold) = match TcpStream::connect(addr).await {
            Ok(s) => (guard, s, None),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                let host = self.clone();
                // If this stream is cancelled while wsl.exe is still running,
                // keep START until the bounded launch actually completes.
                let (guard, cold) = tokio::task::spawn_blocking(move || {
                    host.activate().map(|cold| (guard, cold))
                }).await??;
                let socket = loop {
                    self.check()?;
                    if let Ok(s) = TcpStream::connect(addr).await { break s; }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                };
                (guard, socket, cold)
            }
            Err(e) => return Err(e.into()),
        };
        socket.set_nodelay(true)?;
        self.check()?;
        Ok((IdleLease::acquire(self, cold), socket))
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
        let host = Host::new(key, service)?;
        let (lease, socket) = host.connect().await?;
        anyhow::Ok((host, lease, socket))
    };
    let (host, lease, mut socket) = match timeout(Duration::from_secs(35), start)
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
    host.check()?;
    lease.confirm();
    let _active = ActiveTunnel::enter();
    let forward = async move {
        if framed {
            let (read, write) = socket.into_split();
            tokio::try_join!(to_peer(read, send, true), from_peer(recv, write, true))?;
        } else {
            let mut quic = io::join(recv, send);
            io::copy_bidirectional(&mut socket, &mut quic).await?;
        }
        anyhow::Ok(())
    };
    tokio::select! {
        result = forward => result,
        revoked = host.watch() => revoked,
    }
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
static ACTIVE: std::sync::Mutex<Sessions<Reclaim>> = std::sync::Mutex::new(Sessions::new());

// Ownership belongs to the cold-started instance, not whichever SSH stream
// happens to disconnect last. Only an admitted stream can arm the timer.
#[cfg(any(windows, test))]
struct Sessions<T> {
    active: usize,
    epoch: u64,
    owner: Option<T>,
    confirmed: bool,
}

#[cfg(any(windows, test))]
impl<T> Sessions<T> {
    const fn new() -> Self {
        Self { active: 0, epoch: 0, owner: None, confirmed: false }
    }

    fn acquire(&mut self, cold: Option<T>, matches: impl FnOnce(&T) -> bool) {
        if cold.is_some() || self.owner.as_ref().is_some_and(|owner| !matches(owner)) {
            // Conflicting sessions leave the distribution under user control.
            self.owner = if self.active == 0 { cold } else { None };
            self.confirmed = false;
        }
        self.active += 1;
        self.epoch = self.epoch.wrapping_add(1);
    }

    fn release(&mut self) -> Option<(u64, &T)> {
        self.active -= 1;
        if self.active != 0 { return None; }
        if !self.confirmed { self.owner = None; }
        Some((self.epoch, self.owner.as_ref()?))
    }

    fn take_idle(&mut self, epoch: u64) -> Option<T> {
        if self.active != 0 || self.epoch != epoch { return None; }
        self.owner.take()
    }
}

#[cfg(windows)]
struct IdleLease;

#[cfg(windows)]
struct Reclaim {
    host: Host,
    instance: Instance,
}

#[cfg(windows)]
impl IdleLease {
    fn acquire(host: &Host, cold: Option<Instance>) -> Self {
        let owner = cold.map(|instance| Reclaim { host: host.clone(), instance });
        ACTIVE.lock().unwrap().acquire(owner, |r| {
            r.host.key == host.key && r.host.logon == host.logon && same_reclaim_policy(&r.host.cfg, &host.cfg)
        });
        Self
    }

    fn confirm(&self) {
        ACTIVE.lock().unwrap().confirmed = true;
    }
}

#[cfg(windows)]
impl Drop for IdleLease {
    fn drop(&mut self) {
        let (epoch, delay) = {
            let mut state = ACTIVE.lock().unwrap();
            let Some((epoch, reclaim)) = state.release() else { return };
            (epoch, reclaim.host.cfg.wsl_idle_shutdown_secs)
        };
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(delay.into())).await;
            let _ = tokio::task::spawn_blocking(move || {
                if let Err(e) = Reclaim::run(epoch) {
                    crate::log!("WSL idle shutdown skipped: {e:#}");
                }
            })
            .await;
        });
    }
}

#[cfg(any(windows, test))]
fn idle_processes(output: &[u8]) -> bool {
    let Ok(output) = std::str::from_utf8(output) else { return false };
    let mut init = false;
    let mut probe = false;
    for (index, row) in output.lines().map(str::trim).filter(|s| !s.is_empty()).enumerate() {
        let mut fields = row.split_ascii_whitespace();
        let (Some(pid), Some(uid), Some(tty), Some(comm), None) =
            (fields.next(), fields.next(), fields.next(), fields.next(), fields.next()) else { return false };
        if index == 0 && pid == "PID" && uid == "UID" && tty == "TTY" && matches!(comm, "COMMAND" | "COMM") {
            continue; // BusyBox header
        }
        let (Ok(pid), Ok(uid)) = (pid.parse::<u32>(), uid.parse::<u32>()) else { return false };
        if pid == 0 || uid >= 1000 { return false; }
        if tty == "tty1" && uid == 0 && matches!(comm, "agetty" | "getty" | "systemd") {
            continue;
        }
        if tty != "?" { return false; }
        // A detached shell, build or editor can have no TTY. Only accept
        // known system daemons and WSL's helpers, including truncated comm.
        if pid == 1 {
            if init || uid != 0 || !matches!(comm, "init" | "systemd") { return false; }
            init = true;
        } else if uid == 0 && comm == "ps" {
            probe = true;
        } else if !matches!(comm, "systemd-journal" | "systemd-udevd" | "systemd-resolve"
            | "systemd-network" | "systemd-timesyn" | "systemd-logind" | "systemd-oomd"
            | "dbus-daemon" | "dbus-broker" | "rsyslogd" | "cron" | "crond" | "sshd" | "snapd"
            | "wsl-pro-service" | "unattended-upgr" | "init" | "init-systemd" | "plan9" | "SessionLeader")
            && !(uid == 0 && (comm.starts_with("init(") || comm.starts_with("Relay("))) {
            return false;
        }
    }
    init && probe
}

#[cfg(any(windows, test))]
fn same_idle_instance(expected: &Instance, output: &[u8]) -> bool {
    let Some((end, _)) = output.iter().enumerate().filter(|(_, c)| **c == b'\n').nth(1)
        else { return false };
    instance(&output[..=end]).as_ref() == Some(expected) && idle_processes(&output[end + 1..])
}

#[cfg(any(windows, test))]
fn same_ssh_target(a: &crate::rcy::Config, b: &crate::rcy::Config) -> bool {
    a.wsl_ssh_enabled == b.wsl_ssh_enabled
        && a.wsl_target_revision == b.wsl_target_revision
        && a.wsl_distro == b.wsl_distro
        && a.wsl_ssh_port == b.wsl_ssh_port
}

#[cfg(any(windows, test))]
fn same_reclaim_policy(a: &crate::rcy::Config, b: &crate::rcy::Config) -> bool {
    same_ssh_target(a, b)
        && a.wsl_dedicated == b.wsl_dedicated
        && a.wsl_idle_shutdown_secs == b.wsl_idle_shutdown_secs
        && a.wsl_host_revision == b.wsl_host_revision
}

#[cfg(windows)]
impl Reclaim {
    fn run(epoch: u64) -> Result<()> {
        // Never allow a new activation to race a probe. A stale timer cannot
        // claim a later session. Failed probes permanently relinquish ownership.
        let guard = START.blocking_lock();
        let Some(Self { host, instance }) = ACTIVE.lock().unwrap().take_idle(epoch) else { return Ok(()) };
        host.check()?;
        let distro = &host.cfg.wsl_distro;
        let running = host.wsl(&["--list", "--running", "--quiet"])?;
        if !parse_wsl_running_list(&running).is_some_and(|names| names.contains(distro)) {
            crate::log!("WSL: {distro} {}", crate::i18n::tr("未在运行，跳过回收", "is not running, skipping shutdown"));
            return Ok(());
        }
        // Probe as root so ps sees all users. exec removes our shell from
        // the process list. BusyBox may only provide the header-based form.
        const INSPECT: &str = "cat /proc/sys/kernel/random/boot_id /proc/1/stat || exit 1; \
            if ps -eo pid=,uid=,tty=,comm= >/dev/null 2>&1; then \
                exec ps -eo pid=,uid=,tty=,comm=; else exec ps -o pid,uid,tty,comm; fi";
        host.check()?;
        let output = host.wsl(&["-d", distro, "-u", "root", "--exec", "/bin/sh", "-c", INSPECT])?;
        if !same_idle_instance(&instance, &output) {
            crate::log!("WSL: {}", crate::i18n::tr("检测到其他工作或无法确认实例空闲，跳过回收",
                "Other work or inconclusive WSL instance check, skipping shutdown"));
            return Ok(());
        }
        host.check()?;
        if TERMINATING.swap(true, Ordering::AcqRel) { return Ok(()); }
        drop(guard);
        let result = host.wsl(&["--terminate", distro]);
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
            assert_eq!(parse_wsl_running_list(names.as_bytes()).unwrap(), ["Ubuntu", "Debian"]);
        }
        assert!(idle_processes(b"PID UID TTY COMMAND\n1 0 ? init\n3 0 tty1 agetty\n4 0 ? ps\n"));
        assert!(!idle_processes(b"1 0 ? init\n3 0 tty1 bash\n4 0 ? ps\n"));
        assert!(!idle_processes(b"PID UID TTY COMM\n"));
        assert!(!idle_processes(b"1 0 ? init\n3 0 pts/0 ssh\n4 0 ? ps\n"));
    }

    #[test]
    fn parse_running_distros_strips_utf16_bom() {
        assert_eq!(
            parse_wsl_running_list(&utf16le("\u{feff} Ubuntu \0\r\n\r\n Debian\r\n\0")).unwrap(),
            ["Ubuntu", "Debian"]
        );
    }

    #[test]
    fn parse_running_distros_without_bom_preserves_first_name() {
        assert_eq!(
            parse_wsl_running_list(&utf16le("Ubuntu-24.04\n测试\n")).unwrap(),
            ["Ubuntu-24.04", "测试"]
        );
        assert!(parse_wsl_running_list(&utf16le("\u{feff}\0\r\n")).unwrap().is_empty());
        assert!(parse_wsl_running_list(&[]).unwrap().is_empty());
    }

    #[test]
    fn cold_start_requires_registered_and_previously_stopped_distro() {
        let all = utf16le("Ubuntu\r\nDebian\r\n");
        assert!(was_stopped("Ubuntu", &all, b""));
        assert!(was_stopped("Ubuntu", &all, b"Debian\n"));
        for running in [b"Debian\nUbuntu\n".as_slice(), b"ubuntu\n", b"unknown\n",
            b"Ubuntu\xff", b"\xff\xfe\x55", b"\xff\xfe\x00\xd8"] {
            assert!(!was_stopped("Ubuntu", &all, running));
        }
        assert!(!was_stopped("Ubuntu", &all, &utf16le("Ubuntu\r\n")));
        assert!(!was_stopped("Ubuntu", b"", b""));
        assert!(!was_stopped("Ubuntu", b"Debian\n", b""));
        assert!(!crate::rcy::Config::default().wsl_dedicated);
    }

    #[test]
    fn only_confirmed_cold_launch_arms_shutdown_after_last_stream() {
        let mut sessions = Sessions::<u32>::new();
        sessions.acquire(None, |_| true); // Already running.
        sessions.confirmed = true;
        assert!(sessions.release().is_none());
        sessions.acquire(Some(1), |_| true); // Framing failed.
        assert!(sessions.release().is_none());
        sessions.acquire(Some(2), |_| true);
        sessions.confirmed = true;
        sessions.acquire(None, |owner| *owner == 2);
        assert!(sessions.release().is_none());
        let stale = sessions.release().unwrap().0;
        sessions.acquire(None, |owner| *owner == 2);
        assert!(sessions.take_idle(stale).is_none());
        let current = sessions.release().unwrap().0;
        assert!(sessions.take_idle(stale).is_none());
        assert_eq!(sessions.take_idle(current), Some(2));
        assert!(sessions.take_idle(current).is_none());
    }

    #[test]
    fn conflicting_host_or_overlapping_restart_discards_ownership() {
        for cold in [None, Some(2)] {
            let mut sessions = Sessions::new();
            sessions.acquire(Some(1), |_| true);
            sessions.confirmed = true;
            sessions.acquire(cold, |_| false);
            assert!(sessions.release().is_none());
            assert!(sessions.release().is_none());
        }
    }

    #[test]
    fn active_stream_rechecks_authorization_and_target_but_not_idle_options() {
        let original = crate::rcy::Config { wsl_ssh_enabled: true, ..Default::default() };
        let mut next = original.clone();
        next.wsl_dedicated = true;
        next.wsl_idle_shutdown_secs += 60;
        next.wsl_host_revision += 1;
        assert!(same_ssh_target(&original, &next));
        assert!(!same_reclaim_policy(&original, &next));
        next.wsl_target_revision += 2;
        assert!(!same_ssh_target(&original, &next));
        for change in [
            |c: &mut crate::rcy::Config| c.wsl_ssh_enabled = false,
            |c: &mut crate::rcy::Config| c.wsl_distro = "Debian".into(),
            |c: &mut crate::rcy::Config| c.wsl_ssh_port += 1,
        ] {
            let mut changed = original.clone();
            change(&mut changed);
            assert!(!same_ssh_target(&original, &changed));
        }
    }

    #[test]
    fn reclaim_ignores_unrelated_settings_and_honors_all_policy_fields() {
        let original = crate::rcy::Config::default();
        let mut next = original.clone();
        next.clipboard_mib = 128;
        next.kvm_enabled = true;
        assert!(same_reclaim_policy(&original, &next));
        for change in [
            |c: &mut crate::rcy::Config| c.wsl_dedicated = true,
            |c: &mut crate::rcy::Config| c.wsl_distro = "Debian".into(),
            |c: &mut crate::rcy::Config| c.wsl_ssh_enabled = true,
            |c: &mut crate::rcy::Config| c.wsl_ssh_port += 1,
            |c: &mut crate::rcy::Config| c.wsl_host_revision += 1,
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
    fn idle_shutdown_rejects_detached_jobs_and_incomplete_ps() {
        let idle = "1 0 ? systemd\n15 0 ? init\n18 101 ? dbus-daemon\n20 0 ? sshd\n30 0 ? ps\n";
        assert!(idle_processes(idle.as_bytes()));
        for job in ["42 1000 ? python", "42 1000 ? sshd", "42 0 ? cargo", "42 501 ? bash",
            "42 0 pts/0 sshd", "42 0 ? unknown", "42 bob ? ps", "42 0 ?", "42 0 ? sshd extra"] {
            assert!(!idle_processes(format!("{idle}{job}\n").as_bytes()), "{job}");
        }
        for output in [b"".as_slice(), b"\n", b"1 0 ? init\n", b"3 0 ? ps\n", b"?\n", b"\xff"] {
            assert!(!idle_processes(output));
        }
    }

    #[test]
    fn idle_shutdown_requires_same_boot_and_distro_init() {
        let stamp = "64318f6d-eab0-4c0c-a01a-5935c435fc98\n\
            1 (init) S 0 1 1 0 -1 4194560 1859 0 0 0 5 8 0 0 20 0 1 0 26 3129344\n";
        let expected = instance(stamp.as_bytes()).unwrap();
        assert_eq!(expected.init_ticks, 26);
        let probe = format!("{stamp}1 0 ? init\n3 0 ? ps\n");
        assert!(same_idle_instance(&expected, probe.as_bytes()));
        for changed in [probe.replace("64318f6d", "64318f6e"), probe.replace(" 26 ", " 27 "),
            probe.replace("1 (init)", "2 (init)"), "broken\n".into(), format!("{probe}9 1000 ? vim\n")] {
            assert!(!same_idle_instance(&expected, changed.as_bytes()));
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
