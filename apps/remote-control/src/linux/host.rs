//! An authenticated incoming desktop session. Only an interactive user can
//! grant it; a paired device is necessary but never sufficient.
use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, bail, ensure};
use iroh::{EndpointId, endpoint::{Connection, RecvStream, SendStream}};
use tokio::sync::{Notify, mpsc::{self, error::TryRecvError}, watch};

use crate::{
    i18n::tr,
    net,
    proto::{self, Msg, Quality, VdisplayHello, VdisplaySpec, read_msg},
    sessions,
    video_tx::{OutputFence, OutputHold, VideoTx},
};

#[path = "consent.rs"]
mod consent;
#[path = "media.rs"]
mod media;
#[path = "share.rs"]
mod share;

pub(crate) use consent::{Approval, is_prompt_active};

#[cfg(test)]
pub(crate) const POPOUT_REBIND: &[u8] = b"privacy display rebind";
pub(crate) const POPOUT_CAPTURE_UNAVAILABLE: &[u8] = b"private display capture unavailable";
pub(crate) const POPOUT_CAPTURE_INTERRUPTED: &[u8] = b"private display capture interrupted";

pub fn file_approval_available() -> bool {
    Display::current().is_ok()
}

pub(crate) async fn approve_files(conn: &Connection, peer: &str, preview: Option<&str>) -> Approval {
    let purpose = if preview.is_some() {
        tr("接收这条文字吗？", "Accept this text?")
    } else {
        tr("允许本次连接接收文件吗？", "Accept files for this connection only?")
    };
    let Ok(_exclusive) = ACTIVE.try_lock() else { return Approval::Busy };
    if !file_approval_available() { return Approval::Unavailable; }
    consent::approved(conn, peer, purpose, preview).await
}

static FILE_CONTROL: std::sync::Mutex<Option<(usize, InputGate, Arc<AtomicBool>)>> = std::sync::Mutex::new(None);

pub fn file_control_active(sid: usize) -> bool {
    FILE_CONTROL.lock().unwrap().as_ref().is_some_and(|(id, gate, ready)| {
        *id == sid && gate.enabled() && ready.load(Ordering::Acquire)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CopyStamp {
    pub local_gen: u64,
}

#[derive(Clone, Debug)]
pub(crate) enum LocalClip {
    Text(String),
    Files {
        roots: Vec<std::path::PathBuf>,
        observed: CopyStamp,
    },
}

// A watch sender is never reset in place: an old receiver stays revoked even
// when the same connection comes back from away or a public path.
struct FileEpoch {
    local_gen: Arc<AtomicU64>,
    generation: u64,
    revoked: watch::Sender<bool>,
    recent: share::Recent,
}

impl Default for FileEpoch {
    fn default() -> Self {
        Self { local_gen: Arc::default(), generation: 0, revoked: watch::channel(false).0, recent: Default::default() }
    }
}

impl FileEpoch {
    fn revoke(&mut self) {
        self.local_gen.fetch_add(1, Ordering::AcqRel);
        self.revoked.send_replace(true);
        self.generation = self.generation.checked_add(1).expect("file generation exhausted");
        self.revoked = watch::channel(false).0;
        self.recent.clear();
    }
}

#[derive(Clone)]
struct FileAccess {
    active: Arc<dyn Fn() -> bool + Send + Sync>,
    output: Arc<OutputFence>,
    epoch: Arc<std::sync::Mutex<FileEpoch>>,
}

impl FileAccess {
    fn permit(&self) -> Option<FilePermit> {
        let epoch = self.epoch.lock().unwrap();
        let permit = FilePermit {
            active: self.active.clone(),
            output: self.output.clone(),
            generation: self.output.generation(),
            file_gen: epoch.generation,
            revoked: epoch.revoked.subscribe(),
        };
        permit.is_valid().then_some(permit)
    }
}

#[derive(Clone)]
pub(crate) struct FilePermit {
    active: Arc<dyn Fn() -> bool + Send + Sync>,
    output: Arc<OutputFence>,
    generation: u64,
    file_gen: u64,
    revoked: watch::Receiver<bool>,
}

impl FilePermit {
    pub(crate) fn is_valid(&self) -> bool {
        !*self.revoked.borrow() && (self.active)() && self.output.permits(self.generation)
    }

    pub(crate) fn subscribe_revoked(&self) -> tokio::sync::watch::Receiver<bool> {
        self.revoked.clone()
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> (Self, tokio::sync::watch::Sender<bool>) {
        let (tx, revoked) = watch::channel(false);
        (Self { active: Arc::new(|| true), output: Arc::default(), generation: 0, file_gen: 0, revoked }, tx)
    }
}

pub(crate) struct RemoteFiles {
    pub source: Arc<crate::clipfiles::Source>,
    pub entries: Arc<[crate::clipfiles::Entry]>,
    pub total_bytes: u64,
    pub permit: FilePermit,
}

pub(crate) enum IncomingClip {
    Text(String),
    Files(RemoteFiles),
}

// Rotate observations only after the platform actually accepts the write.
pub(crate) struct ClipboardWrite {
    pub content: IncomingClip,
    pub applied: tokio::sync::oneshot::Sender<mpsc::Receiver<LocalClip>>,
}

impl ClipboardWrite {
    pub fn confirm(self, local: &mut mpsc::Sender<LocalClip>) -> IncomingClip {
        let (next, rx) = mpsc::channel(local.max_capacity());
        if self.applied.send(rx).is_ok() {
            *local = next;
        }
        self.content
    }
}

pub enum Input {
    Event(Msg),
    #[cfg_attr(not(test), allow(dead_code))]
    Pause(tokio::sync::oneshot::Sender<()>),
}

struct Queued {
    generation: u64,
    item: Input,
}

impl Queued {
    fn merge(&mut self, next: &Self) -> bool {
        if self.generation != next.generation { return false; }
        let (Input::Event(msg), Input::Event(next)) = (&mut self.item, &next.item) else {
            return false;
        };
        match (msg, next) {
            (Msg::MouseMove { x, y }, Msg::MouseMove { x: nx, y: ny }) => {
                (*x, *y) = (*nx, *ny);
                true
            }
            (Msg::MouseDelta { dx, dy }, Msg::MouseDelta { dx: nx, dy: ny }) => {
                let (Some(x), Some(y)) = (dx.checked_add(*nx), dy.checked_add(*ny)) else { return false };
                (*dx, *dy) = (x, y);
                true
            }
            _ => false,
        }
    }
}

struct QueueState {
    items: VecDeque<Queued>,
    cap: usize,
    attempt: u64,
    attempt_closed: bool,
    session_closed: bool,
}

impl QueueState {
    fn closed(&self) -> bool { self.session_closed || self.attempt_closed }
    fn waiting(&self) -> bool { self.items.is_empty() && !self.closed() }
}

struct InputQueue {
    state: Mutex<QueueState>,
    readable: Notify,
    writable: Notify,
    wake: Condvar,
}

impl InputQueue {
    fn push(&self, state: &mut QueueState, item: Queued) {
        state.items.push_back(item);
        self.readable.notify_one();
        self.wake.notify_one();
    }

    fn pop(&self, state: &mut QueueState) -> Result<Input, TryRecvError> {
        let Some(queued) = state.items.pop_front() else {
            return Err(if state.closed() { TryRecvError::Disconnected } else { TryRecvError::Empty });
        };
        self.writable.notify_one();
        Ok(queued.item)
    }

    fn close(&self, session: bool) {
        let mut state = self.state.lock().unwrap();
        state.session_closed |= session;
        state.attempt_closed = true;
        self.readable.notify_waiters();
        self.writable.notify_waiters();
        self.wake.notify_all();
    }
}

pub(crate) struct InputSender(Arc<InputQueue>);
#[derive(Clone)]
pub(crate) struct InputReceiver(Arc<InputQueue>);

pub(crate) fn input_channel(cap: usize) -> (InputSender, InputReceiver) {
    let inner = Arc::new(InputQueue {
        state: Mutex::new(QueueState {
            items: VecDeque::with_capacity(cap), cap, attempt: 0, attempt_closed: false, session_closed: false,
        }),
        readable: Notify::new(), writable: Notify::new(), wake: Condvar::new(),
    });
    (InputSender(inner.clone()), InputReceiver(inner))
}

impl Drop for InputSender {
    fn drop(&mut self) { self.0.close(true); }
}

impl InputSender {
    pub(crate) async fn send_event(&self, generation: u64, msg: Msg, permitted: impl FnMut(u64) -> bool) -> Result<()> {
        self.enqueue(Queued { generation, item: Input::Event(msg) }, permitted).await
    }

    async fn enqueue(&self, item: Queued, mut permitted: impl FnMut(u64) -> bool) -> Result<()> {
        let mut waiting_on = None;
        loop {
            let notified = self.0.writable.notified();
            tokio::pin!(notified);
            {
                let mut state = self.0.state.lock().unwrap();
                ensure!(!state.session_closed, "input session closed");
                // A writer may not run between close and reopen. Never inject that old press in the new attempt.
                if state.attempt_closed || waiting_on.is_some_and(|attempt| attempt != state.attempt) {
                    return Ok(());
                }
                if matches!(item.item, Input::Event(_)) && !permitted(item.generation) { return Ok(()); }
                if state.items.back_mut().is_some_and(|tail| tail.merge(&item)) { return Ok(()); }
                if state.items.len() < state.cap {
                    self.0.push(&mut state, item);
                    return Ok(());
                }
                waiting_on = Some(state.attempt);
                notified.as_mut().enable();
            }
            notified.await;
        }
    }

    pub(crate) fn push_release_all(&self) {
        let mut state = self.0.state.lock().unwrap();
        if state.session_closed { return; }
        let before = state.items.len();
        while matches!(state.items.back(), Some(Queued { item: Input::Event(Msg::MouseMove { .. } | Msg::MouseDelta { .. }), .. })) {
            state.items.pop_back();
        }
        if !matches!(state.items.back(), Some(Queued { item: Input::Event(Msg::ReleaseAll), .. })) {
            self.0.push(&mut state, Queued { generation: u64::MAX, item: Input::Event(Msg::ReleaseAll) });
        }
        if state.items.len() < before && state.items.len() < state.cap { self.0.writable.notify_waiters(); }
    }

    #[cfg(test)]
    pub(crate) async fn send_pause(&self, ack: tokio::sync::oneshot::Sender<()>) -> Result<()> {
        self.enqueue(Queued { generation: u64::MAX, item: Input::Pause(ack) }, |_| true).await
    }

    #[cfg(test)]
    pub(crate) fn try_send_pause(&self, ack: tokio::sync::oneshot::Sender<()>) -> Result<()> {
        let mut state = self.0.state.lock().unwrap();
        ensure!(!state.closed() && state.items.len() < state.cap, "input unavailable");
        self.0.push(&mut state, Queued { generation: u64::MAX, item: Input::Pause(ack) });
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn is_closed(&self) -> bool { self.0.state.lock().unwrap().closed() }
}

impl InputReceiver {
    pub(crate) fn reopen_attempt(&self) {
        let mut state = self.0.state.lock().unwrap();
        state.items.clear();
        state.attempt += 1;
        state.attempt_closed = false;
        self.0.writable.notify_waiters();
    }

    pub(crate) fn close_attempt(&self) { self.0.close(false); }
    pub(crate) fn close_session(&self) { self.0.close(true); }
    pub(crate) fn is_closed(&self) -> bool { self.0.state.lock().unwrap().closed() }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool { self.0.state.lock().unwrap().items.is_empty() }

    pub(crate) fn try_recv(&self) -> Result<Input, TryRecvError> {
        self.0.pop(&mut self.0.state.lock().unwrap())
    }

    #[cfg_attr(not(any(test, feature = "wayland-host")), allow(dead_code))]
    pub(crate) async fn recv(&self) -> Option<Input> {
        loop {
            let notified = self.0.readable.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            match self.try_recv() {
                Ok(item) => return Some(item),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => notified.await,
            }
        }
    }

    pub(crate) fn recv_blocking(&self) -> Option<Input> {
        let state = self.0.state.lock().unwrap();
        let mut state = self.0.wake.wait_while(state, |s| s.waiting()).unwrap();
        self.0.pop(&mut state).ok()
    }

    pub(crate) fn recv_blocking_timeout(&self, wait: Duration) -> Result<Input, TryRecvError> {
        let state = self.0.state.lock().unwrap();
        let (mut state, _) = self.0.wake.wait_timeout_while(state, wait, |s| s.waiting()).unwrap();
        self.0.pop(&mut state)
    }

    pub(crate) fn discard_queued_events(&self) {
        let mut state = self.0.state.lock().unwrap();
        let len = state.items.len();
        state.items.retain(|queued| matches!(queued.item, Input::Pause(_)));
        if state.items.len() != len { self.0.writable.notify_waiters(); }
    }
}

// A second connection must never be able to click through a local prompt.
static ACTIVE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
// Host-wide guard: at most one failed auto-unlock attempt per lock cycle across reconnects.
static AUTO_ATTEMPTED_WHILE_LOCKED: AtomicBool = AtomicBool::new(false);
pub use sessions::{close_sessions, session_count};

pub struct Hello {
    pub private_grant: Option<String>,
    pub caps: u8,
    pub quality: Quality,
    pub vdisplay: VdisplayHello,
    pub restore_vdisplays: Vec<VdisplaySpec>,
}

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub bgra: Vec<u8>,
}

/// Single capture producer. The encoder returns raw buffers after consuming a frame.
pub(crate) struct CaptureSink {
    pub frames: mpsc::Sender<Frame>,
    pub paused: Box<dyn Fn() -> bool + Send + Sync>,
    pub pool: std::sync::mpsc::Receiver<Vec<u8>>,
}

impl CaptureSink {
    pub fn new(frames: mpsc::Sender<Frame>, paused: impl Fn() -> bool + Send + Sync + 'static)
        -> (Self, std::sync::mpsc::SyncSender<Vec<u8>>)
    {
        let (recycle, pool) = std::sync::mpsc::sync_channel(3);
        (Self { frames, paused: Box::new(paused), pool }, recycle)
    }

    pub fn pixels(mut buffer: Vec<u8>, len: usize) -> Vec<u8> {
        buffer.resize(len + 16, 0);
        buffer[len..].fill(0); // A smaller frame may have reused a larger image.
        buffer
    }
}

struct Lease {
    files: Arc<std::sync::Mutex<FileEpoch>>,
    conn: Connection,
    output: Arc<OutputFence>,
    stopped: Arc<AtomicBool>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut fc = FILE_CONTROL.lock().unwrap();
        if fc.as_ref().is_some_and(|(id, _, _)| *id == self.conn.stable_id()) {
            *fc = None;
        }
        drop(fc);
        self.stopped.store(true, Ordering::Release);
        self.files.lock().unwrap().revoke();
        self.output.close();
        if self.conn.close_reason().is_none() {
            self.conn.close(0u32.into(), b"desktop session ended");
        }
        sessions::remove(&self.conn);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Display {
    Wayland,
    X11,
}

impl Display {
    // GUI automation and file approvals do not use the interactive desktop grant.
    pub(crate) fn current() -> Result<Self> {
        ensure!(unsafe { libc::geteuid() } != 0, "this operation requires a non-root user");
        Self::for_sharing()
    }

    fn for_sharing() -> Result<Self> {
        ensure!(
            std::env::var_os("STATE_DIRECTORY").is_none(),
            "system services cannot share a desktop"
        );
        match std::env::var("XDG_SESSION_TYPE").as_deref() {
            Ok("wayland") => Ok(Self::Wayland),
            Ok("x11") if std::env::var_os("WAYLAND_DISPLAY").is_none() => Ok(Self::X11),
            _ => bail!("no supported local desktop session"),
        }
    }

    fn question(self, control: bool, root: bool) -> &'static str {
        match (self, control, root) {
            (Self::Wayland, false, true) => tr(
                "允许对方仅查看你选择的 root 管理员屏幕吗？",
                "Allow this device to view the selected screen on the root desktop without control?",
            ),
            (Self::Wayland, true, true) => tr(
                "允许对方查看并以 root 管理员权限控制你选择的屏幕，并在授权后双向同步剪贴板文字吗？",
                "Allow this device to view and control the selected screen with root privileges, and sync text clipboard two-way if granted?",
            ),
            (Self::X11, false, true) => tr(
                "允许对方仅查看整个 root 管理员 X11 桌面（所有显示器）吗？",
                "Allow this device to view the entire root X11 desktop (all monitors) without control?",
            ),
            (Self::X11, true, true) => tr(
                "允许对方查看并以 root 管理员权限控制整个 X11 桌面（所有显示器），并双向分享剪贴板文字以及复制的文件和文件夹内容吗？文件管理器可能在粘贴前读取文件。",
                "Allow this device to view and control the entire X11 desktop (all monitors) with root privileges, and share clipboard text and copied files and folders two-way? File managers may read files before paste.",
            ),
            (Self::Wayland, false, false) => tr("允许对方仅查看你选择的屏幕吗？", "Share the screen you select for viewing only?"),
            (Self::Wayland, true, false) => tr(
                "允许对方查看并控制你选择的屏幕，并在授权后双向同步剪贴板文字吗？",
                "Allow control of the selected screen and two-way text clipboard sync if granted?",
            ),
            (Self::X11, false, false) => tr("允许对方仅查看你的桌面吗？", "Share your entire X11 desktop (all monitors) for viewing only?"),
            (Self::X11, true, false) => tr(
                "允许对方查看并控制整个 X11 桌面（所有显示器），并双向分享剪贴板文字以及复制的文件和文件夹内容吗？文件管理器可能在粘贴前读取文件。",
                "Allow control of your entire X11 desktop (all monitors) and two-way sharing of clipboard text and copied files and folders? File managers may read files before paste.",
            ),
        }
    }
}

const SESSION_UNAVAILABLE: &str = "Cannot verify the local graphical session or its lock state.";

fn require_unlocked(conn: &Connection, stage: &str, result: Result<bool>) -> Result<()> {
    let close = |code: u32, reason: &'static str| {
        if conn.close_reason().is_none() {
            conn.close(code.into(), reason.as_bytes());
        }
    };
    match result {
        Ok(true) => Ok(()),
        Ok(false) => {
            let reason = "desktop locked or inactive";
            close(net::CLOSE_LOCKED, reason);
            bail!(reason);
        }
        Err(e) => {
            close(proto::CLOSE_CAPTURE_FAILED, SESSION_UNAVAILABLE);
            bail!("cannot verify desktop lock ({stage}): {e:#}");
        }
    }
}

fn approval_rejection(approval: Approval) -> Option<(u32, &'static str)> {
    match approval {
        Approval::Allowed => None,
        Approval::Denied => Some((net::CLOSE_DENIED, "local approval denied")),
        Approval::NoAnswer => Some((net::CLOSE_NO_ANSWER, "no answer to local approval request")),
        Approval::Busy => Some((net::CLOSE_BUSY, "another approval request is pending")),
        Approval::Locked => Some((net::CLOSE_LOCKED, "desktop locked or inactive")),
        Approval::SessionUnavailable => Some((proto::CLOSE_CAPTURE_FAILED, SESSION_UNAVAILABLE)),
        Approval::Unavailable => Some((proto::CLOSE_CAPTURE_FAILED, "local approval requires the lobby or zenity")),
    }
}

pub async fn session(
    conn: Connection,
    mut send: SendStream,
    recv: RecvStream,
    hello: Hello,
    key_path: std::path::PathBuf,
    peer: String,
    device: EndpointId,
    auto_accept: bool,
    lock_control: bool,
) -> Result<()> {
    // The node registered this connection under its admission mutex. The
    // contender must release that registration before returning without a lease.
    // The previous session may still be tearing down after admission closed it.
    let _exclusive = tokio::select! {
        biased;
        reason = conn.closed() => {
            sessions::remove(&conn);
            return Err(reason.into());
        }
        guard = tokio::time::timeout(Duration::from_secs(3), ACTIVE.lock()) => match guard {
            Ok(guard) => guard,
            Err(_) => {
                sessions::remove(&conn);
                if conn.close_reason().is_none() {
                    conn.close(net::CLOSE_BUSY.into(), b"another desktop session is active");
                }
                bail!("another desktop session is active");
            }
        }
    };
    let lease = Lease {
        files: Arc::default(),
        conn,
        output: Arc::default(),
        stopped: Arc::default(),
    };
    let conn = &lease.conn;
    ensure!(conn.close_reason().is_none(), "desktop session closed before setup");
    if hello.private_grant.is_some()
        || hello.caps & proto::CAN_DETACHED_DISPLAY != 0
        || !hello.restore_vdisplays.is_empty()
    {
        conn.close(proto::CLOSE_DISPLAY_UNAVAILABLE.into(), b"desktop request not supported");
        bail!("a non-private primary display is required");
    }
    let display = Display::for_sharing().inspect_err(|_| {
        conn.close(proto::CLOSE_DISPLAY_UNAVAILABLE.into(), b"desktop display unavailable");
    })?;
    #[cfg(not(feature = "wayland-host"))]
    if matches!(display, Display::Wayland) {
        let reason = "Wayland hosting is unavailable in this build. Switch to an X11 session or install the modern Wayland-enabled package.";
        conn.close(proto::CLOSE_CAPTURE_FAILED.into(), reason.as_bytes());
        bail!(reason);
    }
    #[cfg(feature = "wayland-host")]
    let (portal_lease, wayland_control, wayland_clipboard) = if matches!(display, Display::Wayland) {
        let (lease_res, (can_ctrl, can_clip)) = tokio::join!(
            crate::wayland::portal::acquire_for_viewer(),
            crate::wayland::probe_portal_caps(),
        );
        match lease_res {
            Ok(lease) => (Some(Arc::new(lease)), can_ctrl, can_clip),
            Err(e) => {
                conn.close(net::CLOSE_BUSY.into(), b"desktop portal busy");
                return Err(e);
            }
        }
    } else {
        (None, false, false)
    };
    #[cfg(not(feature = "wayland-host"))]
    let (wayland_control, wayland_clipboard) = (false, false);
    let can_control = matches!(display, Display::X11) || wayland_control;
    let control = !hello.vdisplay.read_only && can_control;
    let root = crate::vdisplay_driver::is_elevated();
    let clipboard = control && (matches!(display, Display::X11) || wayland_clipboard);
    let allow_lock_wait = auto_accept && lock_control;
    let setup_failed = |_: &_| {
        if conn.close_reason().is_none() {
            conn.close(proto::CLOSE_CAPTURE_FAILED.into(), b"desktop setup write failed");
        }
    };
    if !allow_lock_wait {
        if crate::power::wake_on_connect()
            && matches!(effective_session_state(display).await, Ok(crate::wayland::SessionState::Blanked))
        {
            let _ = wake_blanked_session(display).await;
        }
        require_unlocked(conn, "pre-consent", crate::wayland::unlocked().await)?;
        if !auto_accept {
            send.write_all(&Msg::Waiting.encode()).await.inspect_err(setup_failed)?;
            let approval = consent::approved(conn, &peer, display.question(control, root), None).await;
            if let Some((code, reason)) = approval_rejection(approval) {
                if conn.close_reason().is_none() {
                    conn.close(code.into(), reason.as_bytes());
                }
                bail!(reason);
            }
            require_unlocked(conn, "post-consent", crate::wayland::unlocked().await)?;
        }
    }
    if !hello.vdisplay.read_only && !can_control {
        send.write_all(
            &Msg::HostNotice {
                message: "View only: this desktop does not grant keyboard and pointer control."
                    .into(),
            }
            .encode(),
        )
        .await.inspect_err(setup_failed)?;
    }
    ensure!(conn.close_reason().is_none(), "desktop session closed before stream");
    let allow_privacy = auto_accept && control && crate::privacy::available();
    let auto_privacy = allow_privacy && hello.vdisplay.auto_privacy;
    let privacy = Arc::new(crate::privacy::BacklightPrivacy::default());
    let lock_on_disconnect = Arc::new(AtomicBool::new(false));
    let result = stream(
        &lease,
        send,
        recv,
        hello.quality,
        hello.caps,
        allow_lock_wait,
        allow_privacy,
        auto_privacy,
        privacy.clone(),
        lock_on_disconnect.clone(),
        key_path,
        Access {
            display,
            control,
            clipboard,
            #[cfg(feature = "wayland-host")]
            portal_lease,
        },
    )
    .await;
    let was_privacy = privacy.is_active().await;
    let taken_over = sessions::take_taken_over(conn);
    let other_desktop = sessions::SESSIONS.lock().unwrap().contains_window(&device.to_string(), false);
    if should_lock_on_disconnect(
        allow_lock_wait,
        lock_on_disconnect.load(Ordering::Acquire),
        was_privacy,
        taken_over,
        other_desktop,
        result.is_ok(),
    ) {
        if let Err(e) = crate::wayland::lock_session().await {
            crate::log!("privacy: lock-on-disconnect failed: {e:#}");
        } else if was_privacy {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    if was_privacy {
        privacy.disable().await;
    }
    if let Err(ref e) = result
        && conn.close_reason().is_none()
    {
        let msg = format!("{e:#}");
        let end = msg.floor_char_boundary(msg.len().min(200));
        let code = if e.is::<crate::wayland::Locked>() {
            net::CLOSE_LOCKED
        } else {
            proto::CLOSE_CAPTURE_FAILED
        };
        conn.close(code.into(), msg[..end].as_bytes());
    }
    result
}

struct Access {
    display: Display,
    control: bool,
    clipboard: bool,
    #[cfg(feature = "wayland-host")]
    portal_lease: Option<Arc<crate::wayland::portal::ViewerLease>>,
}

/// Runtime capability may be narrower than the requested grant. It can only
/// shrink during this connection; a later upgrade needs a fresh consent flow.
#[derive(Clone)]
pub struct InputGate {
    clip_sync: Arc<AtomicBool>,
    files: Arc<std::sync::Mutex<FileEpoch>>,
    control: Arc<AtomicBool>,
    response: mpsc::Sender<Msg>,
}

impl InputGate {
    #[cfg(test)]
    pub fn new(control: bool, response: mpsc::Sender<Msg>) -> Self {
        Self {
            files: Arc::default(),
            clip_sync: Arc::new(AtomicBool::new(true)),
            control: Arc::new(AtomicBool::new(control)),
            response,
        }
    }

    fn enabled(&self) -> bool {
        self.control.load(Ordering::Acquire)
    }

    fn clipboard_enabled(&self) -> bool {
        self.enabled() && self.clip_sync.load(Ordering::Acquire)
    }

    #[cfg(any(feature = "wayland-host", test))]
    pub fn view_only(&self) {
        if self.control.swap(false, Ordering::AcqRel) {
            self.files.lock().unwrap().revoke();
            self.reject("View only: the portal did not grant keyboard and pointer control.".into());
        }
    }

    pub fn reject(&self, message: String) {
        let _ = self.response.try_send(Msg::HostNotice { message });
    }
}

struct Channels {
    away: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    input: InputSender,
    output: Arc<OutputFence>,
    gate: InputGate,
    response: mpsc::Sender<Msg>,
    quality: watch::Sender<media::Settings>,
    key: Arc<AtomicBool>,
    key_wake: Arc<tokio::sync::Notify>,
    audio: watch::Sender<proto::AudioCfg>,
    audio_wanted: AtomicBool,
    clips: watch::Sender<Option<share::Decision>>,
    clip_transfers: mpsc::Sender<share::Transfer>,
    allow_lock_wait: bool,
    allow_privacy: bool,
    privacy: Arc<crate::privacy::BacklightPrivacy>,
    lock_on_disconnect: Arc<AtomicBool>,
    locked: Arc<AtomicBool>,
    unlock_busy: Arc<AtomicBool>,
    key_path: std::path::PathBuf,
}

fn should_lock_on_disconnect(
    allow_lock_wait: bool,
    lock_on_disconnect: bool,
    was_privacy: bool,
    taken_over: bool,
    other_desktop: bool,
    session_ok: bool,
) -> bool {
    if !allow_lock_wait || taken_over || other_desktop {
        return false;
    }
    was_privacy || (lock_on_disconnect && session_ok)
}

async fn x11_blanked(display: Display) -> bool {
    matches!(display, Display::X11)
        && tokio::task::spawn_blocking(crate::x11::is_blanked)
            .await
            .unwrap_or(false)
}

async fn effective_state(login: &crate::wayland::Login, display: Display) -> Result<crate::wayland::SessionState> {
    match login.state().await? {
        crate::wayland::SessionState::Unlocked if x11_blanked(display).await => {
            Ok(crate::wayland::SessionState::Blanked)
        }
        other => Ok(other),
    }
}

async fn effective_session_state(display: Display) -> Result<crate::wayland::SessionState> {
    effective_state(&crate::wayland::Login::connect().await?, display).await
}

async fn wake_blanked_session(display: Display) -> bool {
    crate::power::wake_display_async().await;
    let Ok(login) = crate::wayland::Login::connect().await else { return false };
    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(150)).await;
        match effective_state(&login, display).await {
            Ok(crate::wayland::SessionState::Unlocked) => return true,
            Ok(crate::wayland::SessionState::Blanked) => {}
            Ok(crate::wayland::SessionState::Locked | crate::wayland::SessionState::Inactive)
            | Err(_) => return false,
        }
    }
    false
}

async fn session_locked_or_blanked(display: Display) -> bool {
    let Ok(login) = crate::wayland::Login::connect().await else { return false };
    for i in 0..4 {
        if i > 0 {
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        match effective_state(&login, display).await {
            Ok(crate::wayland::SessionState::Locked | crate::wayland::SessionState::Blanked) => {
                return true;
            }
            Ok(crate::wayland::SessionState::Unlocked) => {}
            Ok(crate::wayland::SessionState::Inactive) | Err(_) => return false,
        }
    }
    false
}

async fn wait_unlocked(
    response: &mpsc::Sender<Msg>,
    gate: &InputGate,
    locked: &Arc<AtomicBool>,
    display: Display,
) -> Result<()> {
    locked.store(true, Ordering::Release);
    let mut can = gate.enabled() && crate::unlock::helper_available();
    response.send(Msg::Hint { what: proto::HINT_LOCKED }).await?;
    response.send(Msg::LockState { locked: true, can_unlock: can }).await?;
    let login = crate::wayland::Login::connect().await?;
    let mut poll = tokio::time::interval(Duration::from_millis(150));
    let mut tried_wake = false;
    poll.tick().await;
    loop {
        poll.tick().await;
        match effective_state(&login, display).await? {
            crate::wayland::SessionState::Unlocked => {
                locked.store(false, Ordering::Release);
                AUTO_ATTEMPTED_WHILE_LOCKED.store(false, Ordering::Release);
                crate::power::wake_display_async().await;
                login.wait_display_ready().await;
                let _ = response.send(Msg::Hint { what: proto::HINT_NONE }).await;
                let _ = response.send(Msg::LockState { locked: false, can_unlock: can }).await;
                return Ok(());
            }
            crate::wayland::SessionState::Blanked => {
                if !tried_wake && crate::power::wake_on_connect() {
                    tried_wake = true;
                    crate::power::wake_display_async().await;
                }
            }
            crate::wayland::SessionState::Locked => tried_wake = false,
            crate::wayland::SessionState::Inactive => {
                if can {
                    can = false;
                    let _ = response.send(Msg::LockState { locked: true, can_unlock: false }).await;
                }
            }
        }
    }
}

fn retry_empty_x11_output(display: Display, retries: &mut u8, ready: bool, error: &anyhow::Error) -> bool {
    if display == Display::X11 && *retries > 0 && !ready && error.root_cause().to_string() == "no active RandR outputs" {
        *retries -= 1;
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
async fn run_media(
    lease: &Lease,
    access: &Access,
    allow_lock_wait: bool,
    caps: u8,
    tx: &Arc<VideoTx>,
    key: &Arc<AtomicBool>,
    key_wake: &Arc<tokio::sync::Notify>,
    ready: &Arc<AtomicBool>,
    gate: &InputGate,
    response: &mpsc::Sender<Msg>,
    cursor_tx: &watch::Sender<CursorSync>,
    updates: &watch::Receiver<media::Settings>,
    observed_gen: &Arc<AtomicU64>,
    local_clip_tx: &mpsc::Sender<LocalClip>,
    input_rx: InputReceiver,
    mut send_clip: Option<mpsc::Receiver<ClipboardWrite>>,
    locked: &Arc<AtomicBool>,
    privacy: &Arc<crate::privacy::BacklightPrivacy>,
) -> Result<()> {
    struct CloseSession<'a>(&'a InputReceiver);
    impl Drop for CloseSession<'_> {
        fn drop(&mut self) { self.0.close_session(); }
    }
    let _close_session = CloseSession(&input_rx);
    let _awake = crate::power::Awake::enter();
    let target_fps = Arc::new(AtomicU32::new(60));
    let mut randr_retries = 0u8;
    loop {
        #[cfg(feature = "wayland-host")]
        let mut prechecked_login = None;
        if allow_lock_wait {
            let login = crate::wayland::Login::connect().await?;
            match effective_state(&login, access.display).await? {
                crate::wayland::SessionState::Unlocked => {
                    locked.store(false, Ordering::Release);
                    AUTO_ATTEMPTED_WHILE_LOCKED.store(false, Ordering::Release);
                    #[cfg(feature = "wayland-host")]
                    if matches!(access.display, Display::Wayland) {
                        prechecked_login = Some(login);
                    }
                }
                crate::wayland::SessionState::Blanked => {
                    if crate::power::wake_on_connect() && wake_blanked_session(access.display).await {
                        locked.store(false, Ordering::Release);
                        AUTO_ATTEMPTED_WHILE_LOCKED.store(false, Ordering::Release);
                        randr_retries = 3;
                        privacy.reapply_if_active().await;
                        key.store(true, Ordering::Release);
                    } else {
                        ready.store(false, Ordering::Release);
                        wait_unlocked(response, gate, locked, access.display).await?;
                        randr_retries = 3;
                        privacy.reapply_if_active().await;
                        key.store(true, Ordering::Release);
                    }
                }
                crate::wayland::SessionState::Locked => {
                    ready.store(false, Ordering::Release);
                    wait_unlocked(response, gate, locked, access.display).await?;
                    randr_retries = 3;
                    privacy.reapply_if_active().await;
                    key.store(true, Ordering::Release);
                }
                crate::wayland::SessionState::Inactive => {
                    return Err(anyhow::Error::new(crate::wayland::Locked("desktop session inactive")));
                }
            }
        }
        let (frame_tx, frames) = mpsc::channel(2);
        let pause = tx.clone();
        let (frame_tx, recycle) = CaptureSink::new(frame_tx, move || pause.is_paused());
        input_rx.reopen_attempt();
        let capture_input = input_rx.clone();
        let (attempt_clip_tx, attempt_clip_rx) = if send_clip.is_some() {
            let (tx, rx) = mpsc::channel(4);
            (Some(tx), Some(rx))
        } else {
            (None, None)
        };
        let display = access.display;
        let control = access.control;
        let stopped = lease.stopped.clone();
        let clip_ready = ready.clone();
        let capture_fps = target_fps.clone();
        let capture_key = key.clone();
        let retry = Arc::new(AtomicBool::new(false));
        let capture_retry = retry.clone();
        let mut capture_settings = updates.clone();
        #[cfg(feature = "wayland-host")]
        let gate_c = gate.clone();
        #[cfg(feature = "wayland-host")]
        let portal_lease_c = access.portal_lease.clone();
        let local_clip_c = local_clip_tx.clone();
        let observed_c = observed_gen.clone();
        let report_c = response.clone();
        let cursor_c = cursor_tx.clone();
        let capture = tokio::task::spawn_blocking(move || match display {
            #[cfg(not(feature = "wayland-host"))]
            Display::Wayland => unreachable!("Wayland hosting rejected before consent"),
            #[cfg(feature = "wayland-host")]
            Display::Wayland => crate::wayland::run(
                control,
                frame_tx,
                capture_input,
                stopped,
                attempt_clip_rx,
                local_clip_c,
                gate_c,
                cursor_c,
                capture_fps,
                capture_key,
                portal_lease_c,
                prechecked_login,
            ),
            Display::X11 => crate::x11::run(
                control,
                control && (caps & proto::CAN_LOCK_KEYS != 0),
                frame_tx,
                capture_input,
                stopped,
                attempt_clip_rx,
                local_clip_c,
                observed_c,
                clip_ready,
                report_c,
                cursor_c,
                capture_fps,
                move || {
                    let retry = capture_retry.swap(false, Ordering::AcqRel);
                    let changed = capture_settings.borrow_and_update().has_changed();
                    retry || changed || capture_key.load(Ordering::Acquire)
                },
            ),
        });
        let encoder = media::Video {
            caps,
            target_fps: target_fps.clone(),
            tx: tx.clone(),
            key: key.clone(),
            key_wake: key_wake.clone(),
            ready: ready.clone(),
            output: lease.output.clone(),
            response: response.clone(),
        };
        let updates_c = updates.clone();
        let video = tokio::task::spawn_blocking(move || encoder.run(frames, updates_c, recycle, &retry));
        let workers = media_workers(capture, video);
        tokio::pin!(workers);
        let step = loop {
            tokio::select! {
                biased;
                res = &mut workers => break res,
                clip = async { send_clip.as_mut().unwrap().recv().await }, if send_clip.is_some() => match clip {
                    Some(item) => {
                        if let Some(tx) = &attempt_clip_tx {
                            let _ = tx.send(item).await;
                        }
                    }
                    None => send_clip = None,
                },
            }
        };
        match step {
            Err(e) if access.display == Display::X11
                && e.root_cause().to_string() == "Xorg monitor layout changed; authorize a new session" =>
            {
                return Err(e);
            }
            Err(e) if lease.conn.close_reason().is_none()
                && retry_empty_x11_output(access.display, &mut randr_retries, ready.load(Ordering::Acquire), &e) =>
            {
                tokio::time::sleep(Duration::from_millis(300)).await;
                lease.stopped.store(false, Ordering::Release);
                // The next attempt checks logind again before opening X11.
            }
            Err(e)
                if allow_lock_wait
                    && lease.conn.close_reason().is_none()
                    && (e.is::<crate::wayland::Locked>()
                        || session_locked_or_blanked(access.display).await) =>
            {
                // The lock can clear before the next iteration samples logind.
                randr_retries = 3;
                lease.stopped.store(false, Ordering::Release);
                ready.store(false, Ordering::Release);
                continue;
            }
            other => return other,
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn stream(
    lease: &Lease,
    send: SendStream,
    recv: RecvStream,
    quality: Quality,
    caps: u8,
    allow_lock_wait: bool,
    allow_privacy: bool,
    auto_privacy: bool,
    privacy: Arc<crate::privacy::BacklightPrivacy>,
    lock_on_disconnect: Arc<AtomicBool>,
    key_path: std::path::PathBuf,
    access: Access,
) -> Result<()> {
    let conn = &lease.conn;
    let _ = send.set_priority(100);
    let (input, input_rx) = input_channel(64);
    let (clip_tx, clipboard) = mpsc::channel(4);
    let (local_clip_tx, local_clip_rx) = mpsc::channel(4);
    let (clips, decisions) = watch::channel(None);
    let (incoming, transfers) = mpsc::channel(4);
    let (audio, listen) = watch::channel(proto::AudioCfg { enabled: false, ..Default::default() });
    let (response, messages) = mpsc::channel(32);
    let (cursor_tx, cursor_rx) = watch::channel(CursorSync::default());
    let (settings, updates) = watch::channel(media::Settings { quality, ..Default::default() });
    let key = Arc::new(AtomicBool::new(true));
    let key_wake = Arc::new(tokio::sync::Notify::new());
    let tx = VideoTx::start(
        conn.clone(),
        60,
        20e6,
        key.clone(),
        lease.output.clone(),
    );
    let ready = Arc::new(AtomicBool::new(false));
    let gate = InputGate {
        files: lease.files.clone(),
        clip_sync: Arc::new(AtomicBool::new(true)),
        control: Arc::new(AtomicBool::new(access.control)),
        response: response.clone(),
    };
    *FILE_CONTROL.lock().unwrap() = Some((conn.stable_id(), gate.clone(), ready.clone()));
    let (privacy_on, privacy_err) = if auto_privacy {
        match privacy.enable().await {
            Ok(()) => (true, String::new()),
            Err(e) => {
                crate::log!("privacy: auto-enable failed: {e:#}");
                (false, format!("{e:#}"))
            }
        }
    } else {
        (false, String::new())
    };
    let _ = response.try_send(Msg::PrivacyScreenState {
        on: privacy_on,
        error: privacy_err,
        allowed: allow_privacy,
        physical: false,
    });
    let channels = Channels {
        away: Arc::default(),
        ready: ready.clone(),
        input,
        response: response.clone(),
        quality: settings,
        key: key.clone(),
        key_wake: key_wake.clone(),
        audio,
        audio_wanted: AtomicBool::new(false),
        clips,
        clip_transfers: incoming.clone(),
        output: lease.output.clone(),
        gate: gate.clone(),
        allow_lock_wait,
        allow_privacy,
        privacy: privacy.clone(),
        lock_on_disconnect,
        locked: Arc::new(AtomicBool::new(false)),
        unlock_busy: Arc::new(AtomicBool::new(false)),
        key_path,
    };
    let files = (access.control && access.clipboard && matches!(access.display, Display::X11)).then(|| {
        let (conn, away, ready, stopped, gate) = (conn.clone(), channels.away.clone(),
            ready.clone(), lease.stopped.clone(), gate.clone());
        FileAccess {
            active: Arc::new(move || conn.close_reason().is_none() && !away.load(Ordering::Acquire)
                && ready.load(Ordering::Acquire) && !stopped.load(Ordering::Acquire) && gate.clipboard_enabled()),
            output: lease.output.clone(),
            epoch: lease.files.clone(),
        }
    });
    let local_gen = lease.files.lock().unwrap().local_gen.clone();
    let observed_gen = local_gen.clone();
    // Fence the first frame before either worker can run on a public path.
    let public_since = if net::selected_path_kind_rtt(conn).0 == net::PathKind::Public {
        let hold = lease.output.hold_output();
        tx.paused.store(true, Ordering::Release);
        response.try_send(Msg::Paused { on: true })?;
        Some((tokio::time::Instant::now(), hold))
    } else { None };
    let send_clip = access.clipboard.then_some(clipboard);
    tokio::select! {
        biased;
        _ = conn.closed() => Ok(()),
        result = run_media(
            lease,
            &access,
            allow_lock_wait,
            caps,
            &tx,
            &key,
            &key_wake,
            &ready,
            &gate,
            &response,
            &cursor_tx,
            &updates,
            &observed_gen,
            &local_clip_tx,
            input_rx,
            send_clip,
            &channels.locked,
            &privacy,
        ) => result,
        result = supervise(conn, &channels, &tx, public_since) => result,
        result = receive(recv, &access, &channels, &tx) => result,
        result = transmit(send, messages, cursor_rx, &tx) => result,
        result = share::audio(conn, &channels, listen, tx.audio_red_level()) => result,
        result = share::file_streams(conn, files.as_ref()) => result,
        result = share::incoming(conn, decisions, incoming, access.clipboard, &channels.gate, files.as_ref()) => result,
        result = share::clipboard(conn, &channels, transfers, clip_tx, local_clip_rx, local_gen, files.as_ref()), if access.clipboard => result,
    }
}

// Either worker can see channel EOF before the other worker's actual error
// reaches its JoinHandle. Only an error is terminal on its own.
async fn media_workers(
    mut capture: tokio::task::JoinHandle<Result<()>>,
    mut video: tokio::task::JoinHandle<Result<()>>,
) -> Result<()> {
    tokio::select! {
        biased;
        result = &mut video => { result??; capture.await? }
        result = &mut capture => {
            let res = result?;
            if res.as_ref().is_err_and(|e| e.is::<crate::wayland::Locked>()) {
                let _ = video.await;
                return res;
            }
            res?;
            video.await?
        }
    }
}

const PAUSE_LIMIT: Duration = Duration::from_secs(10);

fn pause_for_path(kind: net::PathKind, paused: bool) -> bool {
    // Losing path selection while paused doesn't start a new grace period.
    kind == net::PathKind::Public || (paused && kind == net::PathKind::None)
}

async fn supervise(
    conn: &Connection,
    ch: &Channels,
    tx: &VideoTx,
    mut since: Option<(tokio::time::Instant, OutputHold)>,
) -> Result<()> {
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    let mut notice = None;
    loop {
        tick.tick().await;
        let kind = net::selected_path_kind_rtt(conn).0;
        let public = pause_for_path(kind, since.is_some());
        let away = ch.away.load(Ordering::Acquire);
        match (public, since.as_mut()) {
            (true, None) => {
                let hold = ch.output.hold_output();
                ch.gate.files.lock().unwrap().revoke();
                tx.paused.store(true, Ordering::Release);
                ch.input.push_release_all();
                since = Some((tokio::time::Instant::now(), hold));
                notice = Some(true);
            }
            (true, Some((start, _))) if away => *start = tokio::time::Instant::now(),
            (true, Some((start, _))) if start.elapsed() >= PAUSE_LIMIT => {
                if let Some((_, hold)) = since.take() { hold.fail_close(); }
                conn.close(net::CLOSE_NO_DIRECT.into(), b"no direct path");
                bail!("no direct path after 10s");
            }
            (false, Some(_)) => {
                let (_, hold) = since.take().unwrap();
                ch.key.store(true, Ordering::Release);
                ch.key_wake.notify_one();
                ch.gate.files.lock().unwrap().revoke();
                hold.commit_advance();
                tx.paused.store(away, Ordering::Release);
                notice = Some(false);
            }
            _ => {}
        }
        // The control stream can stall longer than the public-path budget.
        // Retry a full queue on the next tick without stopping the path watch.
        if let Some(on) = notice {
            match ch.response.try_send(Msg::Paused { on }) {
                Ok(()) => notice = None,
                Err(mpsc::error::TrySendError::Full(_)) => {}
                Err(mpsc::error::TrySendError::Closed(_)) => bail!("control stream closed"),
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum CursorShape {
    Hidden,
    Visible { hash: u64, image: Arc<proto::CursorImage> },
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CursorSync {
    pub monitors: Option<(u32, u32)>,
    pub shape: Option<CursorShape>,
    pub shape_seq: u64,
    pub pos: Option<Option<(u16, u16)>>,
    pub pos_seq: u64,
}

async fn write_msg(send: &mut SendStream, _tx: &VideoTx, msg: &Msg) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(30), send.write_all(&msg.encode())).await??;
    Ok(())
}

async fn transmit(
    mut send: SendStream,
    mut rx: mpsc::Receiver<Msg>,
    mut cursor: watch::Receiver<CursorSync>,
    tx: &VideoTx,
) -> Result<()> {
    let mut stats = tokio::time::interval(Duration::from_secs(1));
    stats.tick().await;
    let mut sent_monitors: Option<(u32, u32)> = None;
    let mut sent_shape_seq: u64 = 0;
    let mut sent_pos_seq: u64 = 0;
    let mut ids: std::collections::HashMap<u64, (u32, u64)> = std::collections::HashMap::new();
    let mut next_id: u32 = 1;
    let mut tick: u64 = 0;
    loop {
        tokio::select! {
            Some(msg) = rx.recv() => write_msg(&mut send, tx, &msg).await?,
            Ok(()) = cursor.changed() => {
                let snap = cursor.borrow_and_update().clone();
                if let Some((w, h)) = snap.monitors
                    && sent_monitors != Some((w, h))
                {
                    let mon = proto::MonitorDesc {
                        name: "Display".into(),
                        id: "linux-0".into(),
                        width: w,
                        height: h,
                        primary: true,
                        ..Default::default()
                    };
                    write_msg(&mut send, tx, &Msg::Monitors { list: vec![mon], current: 0 }).await?;
                    sent_monitors = Some((w, h));
                }
                if snap.shape_seq != sent_shape_seq {
                    if let Some(shape) = snap.shape {
                        match shape {
                            CursorShape::Hidden => {
                                write_msg(&mut send, tx, &Msg::CursorHidden).await?;
                            }
                            CursorShape::Visible { hash, image } => {
                                tick += 1;
                                if let Some(entry) = ids.get_mut(&hash) {
                                    entry.1 = tick;
                                    let id = entry.0;
                                    write_msg(&mut send, tx, &Msg::CursorUse { id }).await?;
                                } else {
                                    let id = next_id;
                                    write_msg(&mut send, tx, &Msg::CursorShape { id, image: (*image).clone() }).await?;
                                    if ids.len() >= 256
                                        && let Some(old) = ids.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| *k)
                                    {
                                        ids.remove(&old);
                                    }
                                    next_id = next_id.wrapping_add(1).max(1);
                                    ids.insert(hash, (id, tick));
                                }
                            }
                        }
                    }
                    sent_shape_seq = snap.shape_seq;
                }
                if snap.pos_seq != sent_pos_seq {
                    if let Some(pos) = snap.pos {
                        let msg = match pos {
                            Some((x, y)) => Msg::CursorPos { visible: true, x, y },
                            None => Msg::CursorPos { visible: false, x: 0, y: 0 },
                        };
                        write_msg(&mut send, tx, &msg).await?;
                    }
                    sent_pos_seq = snap.pos_seq;
                }
            }
            _ = stats.tick() => {
                write_msg(&mut send, tx, &Msg::Stats(tx.take_stats())).await?;
            }
        }
    }
}

fn printable(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| (b' '..=b'~').contains(&b))
}

impl Channels {
    fn permitted(&self, generation: u64) -> bool {
        self.gate.enabled() && self.ready.load(Ordering::Acquire) && self.output.permits(generation)
    }
}

struct InputAgeState {
    epoch: Instant,
    guard: crate::input_guard::InputGuard,
    verdict: crate::input_guard::InputVerdict,
}

impl InputAgeState {
    fn new() -> Self {
        Self {
            epoch: Instant::now(),
            guard: crate::input_guard::InputGuard::new(),
            verdict: crate::input_guard::InputVerdict::Accept,
        }
    }

    fn reset(&mut self) {
        self.guard = crate::input_guard::InputGuard::new();
        self.verdict = crate::input_guard::InputVerdict::Accept;
    }

    fn accepted(&self) -> bool {
        matches!(self.verdict, crate::input_guard::InputVerdict::Accept)
    }
}

async fn receive(
    mut recv: RecvStream,
    access: &Access,
    ch: &Channels,
    tx: &VideoTx,
) -> Result<()> {
    let mut age = InputAgeState::new();
    loop {
        handle_with_guard(read_msg(&mut recv).await?, access, ch, tx, &mut age).await?;
    }
}

fn normalize_ime_up(msg: Msg) -> Msg {
    match msg {
        Msg::ImeTapUp { .. } => Msg::MouseButton { button: 0, down: false },
        other => other,
    }
}

#[cfg(test)]
async fn handle(
    msg: Msg,
    access: &Access,
    ch: &Channels,
    tx: &VideoTx,
) -> Result<()> {
    let mut age = InputAgeState::new();
    handle_with_guard(msg, access, ch, tx, &mut age).await
}

async fn handle_with_guard(
    msg: Msg,
    access: &Access,
    ch: &Channels,
    tx: &VideoTx,
    age: &mut InputAgeState,
) -> Result<()> {
    let msg = normalize_ime_up(msg);
    let generation = ch.output.generation();
    let active = !tx.is_paused() && ch.permitted(generation);
    match msg {
        Msg::Ping { t_us } => ch.response.send(Msg::Pong { t_us }).await?,
        Msg::InputTick { ms } => {
            let recv_ms = age.epoch.elapsed().as_millis() as u64;
            age.verdict = age.guard.check(ms, recv_ms);
            if matches!(age.verdict, crate::input_guard::InputVerdict::Drop { release_all: true }) {
                crate::log!("stale input (>2 s late): dropping buffered events and releasing held keys");
                if active {
                    ch.input.push_release_all();
                }
            }
        }
        Msg::NeedKey { epoch } => {
            tx.on_need_key(epoch);
            if ch.key.load(Ordering::Acquire) {
                ch.key_wake.notify_one();
            }
        }
        Msg::SetCodec { hevc, yuv444, epoch } => {
            ch.quality.send_if_modified(|s| s.codec.update(hevc, yuv444, epoch));
        }
        Msg::Quality(q) => {
            ch.quality.send_modify(|s| s.quality = q);
        }
        Msg::Throttle { fps } => {
            let away = fps == proto::THROTTLE_AWAY;
            let cap = if away { 0 } else { fps };
            ch.quality.send_if_modified(|s| {
                if s.throttle_fps == cap {
                    return false;
                }
                s.throttle_fps = cap;
                true
            });
            let was_away = {
                let mut epoch = ch.gate.files.lock().unwrap();
                let prev = ch.away.swap(away, Ordering::AcqRel);
                if prev != away { epoch.revoke(); }
                prev
            };
            tx.paused.store(away || !ch.output.permits(generation), Ordering::Release);
            if away {
                ch.audio.send_modify(|cfg| cfg.enabled = false);
                if active {
                    ch.input.push_release_all();
                }
            } else {
                if was_away {
                    age.reset();
                }
                ch.key.store(true, Ordering::Release);
                ch.key_wake.notify_one();
                if ch.gate.enabled() && ch.audio_wanted.load(Ordering::Acquire) {
                    ch.audio.send_modify(|cfg| cfg.enabled = true);
                }
            }
        }
        Msg::Audio(cfg) => {
            let want = ch.gate.enabled() && cfg.enabled;
            ch.audio_wanted.store(want, Ordering::Release);
            ch.audio.send_replace(proto::AudioCfg {
                enabled: want && !ch.away.load(Ordering::Acquire),
                ..cfg
            });
        }
        Msg::SetClipboardSync { enabled } => {
            if ch.gate.clip_sync.swap(enabled, Ordering::AcqRel) && !enabled {
                ch.gate.files.lock().unwrap().revoke();
                ch.clips.send_modify(|d| {
                    if let Some(d) = d { d.allowed = false; }
                });
            }
        }
        Msg::ClipOffer {
            seq,
            seen,
            format,
            bytes,
        } => {
            let offer = (seq, seen, format, bytes as usize);
            // A late duplicate must not revive a superseded or rejected offer.
            if ch.clips.borrow().is_some_and(|last| last.offer.0 >= seq) {
                return Ok(());
            }
            let files_allowed = matches!(access.display, Display::X11) && access.control;
            let enabled = ch.gate.clip_sync.load(Ordering::Acquire);
            let reason = if !enabled {
                None // An off preference is not a rejected permission request.
            } else if !active || !access.clipboard {
                Some("Clipboard is paused or not authorized.")
            } else if seq == 0 {
                Some("Invalid clipboard sequence.")
            } else if share::supported(offer, files_allowed) {
                None
            } else {
                use rc_viewer::clipboard::{FORMAT_FILES, FORMAT_TEXT};
                Some(match format {
                    FORMAT_FILES if !files_allowed => "Wayland clipboard sharing supports text only.",
                    FORMAT_FILES => "Invalid file list size (expected 26 bytes to 64 MiB).",
                    FORMAT_TEXT => "Clipboard text must be between 1 byte and 1 MiB.",
                    _ => "Unsupported clipboard format.",
                })
            };
            ch.clips.send_replace(Some(share::Decision {
                offer, allowed: enabled && reason.is_none(), generation,
                file_gen: ch.gate.files.lock().unwrap().generation,
            }));
            if let Some(reason) = reason {
                ch.gate.reject(reason.into());
            }
        }
        Msg::ClipText { seq, seen, text } => {
            let offer = (seq, seen, rc_viewer::clipboard::FORMAT_TEXT, text.len());
            // A late duplicate must not revive a superseded or rejected offer.
            if ch.clips.borrow().is_some_and(|last| last.offer.0 >= seq) {
                return Ok(());
            }
            let enabled = ch.gate.clip_sync.load(Ordering::Acquire);
            let reason = if !enabled {
                None
            } else if !active || !access.clipboard {
                Some("Clipboard is paused or not authorized.")
            } else if seq == 0 {
                Some("Invalid clipboard sequence.")
            } else if text.is_empty()
                || text.len() > rc_proto::proto::MAX_CLIP_TEXT_BYTES
                || text.as_bytes().contains(&0)
            {
                Some("Clipboard text must be between 1 byte and 64 KiB without NUL bytes.")
            } else {
                None
            };
            let allowed = enabled && reason.is_none();
            let decision = share::Decision {
                offer,
                allowed,
                generation,
                file_gen: ch.gate.files.lock().unwrap().generation,
            };
            ch.clips.send_replace(Some(decision));
            if let Some(reason) = reason {
                ch.gate.reject(reason.into());
            } else if allowed {
                let _ = ch.clip_transfers.try_send(share::Transfer::text(decision, text));
            }
        }
        Msg::SetPrivacyScreen { on, .. } => {
            if !on {
                ch.privacy.disable().await;
                let _ = ch.response.send(Msg::PrivacyScreenState {
                    on: false,
                    error: String::new(),
                    allowed: ch.allow_privacy && ch.gate.enabled(),
                    physical: false,
                }).await;
            } else if !ch.allow_privacy || !ch.gate.enabled() {
                let _ = ch.response.send(Msg::PrivacyScreenState {
                    on: false,
                    error: crate::i18n::tr("当前会话不支持隐私屏", "Privacy screen is not available in this session").into(),
                    allowed: false,
                    physical: false,
                }).await;
            } else {
                let (active, error) = match ch.privacy.enable().await {
                    Ok(()) => (true, String::new()),
                    Err(e) => {
                        crate::log!("privacy: enable failed: {e:#}");
                        (false, format!("{e:#}"))
                    }
                };
                let _ = ch.response.send(Msg::PrivacyScreenState {
                    on: active,
                    error,
                    allowed: true,
                    physical: false,
                }).await;
            }
        }
        Msg::SetLockOnDisconnect { on } => {
            if ch.allow_lock_wait {
                ch.lock_on_disconnect.store(on, Ordering::Release);
                crate::log!("privacy: lock-on-disconnect set to {on}");
            }
        }
        Msg::OpenFileTransferDir => {
            if access.control {
                let key_path = ch.key_path.clone();
                tokio::task::spawn_blocking(move || {
                    if let Err(e) = crate::files::open_host_transfer_dir(false, Some(&key_path)) {
                        crate::log!("files: open transfer dir failed: {e:#}");
                    }
                });
            }
        }
        Msg::TextInput { ref text } if !printable(text) => {
            if age.accepted() {
                ch.gate.reject(
                    "Linux text input only accepts printable ASCII; the entire text was rejected."
                        .into(),
                );
            }
        }
        Msg::Unlock { mut secret, auto, .. } => {
            if !ch.allow_lock_wait || !ch.gate.enabled() {
                crate::unlock::wipe_string(&mut secret);
                ch.response.send(Msg::UnlockResult { ok: false, reason: proto::UNLOCK_DISABLED }).await?;
            } else if !ch.locked.load(Ordering::Acquire) {
                crate::unlock::wipe_string(&mut secret);
                ch.response.send(Msg::UnlockResult { ok: true, reason: proto::UNLOCK_NOT_LOCKED }).await?;
            } else if (auto && AUTO_ATTEMPTED_WHILE_LOCKED.load(Ordering::Acquire))
                || ch.unlock_busy.swap(true, Ordering::AcqRel)
            {
                crate::unlock::wipe_string(&mut secret);
                ch.response.send(Msg::UnlockResult { ok: false, reason: proto::UNLOCK_RATE_LIMITED }).await?;
            } else {
                let response = ch.response.clone();
                let busy = ch.unlock_busy.clone();
                let locked = ch.locked.clone();
                tokio::spawn(async move {
                    let reason = tokio::task::spawn_blocking(move || {
                        let code = crate::unlock::request_unlock(&secret);
                        crate::unlock::wipe_string(&mut secret);
                        code
                    })
                    .await
                    .unwrap_or(proto::UNLOCK_DISABLED);
                    busy.store(false, Ordering::Release);
                    let ok = reason == proto::UNLOCK_OK;
                    if ok {
                        AUTO_ATTEMPTED_WHILE_LOCKED.store(false, Ordering::Release);
                    } else if auto {
                        AUTO_ATTEMPTED_WHILE_LOCKED.store(true, Ordering::Release);
                    }
                    if reason == proto::UNLOCK_DISABLED && locked.load(Ordering::Acquire) {
                        let _ = response.send(Msg::LockState { locked: true, can_unlock: false }).await;
                    }
                    let _ = response.send(Msg::UnlockResult { ok, reason }).await;
                });
            }
        }
        Msg::LockKeys { .. } if active && age.accepted() && matches!(access.display, Display::X11) => {
            ch.input.send_event(generation, msg, |g| ch.permitted(g)).await?
        }
        Msg::MouseMove { .. }
        | Msg::MouseButton { .. }
        | Msg::MouseDelta { .. }
        | Msg::Wheel { .. }
        | Msg::Magnify { .. }
        | Msg::Key { .. }
        | Msg::TextInput { .. }
            if active && age.accepted() =>
        {
            ch.input.send_event(generation, msg, |g| ch.permitted(g)).await?
        }
        Msg::ReleaseAll if active => {
            ch.input.send_event(generation, msg, |g| ch.permitted(g)).await?
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
pub(crate) use tests::test_pair;

#[cfg(test)]
#[path = "clipfiles_transport_tests.rs"]
mod clipfiles_transport_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_desktop_prompt_distinguishes_display_and_privilege() {
        for control in [false, true] {
            assert_ne!(Display::Wayland.question(control, true), Display::X11.question(control, true));
            assert_ne!(Display::Wayland.question(control, true), Display::Wayland.question(control, false));
            assert_ne!(Display::X11.question(control, true), Display::X11.question(control, false));
        }
    }

    #[test]
    fn only_empty_post_unlock_x11_start_has_a_retry_budget() {
        let empty = anyhow::anyhow!("no active RandR outputs");
        let layout = anyhow::anyhow!("Xorg monitor layout changed; authorize a new session");
        let mut budget = 3;
        assert!(!retry_empty_x11_output(Display::Wayland, &mut budget, false, &empty));
        assert!(!retry_empty_x11_output(Display::X11, &mut budget, true, &empty));
        assert!(!retry_empty_x11_output(Display::X11, &mut budget, false, &layout));
        for left in [2, 1, 0] {
            assert!(retry_empty_x11_output(Display::X11, &mut budget, false, &empty));
            assert_eq!(budget, left);
        }
        assert!(!retry_empty_x11_output(Display::X11, &mut budget, false, &empty));
    }

    #[test]
    fn losing_path_selection_keeps_the_public_pause_until_recovery() {
        use net::PathKind::{Direct, None, Public, Relay};
        let mut paused = false;
        for (kind, expected) in [
            (None, false), (Public, true), (None, true), (Public, true),
            (Direct, false), (None, false), (Public, true), (Relay, false),
        ] {
            paused = pause_for_path(kind, paused);
            assert_eq!(paused, expected, "{kind:?}");
        }
    }

    #[test]
    fn ime_target_normalizes_only_tagged_up() {
        assert!(matches!(normalize_ime_up(Msg::ImeTapUp { seq: 1 }), Msg::MouseButton { button: 0, down: false }));
        assert!(matches!(normalize_ime_up(Msg::MouseButton { button: 1, down: true }), Msg::MouseButton { button: 1, down: true }));
    }

    #[test]
    fn only_explicit_refusal_closes_as_denied() {
        assert_eq!(approval_rejection(Approval::Allowed), None);
        for (answer, expected) in [
            (Approval::Denied, proto::CLOSE_DENIED),
            (Approval::NoAnswer, proto::CLOSE_NO_ANSWER),
            (Approval::Busy, proto::CLOSE_BUSY),
            (Approval::Locked, proto::CLOSE_LOCKED),
        ] {
            assert_eq!(approval_rejection(answer).unwrap().0, expected);
        }
        assert_eq!(
            approval_rejection(Approval::SessionUnavailable),
            Some((proto::CLOSE_CAPTURE_FAILED, "Cannot verify the local graphical session or its lock state.")),
        );
        assert_eq!(
            approval_rejection(Approval::Unavailable),
            Some((proto::CLOSE_CAPTURE_FAILED, "local approval requires the lobby or zenity")),
        );
    }

    #[tokio::test]
    async fn lock_check_distinguishes_inactive_from_unverifiable() -> Result<()> {
        for (result, code, reason, diagnostic) in [
            (Ok(false), net::CLOSE_LOCKED, "desktop locked or inactive", "desktop locked or inactive"),
            (Err(anyhow::anyhow!("logind timeout")), proto::CLOSE_CAPTURE_FAILED, SESSION_UNAVAILABLE,
                "cannot verify desktop lock (post-consent): logind timeout"),
        ] {
            let (_host, _peer, local, remote) = test_pair(Default::default(), Default::default()).await?;
            require_unlocked(&local, "pre-consent", Ok(true))?;
            assert!(local.close_reason().is_none());
            let error = require_unlocked(&local, "post-consent", result).unwrap_err();
            assert_eq!(error.to_string(), diagnostic);
            let closed = tokio::time::timeout(Duration::from_secs(5), remote.closed()).await?;
            let iroh::endpoint::ConnectionError::ApplicationClosed(close) = closed else {
                panic!("expected application close, got {closed:?}");
            };
            assert_eq!(close.error_code.into_inner(), u64::from(code));
            assert_eq!(&close.reason[..], reason.as_bytes());
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_clean_channel_eof_cannot_hide_the_other_worker_failure() {
        for video_fails in [true, false] {
            let (done, eof) = tokio::sync::oneshot::channel();
            let clean = tokio::spawn(async move {
                done.send(()).unwrap();
                Ok(())
            });
            let failed = tokio::spawn(async move {
                eof.await?;
                tokio::task::yield_now().await;
                bail!(if video_fails { "encoder failed" } else { "capture revoked" })
            });
            let result = if video_fails {
                media_workers(clean, failed).await
            } else {
                media_workers(failed, clean).await
            };
            assert_eq!(result.unwrap_err().to_string(), if video_fails { "encoder failed" } else { "capture revoked" });
        }
    }

    #[test]
    fn text_is_validated_as_a_whole_before_delivery() {
        assert!(printable(" C++ @!~"));
        for mixed in ["ok中文", "user😀", "e\u{301}", "line\n", "x\0", "\u{7f}"] {
            assert!(!printable(mixed));
        }
    }

    pub(crate) async fn test_pair(
        sender: iroh::endpoint::QuicTransportConfig,
        receiver: iroh::endpoint::QuicTransportConfig,
    ) -> Result<(iroh::Endpoint, iroh::Endpoint, Connection, Connection)> {
        use iroh::{Endpoint, EndpointAddr, RelayMode, endpoint::presets::Minimal};
        let bind = || Endpoint::builder(Minimal).relay_mode(RelayMode::Disabled)
            .clear_ip_transports().bind_addr("127.0.0.1:0").unwrap();
        let alpn = b"test/desktop";
        let host = bind().alpns(vec![alpn.to_vec()]).transport_config(sender).bind().await?;
        let peer = bind().transport_config(receiver).bind().await?;
        let addr = EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
        let (remote, local) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(peer.connect(addr, alpn), async { host.accept().await.unwrap().await })
        }).await?;
        Ok((host, peer, local?, remote?))
    }

    pub(super) fn test_channels() -> (Channels, InputReceiver) {
        let (input, rx) = input_channel(1);
        let (response, _) = mpsc::channel(2);
        let channels = Channels {
            away: Arc::default(),
            ready: Arc::new(AtomicBool::new(true)),
            input,
            output: Default::default(),
            gate: InputGate::new(true, response.clone()),
            response,
            quality: watch::channel(media::Settings::default()).0,
            key: Default::default(),
            key_wake: Arc::new(tokio::sync::Notify::new()),
            audio: watch::channel(proto::AudioCfg { enabled: false, ..Default::default() }).0,
            audio_wanted: AtomicBool::new(false),
            clips: watch::channel(None).0,
            clip_transfers: mpsc::channel(4).0,
            allow_lock_wait: false,
            allow_privacy: false,
            privacy: Arc::new(crate::privacy::BacklightPrivacy::default()),
            lock_on_disconnect: Arc::new(AtomicBool::new(false)),
            locked: Arc::new(AtomicBool::new(false)),
            unlock_busy: Arc::new(AtomicBool::new(false)),
            key_path: std::path::PathBuf::new(),
        };
        (channels, rx)
    }

    #[test]
    fn lock_on_disconnect_gate_requires_unattended_clean_last_session() {
        assert!(should_lock_on_disconnect(true, true, false, false, false, true));
        assert!(!should_lock_on_disconnect(false, true, false, false, false, true));
        assert!(!should_lock_on_disconnect(true, false, false, false, false, true));
        assert!(!should_lock_on_disconnect(true, true, false, true, false, true));
        assert!(!should_lock_on_disconnect(true, true, false, false, true, true));
        assert!(!should_lock_on_disconnect(true, true, false, false, false, false));
        // Active privacy screen forces lock on disconnect even on unexpected drop,
        // unless taken over or another desktop session exists.
        assert!(should_lock_on_disconnect(true, false, true, false, false, false));
        assert!(!should_lock_on_disconnect(true, false, true, true, false, false));
        assert!(!should_lock_on_disconnect(true, false, true, false, true, false));
        assert!(!should_lock_on_disconnect(false, false, true, false, false, true));
    }

    #[tokio::test]
    async fn set_lock_on_disconnect_respects_allow_lock_wait() -> Result<()> {
        let (mut ch, _rx) = test_channels();
        let access = Access {
            display: Display::X11,
            control: true,
            clipboard: false,
            #[cfg(feature = "wayland-host")]
            portal_lease: None,
        };
        let tx = VideoTx::start(
            test_pair(Default::default(), Default::default()).await?.2,
            60,
            1e6,
            ch.key.clone(),
            ch.output.clone(),
        );
        handle(Msg::SetLockOnDisconnect { on: true }, &access, &ch, &tx).await?;
        assert!(!ch.lock_on_disconnect.load(Ordering::Acquire));
        ch.allow_lock_wait = true;
        handle(Msg::SetLockOnDisconnect { on: true }, &access, &ch, &tx).await?;
        assert!(ch.lock_on_disconnect.load(Ordering::Acquire));
        handle(Msg::SetLockOnDisconnect { on: false }, &access, &ch, &tx).await?;
        assert!(!ch.lock_on_disconnect.load(Ordering::Acquire));
        Ok(())
    }

    #[tokio::test]
    async fn set_privacy_screen_rejected_when_disallowed() -> Result<()> {
        let (ch, _rx) = test_channels();
        let (resp_tx, mut resp_rx) = mpsc::channel(4);
        let mut ch = ch;
        ch.response = resp_tx;
        let access = Access {
            display: Display::X11,
            control: true,
            clipboard: false,
            #[cfg(feature = "wayland-host")]
            portal_lease: None,
        };
        let tx = VideoTx::start(
            test_pair(Default::default(), Default::default()).await?.2,
            60,
            1e6,
            ch.key.clone(),
            ch.output.clone(),
        );
        handle(
            Msg::SetPrivacyScreen { on: true, prefer_physical: false },
            &access,
            &ch,
            &tx,
        )
        .await?;
        let reply = resp_rx.try_recv().expect("expected PrivacyScreenState reply");
        assert!(matches!(reply, Msg::PrivacyScreenState { on: false, allowed: false, physical: false, .. }));
        Ok(())
    }

    #[tokio::test]
    async fn full_input_preserves_click_order_and_releases() -> Result<()> {
        let (ch, rx) = test_channels();
        let generation = ch.output.generation();
        let send = async {
            for msg in [
                Msg::Key { scan: 0x1d, down: true },
                Msg::MouseMove { x: 10, y: 20 },
                Msg::MouseMove { x: 25, y: 50 },
                Msg::MouseButton { button: 0, down: true },
                Msg::MouseDelta { dx: 3, dy: 4 },
                Msg::MouseDelta { dx: 2, dy: -2 },
                Msg::MouseButton { button: 0, down: false },
                Msg::Key { scan: 0x1d, down: false },
                Msg::ReleaseAll,
            ] {
                ch.input.send_event(generation, msg, |g| ch.permitted(g)).await?;
            }
            Ok(())
        };
        let consume = async {
            tokio::task::yield_now().await;
            for expected in [
                Msg::Key {
                    scan: 0x1d,
                    down: true,
                },
                Msg::MouseMove { x: 25, y: 50 },
                Msg::MouseButton {
                    button: 0,
                    down: true,
                },
                Msg::MouseDelta { dx: 5, dy: 2 },
                Msg::MouseButton {
                    button: 0,
                    down: false,
                },
                Msg::Key {
                    scan: 0x1d,
                    down: false,
                },
                Msg::ReleaseAll,
            ] {
                let Some(Input::Event(msg)) = rx.recv().await else {
                    panic!("missing input")
                };
                assert_eq!(msg.encode(), expected.encode());
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(send, consume)
        })
        .await?;
        result
    }

    #[tokio::test]
    async fn pointer_tail_coalesces_only_within_generation_and_without_overflow() -> Result<()> {
        let (tx, rx) = input_channel(206);
        for x in 0..200 {
            tx.send_event(1, Msg::MouseMove { x, y: x }, |_| true).await?;
        }
        for (g, msg) in [
            (2, Msg::MouseMove { x: 3, y: 4 }),
            (2, Msg::MouseDelta { dx: 2, dy: i16::MAX - 1 }),
            (2, Msg::MouseDelta { dx: -1, dy: 1 }),
            (2, Msg::MouseDelta { dx: 5, dy: 1 }), // y overflows: neither axis may merge
            (2, Msg::Key { scan: 1, down: true }),
            (2, Msg::MouseDelta { dx: 1, dy: 2 }),
        ] {
            tx.send_event(g, msg, |_| true).await?;
        }
        for msg in [
            Msg::MouseMove { x: 199, y: 199 },
            Msg::MouseMove { x: 3, y: 4 },
            Msg::MouseDelta { dx: 1, dy: i16::MAX },
            Msg::MouseDelta { dx: 5, dy: 1 },
            Msg::Key { scan: 1, down: true },
            Msg::MouseDelta { dx: 1, dy: 2 },
        ] {
            let Input::Event(actual) = rx.try_recv()? else { panic!("missing event") };
            assert_eq!(actual.encode(), msg.encode());
        }
        assert!(rx.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn urgent_release_trims_only_tail_and_bypasses_full_queue() -> Result<()> {
        let (tx, rx) = input_channel(4);
        for msg in [
            Msg::MouseMove { x: 1, y: 1 }, Msg::MouseButton { button: 0, down: true },
            Msg::MouseMove { x: 2, y: 2 }, Msg::MouseDelta { dx: 3, dy: 3 },
        ] { tx.send_event(1, msg, |_| true).await?; }
        tx.push_release_all();
        assert!(matches!(rx.try_recv(), Ok(Input::Event(Msg::MouseMove { x: 1, y: 1 }))));
        assert!(matches!(rx.try_recv(), Ok(Input::Event(Msg::MouseButton { down: true, .. }))));
        assert!(matches!(rx.try_recv(), Ok(Input::Event(Msg::ReleaseAll))));
        assert!(rx.is_empty());

        let (tx, rx) = input_channel(1);
        tx.send_event(1, Msg::Key { scan: 1, down: true }, |_| true).await?;
        tx.push_release_all();
        assert!(matches!(rx.try_recv(), Ok(Input::Event(Msg::Key { down: true, .. }))));
        assert!(matches!(rx.try_recv(), Ok(Input::Event(Msg::ReleaseAll))));
        Ok(())
    }

    #[tokio::test]
    async fn discard_keeps_pause_and_wakes_backpressured_writer() -> Result<()> {
        let (tx, rx) = input_channel(2);
        let (pause, released) = tokio::sync::oneshot::channel();
        tx.try_send_pause(pause)?;
        tx.send_event(1, Msg::MouseMove { x: 1, y: 1 }, |_| true).await?;
        let send = tx.send_event(1, Msg::MouseButton { button: 0, down: false }, |_| true);
        tokio::pin!(send);
        assert!(futures_util::poll!(&mut send).is_pending());
        rx.discard_queued_events();
        tokio::time::timeout(Duration::from_secs(2), send).await??;
        let Input::Pause(ack) = rx.try_recv()? else { panic!("discard lost pause") };
        ack.send(()).unwrap();
        released.await?;
        assert!(matches!(rx.try_recv(), Ok(Input::Event(Msg::MouseButton { down: false, .. }))));
        assert!(rx.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn cancelled_reader_preserves_event_and_session_close_wakes_peers() -> Result<()> {
        let (tx, rx) = input_channel(1);
        let mut cancelled = Box::pin(rx.recv());
        assert!(futures_util::poll!(&mut cancelled).is_pending());
        tx.push_release_all();
        drop(cancelled);
        assert!(matches!(rx.recv().await, Some(Input::Event(Msg::ReleaseAll))));

        let reader = || {
            let rx = rx.clone();
            let (ready, parked) = tokio::sync::oneshot::channel();
            let task = tokio::spawn(async move {
                ready.send(()).unwrap();
                rx.recv().await.is_none()
            });
            (parked, task)
        };
        let (ready_a, a) = reader();
        let (ready_b, b) = reader();
        ready_a.await?;
        ready_b.await?;
        drop(tx);
        assert!(tokio::time::timeout(Duration::from_secs(2), async { a.await.unwrap() && b.await.unwrap() }).await?);
        Ok(())
    }

    #[tokio::test]
    async fn attempt_close_wakes_blocking_reader_and_reopen_retires_old_writers() -> Result<()> {
        let (tx, rx) = input_channel(1);
        let reader = rx.clone();
        let (done, result) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || done.send(reader.recv_blocking().is_none()).unwrap());
        rx.close_attempt();
        assert!(result.recv_timeout(Duration::from_secs(2))?);
        worker.join().unwrap();
        rx.reopen_attempt();
        tx.push_release_all();
        {
            let old = tx.send_event(1, Msg::Key { scan: 7, down: true }, |_| true);
            tokio::pin!(old);
            assert!(futures_util::poll!(&mut old).is_pending());
            rx.close_attempt();
            rx.reopen_attempt(); // the blocked producer is not polled until after reopen
            old.await?;
        }
        assert!(rx.is_empty() && !rx.is_closed());
        assert!(matches!(rx.recv_blocking_timeout(Duration::ZERO), Err(TryRecvError::Empty)));
        tx.send_event(1, Msg::MouseMove { x: 8, y: 9 }, |_| true).await?;
        assert!(matches!(rx.recv_blocking(), Some(Input::Event(Msg::MouseMove { x: 8, y: 9 }))));
        drop(tx);
        rx.reopen_attempt();
        assert!(matches!(rx.recv_blocking_timeout(Duration::ZERO), Err(TryRecvError::Disconnected)));
        Ok(())
    }

    #[tokio::test]
    async fn blocked_input_cannot_survive_a_consent_barrier() -> Result<()> {
        let (ch, rx) = test_channels();
        let generation = ch.output.generation();
        let send = |g, msg| ch.input.send_event(g, msg, |g| ch.permitted(g));
        send(generation, Msg::ReleaseAll).await?;
        let queued = send(
            generation,
            Msg::Key {
                scan: 1,
                down: true,
            },
        );
        tokio::pin!(queued);
        tokio::select! {
            biased;
            _=&mut queued=>panic!("backpressure did not wait"),
            _=tokio::task::yield_now()=>{}
        }
        let hold = ch.output.hold_output();
        assert!(matches!(
            rx.recv().await,
            Some(Input::Event(Msg::ReleaseAll))
        ));
        hold.commit_advance();
        queued.await?;
        assert!(rx.try_recv().is_err());
        ch.gate.view_only();
        send(
            ch.output.generation(),
            Msg::Key {
                scan: 1,
                down: true,
            },
        )
        .await?;
        assert!(rx.try_recv().is_err());
        Ok(())
    }

    #[tokio::test]
    async fn clipboard_off_retires_offers_without_revoking_input_or_reporting_errors() -> Result<()> {
        let (_host, _peer, local, _remote) = test_pair(Default::default(), Default::default()).await?;
        let (mut ch, _rx) = test_channels();
        let (response, mut errors) = mpsc::channel(4);
        ch.gate = InputGate::new(true, response);
        let tx = VideoTx::start(local, 60, 20e6, ch.key.clone(), ch.output.clone());
        let access = Access { display: Display::X11, control: true, clipboard: true,
            #[cfg(feature = "wayland-host")] portal_lease: None };
        let offer = |seq| Msg::ClipOffer { seq, seen: 0, format: rc_viewer::clipboard::FORMAT_TEXT, bytes: 1 };
        handle(offer(1), &access, &ch, &tx).await?;
        assert!(ch.clips.borrow().unwrap().allowed);
        handle(Msg::SetClipboardSync { enabled: false }, &access, &ch, &tx).await?;
        assert!(ch.gate.enabled() && !ch.gate.clipboard_enabled());
        assert!(!ch.clips.borrow().unwrap().allowed);
        handle(offer(2), &access, &ch, &tx).await?;
        assert_eq!(ch.clips.borrow().unwrap().offer.0, 2);
        assert!(!ch.clips.borrow().unwrap().allowed && errors.try_recv().is_err());
        handle(Msg::SetClipboardSync { enabled: true }, &access, &ch, &tx).await?;
        handle(offer(2), &access, &ch, &tx).await?;
        assert!(!ch.clips.borrow().unwrap().allowed);
        handle(offer(3), &access, &ch, &tx).await?;
        assert!(ch.clips.borrow().unwrap().allowed);
        let (clip_tx, mut clip_rx) = mpsc::channel(4);
        ch.clip_transfers = clip_tx;
        handle(Msg::ClipText { seq: 4, seen: 0, text: "hello".into() }, &access, &ch, &tx).await?;
        assert!(ch.clips.borrow().unwrap().allowed);
        let transfer = clip_rx.try_recv().expect("inline text delivered");
        assert!(matches!(transfer.content(), IncomingClip::Text(s) if s == "hello"));
        Ok(())
    }

    #[tokio::test]
    async fn initial_audio_request_before_first_frame_is_honored_and_survives_away() -> Result<()> {
        let (_host, _peer, local, _remote) =
            test_pair(Default::default(), Default::default()).await?;
        let (ch, _rx) = test_channels();
        ch.ready.store(false, Ordering::Release);
        let audio_rx = ch.audio.subscribe();
        let tx = VideoTx::start(
            local.clone(),
            60,
            20e6,
            ch.key.clone(),
            ch.output.clone(),
        );
        let access = Access {
            display: Display::X11,
            control: true,
            clipboard: true,
            #[cfg(feature = "wayland-host")]
            portal_lease: None,
        };

        // Initial Msg::Audio arrives right after Hello, before frame 0 sets ch.ready.
        handle(
            Msg::Audio(proto::AudioCfg::default()),
            &access,
            &ch,
            &tx,
        )
        .await?;
        assert!(audio_rx.borrow().enabled, "initial audio enable should not be swallowed before ready");

        let cfg = proto::AudioCfg { channels: 1, lossless: true, max_rate_hz: 96_000, ..Default::default() };
        handle(Msg::Audio(cfg), &access, &ch, &tx).await?;
        assert_eq!(*audio_rx.borrow(), cfg);

        // Going away pauses audio without forgetting the viewer's audio preference.
        handle(
            Msg::Throttle {
                fps: proto::THROTTLE_AWAY,
            },
            &access,
            &ch,
            &tx,
        )
        .await?;
        assert!(!audio_rx.borrow().enabled);

        // Returning from away restores audio.
        handle(Msg::Throttle { fps: 60 }, &access, &ch, &tx).await?;
        assert_eq!(*audio_rx.borrow(), cfg);

        // Explicitly disabling audio stays disabled across away/resume.
        handle(
            Msg::Audio(proto::AudioCfg {
                enabled: false,
                ..Default::default()
            }),
            &access,
            &ch,
            &tx,
        )
        .await?;
        assert!(!audio_rx.borrow().enabled);
        handle(
            Msg::Throttle {
                fps: proto::THROTTLE_AWAY,
            },
            &access,
            &ch,
            &tx,
        )
        .await?;
        handle(Msg::Throttle { fps: 60 }, &access, &ch, &tx).await?;
        assert!(!audio_rx.borrow().enabled);

        // View-only gate rejects audio enable.
        ch.gate.view_only();
        handle(
            Msg::Audio(proto::AudioCfg::default()),
            &access,
            &ch,
            &tx,
        )
        .await?;
        assert!(!audio_rx.borrow().enabled);
        Ok(())
    }
}
