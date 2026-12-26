//! Clipboard over the connection, the same on host and viewer. A local change
//! is announced on the control stream (`ClipOffer`, small) and its data goes
//! on a unidirectional stream of its own, below the control stream's
//! priority, so a large image does not hold up input.
//! Data stream: u8 kind (`proto::STREAM_CLIPBOARD`), u32 seq, u32 seen,
//! u8 format, u32 length, then the data.
//!
//! The newest copy wins (see `ClipOrder`): a transfer is dropped when a newer
//! offer came from the other side, or when the user copied something here
//! after it was offered. Each copy carries the newest seq the sender had
//! heard of from the other side (`seen`), so two copies made at the same
//! moment on both sides are told apart from one made after the other; the
//! host's copy wins such a tie, so both sides end up the same.
//!
//! Copied files go as their list (`clipfiles`); the side that pastes asks for
//! each file on a bidirectional stream, answered from that side's last few
//! copies only.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, Weak},
    time::Instant,
};

use anyhow::{Result, bail};
use iroh::endpoint::{Connection, RecvStream};
use rc_proto::clipboard::{ClipOrder, decode_stream_header, encode_stream_header};
use tokio::{sync::mpsc, task::AbortHandle};

use crate::{
    clipboard::{Clipboard, Content, FORMAT_FILES, FORMAT_TEXT, MAX_TRANSFER, Remote},
    clipfiles::{self, Source},
    log,
    proto::{Msg, STREAM_FILE},
};

/// Copies of files here whose files the other side may still read (a paste
/// in progress can outlast a newer copy).
const SERVED: usize = 8;

/// Windows keeps one OLE apartment for the viewer window, across connections.
#[derive(Clone)]
pub struct SessionClipboard {
    service: bool,
    #[cfg(windows)]
    sta: Arc<Clipboard>,
}

impl SessionClipboard {
    pub fn new(service: bool) -> Result<Self> {
        Ok(Self {
            service,
            #[cfg(windows)]
            sta: Arc::new(Clipboard::start(service)?),
        })
    }

    pub fn disconnect(&self) {
        #[cfg(windows)]
        if let Err(e) = self.sta.bind(None) {
            log!("clipboard: disconnect failed: {e:#}");
        }
    }
}

/// Ordered bind/disconnect commands keep a late STA start out of the media path.
#[derive(Clone)]
pub(crate) struct ViewerClipboard(std::sync::mpsc::Sender<Option<(Connection, mpsc::UnboundedSender<Msg>, Arc<PendingClip>)>>);

#[derive(Default)]
pub(crate) struct PendingClip {
    state: Mutex<(Option<Arc<ClipSync>>, PendingOffers)>,
    ready: tokio::sync::watch::Sender<bool>,
}

// Capability and copy announcements can arrive in either order before binding.
#[derive(Default)]
struct PendingOffers {
    rich: u8,
    latest: u32,
}

impl PendingOffers {
    fn record(&mut self, seq: u32, format: u8) {
        if seq == 0 { self.rich = format; }
        self.latest = self.latest.max(seq);
    }

    fn replay(self, mut offer: impl FnMut(u32, u8)) {
        if self.rich != 0 { offer(0, self.rich); }
        if self.latest != 0 { offer(self.latest, 0); }
    }
}

impl PendingClip {
    pub(crate) fn offer(&self, seq: u32, format: u8) {
        let mut state = self.state.lock().unwrap();
        if let Some(sync) = &state.0 { sync.on_offer(seq, format); } else { state.1.record(seq, format); }
    }

    fn complete(&self, sync: Option<Arc<ClipSync>>) {
        let mut state = self.state.lock().unwrap();
        let offers = std::mem::take(&mut state.1);
        if let Some(sync) = &sync { offers.replay(|seq, format| sync.on_offer(seq, format)); }
        state.0 = sync;
        self.ready.send_replace(true);
    }

    pub(crate) async fn binding(&self) -> Option<Weak<ClipSync>> {
        self.ready.subscribe().wait_for(|ready| *ready).await.ok()?;
        self.state.lock().unwrap().0.as_ref().map(Arc::downgrade)
    }
}

impl ViewerClipboard {
    pub(crate) fn start(rt: tokio::runtime::Handle, key: std::path::PathBuf) -> Result<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<Option<(Connection, mpsc::UnboundedSender<Msg>, Arc<PendingClip>)>>();
        std::thread::Builder::new().name("viewer-clipboard".into()).spawn(crate::session_log::worker(move || {
            let _runtime = rt.enter();
            let sta = match SessionClipboard::new(false) {
                Ok(c) => Some(c),
                Err(e) => { log!("clipboard sharing off: {e:#}"); None }
            };
            while let Ok(command) = rx.recv() {
                match command {
                    Some((conn, tx, pending)) => {
                        let binding = sta.as_ref().filter(|_| conn.close_reason().is_none()).and_then(|sta|
                            ClipSync::attach(&conn, tx, false, sta, &key).map_err(|e| log!("clipboard sharing off: {e:#}")).ok());
                        pending.complete(binding);
                    }
                    None => { if let Some(sta) = &sta { sta.disconnect(); } }
                }
            }
            if let Some(sta) = &sta { sta.disconnect(); }
        }))?;
        Ok(Self(tx))
    }

    pub(crate) fn bind(&self, conn: &Connection, tx: mpsc::UnboundedSender<Msg>, pending: Arc<PendingClip>) {
        if self.0.send(Some((conn.clone(), tx, pending.clone()))).is_err() { pending.complete(None); }
    }
    pub(crate) fn disconnect(&self) { let _ = self.0.send(None); }
}

pub struct ClipSync {
    limit: usize,
    file_worker: Mutex<AbortOnDrop>,
    #[cfg(win_mac_desktop)]
    rich: std::sync::atomic::AtomicU8,
    #[cfg(not(windows))]
    clip: Clipboard,
    #[cfg(windows)]
    clip: Arc<Clipboard>,
    #[cfg(windows)]
    binding: mpsc::UnboundedSender<Content>,
    #[cfg(target_os = "linux")]
    decode: Arc<tokio::sync::Semaphore>,
    order: Mutex<ClipOrder>,
    /// Files copied here, by copy seq: where each entry of the list sent is.
    served: Mutex<VecDeque<(u32, Vec<Option<clipfiles::ServedFile>>)>>,
    /// Files are read as the console user (a host running as the service).
    service: bool,
}

impl ClipSync {
    /// Starts watching the local clipboard and serving pasted files without
    /// claiming `conn.accept_uni()`. Pair with [`crate::uni_demux::accept_uni_loop`]
    /// so audio uni-streams still run even if the clipboard fails to start.
    pub fn start_clip(
        conn: &Connection,
        ctrl: mpsc::UnboundedSender<Msg>,
        host: bool,
        service: bool,
        key: &std::path::Path,
    ) -> Result<Arc<ClipSync>> {
        Self::attach(conn, ctrl, host, &SessionClipboard::new(service)?, key)
    }

    pub fn attach(
        conn: &Connection,
        ctrl: mpsc::UnboundedSender<Msg>,
        host: bool,
        session: &SessionClipboard,
        key: &std::path::Path,
    ) -> Result<Arc<ClipSync>> {
        let service = session.service;
        let limit = (crate::rcy::Config::load(key)?.clipboard_mib << 20).min(MAX_TRANSFER);
        #[cfg(target_os = "linux")]
        let (changed_tx, changed_rx) = tokio::sync::watch::channel(Mutex::new(None));
        #[cfg(not(target_os = "linux"))]
        let (changed_tx, changed_rx) = mpsc::unbounded_channel();
        #[cfg(windows)]
        session.sta.bind(Some(changed_tx.clone()))?;
        let sync = Arc::new(ClipSync {
            file_worker: Mutex::new(AbortOnDrop(None)),
            #[cfg(win_mac_desktop)]
            rich: 0.into(),
            limit,
            #[cfg(windows)]
            clip: session.sta.clone(),
            #[cfg(windows)]
            binding: changed_tx,
            #[cfg(not(windows))]
            clip: Clipboard::start(changed_tx, service)?,
            #[cfg(target_os = "linux")]
            decode: Arc::new(tokio::sync::Semaphore::new(1)),
            order: Mutex::new(ClipOrder::new(host)),
            served: Mutex::default(),
            service,
        });
        // Sequence zero is never a local copy. Legacy peers apply max(seq, 0).
        #[cfg(win_mac_desktop)]
        let _ = ctrl.send(Msg::ClipOffer { seq: 0, seen: 0, format: crate::rcy::HTML, bytes: 0 });
        tokio::spawn(crate::session_log::task(send_loop(conn.clone(), ctrl, changed_rx, Arc::downgrade(&sync))));
        let worker = tokio::spawn(crate::session_log::task(serve_loop(conn.clone(), Arc::downgrade(&sync))));
        sync.file_worker.lock().unwrap().0 = Some(worker.abort_handle());
        Ok(sync)
    }

    fn served_file(&self, seq: u32, index: u32) -> Option<clipfiles::ServedFile> {
        let s = self.served.lock().unwrap();
        let (_, files) = s.iter().find(|(q, _)| *q == seq)?;
        files.get(index as usize)?.clone()
    }

    pub fn on_offer(&self, seq: u32, _format: u8) {
        if seq == 0 {
            // Format 4 is the 1.4 RTF-only announcement. Format 5 includes
            // both RTF and HTML. Real copies never advertise capabilities.
            #[cfg(win_mac_desktop)]
            if matches!(_format, crate::rcy::RTF | crate::rcy::HTML) {
                self.rich.store(_format, std::sync::atomic::Ordering::Release);
            }
            return;
        }
        self.order.lock().unwrap().heard(seq);
    }
}

struct AbortOnDrop(Option<AbortHandle>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            h.abort();
        }
    }
}

#[cfg(target_os = "linux")]
type Changes = tokio::sync::watch::Receiver<Mutex<Option<Content>>>;
#[cfg(not(target_os = "linux"))]
type Changes = mpsc::UnboundedReceiver<Content>;

#[cfg(target_os = "linux")]
async fn next_change(changed: &mut Changes) -> Option<Content> {
    changed.changed().await.ok()?;
    changed.borrow_and_update().lock().unwrap().take()
}

#[cfg(win_mac_desktop)]
fn peer_content(content: Content, rich: u8, limit: usize) -> Content {
    match content {
        Content::Html(t, h) if rich != crate::rcy::HTML
            || t.len() + h.len() + 4 > limit.min(crate::clipboard::MAX_TEXT) => Content::Text(t),
        Content::Rich(t, r) if !matches!(rich, crate::rcy::RTF | crate::rcy::HTML)
            || t.len() + r.len() + 4 > limit => Content::Text(t),
        other => other,
    }
}

async fn send_loop(
    conn: Connection,
    ctrl: mpsc::UnboundedSender<Msg>,
    mut changed: Changes,
    sync: Weak<ClipSync>,
) {
    let mut current = AbortOnDrop(None);
    loop {
        #[cfg(target_os = "linux")]
        let next = next_change(&mut changed);
        #[cfg(not(target_os = "linux"))]
        let next = changed.recv();
        let content = tokio::select! {
            _ = conn.closed() => break,
            c = next => match c {
                Some(c) => c,
                None => break,
            },
        };
        #[cfg(win_mac_desktop)]
        let content = {
            let Some(sync) = sync.upgrade() else { break };
            peer_content(content, sync.rich.load(std::sync::atomic::Ordering::Acquire), sync.limit)
        };
        let mut what = content.describe();
        let (seq, seen, service, limit) = {
            let Some(s) = sync.upgrade() else { break };
            let (seq, seen) = s.order.lock().unwrap().local_copy();
            (seq, seen, s.service, s.limit)
        };
        let t0 = Instant::now();
        let encoded = match content {
            Content::Text(text) => Ok(Ok((FORMAT_TEXT, text.into_bytes(), None))),
            Content::Files(roots) => {
                let listed = tokio::task::spawn_blocking(crate::session_log::worker(move || {
                    crate::term_proc::as_user(service, || clipfiles::scan_for_copy(&roots, limit))?
                })).await;
                match listed {
                    Ok(Ok((entries, paths))) => {
                        what = clipfiles::describe(&entries);
                        Ok(Ok((FORMAT_FILES, clipfiles::encode_list(&entries), Some(paths))))
                    }
                    Ok(Err(e)) => Ok(Err(e)),
                    Err(e) => Err(e),
                }
            }
            #[cfg(windows)]
            content => tokio::task::spawn_blocking(crate::session_log::worker(move || content.into_encoded().map(|(f, d)| (f, d, None)))).await,
            #[cfg(not(windows))]
            content => tokio::task::spawn_blocking(crate::session_log::worker(move || content.encode().map(|(f, d)| (f, d, None)))).await,
        };
        let encoded = match encoded {
            Ok(Ok(e)) if e.1.len() > limit => {
                log!("clipboard: {what} not sent: {} MB is over the {} MB limit", e.1.len() >> 20, limit >> 20);
                None
            }
            Ok(Ok(e)) => Some(e),
            Ok(Err(e)) => {
                log!("clipboard: {what} not sent: {e:#}");
                None
            }
            Err(_) => None,
        };
        let (format, data) = {
            let Some(s) = sync.upgrade() else { break };
            let Some((format, data, paths)) = encoded else {
                s.order.lock().unwrap().unsent();
                continue;
            };
            if let Some(paths) = paths {
                let mut served = s.served.lock().unwrap();
                served.push_back((seq, paths));
                if served.len() > SERVED {
                    served.pop_front();
                }
            }
            (format, data)
        };
        if ctrl.send(Msg::ClipOffer { seq, seen, format, bytes: data.len() as u32 }).is_err() {
            break;
        }
        // A newer copy replaces one still being sent.
        if let Some(h) = current.0.take() {
            h.abort();
        }
        let conn = conn.clone();
        let encode_ms = t0.elapsed().as_millis();
        current.0 = Some(
            tokio::spawn(crate::session_log::task(async move {
                let t1 = Instant::now();
                match send_one(&conn, seq, seen, format, &data).await {
                    Ok(()) => log!(
                        "clipboard: sent {what} as {} KB (encode {encode_ms} ms, send {} ms)",
                        data.len().div_ceil(1024),
                        t1.elapsed().as_millis()
                    ),
                    Err(e) => log!("clipboard: sending {what} failed: {e:#}"),
                }
            }))
            .abort_handle(),
        );
    }
}

async fn send_one(conn: &Connection, seq: u32, seen: u32, format: u8, data: &[u8]) -> Result<()> {
    let mut s = conn.open_uni().await?;
    s.set_priority(-1)?;
    let head = encode_stream_header(seq, seen, format, data.len() as u32);
    s.write_all(&head).await?;
    s.write_all(data).await?;
    s.finish()?;
    s.stopped().await?;
    Ok(())
}

/// Handles an incoming `STREAM_CLIPBOARD` unidirectional stream.
pub(crate) async fn handle_incoming_stream(
    mut recv: RecvStream,
    clip: Option<Weak<ClipSync>>,
    conn: Connection,
) {
    let Some(sync) = clip.as_ref().and_then(Weak::upgrade) else {
        let _ = recv.stop(0u32.into());
        return;
    };
    if let Err(e) = receive_clipboard(recv, &sync, &conn).await {
        log!("clipboard: receive failed: {e:#}");
    }
}

/// The other side pasting files copied here asks for them one by one.
async fn serve_loop(conn: Connection, sync: Weak<ClipSync>) {
    // A desktop takeover may pause KVM without closing its connection.
    // Keep deferred file reads inside this binding's cancellation scope.
    let mut transfers = tokio::task::JoinSet::new();
    loop {
        let (send, mut recv) = tokio::select! {
            _ = conn.closed() => break,
            r = conn.accept_bi() => match r {
                Ok(s) => s,
                Err(_) => break,
            },
        };
        while transfers.try_join_next().is_some() {}
        let sync = sync.clone();
        transfers.spawn(crate::session_log::task(async move {
            let mut kind = [0u8; 1];
            if recv.read_exact(&mut kind).await.is_err() || kind[0] != STREAM_FILE {
                let _ = recv.stop(0u32.into());
                return;
            }
            let Some(service) = sync.upgrade().map(|s| s.service) else {
                let _ = recv.stop(0u32.into());
                return;
            };
            let t0 = Instant::now();
            let lookup = |seq, index| sync.upgrade()?.served_file(seq, index);
            match clipfiles::serve(send, recv, lookup, service).await {
                Ok(n) => log!("clipboard: sent a pasted file ({} KB in {} ms)", n.div_ceil(1024), t0.elapsed().as_millis()),
                Err(e) => log!("clipboard: sending a pasted file failed: {e:#}"),
            }
        }));
    }
}

async fn receive_clipboard(mut r: RecvStream, sync: &ClipSync, conn: &Connection) -> Result<()> {
    let mut head = [0u8; 13];
    r.read_exact(&mut head).await?;
    let (seq, seen, format, len) = decode_stream_header(&head);
    #[cfg(win_mac_desktop)]
    if format == crate::rcy::HTML && len > crate::clipboard::MAX_TEXT {
        let _ = r.stop(0u32.into());
        bail!(crate::i18n::tr("HTML 超过剪贴板大小上限", "HTML exceeds the clipboard size limit"));
    }
    if len > sync.limit {
        let _ = r.stop(0u32.into());
        bail!("{len} bytes is over the limit");
    }
    sync.order.lock().unwrap().heard(seq);
    #[cfg(target_os = "linux")]
    if format == FORMAT_FILES {
        let _ = r.stop(0u32.into());
        bail!("file selections are not supported by the Linux viewer clipboard");
    }
    let superseded = || !sync.order.lock().unwrap().wanted(seq);
    let t0 = Instant::now();
    let mut data = Vec::with_capacity(len);
    while data.len() < len {
        if superseded() {
            let _ = r.stop(0u32.into());
            log!("clipboard: dropped transfer {seq}, a newer copy exists");
            return Ok(());
        }
        match r.read_chunk(len - data.len()).await? {
            Some(c) => data.extend_from_slice(&c),
            None => bail!("transfer {seq} ended after {} of {len} bytes", data.len()),
        }
    }
    let recv_ms = t0.elapsed().as_millis();
    #[cfg(target_os = "linux")]
    let _decode_slot;
    let content = if format == FORMAT_FILES {
        #[cfg(target_os = "macos")]
        let entries = {
            let (entries, bytes) = clipfiles::decode_list_strict(&data)?;
            anyhow::ensure!(bytes <= crate::clipboard::MAX_STAGING_BYTES, "clipboard file copy exceeds 1 GiB");
            Arc::new(entries)
        };
        #[cfg(not(target_os = "macos"))]
        let entries = Arc::new(clipfiles::decode_list(&data)?);
        clipfiles::check_budget(&entries, sync.limit)?;
        let src = Arc::new(Source { conn: conn.clone(), rt: tokio::runtime::Handle::current(), seq });
        Content::Remote(Remote { src, entries })
    } else if format == FORMAT_TEXT {
        #[cfg(windows)]
        { Content::decode_owned(format, data)? }
        #[cfg(not(windows))]
        {
            if data.len() > crate::clipboard::MAX_TEXT {
                anyhow::bail!("text of {} bytes is too long", data.len());
            }
            let text = String::from_utf8(data)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
            Content::Text(text)
        }
    } else {
        #[cfg(windows)]
        { tokio::task::spawn_blocking(crate::session_log::worker(move || Content::decode_owned(format, data))).await?? }
        #[cfg(target_os = "linux")]
        {
            let permit = sync.decode.clone().acquire_owned().await?;
            if superseded() { return Ok(()); }
            let (result, slot) = tokio::task::spawn_blocking(crate::session_log::worker(move || {
                (Content::decode(format, &data), permit)
            })).await?;
            _decode_slot = slot;
            result?
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        { tokio::task::spawn_blocking(crate::session_log::worker(move || Content::decode(format, &data))).await?? }
    };
    // Keep the Linux latest-value slot and accepted sequence in the same order.
    let mut order = sync.order.lock().unwrap();
    if !order.apply(seq, seen) {
        log!("clipboard: dropped {}, a newer copy exists", content.describe());
        return Ok(());
    }
    #[cfg(not(target_os = "linux"))]
    drop(order);
    log!("clipboard: received {} ({} KB in {recv_ms} ms)", content.describe(), len.div_ceil(1024));
    #[cfg(windows)]
    sync.clip.set(&sync.binding, content)?;
    #[cfg(not(windows))]
    sync.clip.set(content);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::ClipOrder as Order;

    #[test]
    fn early_rtf_offer_survives_a_pending_copy_in_either_order() {
        for seqs in [[0, 1, 2], [1, 2, 0], [2, 0, 0]] {
            let pending = super::PendingClip::default();
            for seq in seqs { pending.offer(seq, if seq == 0 { 4 } else { 1 }); }
            let mut replayed = Vec::new();
            pending.state.into_inner().unwrap().1.replay(|seq, format| replayed.push((seq, format)));
            assert_eq!(replayed, [(0, 4), (2, 0)]);
        }
    }

    #[cfg(win_mac_desktop)]
    #[test]
    fn html_needs_explicit_peer_capability_and_respects_budget() {
        use super::{Content, peer_content};
        let html = Content::Html("t".into(), "<b>t</b>".into());
        for (peer, limit) in [(0, 64), (4, 64), (5, 8)] {
            assert_eq!(peer_content(html.clone(), peer, limit), Content::Text("t".into()));
        }
        assert_eq!(peer_content(html.clone(), 5, 64), html);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_pending_encode_keeps_only_the_latest_copy() {
        use super::{Content, Mutex, next_change};
        let (tx, mut rx) = tokio::sync::watch::channel(Mutex::new(None));
        for n in 0..3 {
            tx.send(Mutex::new(Some(Content::Image(crate::clipboard::Image {
                width: 1, height: 1, rgba: vec![n; 4],
            })))).unwrap();
        }
        let Some(Content::Image(image)) = next_change(&mut rx).await else { panic!("missing image") };
        assert_eq!(image.rgba, vec![2; 4]);
        drop(tx);
        assert!(next_change(&mut rx).await.is_none());
    }

    #[test]
    fn a_copy_made_after_the_other_arrived_wins() {
        let (mut h, mut v) = (Order::new(true), Order::new(false));
        let (s, seen) = v.local_copy();
        assert!(h.apply(s, seen));
        // The host copies after that: the viewer takes it.
        let (s, seen) = h.local_copy();
        assert_eq!(seen, 1);
        v.heard(s);
        assert!(v.apply(s, seen));
        // And the viewer may copy again on top.
        let (s, seen) = v.local_copy();
        assert!(h.apply(s, seen));
    }

    #[test]
    fn a_local_copy_while_a_transfer_is_on_its_way_wins() {
        let (mut h, mut v) = (Order::new(true), Order::new(false));
        let (s, seen) = h.local_copy();
        v.heard(s);
        // The user copies on the viewer before the host's image has arrived.
        let (vs, vseen) = v.local_copy();
        assert_eq!(vseen, 1);
        assert!(!v.wanted(s));
        assert!(!v.apply(s, seen));
        // The host takes the viewer's copy: it was made knowing the host's.
        assert!(h.apply(vs, vseen));
    }

    #[test]
    fn copies_at_the_same_moment_end_the_same_on_both_sides() {
        let (mut h, mut v) = (Order::new(true), Order::new(false));
        let (hs, hseen) = h.local_copy();
        let (vs, vseen) = v.local_copy();
        // Neither knew of the other: the host keeps its own, the viewer takes it.
        assert!(!h.apply(vs, vseen));
        assert!(v.apply(hs, hseen));
    }

    #[test]
    fn a_copy_that_was_not_sent_does_not_block_the_other_side() {
        let (mut h, mut v) = (Order::new(true), Order::new(false));
        // The host's copy was too large to send: the viewer never hears of it.
        h.local_copy();
        h.unsent();
        let (s, seen) = v.local_copy();
        assert!(h.apply(s, seen));
    }

    #[test]
    fn only_the_newest_remote_copy_is_applied() {
        let mut v = Order::new(false);
        v.heard(1);
        v.heard(2);
        assert!(!v.wanted(1));
        assert!(!v.apply(1, 0));
        assert!(v.apply(2, 0));
        assert!(!v.apply(2, 0));
    }
}
