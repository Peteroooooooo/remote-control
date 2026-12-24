//! Opt-in, one-way replication into a dedicated subtree. Never mirror deletions.
use super::platform::{Dir, default_dir, resolve, validate};
use crate::term::{
    client,
    protocol::{self, DATA, DONE, END, OPEN, Open, READY, What},
};
use anyhow::{Context, Result, ensure};
use iroh::endpoint::{RecvStream, SendStream};
use notify::Watcher;
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

const BLOCK: usize = 256 * 1024;
const LIMIT: usize = 32 * 1024 * 1024;
const MAX_FILES: usize = 10_000;
type Listing = Vec<(String, bool, u64)>;

#[derive(clap::Args)]
pub struct Args {
    device: String,
    #[arg(required = true)]
    folders: Vec<PathBuf>,
    #[arg(long)]
    watch: bool,
    #[arg(long,default_value_t=10000,value_parser=clap::value_parser!(u32).range(1..=10000))]
    max_files: u32,
    #[arg(long,default_value_t=8192,value_parser=clap::value_parser!(u32).range(64..=1048576))]
    kib_per_sec: u32,
    #[arg(long)]
    exclude: Vec<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
enum Request {
    List(String),
    Put {
        path: String,
        len: usize,
        hashes: Vec<[u8; 32]>,
    },
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    let (file, _) = Dir::source(path)?;
    let mut buf = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() <= LIMIT, "file exceeds 32 MiB: {}", path.display());
    Ok(buf)
}
fn digest(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

fn validate_block_count(len: usize, count: usize) -> Result<()> {
    ensure!(len <= LIMIT && count == len.div_ceil(BLOCK), "invalid file length");
    Ok(())
}

async fn read(stream: &mut RecvStream, kind: u8) -> Result<Vec<u8>> {
    let (tag, bytes) = tokio::time::timeout(Duration::from_secs(60), protocol::read_frame(stream))
        .await??
        .context("sync stream ended")?;
    ensure!(tag == kind, "unexpected sync frame");
    Ok(bytes)
}
async fn send(stream: &mut SendStream, kind: u8, data: &[u8]) -> Result<()> {
    ensure!(data.len() <= 1 << 20, "sync frame too large");
    tokio::time::timeout(Duration::from_secs(60), protocol::write_frame(stream, kind, data)).await??;
    Ok(())
}

pub async fn serve(mut tx: SendStream, mut rx: RecvStream, service: bool, key: &Path) -> Result<()> {
    static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _permit = SLOT.try_acquire()?;
    ensure!(crate::rcy::Config::load(key)?.sync_receive, "sync is disabled");
    send(&mut tx, READY, rc_proto::extensions::SYNC_READY).await?;
    let rt = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        crate::term_proc::as_file_user(service, |home| {
            let root = default_dir(home, None, true)?.join("Sync");
            let _root = Dir::open(&root, true)?;
            for _ in 0..=MAX_FILES {
                let (kind, data) = rt.block_on(async {
                    tokio::time::timeout(Duration::from_secs(60), protocol::read_frame(&mut rx))
                        .await??
                        .context("sync interrupted")
                })?;
                if kind == END {
                    return rt.block_on(send(&mut tx, DONE, &[]));
                }
                ensure!(kind == OPEN && data.len() <= 32768, "invalid sync manifest");
                match serde_json::from_slice(&data)? {
                    Request::List(rel) => {
                        let dir = Dir::open(&resolve(&root, &rel)?, false)?;
                        let (mut entries, _) = dir.entries()?;
                        entries.sort();
                        entries.truncate(512);
                        rt.block_on(send(&mut tx, DONE, &serde_json::to_vec(&entries)?))?;
                    }
                    Request::Put { path, len, hashes } => {
                        validate_block_count(len, hashes.len())?;
                        ensure!(path.contains('/'), "folder required");
                        let dest = resolve(&root, &path)?;
                        let mut folder = root.clone();
                        for part in path.rsplit_once('/').unwrap().0.split('/') {
                            folder.push(part);
                            Dir::open(&folder, true)?;
                        }
                        let _parent = Dir::open(dest.parent().context("missing parent")?, true)?;
                        let exists = dest.try_exists()?;
                        let mut data = if exists { read_file(&dest)? } else { Vec::new() };
                        let mut changed = !exists || data.len() != len;
                        data.resize(len, 0);
                        let needed: Vec<u8> = data
                            .chunks(BLOCK)
                            .zip(&hashes)
                            .map(|(b, h)| u8::from(digest(b) != *h))
                            .collect();
                        rt.block_on(send(&mut tx, DATA, &needed))?;
                        for ((block, hash), need) in data.chunks_mut(BLOCK).zip(hashes).zip(needed) {
                            if need == 0 {
                                continue;
                            }
                            let bytes = rt.block_on(read(&mut rx, DATA))?;
                            ensure!(
                                bytes.len() == block.len() && digest(&bytes) == hash,
                                "sync block mismatch"
                            );
                            block.copy_from_slice(&bytes);
                            changed = true;
                        }
                        if changed {
                            crate::store::write_atomic_with(
                                &dest,
                                &data,
                                std::fs::OpenOptions::new().write(true).create_new(true),
                            )?;
                        }
                        rt.block_on(send(&mut tx, DONE, &[]))?;
                    }
                }
            }
            anyhow::bail!("sync operation limit exceeded")
        })
    })
    .await?
}

fn session(device: &str) -> Result<client::Session> {
    let (id, _) = client::find(device)?;
    tokio::runtime::Handle::current().block_on(client::connect(
        id,
        Open::basic(What::FileSync, String::new(), String::new()),
    ))
}
fn scan(args: &Args) -> Result<()> {
    let mut paths = Vec::new();
    let mut names = std::collections::HashSet::new();
    for folder in &args.folders {
        let root = std::path::absolute(folder)?;
        let _dir = Dir::open(&root, false)?;
        let name = root
            .file_name()
            .and_then(|s| s.to_str())
            .context("folder must have a UTF-8 name")?;
        validate(name)?;
        ensure!(names.insert(name.to_lowercase()), "duplicate destination folder");
        let mut filters = ignore::gitignore::GitignoreBuilder::new(&root);
        for pattern in &args.exclude {
            filters.add_line(None, pattern)?;
        }
        let filters = filters.build()?;
        for item in ignore::WalkBuilder::new(&root)
            .require_git(false)
            .follow_links(false)
            .max_depth(Some(64))
            .build()
        {
            let item = item?;
            if !item.file_type().is_some_and(|t| t.is_file()) {
                continue;
            }
            let path = item.path();
            if filters.matched_path_or_any_parents(path, false).is_ignore() {
                continue;
            }
            let rel = path
                .strip_prefix(&root)?
                .to_str()
                .context("non UTF-8 path")?
                .replace('\\', "/");
            ensure!(paths.len() < args.max_files as usize, "scan limit exceeded");
            paths.push((path.to_owned(), format!("{name}/{rel}")));
        }
    }
    let rt = tokio::runtime::Handle::current();
    let mut s = session(&args.device)?;
    for (src, path) in paths {
        let data = read_file(&src)?;
        let hashes = data.chunks(BLOCK).map(digest).collect();
        let manifest = serde_json::to_vec(&Request::Put {
            path,
            len: data.len(),
            hashes,
        })?;
        rt.block_on(send(&mut s.send, OPEN, &manifest))?;
        let need = rt.block_on(read(&mut s.recv, DATA))?;
        ensure!(need.len() == data.len().div_ceil(BLOCK), "invalid block request");
        for (chunk, needed) in data.chunks(BLOCK).zip(need) {
            if needed == 0 {
                continue;
            }
            rt.block_on(send(&mut s.send, DATA, chunk))?;
            std::thread::sleep(Duration::from_secs_f64(
                chunk.len() as f64 / (1024. * args.kib_per_sec as f64),
            ));
        }
        rt.block_on(read(&mut s.recv, DONE))?;
    }
    rt.block_on(send(&mut s.send, END, &[]))?;
    rt.block_on(read(&mut s.recv, DONE))?;
    rt.block_on(client::bye(&s.conn, &s.ep));
    Ok(())
}

pub fn run(args: Args) -> Result<()> {
    let rt = crate::runtime()?;
    let _entered = rt.enter();
    if !args.watch {
        return scan(&args);
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
        Ok(e) if !e.kind.is_access() => {
            let _ = tx.try_send(());
        }
        Err(e) => eprintln!("watch: {e}"),
        _ => {}
    })?;
    for folder in &args.folders {
        watcher.watch(folder, notify::RecursiveMode::Recursive)?;
    }
    loop {
        scan(&args)?;
        rx.recv()?;
        std::thread::sleep(Duration::from_millis(350));
        while rx.try_recv().is_ok() {}
    }
}

fn list(device: &str, path: String) -> Result<Listing> {
    let rt = crate::runtime()?;
    let _entered = rt.enter();
    let mut s = session(device)?;
    rt.block_on(send(&mut s.send, OPEN, &serde_json::to_vec(&Request::List(path))?))?;
    let entries = rt.block_on(read(&mut s.recv, DONE))?;
    rt.block_on(send(&mut s.send, END, &[]))?;
    rt.block_on(read(&mut s.recv, DONE))?;
    rt.block_on(client::bye(&s.conn, &s.ep));
    Ok(serde_json::from_slice(&entries)?)
}

#[derive(Clone, Default)]
struct Panel {
    device: String,
    path: String,
    entries: Listing,
    error: String,
    pending: Option<std::sync::Arc<std::sync::Mutex<Option<Result<Listing, String>>>>>,
}
pub fn panel(ui: &mut egui::Ui) {
    ui.collapsing("Remote sync folders", |ui| {
        let id = ui.id().with("sync");
        let mut p = ui.data_mut(|d| d.get_temp::<Panel>(id)).unwrap_or_default();
        if let Some(job) = p.pending.clone()
            && let Some(result) = job.lock().unwrap().take()
        {
            p.pending = None;
            match result {
                Ok(entries) => p.entries = entries,
                Err(e) => p.error = e,
            }
        }
        ui.add_enabled_ui(p.pending.is_none(), |ui| {
            if ui.text_edit_singleline(&mut p.device).changed() {
                p.entries.clear();
                p.path.clear();
            }
            ui.label(format!("/{}", p.path));
            let mut refresh = ui.button("List").clicked();
            if ui.button("Parent").clicked() {
                p.path = p
                    .path
                    .rsplit_once('/')
                    .map_or(String::new(), |(parent, _)| parent.into());
                refresh = true;
            }
            ui.label(&p.error);
            egui::ScrollArea::vertical().max_height(180.).show(ui, |ui| {
                for (name, dir, size) in &p.entries {
                    if *dir {
                        if ui.button(format!("{name}/")).clicked() {
                            if !p.path.is_empty() {
                                p.path.push('/');
                            }
                            p.path.push_str(name);
                            refresh = true;
                        }
                    } else {
                        ui.label(format!("{name}   {size} B"));
                    }
                }
            });
            if refresh {
                let (device, path, ctx) = (p.device.clone(), p.path.clone(), ui.ctx().clone());
                p.error.clear();
                p.entries.clear();
                let job = std::sync::Arc::new(std::sync::Mutex::new(None));
                p.pending = Some(job.clone());
                std::thread::spawn(move || {
                    *job.lock().unwrap() = Some(list(&device, path).map_err(|e| format!("{e:#}")));
                    ctx.request_repaint();
                });
            }
        });
        ui.data_mut(|d| d.insert_temp(id, p));
    });
}

#[cfg(all(test, win_mac_desktop))]
mod tests {
    use super::*;

    #[test]
    fn sync_requests_round_trip_list_and_put_manifests() {
        for request in [
            Request::List("项目".into()),
            Request::Put {
                path: "项目/data.bin".into(),
                len: BLOCK + 1,
                hashes: vec![digest(&vec![0; BLOCK]), digest(&[1])],
            },
        ] {
            let bytes = serde_json::to_vec(&request).unwrap();
            assert_eq!(serde_json::from_slice::<Request>(&bytes).unwrap(), request);
        }
    }

    #[test]
    fn digest_is_stable_and_distinguishes_changed_blocks() {
        assert_eq!(digest(b"abc"), digest(&[97, 98, 99]));
        assert_eq!(
            crate::term::encode_hex_32(&digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_ne!(digest(b"abc"), digest(b"abd"));
    }

    #[test]
    fn sync_requires_one_hash_per_block_including_a_partial_tail() {
        for (len, count) in [(0, 0), (1, 1), (BLOCK, 1), (BLOCK + 1, 2), (LIMIT, 128)] {
            assert!(validate_block_count(len, count).is_ok(), "{len}");
            assert!(validate_block_count(len, count + 1).is_err(), "{len}");
            if count > 0 {
                assert!(validate_block_count(len, count - 1).is_err(), "{len}");
            }
        }
        assert!(validate_block_count(LIMIT + 1, 129).is_err());
    }
}
