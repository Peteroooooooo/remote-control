//! The OPEN frame uses the existing terminal admission and device proof. Only
//! after both peers agree on the version is the stream an opaque SSH transport.
use super::{
    client,
    protocol::{Open, What},
};
use anyhow::{Result, ensure};
use iroh::endpoint::{RecvStream, SendStream};
use std::{net::SocketAddr, time::Duration};
use tokio::{
    io::{self, AsyncRead, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

pub fn config(device: &str) -> Result<()> {
    ensure!(
        !device.is_empty()
            && device.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
            && !device.starts_with('-'),
        "use a device ID or a simple alias"
    );
    println!(
        r#"# Client: ~/.ssh/config
Host rcy-{device}
    HostName rcy-{device}
    ProxyCommand remote-control wsl-proxy {device}
    StrictHostKeyChecking ask

# Windows: %UserProfile%\.wslconfig
# [wsl2]
# localhostForwarding=true

# WSL: /etc/ssh/sshd_config
# Port 2223
# ListenAddress 127.0.0.1
# PasswordAuthentication no
# PermitRootLogin no"#
    );
    Ok(())
}

pub fn run(device: &str, listen: Option<SocketAddr>) -> Result<()> {
    let (id, _) = client::find(device)?;
    let rt = if listen.is_some() {
        crate::runtime()?
    } else {
        client::runtime()?
    };
    let result = rt.block_on(async {
        let Some(addr) = listen else {
            return proxy(id, io::stdin(), io::stdout()).await;
        };
        ensure!(addr.ip().is_loopback(), "only loopback listeners are allowed");
        let listener = TcpListener::bind(addr).await?;
        eprintln!("WSL SSH listening on {}", listener.local_addr()?);
        let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(16));
        loop {
            let slot = slots.clone().acquire_owned().await?;
            let (socket, _) = listener.accept().await?;
            socket.set_nodelay(true)?;
            tokio::spawn(async move {
                let _slot = slot;
                let (read, write) = socket.into_split();
                if let Err(e) = proxy(id, read, write).await {
                    eprintln!("WSL SSH: {e:#}");
                }
            });
        }
    });
    // A blocked stdin read cannot be cancelled by dropping the copy future.
    rt.shutdown_background();
    result
}

async fn proxy(id: iroh::EndpointId, read: impl AsyncRead + Unpin, write: impl AsyncWrite + Unpin) -> Result<()> {
    let open = Open::basic(What::WslSsh, String::new(), String::new());
    let session = timeout(Duration::from_secs(60), client::connect(id, open)).await??;
    let result = bridge(read, write, session.send, session.recv).await;
    client::bye(&session.conn, &session.ep).await;
    result
}

async fn bridge(
    mut read: impl AsyncRead + Unpin,
    mut write: impl AsyncWrite + Unpin,
    mut send: SendStream,
    mut recv: RecvStream,
) -> Result<()> {
    // Preserve half-close on upload EOF, but never wait for stdin after server EOF.
    let upload = async {
        io::copy(&mut read, &mut send).await?;
        send.finish()?;
        anyhow::Ok(())
    };
    let download = async {
        io::copy(&mut recv, &mut write).await?;
        write.shutdown().await?;
        anyhow::Ok(())
    };
    tokio::pin!(download);
    tokio::select! {
        r = upload => { r?; download.await }
        r = &mut download => r,
    }
}

#[cfg(not(windows))]
pub async fn serve(_: SendStream, _: RecvStream, _: bool, _: &std::path::Path) -> Result<()> {
    anyhow::bail!("WSL SSH requires a Windows host")
}

#[cfg(windows)]
pub fn activate(distro: &str) -> Result<()> {
    use std::os::windows::process::CommandExt;
    crate::rcy::validate_distro(distro)?;
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or_else(|| anyhow::anyhow!("SystemRoot"))?)
        .join(r"System32\wsl.exe");
    for args in [&["/usr/sbin/service", "ssh", "start"][..], &["/usr/sbin/sshd"][..]] {
        let status = std::process::Command::new(&exe)
            .creation_flags(0x08000000)
            .args(["-d", distro, "-u", "root", "--exec"])
            .args(args)
            .stdin(std::process::Stdio::null())
            .status()?;
        if status.success() {
            return Ok(());
        }
    }
    anyhow::bail!("unable to start WSL sshd")
}

#[cfg(windows)]
pub async fn serve(mut send: SendStream, recv: RecvStream, service: bool, key: &std::path::Path) -> Result<()> {
    use super::protocol::{READY, write_frame};
    use std::net::Ipv4Addr;
    use tokio::net::TcpStream;

    static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);
    let _slot = LIMIT.try_acquire()?;
    let cfg = crate::rcy::Config::load(key)?;
    ensure!(cfg.wsl_ssh_enabled, "WSL SSH disabled");
    crate::rcy::validate_distro(&cfg.wsl_distro)?;
    let addr = (Ipv4Addr::LOCALHOST, cfg.wsl_ssh_port);
    let _lease = IdleLease::acquire(key, &cfg, service).await;
    let socket = timeout(Duration::from_secs(12), async {
        let _guard = START.lock().await;
        match TcpStream::connect(addr).await {
            Ok(s) => return Ok(s),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => (),
            Err(e) => return Err(e.into()),
        }
        if service {
            ensure!(
                crate::term_proc::env_state() != "headless",
                "sign in to the WSL owner account"
            );
        }
        let distro = cfg.wsl_distro;
        let launch = tokio::task::spawn_blocking(move || {
            if service {
                crate::term_proc::self_as_user(&format!("wsl-activate {distro}"), Duration::from_secs(12))?;
                Ok(())
            } else {
                activate(&distro)
            }
        });
        let mut launch = Some(launch);
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if let Ok(s) = TcpStream::connect(addr).await {
                return anyhow::Ok(s);
            }
            if let Some(task) = launch.as_ref()
                && task.is_finished()
            {
                launch.take().unwrap().await??;
            }
        }
    })
    .await??;
    socket.set_nodelay(true)?;
    write_frame(&mut send, READY, rc_proto::extensions::WSL_READY).await?;
    let (read, write) = socket.into_split();
    let mut tcp = io::join(read, write);
    let mut quic = io::join(recv, send);
    io::copy_bidirectional(&mut tcp, &mut quic).await?;
    Ok(())
}

#[cfg(windows)]
static START: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
#[cfg(windows)]
static ACTIVE: std::sync::Mutex<(usize, u64)> = std::sync::Mutex::new((0, 0));

#[cfg(windows)]
struct IdleLease {
    key: std::path::PathBuf,
    distro: String,
    delay: u32,
}
#[cfg(windows)]
impl IdleLease {
    async fn acquire(key: &std::path::Path, cfg: &crate::rcy::Config, service: bool) -> Self {
        let _guard = START.lock().await;
        let mut state = ACTIVE.lock().unwrap();
        state.0 += 1;
        state.1 = state.1.wrapping_add(1);
        // A Session 0 service may be serving a different console user at expiry.
        let delay = if !service && cfg.wsl_dedicated {
            cfg.wsl_idle_shutdown_secs
        } else {
            0
        };
        Self {
            key: key.to_owned(),
            distro: cfg.wsl_distro.clone(),
            delay,
        }
    }
}
#[cfg(windows)]
impl Drop for IdleLease {
    fn drop(&mut self) {
        let epoch = {
            let mut state = ACTIVE.lock().unwrap();
            state.0 -= 1;
            if state.0 != 0 || self.delay == 0 {
                return;
            }
            state.1
        };
        let (key, distro, delay) = (self.key.clone(), self.distro.clone(), self.delay);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(delay.into())).await;
            tokio::task::spawn_blocking(move || {
                use std::os::windows::process::CommandExt;
                let _guard = START.blocking_lock();
                if *ACTIVE.lock().unwrap() != (0, epoch) {
                    return;
                }
                let Ok(c) = crate::rcy::Config::load(&key) else { return };
                if !c.wsl_ssh_enabled || !c.wsl_dedicated || c.wsl_distro != distro || c.wsl_idle_shutdown_secs != delay
                {
                    return;
                }
                let Some(root) = std::env::var_os("SystemRoot") else {
                    return;
                };
                let exe = std::path::PathBuf::from(root).join(r"System32\wsl.exe");
                let Ok(running) = std::process::Command::new(&exe)
                    .creation_flags(0x08000000)
                    .args(["--list", "--running", "--quiet"])
                    .output()
                else {
                    return;
                };
                let units: Vec<_> = running
                    .stdout
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                if !running.status.success() || !String::from_utf16_lossy(&units).lines().any(|s| s.trim() == distro) {
                    return;
                }
                let Ok(check) = std::process::Command::new(&exe)
                    .creation_flags(0x08000000)
                    .args(["-d", &distro, "--exec", "/usr/bin/ps", "-eo", "tty="])
                    .output()
                else {
                    return;
                };
                if !check.status.success() || !String::from_utf8_lossy(&check.stdout).lines().all(|s| s.trim() == "?") {
                    return;
                }
                let _ = std::process::Command::new(exe)
                    .creation_flags(0x08000000)
                    .args(["--terminate", &distro])
                    .output();
            })
            .await
            .ok();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::config;

    #[test]
    fn ssh_config_accepts_simple_device_aliases() {
        for alias in ["laptop", "PC01", "dev_box-2.local"] {
            assert!(config(alias).is_ok(), "{alias:?}");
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
            assert!(config(alias).is_err(), "{alias:?}");
        }
    }
}
