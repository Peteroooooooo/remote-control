//! One private pipe pair per browser process. The lobby owns the selected
//! profile's node (possibly in-process); a child must never fall back to the
//! default profile or receive the proxy secret on its command line.
use anyhow::{Context, Result, anyhow, ensure};
use std::{
    io::{BufRead, BufReader, Write},
    sync::mpsc::{self, RecvTimeoutError},
    time::Duration,
};
use tokio::sync::{oneshot, watch};

type Reply = Result<String, String>;

#[cfg(win_mac_desktop)]
pub(super) fn launch(
    key: &std::path::Path,
    peer: iroh::EndpointId,
    name: &str,
    authorized: impl Fn() -> bool,
    proxy: impl Fn() -> Result<String>,
) -> Result<()> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(crate::install::live_exe()?)
        .arg("browse-files")
        .arg(peer.to_string())
        .arg("--key")
        .arg(key)
        .arg("--name")
        .arg(name)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = serve(
        BufReader::new(child.stdout.take().expect("piped stdout")),
        child.stdin.take().expect("piped stdin"),
        authorized,
        proxy,
    );
    // The child's stdin has now closed, including on revocation and IO errors.
    // Only this background thread waits for the child (also reaps it on macOS).
    let status = child.wait()?;
    ensure!(status.success(), "browser exited: {status}");
    match result {
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) =>
        {
            Ok(())
        }
        other => other,
    }
}

fn serve(
    input: impl BufRead,
    mut output: impl Write,
    authorized: impl Fn() -> bool,
    proxy: impl Fn() -> Result<String>,
) -> Result<()> {
    for command in input.lines() {
        let command = command?;
        if !authorized() {
            break;
        }
        let reply: Reply = match command.as_str() {
            "proxy" => proxy().map_err(|e| format!("{e:#}")),
            // Check pairing during long transfers, even when both windows
            // are minimized. This only reads the current lobby snapshot.
            "check" => Ok(String::new()),
            _ => anyhow::bail!("unexpected browser request"),
        };
        writeln!(output, "{}", serde_json::to_string(&reply)?)?;
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct Bridge {
    requests: mpsc::SyncSender<oneshot::Sender<Reply>>,
    alive: watch::Receiver<()>,
}

impl Bridge {
    pub(super) fn channel() -> (Self, mpsc::Receiver<oneshot::Sender<Reply>>, watch::Sender<()>) {
        let (requests, rx) = mpsc::sync_channel(1);
        let (guard, alive) = watch::channel(());
        (Self { requests, alive }, rx, guard)
    }

    pub(super) fn start(repaint: impl FnOnce() + Send + 'static) -> Result<Self> {
        let (bridge, rx, guard) = Self::channel();
        std::thread::Builder::new()
            .name("browser-access".into())
            .spawn(move || {
                let _ = relay(rx, std::io::stdin().lock(), std::io::stdout());
                drop(guard);
                repaint();
            })?;
        Ok(bridge)
    }

    pub(super) fn closed(&self) -> bool {
        self.alive.has_changed().is_err()
    }

    pub(super) async fn revoked(&mut self) {
        let _ = self.alive.changed().await;
    }

    pub(super) async fn proxy(&self) -> Result<String> {
        use crate::i18n::tr;
        let (send, recv) = oneshot::channel();
        self.requests
            .try_send(send)
            .map_err(|_| anyhow!(tr("大厅暂不可用", "Lobby unavailable")))?;
        tokio::time::timeout(Duration::from_secs(5), recv)
            .await
            .context(tr("大厅响应超时", "Lobby did not respond"))??
            .map_err(anyhow::Error::msg)
    }
}

fn relay(
    requests: mpsc::Receiver<oneshot::Sender<Reply>>,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<()> {
    loop {
        let request = match requests.recv_timeout(Duration::from_secs(1)) {
            Ok(sender) if sender.is_closed() => continue,
            Ok(sender) => Some(sender),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        writeln!(output, "{}", if request.is_some() { "proxy" } else { "check" })?;
        output.flush()?;
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let reply = serde_json::from_str(&line)?;
        if let Some(sender) = request {
            let _ = sender.send(reply);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revoked_peer_never_receives_another_grant() -> Result<()> {
        let checks = std::cell::Cell::new(0);
        let mut replies = Vec::new();
        serve(
            &b"proxy\ncheck\nproxy\n"[..],
            &mut replies,
            || {
                checks.set(checks.get() + 1);
                checks.get() < 3
            },
            || Ok("local grant".into()),
        )?;
        assert_eq!(String::from_utf8(replies)?, "{\"Ok\":\"local grant\"}\n{\"Ok\":\"\"}\n");
        Ok(())
    }

    #[tokio::test]
    async fn stalled_lobby_does_not_block_cancellation() {
        let (mut bridge, _pending, guard) = Bridge::channel();
        let reader = bridge.clone();
        let task = async {
            tokio::select! {
                biased;
                _ = reader.proxy() => panic!("stalled proxy returned"),
                _ = bridge.revoked() => {}
            }
        };
        drop(guard);
        tokio::time::timeout(Duration::from_millis(100), task).await.unwrap();
        assert!(bridge.closed());
    }
}
