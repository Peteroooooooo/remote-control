//! Only explicit, individually approved UTF-8 transfers. Never mirror changes,
//! paste, or open the user's selection in the background.
use std::{
    fs::File,
    io::{Read, Write},
    os::fd::{AsRawFd, OwnedFd},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use ashpd::desktop::{
    Session, clipboard::{Clipboard, SetSelectionOptions}, remote_desktop::RemoteDesktop,
};
use futures_util::StreamExt;
use tokio::{io::{Interest, unix::AsyncFd}, sync::mpsc::Receiver, time::timeout};

use super::ReadSelection;

const TEXT: &[&str] = &["text/plain;charset=utf-8", "text/plain"];
const LIMIT: usize = 64 * 1024;
const WAIT: Duration = Duration::from_secs(3);

fn pipe(fd: OwnedFd, interest: Interest) -> Result<AsyncFd<File>> {
    // Keep both directions cancellable on lock, even if the other app stalls.
    let raw = fd.as_raw_fd();
    let flags = unsafe { libc::fcntl(raw, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: File owns this stable descriptor until AsyncFd is dropped.
    Ok(unsafe { AsyncFd::register_with_interest(File::from(fd), interest) }?)
}

async fn write(fd: OwnedFd, mut text: &[u8]) -> Result<()> {
    let file = pipe(fd, Interest::WRITABLE)?;
    while !text.is_empty() {
        let mut ready = file.writable().await?;
        if let Ok(result) = ready.try_io(|inner| inner.get_ref().write(text)) {
            let n = result?;
            ensure!(n > 0, "clipboard consumer closed");
            text = &text[n..];
        }
    }
    Ok(())
}

async fn read(fd: OwnedFd) -> Result<String> {
    let file = pipe(fd, Interest::READABLE)?;
    let mut text = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut ready = file.readable().await?;
        if let Ok(result) = ready.try_io(|inner| inner.get_ref().read(&mut buf)) {
            let n = result?;
            if n == 0 { break; }
            ensure!(text.len() + n <= LIMIT && !buf[..n].contains(&0), "invalid or oversized clipboard text");
            text.extend_from_slice(&buf[..n]);
        }
    }
    ensure!(!text.is_empty(), "no clipboard text");
    // Never include an invalid selection in an error returned to a peer.
    String::from_utf8(text).map_err(|_| anyhow::anyhow!("clipboard is not UTF-8"))
}

pub(super) async fn run(
    session: &Session<RemoteDesktop>, api: &Clipboard,
    mut rx: Receiver<String>, mut requests: Receiver<ReadSelection>, stopped: &AtomicBool,
) -> Result<()> {
    let transfers = api.receive_selection_transfer::<RemoteDesktop>().await?;
    let changes = api.receive_selection_owner_changed::<RemoteDesktop>().await?;
    tokio::pin!(transfers, changes);
    // Session serialization is the D-Bus object path. Never answer another session.
    let path = serde_json::to_value(session)?;
    let mut selection = String::new();
    let mut mime = Some(TEXT[0]);
    loop {
        tokio::select! {
            change = changes.next() => {
                let Some((owner, info)) = change else { bail!("clipboard portal disconnected") };
                if serde_json::to_value(owner)? != path { continue; }
                if info.session_is_owner() != Some(true) {
                    selection.clear();
                    // Metadata only. SelectionRead is restricted to the explicit request below.
                    mime = TEXT.iter().copied().find(|t| info.mime_types().iter().any(|m| m == t));
                }
            }
            Some(reply) = requests.recv() => {
                if reply.is_closed() || stopped.load(Ordering::Acquire) { continue; }
                let answer = timeout(WAIT, async {
                    ensure!(selection.is_empty(), "selection is already shared");
                    let kind = mime.ok_or_else(|| anyhow::anyhow!("no plain text in this selection"))?;
                    let fd = api.selection_read(session, kind).await?;
                    read(fd.into()).await
                }).await.unwrap_or_else(|_| Err(anyhow::anyhow!("clipboard read timed out")));
                if !stopped.load(Ordering::Acquire) { let _ = reply.send(answer); }
            }
            Some(text) = rx.recv() => {
                if stopped.load(Ordering::Acquire) { break; }
                ensure!(!text.is_empty() && text.len() <= LIMIT && !text.contains('\0'), "invalid clipboard text");
                api.set_selection(session, SetSelectionOptions::default().set_mime_types(TEXT)).await?;
                selection = text;
            }
            item = transfers.next() => {
                let Some((owner, mime, serial)) = item else { bail!("clipboard portal disconnected") };
                if serde_json::to_value(owner)? != path { continue; }
                let accepted = TEXT.contains(&mime.as_str()) && !selection.is_empty() && !stopped.load(Ordering::Acquire);
                let ok = if accepted {
                    let fd = api.selection_write(session, serial).await?;
                    matches!(timeout(WAIT, write(fd.into(), selection.as_bytes())).await, Ok(Ok(())))
                } else { false };
                api.selection_write_done(session, serial, ok).await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn transfer_keeps_utf8_atomic_and_bounded() -> Result<()> {
        let (rx, tx) = std::io::pipe()?;
        let text = "中🖱".repeat(2000);
        let (got, ()) = tokio::try_join!(read(rx.into()), write(tx.into(), text.as_bytes()))?;
        assert_eq!(got, text);
        for invalid in [vec![0xff], vec![0], vec![b'x'; LIMIT + 1]] {
            let (rx, tx) = std::io::pipe()?;
            let (got, _) = tokio::join!(read(rx.into()), write(tx.into(), &invalid));
            assert!(got.is_err());
        }
        Ok(())
    }
}
