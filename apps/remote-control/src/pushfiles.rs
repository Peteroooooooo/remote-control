//! Dropped files, sent from the viewer to the host without a copy and paste.
//!
//! A drop on the session window sends one bidirectional stream:
//! `u8 STREAM_PUSH`, then the drop point in the host's virtual-screen pixels
//! (`i32 x, i32 y`, both `i32::MIN` when unknown), the list in `clipfiles`'s format
//! (`u32 count`, each entry `dir u8, size u64, mtime u64, rel u32+UTF-8`),
//! then the bytes of every file in list order. The host saves them in the
//! folder under that point (`pushtarget`: the desktop, an Explorer window's
//! folder, or a desktop folder icon), keeping existing files (a second
//! `a.txt` becomes `a (1).txt`), and answers `u8 0, u32 length, folder`, or
//! `u8 1, u32 length, message`.
//!
//! Paths come from the list and are checked like the clipboard's (`..`, `\`,
//! `:` and empty parts are refused), so a stream can only add files below
//! that folder.

use std::{
    ffi::OsStr,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use crate::{
    clipfiles::{self, Entry, MAX_ENTRIES},
    log,
    proto::STREAM_PUSH,
};

/// One read or write at a time, like the clipboard's file streams.
const CHUNK: usize = 256 * 1024;
/// A refused stream's message fits the control stream's budget many times.
const MAX_ERROR: usize = 4096;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub files: usize,
    pub dirs: usize,
    pub bytes: u64,
}

impl Stats {
    pub fn describe(&self) -> String {
        format!(
            "{} files, {} folders ({:.1} MB)",
            self.files,
            self.dirs,
            self.bytes as f64 / 1e6
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    pub stats: Stats,
    /// The folder on the other side the files were saved in.
    pub path: String,
}

/// Sends `roots` (files or folders, everything inside) to the other side,
/// which saves them in the folder under `target` (host virtual-screen pixels;
/// `None` is its desktop). Blocking file reads run off the reactor.
/// `progress` is called with (files done, files in all).
pub async fn send(
    conn: &Connection,
    roots: Vec<PathBuf>,
    target: Option<(i32, i32)>,
    progress: impl Fn(usize, usize) + Send + Sync,
) -> Result<Sent> {
    if roots.is_empty() {
        bail!("{}", crate::i18n::tr("没有拖入文件", "No files were dropped"));
    }
    let (entries, paths) = tokio::task::spawn_blocking(move || clipfiles::scan(&roots)).await??;
    if entries.is_empty() {
        bail!("{}", crate::i18n::tr("没有可发送的文件", "There is nothing to send"));
    }
    let stats = Stats {
        dirs: entries.iter().filter(|e| e.dir).count(),
        files: entries.iter().filter(|e| !e.dir).count(),
        bytes: entries.iter().filter(|e| !e.dir).map(|e| e.size).sum(),
    };
    let total = stats.files;

    let (mut send, mut recv) = conn.open_bi().await?;
    // Below input and the clipboard's small copies: a large drop must not hold
    // up the session.
    let _ = send.set_priority(-2);
    send.write_all(&[STREAM_PUSH]).await?;
    let (x, y) = target.unwrap_or((i32::MIN, i32::MIN));
    send.write_all(&x.to_be_bytes()).await?;
    send.write_all(&y.to_be_bytes()).await?;
    // The list and the bytes share the stream: the receiver walks the list in
    // order and knows each file's size from it.
    send.write_all(&clipfiles::encode_list(&entries)).await?;

    let mut done = 0usize;
    for (index, entry) in entries.iter().enumerate() {
        if entry.dir {
            continue;
        }
        let path = paths[index].clone();
        let size = entry.size;
        let mut file = tokio::task::spawn_blocking(move || std::fs::File::open(&path))
            .await?
            .with_context(|| paths[index].display().to_string())?;
        let mut left = size;
        while left > 0 {
            let want = CHUNK.min(left as usize);
            let (f, chunk) = tokio::task::spawn_blocking(move || {
                let mut buf = vec![0u8; want];
                let n = file.read(&mut buf);
                (
                    file,
                    n.map(|n| {
                        buf.truncate(n);
                        buf
                    }),
                )
            })
            .await?;
            file = f;
            let chunk = chunk?;
            if chunk.is_empty() {
                bail!(
                    "{}{}",
                    crate::i18n::tr("文件在发送过程中变短了：", "A file got shorter while being sent: "),
                    entry.rel
                );
            }
            send.write_all(&chunk).await?;
            left -= chunk.len() as u64;
        }
        done += 1;
        progress(done, total);
    }
    send.finish()?;

    let path = read_reply(&mut recv).await?;
    Ok(Sent { stats, path })
}

/// The reply: `u8 0, u32 length, folder`, or `u8 1, u32 length, message`.
/// A build from before the folder was part of the reply ends after the
/// status byte; that still means the files were saved, so the folder is
/// reported as empty rather than as a failure.
async fn read_reply(recv: &mut RecvStream) -> Result<String> {
    let mut status = [0u8; 1];
    recv.read_exact(&mut status).await.context(crate::i18n::tr(
        "对方没有回应（可能不支持拖拽传输）",
        "The other side did not answer (it may not support dropped files)",
    ))?;
    if status[0] != 0 {
        bail!("{}", read_text(recv).await?);
    }
    let mut len = [0u8; 4];
    if recv.read_exact(&mut len).await.is_err() {
        return Ok(String::new());
    }
    let len = (u32::from_be_bytes(len) as usize).min(MAX_ERROR);
    let mut path = vec![0u8; len];
    recv.read_exact(&mut path).await?;
    Ok(String::from_utf8_lossy(&path).into_owned())
}

async fn read_text(recv: &mut RecvStream) -> Result<String> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = (u32::from_be_bytes(len) as usize).min(MAX_ERROR);
    let mut msg = vec![0u8; len];
    recv.read_exact(&mut msg).await?;
    Ok(String::from_utf8_lossy(&msg).into_owned())
}

/// Saves one pushed stream into the folder under its drop point.
pub async fn receive(send: SendStream, mut recv: RecvStream, service: bool) -> Result<()> {
    let mut point = [0u8; 8];
    recv.read_exact(&mut point).await?;
    let x = i32::from_be_bytes(point[0..4].try_into().expect("4 bytes"));
    let y = i32::from_be_bytes(point[4..8].try_into().expect("4 bytes"));
    let target = ((x, y) != (i32::MIN, i32::MIN)).then_some((x, y));
    let root = tokio::task::spawn_blocking(move || crate::pushtarget::resolve(target, service)).await?;
    receive_into(send, recv, root).await
}

/// Saves one pushed stream below `root`.
async fn receive_into(mut send: SendStream, mut recv: RecvStream, root: PathBuf) -> Result<()> {
    match save_all(&mut recv, &root).await {
        Ok(stats) => {
            log!("file push: received {} into {}", stats.describe(), root.display());
            let path = root.to_string_lossy();
            send.write_all(&[0]).await?;
            send.write_all(&(path.len() as u32).to_be_bytes()).await?;
            send.write_all(path.as_bytes()).await?;
            send.finish()?;
            // The viewer waits for this byte: do not let the stream (or a
            // closing connection) overtake it.
            let _ = send.stopped().await;
            Ok(())
        }
        Err(e) => {
            let msg = format!("{}: {e:#}", root.display());
            log!("file push: receive failed: {msg}");
            let msg = &msg.as_bytes()[..msg.len().min(MAX_ERROR)];
            let mut reply = vec![1u8];
            reply.extend_from_slice(&(msg.len() as u32).to_be_bytes());
            reply.extend_from_slice(msg);
            let _ = send.write_all(&reply).await;
            let _ = send.finish();
            let _ = send.stopped().await;
            Err(e)
        }
    }
}

async fn save_all(recv: &mut RecvStream, root: &Path) -> Result<Stats> {
    let entries = read_list(recv).await?;
    let dirs: Vec<String> = entries.iter().filter(|e| e.dir).map(|e| e.rel.clone()).collect();
    let root_owned = root.to_path_buf();
    tokio::task::spawn_blocking(move || create_dirs(&root_owned, &dirs)).await??;

    let mut stats = Stats::default();
    let mut seq = 0u32;
    for entry in entries.iter().filter(|e| !e.dir) {
        let root = root.to_path_buf();
        let rel = entry.rel.clone();
        let dest = tokio::task::spawn_blocking(move || prepare_dest(&root, &rel)).await??;
        receive_file(recv, &dest, entry.size, seq).await?;
        stats.files += 1;
        stats.bytes += entry.size;
        seq += 1;
    }
    Ok(stats)
}

/// The list sent by a viewer: `u32 count`, then each entry (see the module
/// comment). Checked like the clipboard's list, one entry at a time so a
/// hostile count never asks for a large allocation.
async fn read_list(recv: &mut RecvStream) -> Result<Vec<Entry>> {
    let mut n = [0u8; 4];
    recv.read_exact(&mut n).await?;
    let n = u32::from_be_bytes(n) as usize;
    if n == 0 || n > MAX_ENTRIES {
        bail!("{}", crate::i18n::tr("文件列表无效", "The file list is not valid"));
    }
    let mut out = Vec::with_capacity(n.min(1024));
    for _ in 0..n {
        let mut head = [0u8; 21];
        recv.read_exact(&mut head).await?;
        let dir = head[0] != 0;
        let size = u64::from_be_bytes(head[1..9].try_into().expect("8 bytes"));
        let mtime = u64::from_be_bytes(head[9..17].try_into().expect("8 bytes"));
        let len = u32::from_be_bytes(head[17..21].try_into().expect("4 bytes")) as usize;
        if len == 0 || len > 4 * clipfiles::MAX_NAME {
            bail!("{}", crate::i18n::tr("文件列表无效", "The file list is not valid"));
        }
        let mut rel = vec![0u8; len];
        recv.read_exact(&mut rel).await?;
        let rel = String::from_utf8(rel).context("file name")?;
        if !clipfiles::name_ok(&rel) {
            bail!("{} {rel:?}", crate::i18n::tr("文件列表里的路径无效：", "Bad path in the file list: "));
        }
        out.push(Entry { rel, dir, size, mtime });
    }
    Ok(out)
}

fn create_dirs(root: &Path, dirs: &[String]) -> Result<()> {
    for rel in dirs {
        let mut p = root.to_path_buf();
        for part in rel.split('/') {
            p.push(part);
        }
        std::fs::create_dir_all(&p).with_context(|| p.display().to_string())?;
    }
    Ok(())
}

/// The file's own folder, made, and a name that is not taken yet.
fn prepare_dest(root: &Path, rel: &str) -> Result<PathBuf> {
    if !clipfiles::name_ok(rel) {
        bail!("{} {rel:?}", crate::i18n::tr("文件路径无效：", "Bad file path: "));
    }
    let mut dest = root.to_path_buf();
    for part in rel.split('/') {
        dest.push(part);
    }
    let Some(parent) = dest.parent() else {
        bail!("{}", crate::i18n::tr("文件路径无效", "The file path is not valid"));
    };
    std::fs::create_dir_all(parent).with_context(|| parent.display().to_string())?;
    let Some(name) = dest.file_name() else {
        bail!("{}", crate::i18n::tr("文件路径无效", "The file path is not valid"));
    };
    Ok(unique_dest(parent, name))
}

/// `dir\name`, or the first free `name (1)\ext`, `name (2)\ext`, ...
fn unique_dest(dir: &Path, name: &OsStr) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let path = Path::new(name);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|s| s.to_string_lossy().into_owned());
    for i in 1..=999u32 {
        let candidate = match &ext {
            Some(ext) => format!("{stem} ({i}).{ext}"),
            None => format!("{stem} ({i})"),
        };
        let candidate = dir.join(candidate);
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{}-{}", std::process::id(), path.to_string_lossy()))
}

/// Reads one file's `size` bytes into `dest` through a hidden part file, so
/// a broken transfer never leaves a half file under the real name.
async fn receive_file(recv: &mut RecvStream, dest: &Path, size: u64, seq: u32) -> Result<()> {
    let Some(parent) = dest.parent() else { bail!("no folder for {}", dest.display()) };
    let Some(name) = dest.file_name() else { bail!("no name for {}", dest.display()) };
    let part = parent.join(format!(
        ".{}.{}.{seq}.rcpart",
        name.to_string_lossy(),
        std::process::id()
    ));
    let part_for_open = part.clone();
    let mut file = tokio::task::spawn_blocking(move || {
        std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(&part_for_open)
    })
    .await??;

    let mut left = size;
    while left > 0 {
        let want = CHUNK.min(left as usize);
        let Some(chunk) = recv.read_chunk(want).await? else {
            drop(file);
            cleanup(&part).await;
            bail!(
                "{}",
                crate::i18n::tr("文件在接收过程中中断了", "A file ended before all its bytes arrived")
            );
        };
        if chunk.is_empty() {
            drop(file);
            cleanup(&part).await;
            bail!("{}", crate::i18n::tr("文件在接收过程中中断了", "A file ended before all its bytes arrived"));
        }
        left -= chunk.len() as u64;
        let (f, r) = tokio::task::spawn_blocking(move || {
            let r = file.write_all(&chunk);
            (file, r)
        })
        .await?;
        file = f;
        if let Err(e) = r {
            drop(file);
            cleanup(&part).await;
            return Err(e.into());
        }
    }
    let part_finish = part.clone();
    let dest_owned = dest.to_path_buf();
    let renamed = tokio::task::spawn_blocking(move || -> Result<()> {
        file.sync_all()?;
        drop(file);
        std::fs::rename(&part_finish, &dest_owned).with_context(|| dest_owned.display().to_string())?;
        Ok(())
    })
    .await?;
    if let Err(e) = renamed {
        cleanup(&part).await;
        return Err(e);
    }
    Ok(())
}

async fn cleanup(part: &Path) {
    let part = part.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(part)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rc-pushfiles-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_second_file_of_the_same_name_gets_a_number() {
        let dir = temp("names");
        assert_eq!(unique_dest(&dir, OsStr::new("a.txt")), dir.join("a.txt"));
        std::fs::write(dir.join("a.txt"), b"1").unwrap();
        assert_eq!(unique_dest(&dir, OsStr::new("a.txt")), dir.join("a (1).txt"));
        std::fs::write(dir.join("a (1).txt"), b"2").unwrap();
        assert_eq!(unique_dest(&dir, OsStr::new("a.txt")), dir.join("a (2).txt"));
        std::fs::write(dir.join("noext"), b"3").unwrap();
        assert_eq!(unique_dest(&dir, OsStr::new("noext")), dir.join("noext (1)"));
        std::fs::write(dir.join(".hidden"), b"4").unwrap();
        assert_eq!(unique_dest(&dir, OsStr::new(".hidden")), dir.join(".hidden (1)"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_destination_stays_below_the_save_folder() {
        let dir = temp("dest");
        let dest = prepare_dest(&dir, "top/sub/a.txt").unwrap();
        assert_eq!(dest, dir.join("top").join("sub").join("a.txt"));
        assert!(dir.join("top").join("sub").is_dir());
        assert!(prepare_dest(&dir, "../outside").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_drop_reaches_the_save_folder() {
        use iroh::{Endpoint, endpoint::presets};
        use std::time::Duration;

        let dest = temp("e2e-dest");
        let src = temp("e2e-src");
        std::fs::create_dir_all(src.join("dir")).unwrap();
        std::fs::write(src.join("dir/a.txt"), b"hello").unwrap();
        std::fs::write(src.join("b.bin"), [1u8, 2, 3]).unwrap();

        let endpoint = || {
            Endpoint::builder(presets::Minimal)
                .alpns(vec![b"rc/push-test".to_vec()])
                .relay_mode(iroh::RelayMode::Disabled)
        };
        let server = endpoint().bind().await.unwrap();
        let client = endpoint().bind().await.unwrap();

        let server2 = server.clone();
        let dest2 = dest.clone();
        let task = tokio::spawn(async move {
            let conn = server2.accept().await.unwrap().await.unwrap();
            for _ in 0..2 {
                let (send, mut recv) = conn.accept_bi().await.unwrap();
                let mut kind = [0u8; 1];
                recv.read_exact(&mut kind).await.unwrap();
                assert_eq!(kind[0], STREAM_PUSH);
                let mut point = [0u8; 8];
                recv.read_exact(&mut point).await.unwrap();
                receive_into(send, recv, dest2.clone()).await.unwrap();
            }
        });

        let conn = tokio::time::timeout(Duration::from_secs(20), client.connect(server.addr(), b"rc/push-test"))
            .await
            .expect("connect timed out")
            .unwrap();
        let roots = vec![src.join("dir"), src.join("b.bin")];
        let sent = send(&conn, roots.clone(), Some((100, 200)), |_, _| {}).await.unwrap();
        assert_eq!(sent.stats.files, 2);
        assert_eq!(sent.stats.bytes, 8);
        assert_eq!(sent.path, dest.to_string_lossy());
        // The same drop again keeps the first files and numbers the new ones.
        send(&conn, roots, Some((100, 200)), |_, _| {}).await.unwrap();
        task.await.unwrap();

        assert_eq!(std::fs::read(dest.join("dir/a.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(dest.join("b.bin")).unwrap(), [1, 2, 3]);
        assert_eq!(std::fs::read(dest.join("dir/a (1).txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(dest.join("b (1).bin")).unwrap(), [1, 2, 3]);
        let _ = client.close().await;
        let _ = server.close().await;
        std::fs::remove_dir_all(&dest).unwrap();
        std::fs::remove_dir_all(&src).unwrap();
    }
}
