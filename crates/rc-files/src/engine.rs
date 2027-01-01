use crate::{
    metrics::{Direction, Meter, Phase, TransferJobSnapshot},
    paths::{SourceEntry, batch_title, join_validated, part_path, unique_target_path},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use iroh::endpoint::{Connection, ConnectionError, RecvStream, SendStream};
use rc_proto::{i18n::tr, proto::*};
use rc_proto::files::{
    CHUNK_SIZE, DONE_OFFSET, Entry, MAX_ENTRIES, MAX_MSG, WireMsg, decode_msg, encode_msg,
    validate_relative_path, validate_text,
};
use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

const BACKOFF_SECS: &[u64] = &[1, 2, 4, 8, 15, 15];
const ACK_INTERVAL: Duration = Duration::from_millis(250);
use rc_net::net::FILE_PATH_ERR as PATH_ERR;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(35);
const PEER_REASON_TIMEOUT: Duration = Duration::from_millis(500);
const CANCEL_STREAM_CODE: u32 = u32::from_be_bytes(*b"RCCN");

/// In-memory publication receipts for interrupted receives.
#[derive(Clone, Default)]
pub struct RecvTracker {
    inner: Arc<Mutex<TrackerState>>,
}

type BatchKey = (String, PathBuf, [u8; 16]); // peer, destination, batch ID

#[derive(Default)]
struct TrackerState {
    order: VecDeque<BatchKey>,
    done: HashMap<BatchKey, HashMap<usize, (Entry, PathBuf)>>,
}

impl RecvTracker {
    fn saved_path(&self, key: &BatchKey, idx: usize, entry: &Entry) -> Option<PathBuf> {
        let st = self.inner.lock().unwrap();
        let (published, path) = st.done.get(key)?.get(&idx)?;
        (published == entry).then(|| path.clone())
    }

    fn mark_done(&self, key: &BatchKey, idx: usize, entry: &Entry, path: &Path) {
        let mut st = self.inner.lock().unwrap();
        if !st.done.contains_key(key) {
            if st.order.len() >= 64
                && let Some(old) = st.order.pop_front()
            {
                st.done.remove(&old);
            }
            st.order.push_back(key.clone());
        }
        st.done.entry(key.clone()).or_default().insert(idx, (entry.clone(), path.to_owned()));
    }

    fn clear_batch(&self, key: &BatchKey) {
        let mut st = self.inner.lock().unwrap();
        st.done.remove(key);
        st.order.retain(|k| k != key);
    }
}

pub enum RecvOutcome {
    Files(TransferJobSnapshot),
    Text(String),
}

async fn write_msg(send: &mut SendStream, msg: &WireMsg) -> Result<()> {
    let buf = encode_msg(msg)?;
    send.write_all(&buf).await?;
    Ok(())
}

async fn read_msg(recv: &mut RecvStream) -> Result<WireMsg> {
    let mut len_buf = [0u8; 4];
    recv.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    ensure!(len <= MAX_MSG, "file control message too large");
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body).await?;
    decode_msg(&body)
}

fn is_cancel_reset(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<iroh::endpoint::ReadExactError>(),
            Some(iroh::endpoint::ReadExactError::ReadError(iroh::endpoint::ReadError::Reset(code)))
                if *code == CANCEL_STREAM_CODE.into()
        ) || matches!(
            cause.downcast_ref::<iroh::endpoint::ReadError>(),
            Some(iroh::endpoint::ReadError::Reset(code))
                if *code == CANCEL_STREAM_CODE.into()
        )
    })
}

async fn read_msg_or_cancel(recv: &mut RecvStream) -> Result<WireMsg> {
    match read_msg(recv).await {
        Err(e) if is_cancel_reset(&e) => Err(ReceiveCancelled.into()),
        other => other,
    }
}

pub async fn send_text(conn: &Connection, text: &str) -> Result<()> {
    validate_text(text)?;
    let (mut send, mut recv) = conn.open_bi().await?;
    write_msg(&mut send, &WireMsg::TextPush { text: text.to_owned() }).await?;
    let _ = send.finish();
    match read_msg(&mut recv).await? {
        WireMsg::BatchDone => Ok(()),
        WireMsg::Error { message } => bail!("{message}"),
        other => bail!("unexpected text reply: {other:?}"),
    }
}

/// Sends a batch of files/folders with automatic disconnect-resume (`Reconnecting`).
/// Losing the allowed path ends this connection; only a previously accepted batch may redial.
pub async fn send_batch<D, DFut, F>(
    mut dial: D,
    peer_id: String,
    job_id: String,
    batch_id: [u8; 16],
    sources: Vec<SourceEntry>,
    cancel: CancellationToken,
    mut on_snap: F,
) -> Result<TransferJobSnapshot>
where
    D: FnMut() -> DFut,
    DFut: Future<Output = std::result::Result<Connection, DialError>>,
    F: FnMut(TransferJobSnapshot) + Send,
{
    let entries: Vec<Entry> = sources.iter().map(|s| s.entry.clone()).collect();
    let files_total = entries.iter().filter(|e| !e.is_dir).count() as u32;
    let bytes_total: u64 = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
    let title = batch_title(&entries);

    let mut snap = TransferJobSnapshot {
        job_id,
        peer_id,
        direction: Direction::Send,
        phase: Phase::Preparing,
        title,
        files_done: 0,
        files_total,
        bytes_done: 0,
        bytes_total,
        speed_bps: 0.0,
        eta_secs: None,
        primary_saved_path: None,
        saved_file_paths: None,
        saved_dir: None,
        error_message: None,
        can_retry: false,
        can_cancel: true,
        updated_at_ms: TransferJobSnapshot::now_ms(),
    };
    on_snap(snap.clone());

    let mut meter = Meter::default();
    let mut retry = RetryState::default();

    loop {
        let dialled = tokio::select! {
            biased;
            _ = cancel.cancelled() => return finish_snap(&mut snap, Phase::Cancelled, None, &mut on_snap),
            result = dial() => result,
        };
        let result = match dialled {
            Ok(conn) => send_once(&conn, batch_id, &sources, &entries, &cancel, &mut retry, &mut meter, &mut snap, &mut on_snap).await,
            Err(DialError::Fatal(msg)) => Err(SendErr::Fatal(msg)),
            Err(DialError::Transient(msg)) => Err(SendErr::Network(msg)),
        };
        match result {
            Ok(()) => {
                snap.bytes_done = bytes_total;
                snap.files_done = files_total;
                snap.speed_bps = 0.0;
                snap.eta_secs = Some(0);
                return finish_snap(&mut snap, Phase::Completed, None, &mut on_snap);
            }
            Err(SendErr::Cancelled) => {
                return finish_snap(&mut snap, Phase::Cancelled, None, &mut on_snap);
            }
            Err(SendErr::Fatal(msg)) => {
                return finish_snap(&mut snap, Phase::Failed, Some(msg), &mut on_snap);
            }
            Err(SendErr::Network(msg)) => {
                if !retry.accepted || retry.attempt >= BACKOFF_SECS.len() {
                    return finish_snap(&mut snap, Phase::Failed, Some(msg), &mut on_snap);
                }
                snap.error_message = Some(msg);
                if !wait_reconnect(&mut snap, &mut meter, retry.attempt, &cancel, &mut on_snap).await {
                    return finish_snap(&mut snap, Phase::Cancelled, None, &mut on_snap);
                }
                retry.attempt += 1;
            }
        }
    }
}

/// Whether a failed dial can be retried after the receiver has accepted the batch.
#[derive(Debug, Clone)]
pub enum DialError {
    Fatal(String),
    Transient(String),
}

impl std::fmt::Display for DialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Fatal(msg) | Self::Transient(msg) => f.write_str(msg) }
    }
}

impl std::error::Error for DialError {}

/// Apply the admission grace before either endpoint opens the identity stream.
async fn wait_admission(conn: &Connection) -> Result<()> {
    if let Err(error) = rc_net::net::wait_file_path_allowed(conn, rc_net::net::FILE_PATH_UPGRADE_GRACE).await {
        if let Some(reason) = conn.close_reason() { return Err(reason.into()); }
        conn.close(CLOSE_NO_DIRECT.into(), PATH_ERR.as_bytes());
        return Err(error);
    }
    Ok(())
}

pub async fn admit_outbound(conn: &Connection, proof: &str) -> Result<(), DialError> {
    wait_admission(conn).await.map_err(|e| classify_dial_error(&e))?;
    rc_net::net::send_file_identity(conn, proof).await.map_err(|e|
        classify_dial_error(&conn.close_reason().map_or(e, Into::into)))
}

pub async fn admit_inbound(conn: &Connection) -> Result<String> {
    wait_admission(conn).await?;
    rc_net::net::read_file_identity(conn).await
}

fn close_code_message(code: u64) -> String {
    match u32::try_from(code).ok() {
        Some(CLOSE_NOT_MET) => tr("对方尚未识别此设备", "Remote peer does not recognize this device"),
        Some(CLOSE_BUSY) => tr("对方正忙或正在等待确认", "Remote peer is busy or awaiting confirmation"),
        Some(CLOSE_SHUTDOWN) => tr("对方正在关机或重启", "Remote PC is restarting or shutting down"),
        Some(CLOSE_STOPPED) => tr("对方的远控程序已关闭", "Remote peer closed the app"),
        Some(CLOSE_DENIED) => tr("对方拒绝了", "Connection was denied"),
        Some(CLOSE_NO_ANSWER) => tr("对方没有确认", "No response on remote PC"),
        Some(CLOSE_LOCKED) => tr("对方锁屏了", "Remote PC is locked"),
        Some(CLOSE_RDP) => tr(
            "对方正被 Windows 远程桌面 (RDP) 占用",
            "Remote PC is in a Windows Remote Desktop (RDP) session",
        ),
        Some(CLOSE_NO_DIRECT) => PATH_ERR,
        Some(CLOSE_DISCONNECTED) => tr("对方已断开连接", "Disconnected by remote PC"),
        Some(CLOSE_HANDOFF) => tr("对方正在切换后台服务", "Remote PC is switching to background service"),
        Some(CLOSE_DISPLAY_UNAVAILABLE) => tr("目标显示器不可用", "Target display unavailable"),
        Some(CLOSE_CAPTURE_FAILED) => tr("对方无法采集画面", "Remote capture failed"),
        Some(CLOSE_TAKEN_OVER) => tr("会话已由另一台设备接管", "Session taken over by another device"),
        Some(CLOSE_USER_EXIT) => tr("对方已退出会话", "Remote peer left the session"),
        Some(CLOSE_PRIVACY_REBIND) => tr("对方正在切换隐私显示器", "Remote peer is switching privacy displays"),
        Some(CLOSE_LAYOUT_BUSY) => tr("对方正在切换显示布局", "Remote peer is switching display layouts"),
        Some(CLOSE_REPLACED) => tr("连接已被新会话替换", "Connection replaced by a new session"),
        _ => return format!("{} ({code})", tr("对方已关闭文件连接", "Remote peer closed the file connection")),
    }.into()
}

fn app_code(error: &ConnectionError) -> Option<u64> {
    match error {
        ConnectionError::ApplicationClosed(close) => Some(close.error_code.into_inner()),
        _ => None,
    }
}

fn classify_close(code: u64) -> DialError {
    let message = close_code_message(code);
    match u32::try_from(code).ok() {
        Some(CLOSE_HANDOFF | CLOSE_NO_DIRECT) => DialError::Transient(message),
        _ => DialError::Fatal(message),
    }
}

pub fn classify_dial_error(error: &anyhow::Error) -> DialError {
    use iroh::endpoint::{ConnectError, ConnectingError};
    use std::io::ErrorKind::*;

    if let Some(typed) = error.downcast_ref::<DialError>() { return typed.clone(); }
    let connection = error.chain().find_map(|e| e.downcast_ref::<ConnectionError>());
    if let Some(code) = connection.and_then(app_code) { return classify_close(code); }
    let message = format!("{error:#}");
    let connect = error.chain().find_map(|e| e.downcast_ref::<ConnectError>());
    if matches!(connect, Some(ConnectError::Connecting { source: ConnectingError::HandshakeFailure { .. }, .. })) {
        return DialError::Fatal(message);
    }
    if error.root_cause().to_string() == PATH_ERR { return DialError::Transient(PATH_ERR.into()); }
    if matches!(connection, Some(ConnectionError::LocallyClosed | ConnectionError::Reset |
            ConnectionError::TimedOut | ConnectionError::TransportError(_)))
        || connect.is_some()
        || error.chain().any(|e| e.is::<tokio::time::error::Elapsed>() ||
            e.downcast_ref::<std::io::Error>().is_some_and(|e| matches!(e.kind(), TimedOut |
                ConnectionRefused | ConnectionReset | ConnectionAborted | NetworkUnreachable | HostUnreachable)))
    {
        DialError::Transient(message)
    } else {
        DialError::Fatal(message)
    }
}

pub fn format_text_error(error: &anyhow::Error) -> String {
    match error.chain().filter_map(|e| e.downcast_ref::<ConnectionError>()).find_map(app_code) {
        Some(code) if code == u64::from(CLOSE_DENIED) =>
            tr("对方未接受文字", "The recipient did not accept the text.").into(),
        Some(code) => close_code_message(code),
        None => format!("{error:#}"),
    }
}

#[derive(Default)]
struct RetryState {
    accepted: bool,
    attempt: usize,
    high_bytes: u64,
    high_files: u32,
}

impl RetryState {
    fn confirm(&mut self, bytes: u64, files: u32) {
        if bytes > self.high_bytes || files > self.high_files {
            self.high_bytes = self.high_bytes.max(bytes);
            self.high_files = self.high_files.max(files);
            self.attempt = 0;
        }
    }
}

#[derive(Debug)]
enum SendErr {
    Cancelled,
    Fatal(String),
    Network(String),
}

fn classify_conn_error(conn: &Connection, err: anyhow::Error) -> SendErr {
    let code = err.chain().filter_map(|e| e.downcast_ref::<ConnectionError>()).find_map(app_code)
        .or_else(|| conn.close_reason().as_ref().and_then(app_code));
    if let Some(code) = code {
        if code == u64::from(CLOSE_USER_EXIT) { return SendErr::Cancelled; }
        return match classify_close(code) {
            DialError::Fatal(msg) => SendErr::Fatal(msg),
            DialError::Transient(msg) => SendErr::Network(msg),
        };
    }
    use iroh::endpoint::{ClosedStream, ReadExactError, WriteError};
    if err.chain().any(|e| e.is::<ConnectionError>() || e.is::<ReadExactError>() || e.is::<WriteError>() || e.is::<ClosedStream>()) {
        SendErr::Network(format!("文件连接已中断：{err:#}"))
    } else {
        SendErr::Fatal(format!("无效的文件传输消息：{err:#}"))
    }
}

async fn send_once<F>(
    conn: &Connection,
    batch_id: [u8; 16],
    sources: &[SourceEntry],
    entries: &[Entry],
    cancel: &CancellationToken,
    retry: &mut RetryState,
    meter: &mut Meter,
    snap: &mut TransferJobSnapshot,
    on_snap: &mut F,
) -> std::result::Result<(), SendErr>
where
    F: FnMut(TransferJobSnapshot),
{
    let network = |e| classify_conn_error(conn, e);
    if let Some(e) = conn.close_reason() { return Err(network(e.into())); }
    let deadline = tokio::time::Instant::now() + HANDSHAKE_TIMEOUT;
    let (mut send, mut recv) = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(SendErr::Cancelled),
        result = tokio::time::timeout_at(deadline, conn.open_bi()) => {
            result
                .map_err(|_| SendErr::Network("等待文件传输确认超时".into()))?
                .map_err(|e| network(e.into()))?
        }
    };
    let header = encode_msg(&WireMsg::BatchHeader { batch_id, entries: entries.to_vec() })
        .map_err(|e| SendErr::Fatal(e.to_string()))?;
    let offsets = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            let _ = send.reset(CANCEL_STREAM_CODE.into());
            return Err(SendErr::Cancelled);
        }
        result = tokio::time::timeout_at(deadline, async {
            if let Err(e) = send.write_all(&header).await {
                let err = network(e.into());
                if matches!(err, SendErr::Network(_))
                    && let Ok(Ok(msg)) = tokio::time::timeout(PEER_REASON_TIMEOUT, read_msg(&mut recv)).await
                {
                    match msg {
                        WireMsg::BatchCancel => return Err(SendErr::Cancelled),
                        WireMsg::Error { message } => return Err(SendErr::Fatal(message)),
                        _ => {}
                    }
                }
                return Err(err);
            }
            match read_msg(&mut recv).await.map_err(network)? {
                WireMsg::ResumeReply { offsets } if offsets.len() == entries.len()
                    && offsets.iter().zip(entries).all(|(&off, e)| off == DONE_OFFSET || off <= e.size) => Ok(offsets),
                WireMsg::BatchCancel => Err(SendErr::Cancelled),
                WireMsg::Error { message } => Err(SendErr::Fatal(message)),
                _ => Err(SendErr::Fatal("无效的文件续传应答".into())),
            }
        }) => result.map_err(|_| SendErr::Network("等待文件传输确认超时".into()))??,
    };

    retry.accepted = true;
    snap.error_message = None;
    snap.phase = Phase::Transferring;
    let mut base_done = 0;
    let mut files_done = 0;
    for (entry, &off) in entries.iter().zip(&offsets).filter(|(e, _)| !e.is_dir) {
        if off == DONE_OFFSET {
            base_done += entry.size;
            files_done += 1;
        } else {
            base_done += off;
        }
    }
    retry.confirm(base_done, files_done);
    apply_ack(meter, snap, base_done, files_done, on_snap);

    // Poll the peer's response concurrently with disk reads and flow-controlled writes.
    // No detached reader, queue, or partially-read control frame on cancellation.
    let replies = async {
        loop {
            match read_msg(&mut recv).await.map_err(network)? {
                WireMsg::ProgressAck { bytes_done, files_done } => {
                    if bytes_done > snap.bytes_total || files_done > snap.files_total {
                        return Err(SendErr::Fatal("无效的文件传输进度".into()));
                    }
                    retry.confirm(bytes_done, files_done);
                    apply_ack(meter, snap, bytes_done, files_done, on_snap);
                }
                WireMsg::BatchDone => return Ok(()),
                WireMsg::BatchCancel => return Err(SendErr::Cancelled),
                WireMsg::Error { message } => return Err(SendErr::Fatal(message)),
                _ => return Err(SendErr::Fatal("无效的文件传输应答".into())),
            }
        }
    };
    tokio::pin!(replies);
    let upload = async {
        let mut buf = vec![0u8; CHUNK_SIZE];
        for (idx, (src, &off)) in sources.iter().zip(&offsets).enumerate() {
            if src.entry.is_dir || off == DONE_OFFSET { continue; }
            let path = src.local_path.as_ref()
                .ok_or_else(|| SendErr::Fatal(format!("missing path for entry {idx}")))?;
            let mut file = tokio::fs::File::open(path).await
                .map_err(|e| SendErr::Fatal(format!("open {}: {e}", path.display())))?;
            if off > 0 {
                file.seek(std::io::SeekFrom::Start(off)).await.map_err(|e| SendErr::Fatal(e.to_string()))?;
            }
            let mut remaining = src.entry.size - off;
            while remaining > 0 {
                let want = remaining.min(buf.len() as u64) as usize;
                let n = file.read(&mut buf[..want]).await
                    .map_err(|e| SendErr::Fatal(format!("read {}: {e}", path.display())))?;
                if n == 0 { return Err(SendErr::Fatal(format!("source file shrank: {}", src.entry.relative))); }
                send.write_all(&buf[..n]).await.map_err(|e| network(e.into()))?;
                remaining -= n as u64;
            }
        }
        write_msg(&mut send, &WireMsg::BatchDone).await.map_err(network)?;
        send.finish().map_err(|e| network(e.into()))?;
        Ok(())
    };
    let exchange = async {
        let written = tokio::select! {
            biased;
            reply = &mut replies => return reply.and(Err(SendErr::Fatal("文件尚未发完就收到了完成应答".into()))),
            result = upload => result,
        };
        match written {
            Ok(()) => (&mut replies).await,
            Err(err @ SendErr::Network(_)) => {
                // A receiver may reset the data stream just after sending its disk error.
                match tokio::time::timeout(PEER_REASON_TIMEOUT, &mut replies).await {
                    Ok(Err(peer @ (SendErr::Fatal(_) | SendErr::Cancelled))) => Err(peer),
                    _ => Err(err),
                }
            }
            Err(err) => Err(err),
        }
    };
    tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            let _ = send.reset(CANCEL_STREAM_CODE.into());
            let _ = tokio::time::timeout(PEER_REASON_TIMEOUT, &mut replies).await;
            Err(SendErr::Cancelled)
        }
        result = exchange => result,
    }
}

fn apply_ack<F>(
    meter: &mut Meter,
    snap: &mut TransferJobSnapshot,
    bytes_done: u64,
    files_done: u32,
    on_snap: &mut F,
) where
    F: FnMut(TransferJobSnapshot),
{
    let (speed_bps, eta_secs) = meter.update(Instant::now(), bytes_done, snap.bytes_total);
    snap.bytes_done = bytes_done;
    snap.files_done = files_done;
    snap.speed_bps = speed_bps;
    snap.eta_secs = eta_secs;
    snap.updated_at_ms = TransferJobSnapshot::now_ms();
    on_snap(snap.clone());
}

async fn wait_reconnect<F>(
    snap: &mut TransferJobSnapshot,
    meter: &mut Meter,
    attempt: usize,
    cancel: &CancellationToken,
    on_snap: &mut F,
) -> bool
where
    F: FnMut(TransferJobSnapshot),
{
    meter.reset();
    snap.phase = Phase::Reconnecting;
    snap.speed_bps = 0.0;
    snap.eta_secs = None;
    snap.updated_at_ms = TransferJobSnapshot::now_ms();
    on_snap(snap.clone());
    tokio::select! {
        biased;
        _ = cancel.cancelled() => false,
        _ = tokio::time::sleep(Duration::from_secs(BACKOFF_SECS[attempt])) => true,
    }
}

fn finish_snap<F>(
    snap: &mut TransferJobSnapshot,
    phase: Phase,
    error: Option<String>,
    on_snap: &mut F,
) -> Result<TransferJobSnapshot>
where
    F: FnMut(TransferJobSnapshot),
{
    snap.phase = phase;
    snap.can_cancel = false;
    snap.can_retry = snap.direction == Direction::Send && matches!(phase, Phase::Failed | Phase::Cancelled);
    snap.error_message = error.clone();
    snap.updated_at_ms = TransferJobSnapshot::now_ms();
    on_snap(snap.clone());
    match phase {
        Phase::Completed | Phase::Cancelled => Ok(snap.clone()),
        _ => Err(anyhow!("{}", error.unwrap_or_else(|| "transfer failed".into()))),
    }
}

/// Receives a single incoming file batch or text push on an accepted connection.
pub async fn recv_batch<F, T>(
    conn: &Connection,
    peer_id: String,
    job_id: String,
    dest_root: &Path,
    tracker: &RecvTracker,
    cancel: CancellationToken,
    mut on_snap: F,
    on_text: T,
) -> Result<RecvOutcome>
where
    F: FnMut(TransferJobSnapshot),
    T: FnOnce(&str) -> Result<()>,
{
    let deadline = tokio::time::Instant::now() + HANDSHAKE_TIMEOUT;
    let (mut send, mut recv) = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(ReceiveCancelled.into()),
        result = tokio::time::timeout_at(deadline, conn.accept_bi()) => result.context("等待文件传输请求超时")??,
    };
    let result = recv_on_stream(conn, &mut send, &mut recv, deadline, peer_id, job_id,
        dest_root, tracker, &cancel, &mut on_snap, on_text).await;
    if let Err(err) = &result {
        let _ = recv.stop(0u32.into()); // Stop incoming file bytes before draining the error reply.
        let msg = if err.is::<ReceiveCancelled>() { WireMsg::BatchCancel }
            else { WireMsg::Error { message: format!("{err:#}") } };
        terminal_reply(&mut send, &msg).await;
    }
    result
}

#[derive(Debug)]
struct ReceiveCancelled;
impl std::fmt::Display for ReceiveCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("文件接收已取消") }
}
impl std::error::Error for ReceiveCancelled {}

async fn terminal_reply(send: &mut SendStream, msg: &WireMsg) {
    let _ = tokio::time::timeout(Duration::from_millis(300), async {
        write_msg(send, msg).await?;
        send.finish()?;
        send.stopped().await?;
        Ok::<_, anyhow::Error>(())
    }).await;
}

async fn recv_io<T>(
    cancel: &CancellationToken,
    io: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(ReceiveCancelled.into()),
        res = io => res,
    }
}

async fn recv_on_stream<F, T>(
    conn: &Connection, send: &mut SendStream, recv: &mut RecvStream,
    deadline: tokio::time::Instant, peer_id: String, job_id: String,
    dest_root: &Path, tracker: &RecvTracker, cancel: &CancellationToken,
    on_snap: &mut F, on_text: T,
) -> Result<RecvOutcome>
where
    F: FnMut(TransferJobSnapshot),
    T: FnOnce(&str) -> Result<()>,
{
    let check = || -> Result<()> {
        if cancel.is_cancelled() { return Err(ReceiveCancelled.into()); }
        if let Some(e) = conn.close_reason() { return Err(e.into()); }
        Ok(())
    };
    check()?;
    let first = tokio::time::timeout_at(deadline, recv_io(cancel, read_msg(recv)))
        .await.context("等待文件传输请求超时")??;
    let (batch_id, entries) = match first {
        WireMsg::TextPush { text } => {
            validate_text(&text)?;
            check()?;
            on_text(&text)?;
            tokio::time::timeout_at(deadline, recv_io(cancel, write_msg(send, &WireMsg::BatchDone)))
                .await.context("发送文本接收确认超时")??;
            let _ = send.finish();
            let _ = tokio::time::timeout(Duration::from_secs(2), send.stopped()).await;
            return Ok(RecvOutcome::Text(text));
        }
        WireMsg::BatchHeader { batch_id, entries } => (batch_id, entries),
        other => bail!("unexpected initial message: {other:?}"),
    };

    ensure!(!entries.is_empty() && entries.len() <= MAX_ENTRIES, "invalid entry count");
    for e in &entries {
        validate_relative_path(&e.relative)?;
    }

    check()?;
    tokio::fs::create_dir_all(dest_root)
        .await
        .context("无法创建接收目录")?;

    let mut primary_saved_path: Option<PathBuf> = None;
    for e in &entries {
        if e.is_dir {
            let dir_path = join_validated(dest_root, &e.relative)?;
            check()?;
            tokio::fs::create_dir_all(&dir_path).await.context("无法创建子目录")?;
            if primary_saved_path.is_none() {
                primary_saved_path = Some(dir_path);
            }
        }
    }

    let key = (peer_id.clone(), dest_root.to_owned(), batch_id);
    let mut saved_files = vec![None; entries.len()];
    let mut offsets = Vec::with_capacity(entries.len());
    let mut bytes_done: u64 = 0;
    let mut files_done: u32 = 0;
    for (idx, e) in entries.iter().enumerate() {
        if e.is_dir {
            offsets.push(DONE_OFFSET);
            continue;
        }
        if let Some(path) = tracker.saved_path(&key, idx, e)
            && tokio::fs::symlink_metadata(&path).await.is_ok_and(|m| m.is_file() && m.len() == e.size)
        {
            saved_files[idx] = Some(path);
            offsets.push(DONE_OFFSET);
            bytes_done += e.size;
            files_done += 1;
            continue;
        }
        let p = part_path(dest_root, &batch_id, idx);
        let off = match tokio::fs::metadata(&p).await {
            Ok(m) if m.len() <= e.size => m.len(),
            Ok(_) => {
                check()?;
                tokio::fs::remove_file(&p).await.context("无法清除过长的临时文件")?;
                0
            }
            Err(_) => 0,
        };
        offsets.push(off);
        bytes_done += off;
    }

    check()?;
    recv_io(cancel, write_msg(send, &WireMsg::ResumeReply { offsets: offsets.clone() })).await?;

    let files_total = entries.iter().filter(|e| !e.is_dir).count() as u32;
    let bytes_total: u64 = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
    let mut snap = TransferJobSnapshot {
        job_id,
        peer_id,
        direction: Direction::Receive,
        phase: Phase::Transferring,
        title: batch_title(&entries),
        files_done,
        files_total,
        bytes_done,
        bytes_total,
        speed_bps: 0.0,
        eta_secs: None,
        primary_saved_path: primary_saved_path.clone(),
        saved_file_paths: None,
        saved_dir: Some(dest_root.to_path_buf()),
        error_message: None,
        can_retry: false,
        can_cancel: true,
        updated_at_ms: TransferJobSnapshot::now_ms(),
    };
    on_snap(snap.clone());

    let mut meter = Meter::default();
    meter.update(Instant::now(), bytes_done, bytes_total);
    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut last_ack = Instant::now();

    let mut active_part = None;
    let transfer: Result<()> = async {
        for (idx, (entry, &off)) in entries.iter().zip(&offsets).enumerate() {
            if entry.is_dir || off == DONE_OFFSET {
                continue;
            }
            let p = part_path(dest_root, &batch_id, idx);
            active_part = Some(p.clone());
            check()?;
            let mut file = tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .open(&p)
                .await.context("无法打开接收文件")?;
            check()?;
            file.set_len(off).await.context("无法设置接收文件长度")?;
            file.seek(std::io::SeekFrom::Start(off)).await?;

            let mut remaining = entry.size - off;
            while remaining > 0 {
                let want = (remaining as usize).min(buf.len());
                let n = recv_io(cancel, async {
                    match recv.read(&mut buf[..want]).await {
                        Err(iroh::endpoint::ReadError::Reset(code)) if code == CANCEL_STREAM_CODE.into() => Err(ReceiveCancelled.into()),
                        res => Ok(res?),
                    }
                }).await?;
                let Some(n) = n else {
                    bail!("peer closed stream mid-file");
                };
                check()?;
                file.write_all(&buf[..n]).await.context("无法写入接收文件")?;
                remaining -= n as u64;
                bytes_done += n as u64;

                if last_ack.elapsed() >= ACK_INTERVAL {
                    recv_io(cancel, write_msg(send, &WireMsg::ProgressAck { bytes_done, files_done })).await?;
                    apply_ack(&mut meter, &mut snap, bytes_done, files_done, on_snap);
                    last_ack = Instant::now();
                }
            }
            file.flush().await.context("无法刷新接收文件")?;
            drop(file);

            let target = unique_target_path(dest_root, &entry.relative)?;
            if let Some(parent) = target.parent() {
                check()?;
                tokio::fs::create_dir_all(parent).await.context("无法创建文件目录")?;
            }
            check()?;
            tokio::fs::rename(&p, &target).await.context("无法发布接收文件")?;
            active_part = None;
            tracker.mark_done(&key, idx, entry, &target);
            if primary_saved_path.is_none() {
                primary_saved_path = Some(target.clone());
            }
            saved_files[idx] = Some(target);
            files_done += 1;
            recv_io(cancel, write_msg(send, &WireMsg::ProgressAck { bytes_done, files_done })).await?;
            apply_ack(&mut meter, &mut snap, bytes_done, files_done, on_snap);
            last_ack = Instant::now();
        }
        // This is a new control exchange; completed large files may take longer than 35 s.
        tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
            match recv_io(cancel, read_msg_or_cancel(recv)).await? {
                WireMsg::BatchDone => {
                    check()?;
                    recv_io(cancel, write_msg(send, &WireMsg::BatchDone)).await
                }
                WireMsg::BatchCancel => Err(ReceiveCancelled.into()),
                _ => bail!("无效的文件传输结束消息"),
            }
        }).await.context("等待文件传输结束确认超时")?
    }.await;
    if transfer.as_ref().is_err_and(|e| e.is::<ReceiveCancelled>()) {
        if let Some(p) = active_part { let _ = tokio::fs::remove_file(p).await; }
        tracker.clear_batch(&key);
        let _ = recv.stop(CANCEL_STREAM_CODE.into());
        terminal_reply(send, &WireMsg::BatchCancel).await;
        return Ok(RecvOutcome::Files(finish_snap(&mut snap, Phase::Cancelled, None, on_snap)?));
    }
    transfer?;
    let _ = send.finish();
    let _ = tokio::time::timeout(Duration::from_secs(2), send.stopped()).await;
    tracker.clear_batch(&key);
    snap.primary_saved_path = primary_saved_path;
    snap.saved_file_paths = Some(saved_files.into_iter().flatten().collect());
    snap.bytes_done = bytes_total;
    snap.files_done = files_total;
    snap.speed_bps = 0.0;
    snap.eta_secs = Some(0);
    Ok(RecvOutcome::Files(finish_snap(&mut snap, Phase::Completed, None, on_snap)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::collect_sources;
    use iroh::{Endpoint, EndpointAddr};

    async fn connect(ep: &Endpoint, target: EndpointAddr) -> std::result::Result<Connection, DialError> {
        ep.connect(target, rc_proto::files::FILES_ALPN).await.map_err(|e| DialError::Transient(e.to_string()))
    }

    fn directory() -> SourceEntry {
        SourceEntry { entry: Entry { relative: "folder".into(), size: 0, is_dir: true }, local_path: None }
    }

    #[tokio::test]
    async fn first_dial_errors_fail_once_and_allow_manual_retry() {
        for err in [DialError::Transient("offline".into()), DialError::Transient(PATH_ERR.into()), DialError::Fatal("denied".into())] {
            let mut calls = 0;
            let mut snaps = Vec::new();
            let result = send_batch(|| { calls += 1; std::future::ready(Err(err.clone())) },
                "p".into(), "j".into(), [1; 16], vec![directory()], CancellationToken::new(),
                |s| snaps.push(s)).await;
            assert_eq!(result.unwrap_err().to_string(), err.to_string());
            assert_eq!(calls, 1);
            assert_eq!(snaps.iter().map(|s| s.phase).collect::<Vec<_>>(), [Phase::Preparing, Phase::Failed]);
            assert!(snaps.last().unwrap().can_retry);
        }
    }

    #[test]
    fn dial_classification_distinguishes_path_loss_from_policy_denials() {
        use iroh::endpoint::{ApplicationClose, ReadError, ReadExactError};
        for code in [CLOSE_NO_DIRECT, CLOSE_HANDOFF, CLOSE_DENIED, CLOSE_NOT_MET, CLOSE_LOCKED, CLOSE_RDP, CLOSE_DISCONNECTED] {
            let close = ApplicationClose { error_code: code.into(), reason: Default::default() };
            let error = anyhow::Error::from(ReadExactError::from(ReadError::ConnectionLost(
                ConnectionError::ApplicationClosed(close)))).context("identity");
            let result = classify_dial_error(&error);
            assert_eq!(result.to_string(), close_code_message(code.into()));
            assert_eq!(matches!(result, DialError::Transient(_)), matches!(code, CLOSE_NO_DIRECT | CLOSE_HANDOFF));
        }
        for cause in [ConnectionError::LocallyClosed, ConnectionError::Reset, ConnectionError::TimedOut] {
            assert!(matches!(classify_dial_error(&anyhow::Error::from(cause).context("dial")), DialError::Transient(_)));
        }
        assert!(matches!(classify_dial_error(&anyhow!(PATH_ERR).context("wait")), DialError::Transient(m) if m == PATH_ERR));
    }

    #[tokio::test]
    async fn admitted_path_loss_and_redial_timeout_resume_the_partial_file() {
        let (ep, host, target) = loopback_pair().await;
        let tmp = std::env::temp_dir().join(format!("rc-files-no-direct-{}", TransferJobSnapshot::now_ms()));
        let dst = tmp.join("dst");
        std::fs::create_dir_all(&dst).unwrap();
        let src = tmp.join("data.bin");
        let payload: Vec<u8> = (0..256 * 1024).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &payload).unwrap();
        let batch = [3; 16];
        let part = part_path(&dst, &batch, 0);
        let offset = 32768;
        let mut calls = 0;
        let mut snaps = Vec::new();
        let send = send_batch(|| {
            calls += 1;
            let timeout = calls == 2;
            let target = target.clone();
            let ep = &ep;
            async move {
                if timeout { return Err(classify_dial_error(&anyhow!(PATH_ERR))); }
                let conn = connect(ep, target).await?;
                admit_outbound(&conn, "test-file-proof").await?;
                Ok(conn)
            }
        }, "p".into(), "s".into(), batch, collect_sources(&[src]).unwrap(), CancellationToken::new(),
            |s| snaps.push(s));
        let peer = async {
            let conn = host.accept().await.unwrap().await.unwrap();
            assert_eq!(admit_inbound(&conn).await.unwrap(), "test-file-proof");
            let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
            assert!(matches!(read_msg(&mut rx).await.unwrap(), WireMsg::BatchHeader { batch_id, .. } if batch_id == batch));
            write_msg(&mut tx, &WireMsg::ResumeReply { offsets: vec![0] }).await.unwrap();
            let mut prefix = vec![0; offset];
            rx.read_exact(&mut prefix).await.unwrap();
            std::fs::write(&part, prefix).unwrap();
            conn.close(CLOSE_NO_DIRECT.into(), PATH_ERR.as_bytes());

            let conn = host.accept().await.unwrap().await.unwrap();
            assert_eq!(admit_inbound(&conn).await.unwrap(), "test-file-proof");
            recv_batch(&conn, "p".into(), "r".into(), &dst, &RecvTracker::default(), CancellationToken::new(),
                |_| {}, |_| Ok(())).await.unwrap()
        };
        let (sent, received) = tokio::time::timeout(Duration::from_secs(15),
            async { tokio::join!(send, peer) }).await.unwrap();
        assert_eq!(sent.unwrap().phase, Phase::Completed);
        assert!(matches!(received, RecvOutcome::Files(s) if s.phase == Phase::Completed));
        assert_eq!(calls, 3);
        let errors: Vec<_> = snaps.iter().filter(|s| s.phase == Phase::Reconnecting)
            .map(|s| s.error_message.as_deref()).collect();
        assert_eq!(errors, [Some(PATH_ERR), Some(PATH_ERR)]);
        assert!(snaps.iter().any(|s| s.phase == Phase::Transferring && s.bytes_done == offset as u64));
        assert_eq!(std::fs::read(dst.join("data.bin")).unwrap(), payload);
        assert!(!part.exists());
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn only_new_byte_or_file_high_water_resets_backoff() {
        let mut retry = RetryState::default();
        retry.confirm(50, 1);
        retry.attempt = 4;
        retry.confirm(10, 1);
        retry.confirm(50, 0);
        assert_eq!(retry.attempt, 4);
        retry.confirm(20, 2);
        assert_eq!(retry.attempt, 0);
        retry.attempt = 3;
        retry.confirm(50, 2);
        assert_eq!(retry.attempt, 3);
        retry.confirm(51, 1);
        assert_eq!(retry.attempt, 0);
    }

    #[tokio::test]
    async fn accepted_handoff_reconnects_but_application_denial_is_terminal() {
        use rc_proto::proto::{CLOSE_DENIED, CLOSE_HANDOFF};
        let (ep, host, target) = loopback_pair().await;
        let mut snaps = Vec::new();
        let mut calls = 0;
        let send = send_batch(|| {
            calls += 1;
            connect(&ep, target.clone())
        }, "p".into(), "j".into(), [4; 16], vec![directory()], CancellationToken::new(), |s| snaps.push(s));
        let server = async {
            for code in [CLOSE_HANDOFF, CLOSE_DENIED] {
                let conn = host.accept().await.unwrap().await.unwrap();
                let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
                assert!(matches!(read_msg(&mut rx).await.unwrap(), WireMsg::BatchHeader { .. }));
                write_msg(&mut tx, &WireMsg::ResumeReply { offsets: vec![DONE_OFFSET] }).await.unwrap();
                assert_eq!(read_msg(&mut rx).await.unwrap(), WireMsg::BatchDone);
                conn.close(code.into(), b"test");
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(8), async { tokio::join!(send, server) }).await.unwrap();
        assert!(result.unwrap_err().to_string().contains("拒绝"));
        assert_eq!(calls, 2);
        let reconnects: Vec<_> = snaps.iter().filter(|s| s.phase == Phase::Reconnecting).collect();
        assert_eq!(reconnects.len(), 1);
        assert!(reconnects[0].error_message.as_deref().unwrap().contains("切换"));
        assert_eq!(snaps.iter().filter(|s| s.phase == Phase::Transferring && s.error_message.is_none()).count(), 2);
        assert_eq!(snaps.last().unwrap().phase, Phase::Failed);
    }

    #[tokio::test]
    async fn stream_loss_retries_only_after_valid_resume() {
        for accept in [false, true] {
            let (ep, host, target) = loopback_pair().await;
            let cancel = CancellationToken::new();
            let mut phases = Vec::new();
            let mut calls = 0;
            let send = send_batch(|| { calls += 1; connect(&ep, target.clone()) }, "p".into(), "j".into(),
                [8; 16], vec![directory()], cancel.clone(), |s| {
                    if s.phase == Phase::Reconnecting {
                        assert!(s.error_message.as_deref().unwrap().contains("中断"));
                        cancel.cancel();
                    }
                    phases.push(s.phase);
                });
            let peer = async {
                let conn = host.accept().await.unwrap().await.unwrap();
                let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
                assert!(matches!(read_msg(&mut rx).await.unwrap(), WireMsg::BatchHeader { .. }));
                if accept {
                    write_msg(&mut tx, &WireMsg::ResumeReply { offsets: vec![DONE_OFFSET] }).await.unwrap();
                    assert_eq!(read_msg(&mut rx).await.unwrap(), WireMsg::BatchDone);
                }
                tx.finish().unwrap();
                (conn, tx, rx) // Lose the response stream, not the connection (no application close code).
            };
            let (res, _peer) = tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(send, peer) }).await.unwrap();
            assert_eq!(calls, 1);
            if accept {
                assert_eq!(res.unwrap().phase, Phase::Cancelled);
                assert_eq!(phases, [Phase::Preparing, Phase::Transferring, Phase::Reconnecting, Phase::Cancelled]);
            } else {
                assert!(res.is_err());
                assert_eq!(phases, [Phase::Preparing, Phase::Failed]);
            }
        }
    }

    #[tokio::test]
    async fn sender_cancel_interrupts_stalled_resume_reply() {
        let (ep, host, target) = loopback_pair().await;
        let cancel = CancellationToken::new();
        let mut phases = Vec::new();
        let send = send_batch(|| {
            connect(&ep, target.clone())
        }, "p".into(), "j".into(), [5; 16], vec![directory()], cancel.clone(), |s| phases.push(s.phase));
        let peer = async {
            let conn = host.accept().await.unwrap().await.unwrap();
            let (tx, mut rx) = conn.accept_bi().await.unwrap();
            assert!(matches!(read_msg(&mut rx).await.unwrap(), WireMsg::BatchHeader { .. }));
            cancel.cancel();
            (conn, tx, rx)
        };
        let (result, _peer) = tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(send, peer) }).await.unwrap();
        assert_eq!(result.unwrap().phase, Phase::Cancelled);
        assert_eq!(phases, [Phase::Preparing, Phase::Cancelled]);
    }

    #[tokio::test]
    async fn receiver_cancel_before_stream_and_during_batch_done() {
        let (ep, host, target) = loopback_pair().await;
        let dst = std::env::temp_dir().join(format!("rc-files-cancel-control-{}", TransferJobSnapshot::now_ms()));
        let (out, incoming) = tokio::join!(connect(&ep, target), async { host.accept().await.unwrap().await.unwrap() });
        let out = out.unwrap();
        let cancel = CancellationToken::new();
        let tracker = RecvTracker::default();
        let receive = recv_batch(&incoming, "p".into(), "j".into(), &dst, &tracker, cancel.clone(), |_| panic!(), |_| panic!());
        let (res, ()) = tokio::time::timeout(Duration::from_secs(1), async {
            tokio::join!(receive, async { tokio::task::yield_now().await; cancel.cancel(); })
        }).await.unwrap();
        assert!(res.err().unwrap().is::<ReceiveCancelled>());
        assert!(!dst.exists());
        let cancel = CancellationToken::new();
        let receive = recv_batch(&incoming, "p".into(), "j".into(), &dst, &tracker, cancel.clone(), |_| {}, |_| panic!());
        let peer = async {
            let (mut tx, mut rx) = out.open_bi().await.unwrap();
            write_msg(&mut tx, &WireMsg::BatchHeader { batch_id: [9; 16], entries: vec![directory().entry] }).await.unwrap();
            assert_eq!(read_msg(&mut rx).await.unwrap(), WireMsg::ResumeReply { offsets: vec![DONE_OFFSET] });
            cancel.cancel(); // No BatchDone is sent.
            assert_eq!(read_msg(&mut rx).await.unwrap(), WireMsg::BatchCancel);
        };
        let (res, ()) = tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(receive, peer) }).await.unwrap();
        assert!(matches!(res.unwrap(), RecvOutcome::Files(s) if s.phase == Phase::Cancelled));
        std::fs::remove_dir_all(dst).unwrap();
    }

    #[tokio::test]
    async fn receiver_cancel_interrupts_partial_first_frame() {
        let (ep, host, target) = loopback_pair().await;
        let cancel = CancellationToken::new();
        let destination = std::env::temp_dir().join(format!("rc-files-cancel-header-{}", TransferJobSnapshot::now_ms()));
        let peer = async {
            let conn = ep.connect(target, rc_proto::files::FILES_ALPN).await.unwrap();
            let (mut tx, mut rx) = conn.open_bi().await.unwrap();
            tx.write_all(&[0, 0]).await.unwrap();
            assert_eq!(read_msg(&mut rx).await.unwrap(), WireMsg::BatchCancel);
            (conn, tx, rx)
        };
        let receiver = async {
            let conn = host.accept().await.unwrap().await.unwrap();
            // Synchronize at the real stream boundary: the two-byte header cannot complete read_msg.
            let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
            let tracker = RecvTracker::default();
            let mut unexpected_snap = |_| panic!();
            let read = recv_on_stream(&conn, &mut tx, &mut rx, tokio::time::Instant::now()+HANDSHAKE_TIMEOUT,
                "p".into(), "j".into(), &destination, &tracker, &cancel, &mut unexpected_snap, |_| panic!());
            let (result, ()) = tokio::join!(read, async { tokio::task::yield_now().await; cancel.cancel(); });
            assert!(result.err().unwrap().is::<ReceiveCancelled>());
            terminal_reply(&mut tx, &WireMsg::BatchCancel).await;
        };
        tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(peer, receiver) }).await.unwrap();
        assert!(!destination.exists());
    }

    #[tokio::test]
    async fn receiver_reports_publish_error_after_resume_without_redial() {
        let (ep, host, target) = loopback_pair().await;
        let blocked = std::env::temp_dir().join(format!("rc-files-not-dir-{}", TransferJobSnapshot::now_ms()));
        std::fs::create_dir(&blocked).unwrap();
        let parent = blocked.join("parent");
        std::fs::write(&parent, b"abc").unwrap();
        let file = SourceEntry { entry: Entry { relative: "parent/file.bin".into(), size: 3, is_dir: false }, local_path: Some(parent) };
        let mut calls = 0;
        let mut phases = Vec::new();
        let send = send_batch(|| {
            calls += 1;
            connect(&ep, target.clone())
        }, "p".into(), "j".into(), [6; 16], vec![file], CancellationToken::new(), |s| phases.push(s.phase));
        let receiver = async {
            let conn = host.accept().await.unwrap().await.unwrap();
            recv_batch(&conn, "p".into(), "r".into(), &blocked, &RecvTracker::default(),
                CancellationToken::new(), |_| {}, |_| panic!()).await
        };
        let (sender, receiver) = tokio::join!(send, receiver);
        let local = receiver.err().unwrap();
        assert_eq!(sender.unwrap_err().to_string(), format!("{local:#}"));
        assert!(local.to_string().contains("创建文件目录"));
        assert_eq!(calls, 1);
        assert_eq!(phases, [Phase::Preparing, Phase::Transferring, Phase::Failed]);
        assert_eq!(std::fs::read(blocked.join("parent")).unwrap(), b"abc");
        std::fs::remove_dir_all(blocked).unwrap();
    }

    #[tokio::test]
    async fn revoke_after_resume_cannot_publish_an_empty_file() {
        let (ep, host, target) = loopback_pair().await;
        let dst = std::env::temp_dir().join(format!("rc-files-revoke-empty-{}", TransferJobSnapshot::now_ms()));
        let entry = Entry { relative: "empty".into(), size: 0, is_dir: false };
        let peer = async {
            let conn = ep.connect(target, rc_proto::files::FILES_ALPN).await.unwrap();
            let (mut tx, mut rx) = conn.open_bi().await.unwrap();
            write_msg(&mut tx, &WireMsg::BatchHeader { batch_id: [7; 16], entries: vec![entry] }).await.unwrap();
            assert_eq!(read_msg(&mut rx).await.unwrap(), WireMsg::ResumeReply { offsets: vec![0] });
            assert_eq!(read_msg(&mut rx).await.unwrap(), WireMsg::BatchCancel);
            (conn, tx, rx)
        };
        let receiver = async {
            let conn = host.accept().await.unwrap().await.unwrap();
            let cancel = CancellationToken::new();
            recv_batch(&conn, "p".into(), "j".into(), &dst, &RecvTracker::default(), cancel.clone(),
                |s| if s.phase == Phase::Transferring { cancel.cancel(); }, |_| panic!()).await.unwrap()
        };
        let (_peer, result) = tokio::join!(peer, receiver);
        assert!(matches!(result, RecvOutcome::Files(s) if s.phase == Phase::Cancelled));
        assert_eq!(std::fs::read_dir(&dst).unwrap().count(), 0);
        std::fs::remove_dir(&dst).unwrap();
    }

    #[test]
    fn resume_receipts_match_peer_destination_and_manifest_entry() {
        let tracker = RecvTracker::default();
        let key = ("peer".into(), PathBuf::from("first"), [7; 16]);
        let entry = Entry { relative: "a.jpg".into(), size: 3, is_dir: false };
        let path = key.1.join("a (1).jpg");
        tracker.mark_done(&key, 0, &entry, &path);
        assert_eq!(tracker.saved_path(&key, 0, &entry), Some(path));
        assert!(tracker.saved_path(&("other".into(), key.1.clone(), key.2), 0, &entry).is_none());
        assert!(tracker.saved_path(&(key.0.clone(), "second".into(), key.2), 0, &entry).is_none());
        assert!(tracker.saved_path(&key, 0, &Entry { relative: "b.jpg".into(), ..entry }).is_none());
    }

    async fn loopback_pair() -> (Endpoint, Endpoint, EndpointAddr) {
        use iroh::endpoint::{RelayMode, presets};
        let mk = || {
            Endpoint::builder(presets::Minimal)
                .relay_mode(RelayMode::Disabled)
                .clear_ip_transports()
                .bind_addr("127.0.0.1:0")
                .unwrap()
        };
        let a = mk().bind().await.unwrap();
        let b = mk()
            .alpns(vec![rc_proto::files::FILES_ALPN.to_vec()])
            .bind()
            .await
            .unwrap();
        let addr_b = EndpointAddr::new(b.id()).with_ip_addr(b.bound_sockets()[0]);
        (a, b, addr_b)
    }

    #[tokio::test]
    async fn loopback_folder_collision_and_empty_dir() {
        let tmp = std::env::temp_dir().join(format!("rc-files-test-{}", TransferJobSnapshot::now_ms()));
        let src = tmp.join("src/my_folder");
        let dst = tmp.join("dst");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::create_dir_all(src.join("empty_sub")).unwrap();
        let payload: Vec<u8> = (0..(512 * 1024)).map(|i| (i % 251) as u8).collect();
        std::fs::write(src.join("hello.txt"), b"hi").unwrap();
        std::fs::write(src.join("sub/data.bin"), &payload).unwrap();

        let (ep_a, ep_b, addr_b) = loopback_pair().await;
        let tracker = RecvTracker::default();

        for run in 0..2 {
            let dst_c = dst.clone();
            let tr_c = tracker.clone();
            let ep_b_c = ep_b.clone();
            let recv_task = tokio::spawn(async move {
                let inc = ep_b_c.accept().await.unwrap();
                let conn = inc.await.unwrap();
                recv_batch(&conn, "peer".into(), format!("r{run}"), &dst_c, &tr_c, CancellationToken::new(), |_| {}, |_| Ok(())).await.unwrap()
            });

            let sources = collect_sources(&[src.clone()]).unwrap();
            let ep_a_c = ep_a.clone();
            let addr_c = addr_b.clone();
            let snap = send_batch(
                move || {
                    let ep = ep_a_c.clone();
                    let addr = addr_c.clone();
                    async move { connect(&ep, addr).await }
                },
                "peer".into(),
                format!("s{run}"),
                [run as u8 + 1; 16],
                sources,
                CancellationToken::new(),
                |_| {},
            )
            .await
            .unwrap();
            assert_eq!(snap.phase, Phase::Completed);
            let RecvOutcome::Files(rsnap) = recv_task.await.unwrap() else { panic!() };
            assert_eq!(rsnap.phase, Phase::Completed);
            let root = dst.join("my_folder");
            assert_eq!(rsnap.primary_saved_path.as_ref(), Some(&root));
            assert_eq!(rsnap.saved_dir.as_ref(), Some(&dst));
            let suffix = if run == 0 { "" } else { " (1)" };
            let paths = rsnap.saved_file_paths.unwrap();
            assert_eq!(paths.len(), 2);
            assert!(paths.contains(&root.join(format!("hello{suffix}.txt"))));
            assert!(paths.contains(&root.join(format!("sub/data{suffix}.bin"))));
        }

        assert_eq!(std::fs::read(dst.join("my_folder/hello.txt")).unwrap(), b"hi");
        assert_eq!(std::fs::read(dst.join("my_folder/hello (1).txt")).unwrap(), b"hi");
        assert_eq!(std::fs::read(dst.join("my_folder/sub/data.bin")).unwrap(), payload);
        assert_eq!(std::fs::read(dst.join("my_folder/sub/data (1).bin")).unwrap(), payload);
        assert!(dst.join("my_folder/empty_sub").is_dir());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn loopback_resume_from_existing_part() {
        let tmp = std::env::temp_dir().join(format!("rc-files-resume-{}", TransferJobSnapshot::now_ms()));
        let src_file = tmp.join("big.bin");
        let dst = tmp.join("dst");
        std::fs::create_dir_all(&dst).unwrap();
        let payload: Vec<u8> = (0..(768 * 1024)).map(|i| ((i * 7) % 253) as u8).collect();
        std::fs::write(&src_file, &payload).unwrap();

        let batch_id = [42u8; 16];
        let first = tmp.join("first.jpg");
        std::fs::write(&first, b"new").unwrap();
        std::fs::write(dst.join("first.jpg"), b"old").unwrap();
        let missing = tmp.join("missing.png");
        std::fs::write(&missing, b"png").unwrap();
        let sources = collect_sources(&[first, missing, src_file]).unwrap();
        let part = part_path(&dst, &batch_id, 2);
        let (ep_a, ep_b, addr_b) = loopback_pair().await;
        let tracker = RecvTracker::default();

        // First transport closes after publishing the collision-renamed photo, midway through big.bin.
        let (_, interrupted) = tokio::join!(async {
            let conn = ep_a.connect(addr_b.clone(), rc_proto::files::FILES_ALPN).await.unwrap();
            let (mut tx, mut rx) = conn.open_bi().await.unwrap();
            let entries = sources.iter().map(|s| s.entry.clone()).collect();
            write_msg(&mut tx, &WireMsg::BatchHeader { batch_id, entries }).await.unwrap();
            assert_eq!(read_msg(&mut rx).await.unwrap(), WireMsg::ResumeReply { offsets: vec![0, 0, 0] });
            tx.write_all(b"newpng").await.unwrap();
            tx.write_all(&payload[..300 * 1024]).await.unwrap();
            tx.finish().unwrap();
            (conn, rx)
        }, async {
            let conn = ep_b.accept().await.unwrap().await.unwrap();
            recv_batch(&conn, "peer".into(), "interrupted".into(), &dst, &tracker, CancellationToken::new(),
                |snap| assert!(snap.saved_file_paths.is_none()), |_| Ok(())).await
        });
        assert!(interrupted.err().unwrap().to_string().contains("mid-file"));
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 300 * 1024);
        std::fs::remove_file(dst.join("missing.png")).unwrap(); // A lost publication must be received again.
        let dst_c = dst.clone();
        let ep_b_c = ep_b.clone();
        let recv_task = tokio::spawn(async move {
            let conn = ep_b_c.accept().await.unwrap().await.unwrap();
            recv_batch(&conn, "peer".into(), "r".into(), &dst_c, &tracker, CancellationToken::new(), |_| {}, |_| Ok(())).await.unwrap()
        });

        let snap = send_batch(
            move || {
                let ep = ep_a.clone();
                let addr = addr_b.clone();
                async move { connect(&ep, addr).await }
            },
            "peer".into(),
            "s".into(),
            batch_id,
            sources,
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(snap.phase, Phase::Completed);
        let RecvOutcome::Files(received) = recv_task.await.unwrap() else { panic!() };
        let first = dst.join("first (1).jpg");
        assert_eq!(received.primary_saved_path, Some(dst.join("missing.png")));
        assert_eq!(&*received.saved_file_paths.unwrap(), &[first.clone(), dst.join("missing.png"), dst.join("big.bin")]);
        assert_eq!(std::fs::read(dst.join("missing.png")).unwrap(), b"png");
        assert_eq!(std::fs::read(first).unwrap(), b"new");
        assert_eq!(std::fs::read(dst.join("first.jpg")).unwrap(), b"old");
        assert_eq!(std::fs::read(dst.join("big.bin")).unwrap(), payload);
        assert!(!part.exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn loopback_sender_cancel_mid_file_no_corrupt() {
        let tmp = std::env::temp_dir().join(format!("rc-files-scancel-{}", TransferJobSnapshot::now_ms()));
        let src_file = tmp.join("large.bin");
        let dst = tmp.join("dst");
        std::fs::create_dir_all(&dst).unwrap();
        let payload = vec![0xABu8; 32 * 1024 * 1024];
        std::fs::write(&src_file, &payload).unwrap();

        let batch_id = [77u8; 16];
        let part = part_path(&dst, &batch_id, 0);
        let (ep_a, ep_b, addr_b) = loopback_pair().await;
        let tracker = RecvTracker::default();
        let dst_c = dst.clone();
        let ep_b_c = ep_b.clone();
        let recv_task = tokio::spawn(async move {
            let conn = ep_b_c.accept().await.unwrap().await.unwrap();
            recv_batch(&conn, "peer".into(), "r".into(), &dst_c, &tracker, CancellationToken::new(), |_| {}, |_| Ok(())).await.unwrap()
        });

        let send_cancel = CancellationToken::new();
        let cancel_trigger = send_cancel.clone();
        let part_watch = part.clone();
        let watcher = tokio::spawn(async move {
            for _ in 0..5000 {
                if std::fs::metadata(&part_watch).is_ok_and(|m| m.len() > 0) {
                    cancel_trigger.cancel();
                    return;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            cancel_trigger.cancel();
        });

        let sources = collect_sources(&[src_file]).unwrap();
        let snap = send_batch(
            move || {
                let ep = ep_a.clone();
                let addr = addr_b.clone();
                async move { connect(&ep, addr).await }
            },
            "peer".into(),
            "s".into(),
            batch_id,
            sources,
            send_cancel,
            |_| {},
        )
        .await
        .unwrap();
        watcher.await.unwrap();

        assert_eq!(snap.phase, Phase::Cancelled);
        assert!(snap.can_retry);
        let RecvOutcome::Files(rsnap) = recv_task.await.unwrap() else { panic!() };
        assert_eq!(rsnap.phase, Phase::Cancelled);
        assert!(rsnap.saved_file_paths.is_none());
        assert!(!rsnap.can_retry);
        assert!(!dst.join("large.bin").exists());
        assert!(!part.exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn loopback_receiver_cancel_mid_file_stops_sender() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let tmp = std::env::temp_dir().join(format!("rc-files-rcancel-{}", TransferJobSnapshot::now_ms()));
        let src_file = tmp.join("large.bin");
        let dst = tmp.join("dst");
        std::fs::create_dir_all(&dst).unwrap();
        let payload = vec![0xCDu8; 32 * 1024 * 1024];
        std::fs::write(&src_file, &payload).unwrap();

        let batch_id = [88u8; 16];
        let part = part_path(&dst, &batch_id, 0);
        let (ep_a, ep_b, addr_b) = loopback_pair().await;
        let tracker = RecvTracker::default();
        let recv_cancel = CancellationToken::new();
        let cancel_trigger = recv_cancel.clone();
        let part_watch = part.clone();
        let watcher = tokio::spawn(async move {
            for _ in 0..5000 {
                if std::fs::metadata(&part_watch).is_ok_and(|m| m.len() > 0) {
                    cancel_trigger.cancel();
                    return;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            cancel_trigger.cancel();
        });

        let dst_c = dst.clone();
        let ep_b_c = ep_b.clone();
        let recv_task = tokio::spawn(async move {
            let conn = ep_b_c.accept().await.unwrap().await.unwrap();
            recv_batch(&conn, "peer".into(), "r".into(), &dst_c, &tracker, recv_cancel, |_| {}, |_| Ok(())).await.unwrap()
        });

        let dial_count = Arc::new(AtomicUsize::new(0));
        let dial_count_c = dial_count.clone();
        let sources = collect_sources(&[src_file]).unwrap();
        let snap = send_batch(
            move || {
                dial_count_c.fetch_add(1, Ordering::SeqCst);
                let ep = ep_a.clone();
                let addr = addr_b.clone();
                async move { connect(&ep, addr).await }
            },
            "peer".into(),
            "s".into(),
            batch_id,
            sources,
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();
        watcher.await.unwrap();

        assert_eq!(snap.phase, Phase::Cancelled);
        assert!(snap.can_retry);
        assert_eq!(dial_count.load(Ordering::SeqCst), 1);
        let RecvOutcome::Files(rsnap) = recv_task.await.unwrap() else { panic!() };
        assert_eq!(rsnap.phase, Phase::Cancelled);
        assert!(rsnap.saved_file_paths.is_none());
        assert!(!rsnap.can_retry);
        assert!(!dst.join("large.bin").exists());
        assert!(!part.exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
