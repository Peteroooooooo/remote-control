//! Dedicated, explicitly admitted terminal connection. No desktop pipeline.
use super::{client, protocol};
use crate::{
    clipsync::ClipSync,
    proto::Msg,
    rcy::{Config, Edge},
};
use anyhow::{Context, Result, bail, ensure};
use iroh::{
    EndpointId,
    endpoint::{Connection, RecvStream, SendStream},
};
use rc_proto::extensions::{KVM_BOUNDS_FRAME, KVM_REVERSE_FRAME, decode_kvm_bounds, kvm_bounds_frame};
use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};
pub(crate) mod arbitration;
mod daemon;
mod network;
use network::Network;
pub(crate) use network::detect;
use daemon::Runtime;
#[allow(unused_imports)]
pub(crate) use daemon::{RuntimePhase, RuntimeSnapshot, maintain, status_snapshot};
#[cfg(windows)]
#[path = "windows.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod native;

#[derive(Default)]
struct Desktops {
    peers: HashMap<EndpointId, usize>,
    hosted: usize,
}

static VIDEO: LazyLock<watch::Sender<Desktops>> = LazyLock::new(|| watch::channel(Desktops::default()).0);
type ReportedDesktops = (BTreeSet<EndpointId>, bool);
static OTHER_DESKTOP: LazyLock<watch::Sender<ReportedDesktops>> = LazyLock::new(|| watch::channel(Default::default()).0);

pub(crate) fn remote_desktop(active: ReportedDesktops) {
    OTHER_DESKTOP.send_if_modified(|old| {
        if active == *old {
            return false;
        }
        *old = active;
        true
    });
}

pub(crate) fn desktop_peers() -> ReportedDesktops {
    let video = VIDEO.borrow();
    (video.peers.keys().copied().collect(), video.hosted != 0)
}

fn paused_for(peer: EndpointId, local: &Desktops, other: &ReportedDesktops) -> bool {
    local.hosted != 0 || other.1 || local.peers.contains_key(&peer) || other.0.contains(&peer)
}

pub struct Video {
    id: EndpointId,
    hosted: bool,
}
impl Video {
    pub fn enter(id: EndpointId) -> Self {
        Self::register(id, false)
    }

    pub fn hosted(id: EndpointId) -> Self {
        Self::register(id, true)
    }

    fn register(id: EndpointId, hosted: bool) -> Self {
        VIDEO.send_modify(|active| {
            *active.peers.entry(id).or_default() += 1;
            active.hosted += usize::from(hosted);
        });
        crate::rcy::scenes::wake();
        Self { id, hosted }
    }
}
impl Drop for Video {
    fn drop(&mut self) {
        VIDEO.send_modify(|active| {
            active.hosted -= usize::from(self.hosted);
            if let Some(n) = active.peers.get_mut(&self.id) {
                *n -= 1;
                if *n == 0 {
                    active.peers.remove(&self.id);
                }
            }
        });
        crate::rcy::scenes::wake();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Standby,
    DormKvm,
    RemoteDesktop,
}
#[derive(Default)]
struct Latency {
    active: bool,
    slow_ticks: u8,
}

impl Latency {
    fn sample(&mut self, rtt_ms: Option<f64>, limit: f64) -> bool {
        match rtt_ms {
            Some(ms) if ms > 0.0 && ms < limit => {
                self.active = true;
                self.slow_ticks = 0;
            }
            Some(ms) if self.active && ms > 0.0 && ms <= 2.0 * limit => {
                self.slow_ticks += 1;
                self.active = self.slow_ticks < 4;
            }
            _ => *self = Self::default(),
        }
        self.active
    }
}

fn mode(desktop: bool, local: bool, latency_ok: bool) -> Mode {
    if desktop {
        Mode::RemoteDesktop
    } else if local && latency_ok {
        Mode::DormKvm
    } else {
        Mode::Standby
    }
}

fn session_phase(current: Mode, peer: bool, peer_paused: bool) -> RuntimePhase {
    if current == Mode::RemoteDesktop || peer_paused {
        RuntimePhase::PausedByDesktop
    } else if current == Mode::DormKvm && peer {
        RuntimePhase::DormKvm
    } else {
        RuntimePhase::Standby
    }
}

const MODIFIERS: [u16; 8] = [0x1d, 0xe01d, 0x38, 0xe038, 0x2a, 0x36, 0xe05b, 0xe05c];
const CTRL: u8 = 0b0000_0011;
const ALT: u8 = 0b0000_1100;
const SHIFT: u8 = 0b0011_0000;
const META: u8 = 0b1100_0000;

struct Output(crate::inject::Injector);
impl Output {
    fn flush(&mut self) {
        self.0.release_all("KVM handoff");
        for scan in MODIFIERS {
            self.0.key(scan, false);
        }
    }
    fn apply(&mut self, msg: Msg) {
        match msg {
            Msg::MouseMove { x, y } => self.0.move_to(x, y),
            Msg::MouseButton { button, down } if button < 5 => {
                self.0.button(button, down);
            }
            Msg::Wheel { delta, horizontal } => self.0.wheel(delta, horizontal),
            Msg::Key { scan, down } => self.0.key(scan, down),
            Msg::ReleaseAll => self.flush(),
            _ => {}
        }
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.flush();
    }
}

// Both the hook -> wire and wire -> injector queues have a single producer.
// A burst of motion uses one slot and never consumes reliable FIFO capacity.
#[derive(Default)]
struct Motion {
    position: AtomicU64,
    ready: tokio::sync::Notify,
}

impl Motion {
    fn update(&self, sequence: u32, x: u16, y: u16) {
        // The high word identifies the next reliable event, starting at 1.
        let position = (u64::from(sequence) << 32) | (u64::from(x) << 16) | u64::from(y);
        if self.position.swap(position, Ordering::AcqRel) == 0 {
            self.ready.notify_one();
        }
    }

    fn take(&self, sequence: u32) -> Option<(u16, u16)> {
        let mut position = self.position.load(Ordering::Acquire);
        while position != 0 {
            // A key and another move may arrive between polling the FIFO and
            // consuming the notification. Leave that position for after the key.
            if position >> 32 != u64::from(sequence) {
                self.ready.notify_one();
                return None;
            }
            match self
                .position
                .compare_exchange(position, 0, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Some(((position >> 16) as u16, position as u16)),
                Err(new) => position = new,
            }
        }
        None
    }
}

struct Control {
    before: Option<(u16, u16)>,
    msg: Msg,
}

struct InputSender {
    motion: Arc<Motion>,
    tx: mpsc::Sender<Control>,
    sequence: u32,
}

struct InputReceiver {
    motion: Arc<Motion>,
    rx: mpsc::Receiver<Control>,
    pending: Option<Msg>,
    sequence: u32,
}

fn input_channel() -> (InputSender, InputReceiver) {
    let (tx, rx) = mpsc::channel(128);
    let motion = Arc::<Motion>::default();
    (
        InputSender {
            tx,
            sequence: 1,
            motion: motion.clone(),
        },
        InputReceiver {
            rx,
            motion,
            pending: None,
            sequence: 1,
        },
    )
}

impl InputSender {
    fn try_send(&mut self, msg: Msg) -> Result<(), ()> {
        if let Msg::MouseMove { x, y } = msg {
            self.motion.update(self.sequence, x, y);
            return Ok(());
        }
        // Seal the last position before a click, key or release. Motion after
        // that event must not replace the position the user clicked on.
        self.tx
            .try_send(Control {
                before: self.motion.take(self.sequence),
                msg,
            })
            .map_err(|_| ())?;
        self.sequence = self.sequence.wrapping_add(1).max(1);
        Ok(())
    }
}

impl InputReceiver {
    async fn recv(&mut self) -> Option<Msg> {
        if let Some(msg) = self.pending.take() {
            return Some(msg);
        }
        loop {
            tokio::select! {
                biased;
                event = self.rx.recv() => {
                    let Some(event) = event else {
                        return self.motion.take(self.sequence).map(|(x,y)| Msg::MouseMove { x, y });
                    };
                    self.sequence = self.sequence.wrapping_add(1).max(1);
                    if let Some((x, y)) = event.before {
                        self.pending = Some(event.msg);
                        return Some(Msg::MouseMove { x, y });
                    }
                    return Some(event.msg);
                }
                _ = self.motion.ready.notified() => {
                    if let Some((x, y)) = self.motion.take(self.sequence) {
                        return Some(Msg::MouseMove { x, y });
                    }
                }
            }
        }
    }
}

const EDGE_INSET: i32 = 6;
const REENTRY_DELAY: Duration = Duration::from_millis(200);

#[derive(Debug, PartialEq, Eq)]
enum Handoff {
    Enter,
    // Keyboard toggles and teardown restore the pre-entry cursor position.
    Leave(Option<(i32, i32)>),
}

#[derive(Default)]
struct Hotkeys {
    // One bit per physical key in MODIFIERS, independent of wire mappings.
    held: u8,
    released: u8,
    k_down: bool,
    swallow_k: bool,
    swallow_f12: bool,
}

// A hook must never wait on the network or inject input into its own callback.
struct Capture {
    tx: InputSender,
    handoff: mpsc::Sender<Handoff>,
    enabled: Arc<AtomicBool>,
    remote: bool,
    // A press delivered locally must also be released locally. Track all
    // mouse buttons, including mouse-side buttons and simultaneous drags.
    local_buttons: u32,
    #[cfg(windows)]
    pending_entry: Option<(i32, i32)>,
    hotkeys: Hotkeys,
    returned_at: Option<Instant>,
    edge: Edge,
    origin: (i32, i32),
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    // Coordinates are local until entry and in the host's units while remote.
    host_size: Option<(i32, i32)>,
}
impl Capture {
    fn new(tx: InputSender, handoff: mpsc::Sender<Handoff>, enabled: Arc<AtomicBool>, edge: Edge) -> Self {
        Self {
            tx,
            handoff,
            enabled,
            edge,
            remote: false,
            local_buttons: 0,
            #[cfg(windows)]
            pending_entry: None,
            hotkeys: Hotkeys::default(),
            returned_at: None,
            origin: (0, 0),
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            host_size: None,
        }
    }

    fn handoff(&mut self, request: Handoff) -> bool {
        self.hotkeys.released = self.hotkeys.held;
        #[cfg(windows)]
        if matches!(&request, Handoff::Leave(_)) && let Err(e) = native::post_cursor(&request) {
            crate::log!("{}: {e:#}", crate::i18n::tr("跳过本次 KVM 跨屏", "Skipping this KVM handoff"));
            self.enabled.store(false, Ordering::Release);
            return false;
        }
        let local = self.handoff.try_send(request);
        let remote = self.tx.try_send(Msg::ReleaseAll);
        if local.is_err() || remote.is_err() {
            // Closing the session flushes even a saturated remote injector.
            self.enabled.store(false, Ordering::Release);
            return false;
        }
        true
    }

    // Handle physical Ctrl+Alt+Shift+K before local pass-through or remapping.
    // Swallow repeats and the matching key-up even if focus has changed.
    fn shortcut(&mut self, scan: u16, down: bool) -> bool {
        let keys = &mut self.hotkeys;
        if let Some(index) = MODIFIERS.iter().position(|&m| m == scan) {
            let bit = 1 << index;
            let released = keys.released & bit != 0;
            if down {
                keys.held |= bit;
            } else {
                keys.held &= !bit;
                keys.released &= !bit;
            }
            return released;
        }
        match scan {
            0x25 => {
                let repeat = std::mem::replace(&mut keys.k_down, down);
                if !down {
                    return std::mem::take(&mut keys.swallow_k);
                }
                if repeat {
                    return keys.swallow_k;
                }
                let held = keys.held;
                if held & CTRL == 0 || held & ALT == 0 || held & SHIFT == 0 || held & META != 0 {
                    return false;
                }
                keys.swallow_k = true;
                if self.remote {
                    self.leave(None);
                } else {
                    let (width, height) = self.target_size();
                    self.enter(width / 2, height / 2);
                }
                true
            }
            0x58 if down && (self.remote || keys.swallow_f12) => {
                keys.swallow_f12 = true;
                self.leave(Some(self.seam_position()));
                true
            }
            0x58 if !down => std::mem::take(&mut keys.swallow_f12),
            _ => false,
        }
    }

    fn event(&mut self, msg: Msg) -> bool {
        if let Msg::MouseButton { button, down } = msg
            && !self.remote
        {
            if let Some(bit) = 1u32.checked_shl(u32::from(button)) {
                if down {
                    self.local_buttons |= bit;
                    // A click can arrive between posting ENTER and parking.
                    #[cfg(windows)]
                    { self.pending_entry = None; }
                } else {
                    self.local_buttons &= !bit;
                }
            }
            return false;
        }
        if let Msg::Key { scan, down } = msg
            && self.enabled.load(Ordering::Acquire)
            && self.shortcut(scan, down)
        {
            return true;
        }
        self.forward(msg)
    }

    fn forward(&mut self, msg: Msg) -> bool {
        if !self.remote || !self.enabled.load(Ordering::Acquire) {
            return false;
        }
        if self.tx.try_send(msg).is_err() {
            self.leave(None);
        }
        true
    }

    fn target_size(&self) -> (i32, i32) {
        self.host_size.unwrap_or((self.width, self.height))
    }

    fn enter(&mut self, x: i32, y: i32) -> bool {
        if self.local_buttons != 0 {
            #[cfg(windows)]
            native::recheck_after_drag();
            return false;
        }
        #[cfg(windows)]
        if native::on_hook_thread() {
            // Never relay a click, key or move before parking really succeeded.
            if self.pending_entry.is_none() {
                if let Err(e) = native::post_cursor(&Handoff::Enter) {
                    crate::log!("{}: {e:#}", crate::i18n::tr("跳过本次 KVM 跨屏", "Skipping this KVM handoff"));
                    self.enabled.store(false, Ordering::Release);
                    return false;
                }
                self.pending_entry = Some((x, y));
            }
            return true;
        }
        self.commit_entry(x, y)
    }

    fn commit_entry(&mut self, x: i32, y: i32) -> bool {
        if !self.handoff(Handoff::Enter) {
            return false;
        }
        self.remote = true;
        self.move_to(x, y)
    }

    fn leave(&mut self, position: Option<(i32, i32)>) {
        if self.remote {
            self.remote = false;
            self.returned_at = Some(Instant::now());
            self.handoff(Handoff::Leave(position));
        }
    }

    fn seam_position(&self) -> (i32, i32) {
        let (w, h) = (self.width - 1, self.height - 1);
        let (tw, th) = self.target_size();
        let (x, y) = match self.edge {
            Edge::Left => (EDGE_INSET, scale_axis(self.y, th, self.height)),
            Edge::Right => (w - EDGE_INSET, scale_axis(self.y, th, self.height)),
            Edge::Top => (scale_axis(self.x, tw, self.width), EDGE_INSET),
            Edge::Bottom => (scale_axis(self.x, tw, self.width), h - EDGE_INSET),
        };
        (
            self.origin.0.saturating_add(x.clamp(0, w)),
            self.origin.1.saturating_add(y.clamp(0, h)),
        )
    }

    fn motion(&mut self, x: i32, y: i32, dx: i32, dy: i32) -> bool {
        if !self.enabled.load(Ordering::Acquire) {
            self.leave(None);
            return false;
        }
        let (w, h) = (self.width - 1, self.height - 1);
        if !self.remote {
            let (x, y) = (x.saturating_sub(self.origin.0), y.saturating_sub(self.origin.1));
            let at_edge = match self.edge {
                Edge::Left => x <= 0 && dx < 0,
                Edge::Right => x >= w && dx > 0,
                Edge::Top => y <= 0 && dy < 0,
                Edge::Bottom => y >= h && dy > 0,
            };
            if !at_edge || self.returned_at.is_some_and(|t| t.elapsed() < REENTRY_DELAY) {
                return false;
            }
            let (tw, th) = self.target_size();
            let x = scale_axis(x, self.width, tw);
            let y = scale_axis(y, self.height, th);
            let (x, y) = match self.edge {
                Edge::Left => (tw - 1 - EDGE_INSET, y),
                Edge::Right => (EDGE_INSET, y),
                Edge::Top => (x, th - 1 - EDGE_INSET),
                Edge::Bottom => (x, EDGE_INSET),
            };
            return self.enter(x, y);
        }
        let (width, height) = self.target_size();
        let (w, h) = (width - 1, height - 1);
        let (x, y) = (self.x.saturating_add(dx), self.y.saturating_add(dy));
        if match self.edge {
            Edge::Left => x > w,
            Edge::Right => x < 0,
            Edge::Top => y > h,
            Edge::Bottom => y < 0,
        } {
            // Apply the final delta along the seam before returning.
            (self.x, self.y) = (x, y);
            self.leave(Some(self.seam_position()));
            return false;
        }
        self.move_to(x, y)
    }

    fn move_to(&mut self, x: i32, y: i32) -> bool {
        let (width, height) = self.target_size();
        let (w, h) = (width - 1, height - 1);
        self.x = x.clamp(0, w);
        self.y = y.clamp(0, h);
        self.forward(Msg::MouseMove {
            x: (self.x as i64 * 65535 / w as i64) as u16,
            y: (self.y as i64 * 65535 / h as i64) as u16,
        })
    }
}
// Scale the parallel axis only on handoff. Motion itself remains one-to-one,
// including tiny trackpad deltas that would be lost by rounding each sample.
fn scale_axis(position: i32, from: i32, to: i32) -> i32 {
    let source = i64::from(from - 1);
    let position = i64::from(position.clamp(0, from - 1));
    ((position * i64::from(to - 1) + source / 2) / source) as i32
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.leave(None);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum KeyMode {
    Native,
    Physical,
    Smart,
}

fn key_mode(host_mac: bool, smart: bool, cmd_as_ctrl: bool) -> KeyMode {
    if host_mac || (!smart && cmd_as_ctrl) {
        KeyMode::Native
    } else if smart {
        KeyMode::Smart
    } else {
        KeyMode::Physical
    }
}

#[test]
fn mac_key_mode_preserves_native_chords_between_macs() {
    assert_eq!(key_mode(true, true, false), KeyMode::Native);
    assert_eq!(key_mode(false, true, true), KeyMode::Smart);
    assert_eq!(key_mode(false, false, true), KeyMode::Native);
    assert_eq!(key_mode(false, false, false), KeyMode::Physical);
}

fn capture(
    tx: InputSender, enabled: Arc<AtomicBool>, wake: Arc<native::Wake>, edge: Edge,
    keys: KeyMode, host_size: Option<(i32, i32)>,
) -> Result<()> {
    // One sleeping worker per active hook. Drop Capture (and its sender)
    // before joining so the last handoff is processed even on a disconnect.
    std::thread::scope(|scope| {
        let (handoff, mut requests) = mpsc::channel(4);
        std::thread::Builder::new()
            .name("kvm-handoff".into())
            .spawn_scoped(scope, move || {
                #[cfg(target_os = "macos")]
                let mut cursor = None;
                while let Some(request) = requests.blocking_recv() {
                    #[cfg(windows)]
                    let _ = request;
                    #[cfg(target_os = "macos")]
                    match request {
                        Handoff::Enter => cursor = Some(native::CursorGuard::enter()),
                        Handoff::Leave(position) => {
                            if let Some(guard) = cursor.take() {
                                guard.restore(position);
                            }
                        }
                    }
                    drop(Output(native::injector()));
                }
            })?;
        let mut state = Capture::new(tx, handoff, enabled, edge);
        state.host_size = host_size;
        native::capture(&mut state, &wake, keys)
    })
}

pub fn connect(device: &str, cfg: Config) -> Result<()> {
    if !cfg.kvm_enabled {
        return Ok(());
    }
    // Resolve a name only once. A retry must never switch to a different peer.
    let (id, _) = client::find(device)?;
    crate::runtime()?.block_on(daemon::maintain_mode(
        id, &crate::net::default_key_path(), client::default_query(), false, std::future::pending(),
    ))
}

#[derive(Clone, Copy)]
struct HostOffer {
    local_id: EndpointId,
    peer_auto: bool,
}

impl HostOffer {
    fn reciprocal(self, peer: EndpointId, cfg: &Config) -> bool {
        self.peer_auto && cfg.kvm_auto_peer.parse::<EndpointId>().ok() == Some(peer)
    }

    // Compare the proven long-lived IDs, never the disposable QUIC keys.
    fn reverse(self, peer: EndpointId, cfg: &Config) -> bool {
        self.reciprocal(peer, cfg) && self.local_id < peer
    }
}

pub async fn serve(
    id: EndpointId,
    conn: &Connection,
    mut send: SendStream,
    recv: RecvStream,
    key: &Path,
    service: bool,
    local_id: EndpointId,
    open: &protocol::Open,
) -> Result<()> {
    let cfg = Config::load(key)?;
    if !cfg.kvm_enabled {
        conn.close(crate::net::CLOSE_DENIED.into(), b"KVM disabled");
        return Ok(());
    }
    let offer = rc_proto::extensions::kvm_bounds_offer(&open.cwd).map(|peer_auto| HostOffer { local_id, peer_auto });
    if offer.is_some_and(|offer| offer.reverse(id, &cfg)) {
        // Do not send READY for a losing dial, even transiently.
        let message = format!("{}{}", daemon::REVERSE, daemon::reciprocal_reason());
        protocol::write_frame(&mut send, protocol::ERROR, message.as_bytes()).await?;
        let _ = send.finish();
        let _ = tokio::time::timeout(Duration::from_millis(500), send.stopped()).await;
        return Ok(());
    }
    let client_os = open.text.as_str();
    let _link = crate::rcy::scenes::Link::start(key);
    let mut runtime = Runtime::new(id);
    let _legacy = offer.is_none().then(|| arbitration::Lease::Incoming(id).register());
    if _legacy.is_some() && cfg.kvm_auto_peer.parse::<EndpointId>().ok() == Some(id) {
        runtime.legacy_inbound(true);
        if !arbitration::drained(id, _link.is_some()).await {
            conn.close(crate::net::CLOSE_BUSY.into(), b"KVM handoff");
            return Ok(());
        }
    }
    protocol::write_frame(&mut send, protocol::READY, rc_proto::extensions::kvm_ready(client_os)).await?;
    let platform = match client_os {
        "windows" => crate::proto::PLATFORM_WINDOWS,
        "macos" => crate::proto::PLATFORM_MACOS,
        _ => crate::proto::PLATFORM_PC,
    };
    run(&mut runtime, conn, send, recv, key, platform, true, service, offer).await?;
    Ok(())
}

struct Stop(Arc<AtomicBool>, Arc<native::Wake>);
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
        self.1.stop();
    }
}

// Re-dialing cannot fix a failed native hook installation (e.g. missing
// Accessibility permission). Preserve the OS error for the CLI or startup log.
#[derive(Debug)]
struct InputUnavailable;
impl std::fmt::Display for InputUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KVM input unavailable")
    }
}

// Each activation owns its channels. A delayed event from before a desktop
// handoff cannot be delivered to the next hook, injector or clipboard.
struct Active {
    #[cfg(windows)]
    _latency: Option<crate::wlan::LowLatency>,
    stop: Stop,
    worker: std::thread::JoinHandle<Result<()>>,
    sink: Option<InputSender>,
    input: Option<InputReceiver>,
}

impl Active {
    fn start(cfg: &Config, host: bool, _key: &Path, peer_platform: u8, host_size: Option<(i32, i32)>) -> Result<Self> {
        let enabled = Arc::new(AtomicBool::new(true));
        let wake = Arc::new(native::Wake::default());
        let stop = Stop(enabled.clone(), wake.clone());
        let (tx, mut rx) = input_channel();
        let (worker, sink, input) = if host {
            // Keep the injector on one native thread (Win32 handles are thread local).
            let rt = tokio::runtime::Handle::current();
            #[cfg(target_os = "macos")]
            let smart_windows = peer_platform == crate::proto::PLATFORM_WINDOWS && cfg.smart_windows_keys;
            let worker = std::thread::Builder::new().name("kvm-output".into()).spawn(move || {
                let mut out = Output(native::injector());
                #[cfg(target_os = "macos")]
                out.0.set_smart_windows_keys(smart_windows);
                out.flush();
                rt.block_on(async {
                    while let Some(msg) = rx.recv().await {
                        if !enabled.load(Ordering::Acquire) {
                            break;
                        }
                        out.apply(msg);
                    }
                });
                Ok(())
            })?;
            (worker, Some(tx), None)
        } else {
            let edge = cfg.kvm_edge;
            #[cfg(target_os = "macos")]
            let cmd_as_ctrl = crate::store::Settings::load(&crate::store::settings_path(_key)).cmd_as_ctrl;
            #[cfg(windows)]
            let cmd_as_ctrl = false;
            let keys = key_mode(peer_platform == crate::proto::PLATFORM_MACOS, cfg.smart_mac_keys, cmd_as_ctrl);
            let worker = std::thread::Builder::new()
                .name("kvm-hook".into())
                .spawn(move || capture(tx, enabled, wake, edge, keys, host_size))?;
            (worker, None, Some(rx))
        };
        Ok(Self {
            #[cfg(windows)]
            _latency: crate::wlan::LowLatency::enter(),
            stop,
            worker,
            sink,
            input,
        })
    }

    async fn shutdown(self) -> Result<()> {
        drop(self.stop);
        drop(self.sink); // wake the injector
        tokio::task::spawn_blocking(move || self.worker.join())
            .await?
            .map_err(|_| anyhow::anyhow!(crate::i18n::tr("KVM 工作线程异常退出", "KVM worker panicked")))??;
        // Capture::drop queues ReleaseAll on the hook thread. Keep its
        // receiver alive until the hook and its handoff worker have stopped.
        drop(self.input);
        Ok(())
    }
}

// A display change restarts only native input. Resetting the clipboard's
// sequence numbers unilaterally would make the peer discard later copies.
struct KvmClipboard {
    clip: Arc<ClipSync>,
    outgoing: mpsc::UnboundedReceiver<Msg>,
    transfers: tokio::task::JoinSet<()>,
}

impl KvmClipboard {
    fn start(conn: &Connection, host: bool, service: bool, peer_rich: u8, key: &Path) -> Option<Self> {
        let (offers, outgoing) = mpsc::unbounded_channel();
        let clip = ClipSync::start_clip(conn, offers, host, service, key)
            .inspect_err(|e| crate::log!("{}: {e:#}", crate::i18n::tr("KVM 剪贴板共享已停用", "KVM clipboard sharing off")))
            .ok()?;
        if peer_rich != 0 {
            clip.on_offer(0, peer_rich);
        }
        Some(Self { clip, outgoing, transfers: Default::default() })
    }

    fn receive(&mut self, conn: &Connection, mut stream: RecvStream) {
        let weak = Arc::downgrade(&self.clip);
        let conn = conn.clone();
        while self.transfers.try_join_next().is_some() {}
        self.transfers.spawn(async move {
            let mut tag = [0];
            if stream.read_exact(&mut tag).await.is_ok() && tag[0] == crate::proto::STREAM_CLIPBOARD {
                crate::clipsync::handle_incoming_stream(stream, Some(weak), conn).await;
            }
        });
    }

    async fn shutdown(mut self) -> Result<()> {
        drop(self.outgoing);
        self.transfers.shutdown().await;
        // On macOS the clipboard destructor also joins its native thread.
        tokio::task::spawn_blocking(move || drop(self.clip)).await?;
        Ok(())
    }
}

enum SessionEnd {
    Disabled,
    Disconnected,
}

async fn run(
    runtime: &mut Runtime,
    conn: &Connection,
    mut send: SendStream,
    recv: RecvStream,
    key: &Path,
    peer_platform: u8,
    host: bool,
    service: bool,
    offer: Option<HostOffer>,
) -> Result<SessionEnd> {
    let mut session = Session {
        runtime,
        conn,
        peer_platform,
        host,
        service,
        active: None,
        clipboard: None,
        offer,
    };
    let result = session.exchange(&mut send, recv, key).await;
    // This also covers read/write errors, heartbeat timeouts and a failed reload.
    session.deactivate(&mut send).await?;
    result
}

struct Session<'a> {
    runtime: &'a mut Runtime,
    conn: &'a Connection,
    peer_platform: u8,
    host: bool,
    service: bool,
    active: Option<Active>,
    clipboard: Option<KvmClipboard>,
    offer: Option<HostOffer>,
}

impl Session<'_> {
    async fn deactivate(&mut self, send: &mut SendStream) -> Result<()> {
        let Some(clipboard) = self.clipboard.take() else {
            return self.stop_input(send).await;
        };
        // Cancel active paste streams without waiting for native input teardown.
        let (input, clip) = tokio::join!(self.stop_input(send), clipboard.shutdown());
        input.and(clip)
    }

    async fn stop_input(&mut self, send: &mut SendStream) -> Result<()> {
        if let Some(active) = self.active.take() {
            let result = active.shutdown().await.context(InputUnavailable);
            if !self.host && self.conn.close_reason().is_none() {
                // No more input from the old hook can race this final release.
                // Discard stale queued keystrokes, including on saturation.
                let released = write_packet(send, &control(Msg::ReleaseAll)).await;
                result?;
                released?;
            } else {
                result?;
            }
        }
        Ok(())
    }

    async fn exchange(&mut self, send: &mut SendStream, mut recv: RecvStream, key: &Path) -> Result<SessionEnd> {
        let conn = self.conn;
        let mut cache = crate::rcy::ConfigCache::default();
        let mut cfg = cache.changed(key)?.unwrap_or_default();
        if !cfg.kvm_enabled {
            conn.close(crate::net::CLOSE_DENIED.into(), b"KVM disabled");
            return Ok(SessionEnd::Disabled);
        }
        let peer_id = self.runtime.id;
        let mut reciprocal = self.offer.is_some_and(|offer| offer.reciprocal(peer_id, &cfg));
        #[cfg(windows)]
        let secure_input = false;
        #[cfg(target_os = "macos")]
        let mut secure_input = false;
        self.runtime.diagnostics(reciprocal, secure_input);
        let mut host_size = None;
        let mut desktop = None;
        let mut network = Network::default();
        let mut probes = tokio::task::JoinSet::new();
        let mut probe_failed = false;
        let mut route = None;
        let mut latency = Latency::default();
        let mut rtt = None;
        let mut video = VIDEO.subscribe();
        let mut other_desktop = OTHER_DESKTOP.subscribe();
        let mut timer = tokio::time::interval(Duration::from_millis(250));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut tick = 0u32;
        let mut local = Mode::Standby;
        let mut peer = false;
        let mut peer_paused = false;
        // Capability belongs to this connection, even across desktop handoffs.
        let mut peer_rich = 0;
        let mut last = Instant::now();
        let mut off_lan = None;
        let mut received = 0u32;
        // Keep partial reads across select iterations.
        let mut read = Box::pin(packet(&mut recv));
        loop {
            let mut heartbeat = false;
            let mut sample = false;
            let mut outgoing = None;
            let mut incoming = None;
            tokio::select! {
                _ = conn.closed() => return Ok(SessionEnd::Disconnected),
                _ = video.changed() => heartbeat = true,
                _ = other_desktop.changed() => heartbeat = true,
                Some(probe) = probes.join_next() => {
                    match probe {
                        Ok(Some(result)) => {
                            network = result;
                            probe_failed = false;
                        }
                        _ => {
                            // Stay connected and retry. Never admit input on an unknown network.
                            network = Network::default();
                            probe_failed = true;
                        }
                    }
                }
                _ = timer.tick() => {
                    sample = true;
                    tick = tick.wrapping_add(1);
                    if tick % 4 == 0 && let Some(next) = cache.changed(key)? {
                        if !next.kvm_enabled {
                            conn.close(crate::net::CLOSE_DENIED.into(), b"KVM disabled");
                            return Ok(SessionEnd::Disabled);
                        }
                        if cfg.clipboard_mib != next.clipboard_mib && self.active.is_some() {
                            // Both sides must reset their clipboard sequence counters.
                            self.deactivate(send).await?;
                            write_packet(send, &[0]).await?;
                        } else if cfg.kvm_edge != next.kvm_edge || cfg.smart_mac_keys != next.smart_mac_keys
                            || cfg.smart_windows_keys != next.smart_windows_keys {
                            self.stop_input(send).await?;
                        }
                        if cfg.dorm_gateway_macs != next.dorm_gateway_macs || cfg.dorm_ssids != next.dorm_ssids {
                            route = None;
                            network = Network::default();
                        }
                        if cfg.kvm_auto_peer != next.kvm_auto_peer && self.offer.is_some() {
                            self.stop_input(send).await?;
                            desktop = None;
                        }
                        cfg = next;
                    }
                    if tick == 1 || tick % 4 == 0 {
                        if let Some(offer) = self.offer {
                            reciprocal = offer.reciprocal(peer_id, &cfg);
                            if offer.reverse(peer_id, &cfg) {
                                // The authenticated peer will receive our dial instead.
                                self.deactivate(send).await?;
                                write_packet(send, &[KVM_REVERSE_FRAME]).await?;
                                let _ = send.finish();
                                let _ = tokio::time::timeout(Duration::from_millis(500), send.stopped()).await;
                                return Ok(SessionEnd::Disconnected);
                            }
                        }
                        #[cfg(target_os = "macos")]
                        if !self.host {
                            secure_input = native::secure_input();
                        }
                        self.runtime.diagnostics(reciprocal, secure_input);
                        if self.offer.is_some() || self.active.is_some() {
                            let bounds = native::bounds();
                            if desktop != Some(bounds) {
                                // Rebuild the hook or injector with the new origin too.
                                // A detached/parked cursor must not stay on a removed display.
                                if desktop.is_some() {
                                    self.stop_input(send).await?;
                                }
                                desktop = Some(bounds);
                                if self.offer.is_some() {
                                    let w = (bounds.right - bounds.left).max(2);
                                    let h = (bounds.bottom - bounds.top).max(2);
                                    write_packet(send, &kvm_bounds_frame(w, h, reciprocal)).await?;
                                }
                            }
                        }
                    }
                    let direct = crate::net::direct_addr(conn);
                    // Direct path selection is sampled every heartbeat. The
                    // OS route's source can change even at a stable peer IP.
                    let changed = direct != route || (tick % 4 == 0 && direct.is_some_and(
                        |addr| network.allowed() && !network.same_source(addr),
                    ));
                    if changed {
                        route = direct;
                        network = Network::default();
                        probes = tokio::task::JoinSet::new();
                        probe_failed = false;
                        latency = Latency::default();
                    }
                    if let Some(addr) = direct && probes.is_empty() && (changed || network.refresh_due(&cfg, tick)) {
                        let config = cfg.clone();
                        probes.spawn(async move { Network::refresh(&config, Some(addr)).await });
                    }
                    ensure!(last.elapsed() < Duration::from_secs(2), "KVM heartbeat timeout");
                    heartbeat = true;
                }
                result = &mut read => {
                    let data = result?;
                    drop(read);
                    read = Box::pin(packet(&mut recv));
                    match data.as_slice() {
                        [state @ 0..=1] => {
                            peer = *state == 1;
                            self.runtime.heartbeat();
                            last = Instant::now();
                        }
                        [KVM_BOUNDS_FRAME, ..] if !self.host => {
                            let (size, mutual) = decode_kvm_bounds(&data).ok_or_else(|| anyhow::anyhow!(
                                "{}", crate::i18n::tr("无效的 KVM 桌面尺寸", "Invalid KVM desktop size"),
                            ))?;
                            if host_size != Some(size) {
                                self.stop_input(send).await?;
                                host_size = Some(size);
                            }
                            reciprocal = mutual;
                            self.runtime.diagnostics(reciprocal, secure_input);
                        }
                        [KVM_REVERSE_FRAME] if !self.host => {
                            self.runtime.diagnostics(true, secure_input);
                            return Ok(SessionEnd::Disconnected);
                        }
                        [2, payload @ ..] => match decode_control(payload)? {
                            Msg::Paused { on } => peer_paused = on,
                            Msg::ClipOffer { seq, format, .. } => {
                                if seq == 0 && matches!(format, crate::rcy::RTF | crate::rcy::HTML) {
                                    peer_rich = format;
                                }
                                if let Some(c) = &self.clipboard {
                                    c.clip.on_offer(seq, format);
                                }
                            }
                            msg @ (Msg::Key { .. } | Msg::MouseMove { .. } | Msg::MouseButton { .. }
                                | Msg::Wheel { .. } | Msg::ReleaseAll) if self.host => incoming = Some(msg),
                            _ => {}
                        },
                        _ => bail!("unknown KVM frame"),
                    }
                }
                data = conn.read_datagram(), if self.host => {
                    let data = data?;
                    if data.len() == 8 {
                        let seq = u32::from_be_bytes(data[..4].try_into()?);
                        if seq.wrapping_sub(received) as i32 > 0 {
                            received = seq;
                            incoming = Some(Msg::MouseMove { x: u16::from_be_bytes(data[4..6].try_into()?),
                                y: u16::from_be_bytes(data[6..].try_into()?) });
                        }
                    }
                }
                stream = conn.accept_uni() => {
                    let stream = stream?;
                    if let Some(clipboard) = &mut self.clipboard {
                        clipboard.receive(conn, stream);
                    }
                }
                Some(msg) = async { self.active.as_mut()?.input.as_mut()?.recv().await } => outgoing = Some(msg),
                Some(msg) = async { self.clipboard.as_mut()?.outgoing.recv().await } => outgoing = Some(msg),
            }
            let direct = crate::net::direct_addr(conn);
            let lan = direct.is_some_and(|a| Some(a) == route && network.local(a.ip().to_canonical()));
            if sample {
                rtt = conn.paths().iter().find(|p| p.is_selected()).map(|p| p.rtt().as_secs_f64() * 1000.);
                latency.sample(rtt.filter(|_| lan), cfg.kvm_rtt_ms);
            }
            // A phone or another PC can control this host without sharing
            // the KVM peer's ID. Never inject from both at the same time.
            let blocked = paused_for(peer_id, &video.borrow(), &other_desktop.borrow());
            let current = mode(blocked, lan && !secure_input, latency.active);
            let paused = current == Mode::RemoteDesktop;
            let phase = session_phase(current, peer, peer_paused);
            if phase != RuntimePhase::DormKvm {
                self.deactivate(send).await?;
            } else if let Some(active) = &mut self.active {
                ensure!(
                    active.stop.0.load(Ordering::Acquire) && !active.worker.is_finished(),
                    "KVM capture ended"
                );
                if let (Some(out), Some(msg)) = (&mut active.sink, incoming) {
                    out.try_send(msg).map_err(|_| anyhow::anyhow!("KVM queue full"))?;
                }
            } else {
                desktop.get_or_insert_with(native::bounds);
                self.active = Some(Active::start(
                    &cfg, self.host, key, self.peer_platform, host_size,
                ).context(InputUnavailable)?);
                if self.clipboard.is_none() {
                    self.clipboard = KvmClipboard::start(conn, self.host, self.service, peer_rich, key);
                }
            }
            if sample || current != local {
                use daemon::Reason;
                let reason = if paused { Reason::LocalDesktop }
                    else if peer_paused { Reason::PeerDesktop }
                    else if direct.is_none() { Reason::Route }
                    else if !lan { Reason::Network }
                    else if !latency.active { Reason::Latency }
                    else if !peer { Reason::Peer }
                    else { Reason::None };
                self.runtime.sample(direct, rtt, &network, reason);
            }
            self.runtime.set(phase);

            // A QUIC connection may survive a Wi-Fi change on a relay. Allow
            // time for direct path selection, but never keep polling it there.
            if current == Mode::Standby && !lan && !probe_failed && (direct.is_none() || network.peer.is_some()) {
                if off_lan.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(2) {
                    return Ok(SessionEnd::Disconnected);
                }
            } else {
                off_lan = None;
            }

            if heartbeat || current != local {
                write_packet(send, &[u8::from(current == Mode::DormKvm)]).await?;
                // v1 peers still see a normal zero heartbeat during desktop use.
                if paused != (local == Mode::RemoteDesktop) {
                    write_packet(send, &control(Msg::Paused { on: paused })).await?;
                }
                local = current;
            }
            if let Some(msg) = outgoing
                && self.active.is_some()
            {
                // Motion is already coalesced. Use one ordered stream for the last
                // position and its click, including a move dequeued just before
                // the click. Keep the datagram reader for legacy controllers.
                write_packet(send, &control(msg)).await?;
            }
        }
    }
}

async fn write_packet(send: &mut SendStream, data: &[u8]) -> Result<()> {
    let mut buf = vec![data.len() as u8];
    buf.extend(data);
    tokio::time::timeout(Duration::from_millis(500), send.write_all(&buf)).await??;
    Ok(())
}

fn control(msg: Msg) -> Vec<u8> {
    // KVM already frames the packet. The v1 reader expects the message tag
    // immediately after the control byte, without Msg::encode's u32 length.
    let mut data = vec![2];
    data.extend_from_slice(&msg.encode()[4..]);
    data
}

fn decode_control(payload: &[u8]) -> Result<Msg> {
    // Older v1 writers included the inner length. Zero is not a message tag.
    if let [0, 0, 0, length, body @ ..] = payload {
        ensure!(usize::from(*length) == body.len(), "invalid KVM control length");
        return Msg::decode(body);
    }
    Msg::decode(payload)
}

async fn packet(recv: &mut RecvStream) -> Result<Vec<u8>> {
    let mut n = [0u8; 1];
    recv.read_exact(&mut n).await?;
    ensure!((1..=64).contains(&n[0]), "invalid KVM frame");
    let mut buf = vec![0; n[0] as usize];
    recv.read_exact(&mut buf).await?;
    Ok(buf)
}

// These two tests exercise the process-wide session registry and desktop signal.
#[cfg(test)]
static TEST_SESSIONS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_pause_is_peer_specific_except_when_hosting() {
        let peer = iroh::SecretKey::generate().public();
        let third = iroh::SecretKey::generate().public();
        let mut local = Desktops::default();
        let mut other = ReportedDesktops::default();
        local.peers.insert(third, 1);
        other.0.insert(third);
        assert!(!paused_for(peer, &local, &other));
        assert!(paused_for(third, &local, &other));
        other.0.insert(peer);
        assert!(paused_for(peer, &local, &other));
        other.0.remove(&peer);
        local.peers.insert(peer, 1);
        assert!(paused_for(peer, &local, &other));
        local.peers.remove(&peer);
        local.hosted = 1;
        assert!(paused_for(peer, &local, &other));
        local.hosted = 0;
        other.1 = true;
        assert!(paused_for(peer, &local, &other));
    }

    #[test]
    fn auto_peers_elect_a_single_direction_but_one_way_dials_are_unaffected() {
        let a = iroh::SecretKey::generate().public();
        let b = iroh::SecretKey::generate().public();
        let inbound = |local_id, peer: EndpointId| {
            let offer = HostOffer { local_id, peer_auto: true };
            let cfg = Config { kvm_auto_peer: peer.to_string(), ..Config::default() };
            assert!(!offer.reverse(peer, &Config::default()));
            assert!(!HostOffer { peer_auto: false, ..offer }.reverse(peer, &cfg));
            offer.reverse(peer, &cfg)
        };
        assert_eq!(inbound(a, b), a < b);
        assert_ne!(inbound(a, b), inbound(b, a));
    }

    #[tokio::test]
    async fn reciprocal_reverse_dial_receives_error_before_ready_or_input() -> Result<()> {
        use iroh::{Endpoint, EndpointAddr, RelayMode, endpoint::presets::Minimal};
        let mut keys = [iroh::SecretKey::generate(), iroh::SecretKey::generate()];
        keys.sort_by_key(|k| k.public());
        let [lower, higher] = keys;
        let endpoint = |secret| Endpoint::builder(Minimal).secret_key(secret).relay_mode(RelayMode::Disabled)
            .clear_ip_transports().bind_addr("127.0.0.1:0").unwrap();
        let server = endpoint(lower).alpns(vec![crate::term::ALPN.to_vec()]).bind().await?;
        let client = endpoint(higher).bind().await?;
        let dir = std::env::temp_dir().join(format!("rc-kvm-reverse-{}", client.id()));
        let key = dir.join("device.key");
        Config { kvm_enabled: true, kvm_auto_peer: client.id().to_string(), ..Default::default() }.save(&key)?;
        let addr = EndpointAddr::new(server.id()).with_ip_addr(server.bound_sockets()[0]);
        let (out, incoming) = tokio::join!(
            client.connect(addr, crate::term::ALPN), async { server.accept().await.unwrap().await },
        );
        let (out, incoming) = (out?, incoming?);
        let (mut tx, mut rx) = out.open_bi().await?;
        let open = protocol::Open::basic(
            protocol::What::KvmInput, "macos".into(), rc_proto::extensions::KVM_BOUNDS_AUTO.into(),
        );
        protocol::write_frame(&mut tx, protocol::OPEN, &open.encode()).await?;
        let (send, mut recv) = incoming.accept_bi().await?;
        let (_, body) = protocol::read_frame(&mut recv).await?.unwrap();
        let open = protocol::Open::decode(&body)?;
        let serving = serve(client.id(), &incoming, send, recv, &key, false, server.id(), &open);
        let (_, frame) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::try_join!(serving, protocol::read_frame(&mut rx))
        }).await??;
        let (kind, reason) = frame.unwrap();
        assert_eq!(kind, protocol::ERROR);
        assert!(reason.starts_with(daemon::REVERSE.as_bytes()));
        client.close().await;
        server.close().await;
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[tokio::test]
    async fn local_drag_keeps_all_button_ups_local_across_edges_and_hotkeys() {
        let (tx, mut rx) = input_channel();
        let (handoff, mut requests) = mpsc::channel(2);
        let mut c = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Right);
        for button in [0, 4] {
            assert!(!c.event(Msg::MouseButton { button, down: true }));
        }
        assert!(!c.motion(1, 0, 1, 0));
        assert!(!c.event(Msg::MouseButton { button: 0, down: false }));
        assert!(!c.motion(1, 0, 1, 0));
        c.hotkeys.held = CTRL | SHIFT | ALT;
        assert!(c.shortcut(0x25, true));
        assert!(c.shortcut(0x25, false));
        assert!(!c.remote && requests.is_empty() && rx.rx.is_empty());
        assert!(!c.event(Msg::MouseButton { button: 4, down: false }));
        assert!(c.motion(1, 0, 1, 0));
        assert_eq!(requests.try_recv(), Ok(Handoff::Enter));
        assert_eq!(rx.recv().await, Some(Msg::ReleaseAll));
        assert!(c.event(Msg::MouseButton { button: 0, down: true }));
        assert!(c.event(Msg::MouseButton { button: 0, down: false }));
        assert_eq!(c.local_buttons, 0);
    }

    #[tokio::test]
    async fn mixed_resolutions_scale_entry_and_exit_without_accelerating_motion() {
        let (tx, mut rx) = input_channel();
        let (handoff, mut requests) = mpsc::channel(2);
        let mut c = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Right);
        (c.width, c.height) = (1440, 900);
        assert_eq!(c.target_size(), (1440, 900)); // v1 host
        c.host_size = Some((7680, 2160));
        assert!(c.motion(1439, 450, 1, 0));
        let y = scale_axis(450, 900, 2160);
        assert_eq!((c.x, c.y), (EDGE_INSET, y));
        assert_eq!(rx.recv().await, Some(Msg::ReleaseAll));
        assert!(c.motion(0, 0, 100, 1));
        assert_eq!((c.x, c.y), (106, y + 1));
        assert_eq!(rx.recv().await, Some(Msg::MouseMove {
            x: (106_i64 * 65535 / 7679) as u16,
            y: (i64::from(y + 1) * 65535 / 2159) as u16,
        }));
        assert!(!c.motion(0, 0, -107, -1));
        assert_eq!(requests.try_recv(), Ok(Handoff::Enter));
        assert_eq!(requests.try_recv(), Ok(Handoff::Leave(Some((1433, 450)))));
    }

    #[tokio::test]
    async fn shutdown_keeps_the_receiver_until_capture_drops() {
        let (tx, input) = input_channel();
        let (handoff, mut requests) = mpsc::channel(1);
        let enabled = Arc::new(AtomicBool::new(true));
        let stop = Stop(enabled.clone(), Arc::default());
        let worker = std::thread::spawn(move || {
            let sender = tx.tx.clone();
            let mut c = Capture::new(tx, handoff, enabled.clone(), Edge::Left);
            c.remote = true;
            while enabled.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            drop(c);
            assert!(!sender.is_closed());
            assert_eq!(sender.capacity() + 1, sender.max_capacity());
            Ok(())
        });
        let active = Active {
            #[cfg(windows)]
            _latency: None,
            stop,
            worker,
            sink: None,
            input: Some(input),
        };
        active.shutdown().await.unwrap();
        assert_eq!(requests.try_recv(), Ok(Handoff::Leave(None)));
    }

    #[test]
    fn kvm_controls_round_trip_with_both_v1_frame_layouts() {
        for msg in [
            Msg::ClipOffer {
                seq: 0,
                seen: 0,
                format: 4,
                bytes: 0,
            },
            Msg::Paused { on: true },
            Msg::ReleaseAll,
            Msg::Key {
                scan: 0xe01d,
                down: false,
            },
            Msg::MouseMove { x: 0, y: u16::MAX },
        ] {
            let packet = control(msg.clone());
            assert_eq!(packet[0], 2);
            assert_eq!(Msg::decode(&packet[1..]).unwrap(), msg);
            assert_eq!(decode_control(&packet[1..]).unwrap(), msg);
            assert_eq!(decode_control(&msg.encode()).unwrap(), msg);
        }
        assert!(decode_control(&[0, 0, 0, 2, 6]).is_err());
    }

    #[tokio::test]
    async fn mouse_coalescer_keeps_latest_position_without_dropping_keys() {
        let (mut tx, mut rx) = input_channel();
        let down = Msg::Key { scan: 0x1d, down: true };
        let up = Msg::Key {
            scan: 0x1d,
            down: false,
        };
        let click = Msg::MouseButton { button: 0, down: true };
        let wheel = Msg::Wheel {
            delta: -120,
            horizontal: false,
        };
        tx.try_send(down.clone()).unwrap();
        for x in 0..=10_000 {
            tx.try_send(Msg::MouseMove { x, y: 1 }).unwrap();
        }
        tx.try_send(click.clone()).unwrap();
        tx.try_send(Msg::MouseMove { x: 0, y: 0 }).unwrap();
        for msg in [wheel.clone(), up.clone(), Msg::ReleaseAll] {
            tx.try_send(msg).unwrap();
        }
        let last = Msg::MouseMove {
            x: u16::MAX,
            y: u16::MAX,
        };
        tx.try_send(last.clone()).unwrap();
        assert_eq!(rx.rx.len(), 5);
        for expected in [
            down,
            Msg::MouseMove { x: 10_000, y: 1 },
            click,
            Msg::MouseMove { x: 0, y: 0 },
            wheel,
            up,
            Msg::ReleaseAll,
            last,
        ] {
            assert_eq!(rx.recv().await, Some(expected));
        }
        drop(tx);
        assert_eq!(rx.recv().await, None);
    }

    #[test]
    fn motion_does_not_consume_the_last_reliable_slot() {
        let (mut tx, _rx) = input_channel();
        for _ in 1..tx.tx.max_capacity() {
            tx.try_send(Msg::Key { scan: 1, down: true }).unwrap();
        }
        tx.try_send(Msg::MouseMove { x: 3, y: 7 }).unwrap();
        tx.try_send(Msg::ReleaseAll).unwrap();
        tx.try_send(Msg::MouseMove { x: 4, y: 8 }).unwrap();
        assert!(tx.try_send(Msg::ReleaseAll).is_err());
    }

    #[tokio::test]
    async fn a_late_motion_notification_cannot_overtake_a_click() {
        let (mut tx, mut rx) = input_channel();
        let before = Msg::MouseMove { x: 1, y: 2 };
        let click = Msg::MouseButton { button: 0, down: true };
        let after = Msg::MouseMove { x: 3, y: 4 };
        tx.try_send(before.clone()).unwrap();
        rx.motion.ready.notified().await;
        // The sender runs between the consumer's wakeup and slot read.
        tx.try_send(click.clone()).unwrap();
        tx.try_send(after.clone()).unwrap();
        assert_eq!(rx.motion.take(rx.sequence), None);
        for expected in [before, click, after] {
            assert_eq!(rx.recv().await, Some(expected));
        }
    }

    #[test]
    fn a_full_reliable_queue_returns_control_to_the_local_device() {
        let (tx, _rx) = input_channel();
        let (handoff, mut requests) = mpsc::channel(2);
        let mut capture = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Right);
        assert!(capture.motion(1, 1, 1, 0));
        let key = Msg::Key { scan: 1, down: true };
        for _ in 0..capture.tx.tx.capacity() {
            assert!(capture.event(key.clone()));
        }
        assert!(capture.remote);
        assert!(capture.event(key.clone()));
        assert!(!capture.remote);
        assert!(!capture.enabled.load(Ordering::Acquire));
        assert!(!capture.event(key));
        assert_eq!(requests.try_recv(), Ok(Handoff::Enter));
        assert_eq!(requests.try_recv(), Ok(Handoff::Leave(None)));
    }

    #[test]
    fn crossing_back_preserves_position_and_prevents_immediate_reentry() {
        for (edge, (x, y), (dx, dy), (back_x, back_y), cursor) in [
            (Edge::Left, (0, 40), (-1, 0), (12, 5), (6, 45)),
            (Edge::Right, (100, 40), (1, 0), (-12, 5), (94, 45)),
            (Edge::Top, (50, 0), (0, -1), (5, 12), (55, 6)),
            (Edge::Bottom, (50, 80), (0, 1), (5, -12), (55, 74)),
        ] {
            let (tx, _rx) = input_channel();
            let (handoff, mut requests) = mpsc::channel(2);
            let mut capture = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), edge);
            (capture.width, capture.height) = (101, 81);
            assert!(!capture.motion(x, y, -dx, -dy));
            assert!(capture.motion(x, y, dx, dy));
            assert_eq!(requests.try_recv(), Ok(Handoff::Enter));
            assert!(!capture.motion(x, y, back_x, back_y));
            assert_eq!(requests.try_recv(), Ok(Handoff::Leave(Some(cursor))));
            assert!(!capture.motion(x, y, dx, dy));
            assert!(!capture.remote);
        }
    }

    #[test]
    fn virtual_desktop_crossing_uses_the_outer_edge_and_restores_negative_coordinates() {
        let (tx, _rx) = input_channel();
        let (handoff, mut requests) = mpsc::channel(2);
        let mut capture = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Left);
        capture.origin = (-100, -60);
        (capture.width, capture.height) = (201, 121);
        assert!(!capture.motion(0, 0, -1, 0));
        assert!(capture.motion(-100, -20, -1, 0));
        assert_eq!((capture.x, capture.y), (194, 40));
        assert!(!capture.motion(0, 0, 7, 5));
        assert_eq!(requests.try_recv(), Ok(Handoff::Enter));
        assert_eq!(requests.try_recv(), Ok(Handoff::Leave(Some((-94, -15)))));
    }

    #[tokio::test]
    async fn ctrl_alt_shift_k_toggles_once_per_press_and_releases_both_sides() {
        let (tx, mut rx) = input_channel();
        let (handoff, mut requests) = mpsc::channel(2);
        let mut capture = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Left);
        (capture.width, capture.height) = (101, 81);
        let k = |down| Msg::Key { scan: 0x25, down };
        let modifiers = [0xe01d, 0x38, 0x36];
        for scan in modifiers {
            assert!(!capture.event(Msg::Key { scan, down: true }));
        }
        assert!(capture.event(k(true)));
        assert!(capture.event(k(true)));
        assert!(capture.remote);
        assert_eq!((capture.x, capture.y), (50, 40));
        assert_eq!(requests.try_recv(), Ok(Handoff::Enter));
        for scan in modifiers {
            assert!(capture.event(Msg::Key { scan, down: false }));
        }
        assert!(capture.event(k(false)));
        let modifiers = [0x1d, 0xe038, 0x2a];
        for scan in modifiers {
            assert!(capture.event(Msg::Key { scan, down: true }));
        }
        assert!(capture.event(k(true)));
        assert!(capture.event(k(true)));
        assert!(capture.event(k(false)));
        assert!(!capture.remote);
        assert_eq!(requests.try_recv(), Ok(Handoff::Leave(None)));
        drop(capture);
        assert_eq!(rx.recv().await, Some(Msg::ReleaseAll));
        assert_eq!(rx.recv().await, Some(Msg::MouseMove { x: 32767, y: 32767 }));
        for scan in modifiers {
            assert_eq!(rx.recv().await, Some(Msg::Key { scan, down: true }));
        }
        assert_eq!(rx.recv().await, Some(Msg::ReleaseAll));
        assert_eq!(rx.recv().await, None);
    }

    #[test]
    fn incomplete_chords_and_k_repeats_do_not_steal_local_input() {
        let (tx, _rx) = input_channel();
        let (handoff, mut requests) = mpsc::channel(2);
        let mut capture = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Left);
        for scan in [0x1d, 0x38, 0x25, 0x2a, 0x25] {
            assert!(!capture.event(Msg::Key { scan, down: true }));
        }
        assert!(!capture.event(Msg::Key {
            scan: 0x25,
            down: false
        }));
        assert!(!capture.event(Msg::Key { scan: 0x58, down: true }));
        assert!(!capture.remote);
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn dropping_an_active_capture_requests_cursor_restoration() {
        let (tx, _rx) = input_channel();
        let (handoff, mut requests) = mpsc::channel(2);
        let mut capture = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Right);
        assert!(capture.motion(1, 1, 1, 0));
        drop(capture);
        assert_eq!(requests.try_recv(), Ok(Handoff::Enter));
        assert_eq!(requests.try_recv(), Ok(Handoff::Leave(None)));
    }

    #[tokio::test]
    async fn f12_releases_both_sides_and_never_reaches_the_peer() {
        let (tx, mut rx) = input_channel();
        let (handoff, mut requests) = mpsc::channel(2);
        let mut capture = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), Edge::Right);
        (capture.width, capture.height) = (101, 81);
        assert!(capture.motion(100, 25, 1, 0));
        assert!(capture.event(Msg::Key { scan: 0x58, down: true }));
        assert!(!capture.remote);
        assert!(capture.event(Msg::Key {
            scan: 0x58,
            down: false
        }));
        drop(capture);
        assert_eq!(requests.try_recv(), Ok(Handoff::Enter));
        assert_eq!(requests.try_recv(), Ok(Handoff::Leave(Some((94, 25)))));
        assert_eq!(rx.recv().await, Some(Msg::ReleaseAll));
        assert!(matches!(rx.recv().await, Some(Msg::MouseMove { .. })));
        assert_eq!(rx.recv().await, Some(Msg::ReleaseAll));
        assert_eq!(rx.recv().await, None);
    }

    #[tokio::test]
    async fn session_exchange_pauses_on_ipc_resume_and_stops_on_config_change() -> Result<()> {
        use iroh::{Endpoint, EndpointAddr, RelayMode, endpoint::presets::Minimal};
        let _serial = TEST_SESSIONS.lock().await;
        let dir = std::env::temp_dir().join(format!("rc-kvm-{}", iroh::SecretKey::generate().public()));
        let key = dir.join("device.key");
        Config { kvm_enabled: true, ..Default::default() }.save(&key)?;
        // Never enter a native input hook in CI. A loopback transport is not a LAN adapter.
        let endpoint = || Endpoint::builder(Minimal).relay_mode(RelayMode::Disabled)
            .clear_ip_transports().bind_addr("127.0.0.1:0").unwrap();
        let server = endpoint().alpns(vec![crate::term::ALPN.to_vec()]).bind().await?;
        let client = endpoint().bind().await?;
        let addr = EndpointAddr::new(server.id()).with_ip_addr(server.bound_sockets()[0]);
        let (out, incoming) = tokio::join!(client.connect(addr, crate::term::ALPN),
            async { server.accept().await.unwrap().await });
        let (out, incoming) = (out?, incoming?);
        let (mut tx, mut rx) = out.open_bi().await?;
        write_packet(&mut tx, &[1]).await?;
        let (send, recv) = incoming.accept_bi().await?;
        let mut state = Runtime::new(client.id());
        let session = run(&mut state, &incoming, send, recv, &key, crate::proto::PLATFORM_WINDOWS, true, false, None);
        let controller = async {
            assert_eq!(packet(&mut rx).await?, [0]);
            for on in [true, false] {
                remote_desktop((Default::default(), on));
                loop {
                    let data = packet(&mut rx).await?;
                    if data == [0] { continue; }
                    assert_eq!(data, control(Msg::Paused { on }));
                    break;
                }
                let expected = if on { RuntimePhase::PausedByDesktop } else { RuntimePhase::Standby };
                assert_eq!(status_snapshot().phase, expected);
                write_packet(&mut tx, &[1]).await?;
            }
            Config::update(&key, |cfg| cfg.kvm_enabled = false)?;
            Ok::<_, anyhow::Error>(())
        };
        let result = tokio::time::timeout(Duration::from_secs(6), async {
            tokio::try_join!(session, controller)
        }).await;
        remote_desktop(Default::default());
        client.close().await;
        server.close().await;
        let _ = std::fs::remove_dir_all(dir);
        assert!(matches!(result??, (SessionEnd::Disabled, ())));
        Ok(())
    }

    #[test]
    fn exchange_requires_both_peers_and_pauses_immediately_for_video_or_route_loss() {
        let mut latency = Latency::default();
        assert!(!latency.sample(Some(4.), 3.));
        assert!(latency.sample(Some(2.), 3.));
        let ready = mode(false, true, latency.active);
        assert_eq!(session_phase(ready, false, false), RuntimePhase::Standby);
        assert_eq!(session_phase(ready, true, false), RuntimePhase::DormKvm);
        assert_eq!(session_phase(ready, true, true), RuntimePhase::PausedByDesktop);
        assert_eq!(session_phase(mode(true, true, true), true, false), RuntimePhase::PausedByDesktop);
        assert_eq!(session_phase(mode(false, false, true), true, false), RuntimePhase::Standby);
        for _ in 0..3 { assert!(latency.sample(Some(4.), 3.)); }
        assert!(latency.sample(Some(2.), 3.));
        for _ in 0..3 { assert!(latency.sample(Some(4.), 3.)); }
        assert!(!latency.sample(Some(4.), 3.));
        assert!(latency.sample(Some(2.), 3.));
        assert!(!latency.sample(Some(6.1), 3.));
        assert!(latency.sample(Some(2.), 3.));
        assert!(!latency.sample(None, 3.));
    }

    #[tokio::test]
    async fn capture_crosses_each_edge_and_returns_through_the_opposite_edge() {
        let position = |x: i32, y: i32| Msg::MouseMove {
            x: (x * 65535 / 100) as u16,
            y: (y * 65535 / 80) as u16,
        };
        for (edge, (x, y), (dx, dy), (entry_x, entry_y)) in [
            (Edge::Left, (0, 40), (-1, 0), (100 - EDGE_INSET, 40)),
            (Edge::Right, (100, 40), (1, 0), (EDGE_INSET, 40)),
            (Edge::Top, (50, 0), (0, -1), (50, 80 - EDGE_INSET)),
            (Edge::Bottom, (50, 80), (0, 1), (50, EDGE_INSET)),
        ] {
            let (tx, mut rx) = input_channel();
            let (handoff, mut requests) = mpsc::channel(2);
            let mut capture = Capture::new(tx, handoff, Arc::new(AtomicBool::new(true)), edge);
            (capture.width, capture.height) = (101, 81);
            assert!(!capture.motion(50, 40, dx, dy), "{edge:?}");
            assert!(!capture.motion(x, y, -dx, -dy), "{edge:?}");
            assert!(!capture.remote);
            assert!(requests.is_empty());

            assert!(capture.motion(x, y, dx, dy), "{edge:?}");
            assert!(capture.remote);
            assert_eq!((capture.x, capture.y), (entry_x, entry_y));
            assert_eq!(requests.try_recv(), Ok(Handoff::Enter));
            assert_eq!(rx.recv().await, Some(Msg::ReleaseAll));
            assert_eq!(rx.recv().await, Some(position(entry_x, entry_y)));

            // Reaching the remote boundary is still remote. Only the next pixel crosses it.
            for step in 1..=EDGE_INSET {
                assert!(capture.motion(x, y, -dx, -dy), "{edge:?} step {step}");
                assert!(capture.remote);
                assert_eq!(
                    rx.recv().await,
                    Some(position(entry_x - dx * step, entry_y - dy * step))
                );
            }
            assert!(requests.is_empty());
            assert!(!capture.motion(x, y, -dx, -dy), "{edge:?}");
            assert!(!capture.remote);
            assert_eq!(
                requests.try_recv(),
                Ok(Handoff::Leave(Some((x - dx * EDGE_INSET, y - dy * EDGE_INSET))))
            );
            drop(capture);
            assert_eq!(rx.recv().await, Some(Msg::ReleaseAll));
            assert_eq!(rx.recv().await, None);
        }
    }
}
