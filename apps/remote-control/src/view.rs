//! `remote-control view <id>`: connects to a host and shows its screen in a window.

use std::{
    collections::HashSet,
    net::SocketAddr,
    path::PathBuf,
    sync::{
        Arc, Mutex, Once,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, bail};
use clap::Args;
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayConfig, RelayUrl, SecretKey,
    endpoint::{Connection, ConnectionError, RecvStream, SendStream},
};
use tokio::{sync::{mpsc, watch}, task::AbortHandle};
#[cfg(windows)]
use windows::Win32::Foundation::HWND;

#[cfg(windows)]
use crate::{
    decode::{Decoder, Picture},
    gpu::Gpu,
    present::{Presenter, is_minimized},
};
#[cfg_attr(not(windows), allow(unused_imports))]
use crate::{
    clipsync::ClipSync,
    i18n::{is_en, tr},
    log,
    mf::{self, Codec},
    net,
    proto::{CAN_HEVC, CAN_HEVC444, HostStats, MonitorDesc, Msg, read_msg},
    stats::{now_us, percentile},
    toolbar,
    video_rx::{self, Delivered, FrameQueue, RxCounters},
    window::{self, WindowState},
};

/// The Mac viewer's decoding and drawing (`render_loop` on Windows is below).
#[cfg(target_os = "macos")]
#[path = "mac/render.rs"]
mod render;

#[derive(Args)]
pub struct ViewArgs {
    /// Host device id.
    id: EndpointId,
    /// Direct address of the host (repeatable), e.g. a LAN or EasyTier IP:port.
    #[arg(long)]
    addr: Vec<SocketAddr>,
    /// A relay the host can be reached through (repeatable).
    #[arg(long)]
    via: Vec<RelayUrl>,
    /// This computer's own relay (repeatable).
    #[arg(long, value_delimiter = ',')]
    relay: Vec<RelayUrl>,
    /// Use no public relay (to meet or to find a direct way).
    #[arg(long)]
    no_public: bool,
    /// Only relays, no direct addresses (for tests).
    #[arg(long)]
    relay_only: bool,
    /// The host's name, for the window title.
    #[arg(long)]
    name: Option<String>,
    /// Highest bitrate in Mbit/s, instead of this device's choice in the Display
    /// menu (for tests; not saved).
    #[arg(long)]
    mbps: Option<f64>,
    /// Frames per second (0 = this screen's refresh rate), instead of this
    /// device's choice (for tests; not saved).
    #[arg(long)]
    fps: Option<u8>,
    /// Device key file (default: %APPDATA%\remote-control\device.key); the
    /// session signs its proof with it, unless --proof-stdin.
    #[arg(long)]
    key: Option<PathBuf>,
    /// Read the session key (hex) and its device proof from stdin, one per
    /// line (the lobby; with the service, only the service can read the device key).
    #[arg(long)]
    proof_stdin: bool,
    /// Show only this display, in a window of its own: the Display menu's
    /// "New window" (the host's display id, see `MonitorDesc::id`).
    #[arg(long)]
    display: Option<String>,
    /// Read the host-issued private parent grant from the anonymous stdin pipe.
    #[arg(long, hide = true, requires = "display")]
    private_display: bool,
    /// Continue the same window across privacy changes via its actual parent's inherited pipe.
    #[arg(long, hide = true, requires = "parent")]
    popout_pipe: bool,
    /// The window that opened this one: a drag past this display's edge is
    /// handed to the window showing the display the mouse is over.
    #[arg(long)]
    parent: Option<isize>,
    /// Close after this many seconds (for tests).
    #[arg(long)]
    seconds: Option<u64>,
    /// Move the host's pointer to a few points and check where it lands (for tests).
    #[arg(long)]
    probe: bool,
    /// Watch only: send no mouse or keyboard input (needed when host and
    /// viewer run on the same computer, or input would loop back).
    #[arg(long)]
    view_only: bool,
    /// Append one line of statistics per second to this CSV file.
    #[arg(long)]
    csv: Option<PathBuf>,
    /// Lowest pacing rate, as a multiple of 2 Mbps; 0 = plain BBR (for comparison).
    #[arg(long, default_value_t = 4.0)]
    floor_pacing: f64,
    /// Run lines appended to this file during the session (for tests):
    /// `move X Y` and `click X Y` (fractions of the picture), `keys SCAN...`
    /// (hex scan codes, pressed in order, released in reverse), `sas`,
    /// `monitor next|prev|N` (N from 1, may be out of range), `probe` (as --probe, now),
    /// `shot FILE.bmp` (save the picture shown now, half size), `picture res|fps|mbps|sharp|route V`
    /// (as the Display menu, see `picture_line`), `full` (full screen on or off),
    /// `privacy on|off` (toggle host privacy screen).
    #[arg(long)]
    script: Option<PathBuf>,
    /// The keyboard hook also takes injected keys marked as test keys, and
    /// logs every key it routes (for tests).
    #[arg(long, hide = true)]
    hook_test: bool,
    /// Save a picture of each cursor built from the host's shapes in this folder (for tests).
    #[arg(long, hide = true)]
    cursor_dump: Option<PathBuf>,
    /// Drop this percentage of the received video datagrams (for tests).
    #[arg(long, default_value_t = 0.0)]
    sim_loss: f64,
    /// With --sim-loss: mean number of datagrams lost in a row (1 = each on its own).
    #[arg(long, default_value_t = 1.0)]
    sim_burst: f64,
}

/// Filled by the render thread, emptied once a second.
#[derive(Default)]
struct RenderSecond {
    presented: u64,
    decoded: u64,
    decode_ms: Vec<f64>,
    /// Frame complete (all shards here) to Present returned.
    local_ms: Vec<f64>,
    host_ms: Vec<f64>,
    errors: u64,
    /// Longest time between two shown pictures that ended in this second.
    max_gap_ms: f64,
}

/// Input events gated by the host's `InputGuard` (`host.rs`).
pub fn is_input_msg(m: &Msg) -> bool {
    matches!(
        m,
        Msg::MouseMove { .. }
            | Msg::MouseDelta { .. }
            | Msg::MouseButton { .. }
            | Msg::Pen { .. }
            | Msg::Wheel { .. }
            | Msg::Key { .. }
            | Msg::LockKeys { .. }
            | Msg::TextInput { .. }
            | Msg::GamepadState(_)
    )
}

/// Control message paired with its enqueue-time `InputTick` timestamp (if input).
#[derive(Debug)]
pub struct StampedMsg {
    pub msg: Msg,
    pub tick_ms: Option<u32>,
}

impl StampedMsg {
    pub fn plain(msg: Msg) -> Self {
        Self { msg, tick_ms: None }
    }

    pub fn stamp(msg: Msg, epoch: Instant) -> Self {
        let tick_ms = is_input_msg(&msg).then(|| epoch.elapsed().as_millis() as u32);
        Self { msg, tick_ms }
    }
}

/// Cloneable control-stream sender that stamps input events at enqueue time so
/// QUIC write backpressure during stalls cannot disguise stale buffered input.
#[derive(Clone)]
pub struct CtrlTx {
    tx: mpsc::UnboundedSender<StampedMsg>,
    epoch: Instant,
}

impl CtrlTx {
    pub fn new(tx: mpsc::UnboundedSender<StampedMsg>, epoch: Instant) -> Self {
        Self { tx, epoch }
    }

    pub fn elapsed_ms(&self) -> u64 { self.epoch.elapsed().as_millis() as u64 }

    pub fn send(&self, msg: Msg) -> std::result::Result<(), mpsc::error::SendError<StampedMsg>> {
        self.tx.send(StampedMsg::stamp(msg, self.epoch))
    }
}

struct Shared {
    ctrl: CtrlTx,
    caps: watch::Sender<u8>,
    active_conn: Mutex<Connection>,
    /// Its endpoint (another one after a 线路 change).
    active_ep: Mutex<Endpoint>,
    reconnecting: AtomicBool,
    quit: AtomicBool,
    render: Mutex<RenderSecond>,
    host: Mutex<Option<HostStats>>,
    input_rtt: Mutex<Vec<f64>>,
    probe: Mutex<Vec<(u16, u16)>>,
    first_present: Once,
    last_picture: Mutex<Option<Instant>>,
    /// The last control message from the host (it answers a ping every 200 ms).
    last_heard: Mutex<Instant>,
    /// Closed here because the host went silent, see `HOST_SILENT`.
    silent: AtomicBool,
    /// `shot` from `--script`: where to save the next shown picture.
    shot: Mutex<Option<PathBuf>>,
    /// The host asks its user first (`Msg::Waiting`).
    waiting: AtomicBool,
    /// The host paused the picture: only a public relay between us.
    paused: AtomicBool,
    /// Why the host sends no picture now (`proto::HINT_*`).
    hint: std::sync::atomic::AtomicU8,
    /// When the host said Ctrl+Alt+Del did not go through.
    no_sas: Mutex<Option<Instant>>,
    /// Viewer-side physical gamepad poller (active when not view-only).
    gamepad: Mutex<Option<Arc<crate::gamepad::GamepadViewer>>>,
    /// Set once the host sends `Msg::GamepadDriverStatus` (proving it understands gamepad tags 90..93).
    gamepad_ready: Arc<AtomicBool>,
}

/// How long "Ctrl+Alt+Del did not go through" stays up.
const NO_SAS_SHOWN: Duration = Duration::from_secs(6);

/// The badge and the lines under it for a hint from the host.
fn hint_text(what: u8) -> Option<(&'static str, Vec<(String, String)>)> {
    use crate::proto::{HINT_LOCKED, HINT_MAC_PERMISSION, HINT_NO_DISPLAY, HINT_NO_SAS, HINT_RDP, HINT_UAC};
    let row = |k: &str, v: &str| (k.to_string(), v.to_string());
    Some(match what {
        HINT_RDP => (
            tr("对方正被 Windows 远程桌面 (RDP) 占用", "Remote PC is in a Windows Remote Desktop (RDP) session"),
            vec![
                row(
                    tr("原因", "Reason"),
                    tr(
                        "Windows RDP 会将图形桌面从控制台移走，无法直接采集画面",
                        "Windows RDP detaches the console graphics session, preventing screen capture",
                    ),
                ),
                row(
                    tr("恢复", "Resume"),
                    tr(
                        "断开 Windows 远程桌面 (RDP) 后，画面会自动恢复",
                        "Disconnect the Windows RDP session and the display will return automatically",
                    ),
                ),
            ],
        ),
        HINT_MAC_PERMISSION => (
            tr("对方的 Mac 还没允许录制屏幕", "The remote Mac has not allowed screen recording yet"),
            vec![
                row(
                    tr("对方操作", "On the Mac"),
                    tr(
                        "系统设置 › 隐私与安全性 › 录屏与系统录音，打开 Remote Control，再重新打开它",
                        "System Settings › Privacy & Security › Screen & System Audio Recording: turn on Remote Control, then reopen it",
                    ),
                ),
                row(
                    tr("键鼠", "Input"),
                    tr("同一页的「辅助功能」也要打开 Remote Control", "Also turn it on under Accessibility on the same page"),
                ),
            ],
        ),
        HINT_NO_DISPLAY => (
            tr("对方没有可用的屏幕", "No display available on remote PC"),
            vec![
                row(
                    tr("原因", "Reason"),
                    tr("笔记本合上了盖子，又没接显示器", "Laptop lid is closed with no external monitor"),
                ),
                row(
                    tr("画面", "Display"),
                    tr("打开盖子或接上显示器后自动回来", "Will return automatically when lid opens or monitor connects"),
                ),
            ],
        ),
        HINT_UAC => (
            tr(
                "对方屏幕上有管理员确认，请对方在自己电脑上点“是”",
                "UAC prompt on remote PC — ask them to click Yes",
            ),
            vec![
                row(
                    tr("画面", "Display"),
                    tr("对方点完后自动回来", "Will return automatically once confirmed"),
                ),
                row(
                    tr("以后", "Tip"),
                    tr(
                        "对方装上后台服务，就能远程点管理员确认",
                        "Install the background service on remote PC to interact with UAC",
                    ),
                ),
            ],
        ),
        HINT_LOCKED => (
            tr("对方已锁屏，请对方解锁", "Remote PC is locked — ask them to unlock"),
            vec![
                row(
                    tr("画面", "Display"),
                    tr("对方解锁后自动回来", "Will return automatically once unlocked"),
                ),
                row(
                    tr("以后", "Tip"),
                    tr(
                        "对方装上后台服务，锁屏时也能远程解锁",
                        "Install the background service on remote PC to unlock remotely",
                    ),
                ),
            ],
        ),
        HINT_NO_SAS => (
            tr("Ctrl+Alt+Del 没发过去", "Could not send Ctrl+Alt+Del"),
            vec![row(
                tr("原因", "Reason"),
                tr(
                    "对方没装后台服务；装上后才能远程按 Ctrl+Alt+Del",
                    "Background service is not installed on remote PC",
                ),
            )],
        ),
        _ => return None,
    })
}

/// One line for the lobby, which reads this window's output: `@status
/// connecting|waiting|connected|paused|resumed`, or `@status failed|closed\t<why>`.
fn status(s: &str) {
    println!("@status {s}");
}

/// The session's own key and its device proof (see `ident`).
fn session_key(a: &ViewArgs) -> Result<(SecretKey, String)> {
    let mut lines = std::io::stdin().lines();
    if a.private_display {
        let grant = lines.next().transpose()?.ok_or_else(|| anyhow!("missing private display grant"))?;
        if grant.parse::<EndpointId>().is_err() { bail!("invalid private display grant"); }
        *CHILD_GRANT.lock().unwrap() = Some(grant);
    }
    if a.proof_stdin {
        let mut next = || lines.next().transpose().ok().flatten().unwrap_or_default();
        let (hex, proof) = (next(), next());
        let bytes: Vec<u8> = (0..hex.trim().len() / 2)
            .filter_map(|i| u8::from_str_radix(hex.trim().get(i * 2..i * 2 + 2)?, 16).ok())
            .collect();
        let arr: [u8; 32] = bytes.try_into().map_err(|_| anyhow!("--proof-stdin: bad session key"))?;
        return Ok((SecretKey::from_bytes(&arr), proof.trim().to_string()));
    }
    let device = net::load_key(&a.key.clone().unwrap_or_else(net::default_key_path))?;
    let session = SecretKey::generate();
    let proof = crate::ident::issue(&device, session.public());
    Ok((session, proof))
}

/// The hello's virtual display part, asking for the display this window was
/// popped out for (if any) instead of the last one this device watched.
fn hello_vdisplay(device: &str, read_only: bool) -> crate::proto::VdisplayHello {
    let mut hello = crate::quality::build_vdisp_hello(device, read_only);
    if let Some(display) = window::pinned_display() {
        hello.last_display_id = display;
    }
    hello
}

fn require_h264(caps: &watch::Sender<u8>) {
    caps.send_if_modified(|bits| {
        let before = *bits;
        *bits &= !(CAN_HEVC | CAN_HEVC444);
        *bits != before
    });
}

fn desktop_hello(
    caps: &mut watch::Receiver<u8>,
    proof: String,
    quality: crate::proto::Quality,
    vdisplay: crate::proto::VdisplayHello,
    restore_vdisplays: Vec<crate::proto::VdisplaySpec>,
) -> Msg {
    let caps = *caps.borrow_and_update();
    match CHILD_GRANT.lock().unwrap().as_ref() {
        Some(grant) => Msg::PrivateHello { caps, proof, quality, vdisplay, grant: grant.clone() },
        None if caps & crate::proto::CAN_VDISPLAY_MEMORY != 0 =>
            Msg::HelloWithVdisplayMemory { caps, proof, quality, vdisplay, restore_vdisplays },
        None => Msg::Hello { caps, proof, quality, vdisplay },
    }
}

/// What a window popped out of this one needs to start a session of its own.
struct DetachSpec {
    device: String,
    key: PathBuf,
    addr: Vec<SocketAddr>,
    via: Vec<RelayUrl>,
    relay: Vec<RelayUrl>,
    no_public: bool,
    relay_only: bool,
    read_only: bool,
    lobby_issuer: Option<EndpointId>,
}

static DETACH: std::sync::OnceLock<DetachSpec> = std::sync::OnceLock::new();

/// One child per display in this parent session, including paused children.
#[derive(Debug, PartialEq, Eq)]
enum PopoutAction { Start, Pending, Existing(u32) }

fn reserve_popout(slots: &mut Vec<String>, display: &str, tracked: impl FnOnce() -> Option<u32>) -> PopoutAction {
    if slots.iter().any(|d| d == display) { return PopoutAction::Pending; }
    if let Some(pid) = tracked() { return PopoutAction::Existing(pid); }
    slots.push(display.to_owned());
    PopoutAction::Start
}

/// Open or bring forward this exact display's window; never switch the main picture.
pub fn detach_display(display: String, label: String, private_intent: bool) {
    if !can_detach_display() || display.is_empty() { return; }
    let epoch = PRIVATE_EPOCH.load(Ordering::Acquire);
    let (selected, monitors) = window::monitors_list();
    let Some(idx) = monitors.iter().position(|m| m.id == display) else { return };
    if window::pending_privacy() == Some(false) { return; }
    let private = private_intent || window::privacy_screen() || window::pending_privacy() == Some(true);
    if private && !private_target(&monitors[idx], idx == selected, private_popout_primary().as_deref()) { return; }
    let action = reserve_popout(&mut OPENING.lock().unwrap_or_else(|e| e.into_inner()), &display,
        || window::tracked_child(&display));
    match action {
        PopoutAction::Pending => return,
        PopoutAction::Existing(pid) => { window::focus_tracked_child(pid, &display); return; }
        PopoutAction::Start => {}
    }
    let hold = Opening(display.clone());
    if std::thread::Builder::new()
        .name("pop-out".into())
        .spawn(move || {
            let hold = hold;
            let result = if private {
                window::preparing_display(&label, |cancelled| open_private_display(&hold.0, &label, epoch, cancelled))
            } else {
                detach_in(&hold.0, &label, None, &|| false).map(|_| ())
            };
            if let Err(e) = result {
                log!("open a display window: {e:#}");
                window::mark_failed(&hold.0);
                drop(hold);
                if private { window::show_popout_error(&label, e.to_string()); }
            }
        })
        .is_err()
    {
        window::mark_failed(&display);
    }
}

static OPENING: Mutex<Vec<String>> = Mutex::new(Vec::new());
static HOST_POPOUTS: AtomicBool = AtomicBool::new(false);
pub(crate) static HOST_PRIVATE_SWITCH: AtomicBool = AtomicBool::new(false);
static CHILD_GRANT: Mutex<Option<String>> = Mutex::new(None);
static PARENT_GRANT: Mutex<Option<(String, String)>> = Mutex::new(None);
// A click made before the grant arrives must not use a different session's grant.
static PRIVATE_EPOCH: AtomicU64 = AtomicU64::new(0);

fn publish_popout_scope(confirmed: bool) {
    use crate::popout_link::{Mode, Scope};
    if window::detached() { return; }
    let (_, monitors) = window::monitors_list();
    let (mode, targets) = if window::privacy_screen() {
        match PARENT_GRANT.lock().unwrap().as_ref() {
            Some((grant, primary)) => (Mode::Private(grant.clone()), monitors.into_iter()
                .filter(|m| m.is_virtual && m.id != *primary).map(|m| m.id).collect()),
            None => (Mode::Waiting, Vec::new()),
        }
    } else {
        (Mode::Ordinary, monitors.into_iter().map(|m| m.id).collect())
    };
    crate::popout_link::publish(Scope { mode, targets }, confirmed);
}

fn clear_private_popout() {
    let mut grant = PARENT_GRANT.lock().unwrap();
    *grant = None;
    PRIVATE_EPOCH.fetch_add(1, Ordering::Release);
}

pub(crate) fn private_target(target: &crate::proto::MonitorDesc, current: bool, primary: Option<&str>) -> bool {
    target.is_virtual && !target.id.is_empty() && primary.map_or(!current, |id| id != target.id)
}

fn wait_private_grant(display: &str, epoch: u64, deadline: Instant, cancelled: &dyn Fn() -> bool) -> Result<Option<String>> {
    loop {
        if cancelled() { return Ok(None); }
        if PRIVATE_EPOCH.load(Ordering::Acquire) != epoch { bail!("{}", tr("隐私会话已结束，请重新打开", "Privacy session changed; open the display again")); }
        if let Some((grant, primary)) = &*PARENT_GRANT.lock().unwrap() {
            if primary == display { bail!("{}", tr("这块屏已在主窗口显示", "This display is already in the main window")); }
            return Ok(Some(grant.clone()));
        }
        if Instant::now() >= deadline {
            bail!("{}", tr("被控端未授权隐私副窗。请确认被控端已更新，再重试。", "No private-window grant from the host. Update the host and try again."));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn open_private_display(display: &str, label: &str, epoch: u64, cancelled: &dyn Fn() -> bool) -> Result<()> {
    let Some(grant) = wait_private_grant(display, epoch, Instant::now() + Duration::from_secs(10), cancelled)? else { return Ok(()) };
    let expired = || PRIVATE_EPOCH.load(Ordering::Acquire) != epoch;
    let pid = match detach_in(display, label, Some(&grant), &|| cancelled() || expired()) {
        Err(_) if cancelled() => return Ok(()),
        other => other?,
    };
    let deadline = Instant::now() + window::START_GRACE;
    loop {
        if cancelled() || expired() || Instant::now() >= deadline {
            window::cancel_starting_child(pid);
            if cancelled() { return Ok(()); }
            bail!("{}", tr("隐私副窗未能打开，主窗口不变", "The private window could not open; the main window is unchanged"));
        }
        match window::starting_child_shown(pid) {
            Some(true) => return Ok(()),
            Some(false) => std::thread::sleep(Duration::from_millis(150)),
            None => bail!("{}", private_start_failure(display, pid)),
        }
    }
}

/// Only accept a fixed failure marker from this launch; never show arbitrary log text.
fn private_start_failure(display: &str, pid: u32) -> &'static str {
    use std::io::Read;
    if let Some(spec) = DETACH.get() {
        let path = spec.key.with_file_name(format!("popout-{}.log", file_safe(display)));
        if let Ok(f) = std::fs::File::open(path) {
            let mut buf = Vec::new();
            let _ = f.take(64 * 1024).read_to_end(&mut buf);
            let marker = format!("@popout-capture-failed {pid}");
            if String::from_utf8_lossy(&buf).lines().any(|line| line == marker) {
                return capture_unavailable_text();
            }
        }
    }
    tr("副窗在显示画面前已退出，主窗口不变", "The secondary window exited before showing a picture; the main window is unchanged")
}

#[cfg(test)]
#[test]
fn repeat_popout_click_reuses_a_live_child_even_when_paused() {
    let mut opening = Vec::new();
    assert_eq!(reserve_popout(&mut opening, "v2", || None), PopoutAction::Start);
    assert_eq!(reserve_popout(&mut opening, "v2", || panic!("already opening")), PopoutAction::Pending);
    opening.clear(); // Now tracked, whether it has a picture or is waiting after a privacy switch.
    assert_eq!(reserve_popout(&mut opening, "v2", || Some(23)), PopoutAction::Existing(23));
    assert!(opening.is_empty());
    assert_eq!(reserve_popout(&mut opening, "v4", || None), PopoutAction::Start);
    assert_eq!(reserve_popout(&mut opening, "v2", || None), PopoutAction::Start); // old process actually exited
}

#[cfg(test)]
#[test]
fn private_popout_missing_grant_or_closed_epoch_never_starts_a_child() {
    let epoch = PRIVATE_EPOCH.load(Ordering::Acquire);
    assert!(wait_private_grant("B", epoch, Instant::now(), &|| true).unwrap().is_none());
    assert!(wait_private_grant("B", epoch.wrapping_sub(1), Instant::now(), &|| false).is_err());
    assert!(wait_private_grant("B", epoch, Instant::now(), &|| false).is_err());
}

pub fn private_popout_primary() -> Option<String> {
    PARENT_GRANT.lock().unwrap().as_ref().map(|(_, primary)| primary.clone())
}

struct Opening(String);
impl Drop for Opening {
    fn drop(&mut self) {
        OPENING.lock().unwrap_or_else(|e| e.into_inner()).retain(|id| id != &self.0);
        crate::toolbar::refresh();
    }
}

pub fn pending_popouts() -> Vec<String> {
    OPENING.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn can_detach_display() -> bool {
    DETACH.get().is_some() && HOST_POPOUTS.load(Ordering::Acquire)
}

/// A display id as part of a file name: the host's device names carry `\`.
fn file_safe(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(64).collect()
}

/// A lobby session must ask its own node for the live route and for a proof of
/// a *new* ephemeral key. Never use the local settings key as a fallback.
fn lobby_popout(spec: &'static DetachSpec, issuer: EndpointId) -> Result<(DialPlan, SecretKey, String)> {
    // pipe::call bounds busy-pipe retries, not a stalled reply on an open
    // handle. Keep the user-facing deadline independent and bound stragglers.
    use std::sync::atomic::AtomicUsize;
    static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
    struct Permit;
    impl Drop for Permit {
        fn drop(&mut self) { IN_FLIGHT.fetch_sub(1, Ordering::Relaxed); }
    }
    IN_FLIGHT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 4).then_some(n + 1))
        .map_err(|_| anyhow!("local node is busy opening other display windows"))?;
    let permit = Permit;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new().name("popout-node".into()).spawn(move || {
        let _permit = permit;
        let result = (|| {
            let wait = Duration::from_millis(500);
            let reply = crate::node::call_here_with_wait(&format!("dial\t{}", spec.device), wait)?;
            let plan = parse_dial_reply(&reply).ok_or_else(|| anyhow!("local node did not return a route"))?;
            let key = SecretKey::generate();
            let reply = crate::node::call_here_with_wait(&format!("proof\t{}", key.public()), wait)?;
            let proof = reply.strip_prefix("ok\t").map(str::trim).filter(|p| !p.is_empty())
                .ok_or_else(|| anyhow!("local node did not issue a session proof"))?;
            if !same_popout_issuer(key.public(), proof, issuer) {
                bail!("display session proof does not match the parent device");
            }
            Ok((plan, key, proof.to_owned()))
        })();
        let _ = tx.send(result);
    })?;
    rx.recv_timeout(Duration::from_secs(4)).map_err(|_| anyhow!("local node did not answer in time"))?
}

fn same_popout_issuer(session: EndpointId, proof: &str, issuer: EndpointId) -> bool {
    !proof.is_empty() && crate::ident::identify(session, proof).is_ok_and(|id| id == issuer)
}

fn detach_in(display: &str, label: &str, private_grant: Option<&str>, cancelled: &dyn Fn() -> bool) -> Result<u32> {
    use std::io::Write;
    let Some(spec) = DETACH.get() else { bail!("no session to open a window from") };
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    #[cfg(windows)]
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Pass the base host name; the detached window dynamically appends its
    // currently selected display label in `window::name()`.
    let title = if window::name().is_empty() {
        label.to_string()
    } else {
        window::name()
    };
    let mut args: Vec<String> = vec![
        "view".into(),
        spec.device.clone(),
        "--display".into(),
        display.into(),
        "--name".into(),
        title.clone(),
        "--key".into(),
        spec.key.display().to_string(),
    ];
    args.extend(["--parent".into(), window::this_window().to_string(), "--popout-pipe".into()]);
    if private_grant.is_some() { args.push("--private-display".into()); }
    if spec.read_only || !window::input() {
        args.push("--view-only".into());
    }
    let signed = spec.lobby_issuer.map(|issuer| lobby_popout(spec, issuer)).transpose()?;
    let (addr, via, relay, no_public) = match &signed {
        Some((plan, _, _)) => {
            args.push("--proof-stdin".into());
            (&plan.addrs, &plan.via, &plan.own, spec.no_public || !plan.public)
        }
        None => (&spec.addr, &spec.via, &spec.relay, spec.no_public),
    };
    for a in addr {
        args.extend(["--addr".into(), a.to_string()]);
    }
    for v in via.iter().filter(|v| !no_public || net::public_index(v).is_none()) {
        args.extend(["--via".into(), v.to_string()]);
    }
    for r in relay.iter().filter(|r| !no_public || net::public_index(r).is_none()) {
        args.extend(["--relay".into(), r.to_string()]);
    }
    if no_public {
        args.push("--no-public".into());
    }
    if spec.relay_only {
        args.push("--relay-only".into());
    }
    if window::is_closed() || cancelled() {
        bail!("{}", tr("打开副窗已取消", "Opening the display was cancelled"));
    }
    log!("a window for {title} ({label}): {}", args.join(" "));
    // The window's own output goes to `popout-<display>.log`, as the lobby's
    // windows have theirs: a window that dies at once leaves the reason there,
    // and a second display's window does not truncate the first one's.
    let name = format!("popout-{}.log", file_safe(display));
    let mut out = std::fs::File::create(spec.key.with_file_name(name))?;
    let mut cmd = std::process::Command::new(crate::install::live_exe()?);
    cmd.args(&args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::from(out.try_clone()?))
        .stderr(std::process::Stdio::from(out.try_clone()?));
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let spawned = cmd.spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => {
            let _ = writeln!(out, "spawn failed: {e:#}");
            return Err(e.into());
        }
    };
    if signed.is_some() || private_grant.is_some() {
        let write_res = (|| -> Result<()> {
            let input = child.stdin.as_mut().ok_or_else(|| anyhow!("missing session pipe"))?;
            if let Some(grant) = private_grant { writeln!(input, "{grant}")?; }
            if let Some((_, key, proof)) = signed {
                let hex: String = key.to_bytes().iter().map(|b| format!("{b:02x}")).collect();
                writeln!(input, "{hex}\n{proof}")?;
            }
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    }
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
        unsafe {
            let _ = AllowSetForegroundWindow(child.id());
        }
    }
    let pid = child.id();
    let pipe = match crate::popout_link::writer(child.stdin.take().ok_or_else(|| anyhow!("missing window state pipe"))?) {
        Ok(pipe) => pipe,
        Err(e) => { let _ = child.kill(); let _ = child.wait(); return Err(e); }
    };
    window::track_detached(display.to_string(), child, pipe);
    Ok(pid)
}

pub fn run(a: ViewArgs) -> Result<()> {
    let key = a.key.clone().unwrap_or_else(net::default_key_path);
    crate::i18n::init_from_key(&key);
    crate::theme::init_from_key(&key);
    #[cfg(target_os = "macos")]
    crate::macviewer::init_keys(crate::store::settings_path(&key));
    let r = run_inner(&a);
    if let Err(e) = &r {
        status(&format!("failed\t{e:#}"));
    }
    r
}

/// Interactive preview of the session control window (no network or keyboard hook).
#[cfg(feature = "preview")]
pub fn run_preview(name: &str, no_display: bool, start_full: bool) -> Result<()> {
    let key = net::default_key_path();
    crate::i18n::init_from_key(&key);
    crate::theme::init_from_key(&key);
    window::set_preview_mode();

    let (stamped_tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<StampedMsg>();
    let ctrl_tx = CtrlTx::new(stamped_tx.clone(), Instant::now());
    let (plain_tx, mut plain_rx) = tokio::sync::mpsc::unbounded_channel::<Msg>();
    std::thread::Builder::new().name("preview-plain-fwd".into()).spawn(move || {
        while let Some(m) = plain_rx.blocking_recv() {
            if stamped_tx.send(StampedMsg::plain(m)).is_err() {
                break;
            }
        }
    })?;
    let state = window::WindowState::new(ctrl_tx, (1920, 1080), true, false);
    crate::quality::start("preview-device", None, None);
    crate::quality::connect(plain_tx.clone());
    crate::quality::set_streaming(
        (2560, 1440),
        crate::proto::Streaming { fps: 120, max_kbps: 25_000, can444: true, yuv444: false, detached_display_supported: false, private_primary_switch: false, multi_touch_supported: false, host_mac: false },
    );
    let _ = crate::audio::config::start("preview-device");
    crate::audio::config::connect(plain_tx);
    crate::audio::config::on_host_audio_state(70, false);

    let initial_monitors = if no_display {
        Vec::new()
    } else {
        vec![
            crate::proto::MonitorDesc {
                name: "DISPLAY1".into(),
                id: "phys-1".into(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                primary: true,
                rotation: 0,
                hz: 144,
                is_virtual: false,
                kind: 0,
                slot: 0,
                dpi_percent: 150, dpi_min_percent: 100, dpi_max_percent: 300,
            },
            crate::proto::MonitorDesc {
                name: "DISPLAY2".into(),
                id: "virt-1".into(),
                x: 2560,
                y: 0,
                width: 1920,
                height: 1080,
                primary: false,
                rotation: 0,
                hz: 120,
                is_virtual: true,
                kind: crate::proto::VDISP_KIND_TEMP,
                slot: 1,
                dpi_percent: 100, dpi_min_percent: 100, dpi_max_percent: 300,
            },
        ]
    };
    window::set_vdriver_status(crate::proto::VDRIVER_INSTALLED, String::new());
    window::set_monitors(0, &initial_monitors);
    window::set_no_display(no_display);
    let initial_windows = if no_display {
        Vec::new()
    } else {
        vec![
            crate::proto::WindowDesc {
                hwnd: 0x1001,
                app_key: "code".into(),
                app_name: "VS Code".into(),
                title: "toolbar.rs — remote-control".into(),
                monitor: 1,
                minimized: false,
                ..Default::default()
            },
            crate::proto::WindowDesc {
                hwnd: 0x1002,
                app_key: "explorer".into(),
                app_name: crate::i18n::tr("文件", "Explorer").into(),
                title: crate::i18n::tr("项目文档 — 文件资源管理器", "Project Docs — File Explorer").into(),
                monitor: 1,
                minimized: false,
                ..Default::default()
            },
            crate::proto::WindowDesc {
                hwnd: 0x1003,
                app_key: "msedge".into(),
                app_name: "Edge".into(),
                title: crate::i18n::tr("设计规范参考 - Microsoft Edge", "Design Spec - Microsoft Edge").into(),
                monitor: 0,
                minimized: false,
                ..Default::default()
            },
            crate::proto::WindowDesc {
                hwnd: 0x1004,
                app_key: "wechat".into(),
                app_name: crate::i18n::tr("微信", "WeChat").into(),
                title: crate::i18n::tr("微信", "WeChat").into(),
                monitor: 0,
                minimized: false,
                ..Default::default()
            },
        ]
    };
    window::set_remote_windows(initial_windows.clone());

    toolbar::update(
        toolbar::Tone::Good,
        crate::i18n::tr("局域网直连 · 3 ms", "LAN direct · 3 ms").into(),
        vec![
            (crate::i18n::tr("线路", "Route").into(), crate::i18n::tr("局域网直连", "LAN direct").into()),
            (crate::i18n::tr("延迟", "Latency").into(), "3 ms".into()),
            (crate::i18n::tr("画面", "Video").into(), "2560×1440 · 120 fps".into()),
            (crate::i18n::tr("码率", "Bitrate").into(), "14.2 Mbps".into()),
            (crate::i18n::tr("编码", "Codec").into(), "HEVC (NVENC)".into()),
            (crate::i18n::tr("丢包", "Loss").into(), "0.0%".into()),
        ],
        false,
    );

    std::thread::Builder::new().name("preview-view-ctl".into()).spawn(move || {
        let mut mons = initial_monitors;
        let mut wins = initial_windows;
        let mut idx = 0usize;
        let mut next_id = 2u32;
        while let Some(stamped) = rx.blocking_recv() {
            match stamped.msg {
                Msg::SelectMonitor { index } => {
                    if (index as usize) < mons.len() {
                        idx = index as usize;
                        window::set_monitors(idx, &mons);
                    }
                }
                Msg::WatchWindows { mode } => {
                    if mode >= crate::proto::WIN_WATCH_LIST {
                        window::set_remote_windows(wins.clone());
                    }
                }
                Msg::MoveWindowToMonitor { hwnd, monitor } => {
                    if let Some(pos) = wins.iter().position(|w| w.hwnd == hwnd) {
                        let mut w = wins.remove(pos);
                        w.monitor = monitor;
                        w.minimized = false;
                        wins.insert(0, w);
                        window::set_remote_windows(wins.clone());
                    }
                }
                Msg::VirtualDisplayCreate { width, height, hz, auto, .. } => {
                    let id = format!("virt-{next_id}");
                    next_id += 1;
                    mons.push(crate::proto::MonitorDesc {
                        name: format!("DISPLAY{}", mons.len() + 1),
                        id,
                        x: 0,
                        y: 0,
                        width: width.into(),
                        height: height.into(),
                        primary: mons.is_empty(),
                        rotation: 0,
                        hz,
                        is_virtual: true,
                        kind: if auto { crate::proto::VDISP_KIND_AUTO } else { crate::proto::VDISP_KIND_TEMP },
                        slot: mons.len() as u8,
                        dpi_percent: 100, dpi_min_percent: 100, dpi_max_percent: 300,
                    });
                    idx = mons.len() - 1;
                    window::set_no_display(false);
                    window::set_monitors(idx, &mons);
                    let pic = window::picture();
                    if !pic.is_invalid() {
                        unsafe {
                            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(pic), None, false);
                        }
                    }
                }
                Msg::VirtualDisplayClose { id } => {
                    mons.retain(|m| m.id != id);
                    if idx >= mons.len() {
                        idx = mons.len().saturating_sub(1);
                    }
                    window::set_monitors(idx, &mons);
                    if mons.is_empty() {
                        window::set_no_display(true);
                    }
                }
                Msg::VirtualDisplayDriverInstall => {
                    window::set_vdriver_status(crate::proto::VDRIVER_INSTALLED, String::new());
                }
                Msg::Audio(cfg) => {
                    if cfg.host_volume <= 100 {
                        crate::audio::config::on_host_audio_state(cfg.host_volume, cfg.host_volume == 0);
                    }
                }
                _ => {}
            }
        }
    })?;

    let _pic = window::create(state, name, (1180, 700))?;
    if start_full {
        window::toggle_fullscreen();
    }
    window::run_loop();
    Ok(())
}

/// Parsed `"ok\t{addrs}\t{via}\t{own}\t{public}[\t{name}]"` reply from the local node's `dial` command.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DialPlan {
    addrs: Vec<SocketAddr>,
    via: Vec<RelayUrl>,
    own: Vec<RelayUrl>,
    public: bool,
}

fn parse_dial_reply(reply: &str) -> Option<DialPlan> {
    let body = reply.strip_prefix("ok\t")?;
    let mut parts = body.split('\t');
    let addrs_s = parts.next()?;
    let via_s = parts.next()?;
    let own_s = parts.next()?;
    let public_s = parts.next()?;
    let addrs = addrs_s
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<SocketAddr>().ok())
        .collect();
    let via = via_s
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<RelayUrl>().ok())
        .collect();
    let own = own_s
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<RelayUrl>().ok())
        .collect();
    let public = public_s.trim() != "0";
    Some(DialPlan { addrs, via, own, public })
}

/// How this window reaches the host, on either 线路.
struct Link {
    id: EndpointId,
    secret: SecretKey,
    relays: net::Relays,
    addrs: Vec<SocketAddr>,
    via: Vec<RelayUrl>,
    /// Initial `--no-public` flag; node refreshes may never re-enable public relays.
    no_public: bool,
    /// True only when lobby-launched (`--proof-stdin`); manual CLI invocations never
    /// query or clobber their explicit `--addr`/`--no-public` from another local node.
    from_lobby: bool,
}

impl Link {
    fn new(a: &ViewArgs, secret: SecretKey, proof: String) -> Link {
        let mut via = a.via.clone();
        if via.is_empty() {
            via = a.relay.clone();
            if !a.no_public && a.relay.is_empty() {
                via.extend(net::public_relays());
            }
        }
        let relays = net::Relays { own: a.relay.clone(), public: !a.no_public, theirs: a.via.clone(), token: Some(proof), keep: false };
        // 只走中转 with a primary relay set tests that relay alone (no rollover).
        let settings = crate::store::Settings::load(&crate::store::settings_path(&a.key.clone().unwrap_or_else(net::default_key_path)));
        if settings.primary {
            net::set_primary(settings.relays.first().cloned().unwrap_or_default());
        }
        Link {
            id: a.id,
            secret,
            relays,
            addrs: a.addr.clone(),
            via,
            no_public: a.no_public,
            from_lobby: a.proof_stdin,
        }
    }

    fn own_with_primary(&self, primary: &[RelayUrl]) -> Vec<RelayUrl> {
        let own: Vec<RelayUrl> = self.via.iter().filter(|u| net::public_index(u).is_none()).cloned().collect();
        let only: Vec<RelayUrl> = own.iter().filter(|u| primary.iter().any(|p| rc_net::select::same_relay(p, u))).cloned().collect();
        if only.is_empty() { own } else { only }
    }

    /// The self-hosted relays to the host: what 只走中转 goes through (a
    /// public relay carries no session, see `rc_net::select`). With a
    /// primary relay set and offered by the host, only that one.
    fn own(&self) -> Vec<RelayUrl> {
        let primary = rc_net::select::primary();
        self.own_with_primary(&primary)
    }

    fn dial_parts_with_primary(&self, relay_only: bool, primary: &[RelayUrl]) -> (Vec<SocketAddr>, Vec<RelayUrl>) {
        let own = self.own_with_primary(primary);
        match (relay_only, own.is_empty()) {
            (false, _) => (self.addrs.clone(), self.via.clone()),
            (true, true) if self.from_lobby || !self.relays.public => (Vec::new(), Vec::new()),
            // --relay-only without a self-hosted relay (tests): the relays it has.
            (true, true) => (Vec::new(), self.via.clone()),
            (true, false) => (Vec::new(), own),
        }
    }

    fn dial_parts(&self, relay_only: bool) -> (Vec<SocketAddr>, Vec<RelayUrl>) {
        let primary = rc_net::select::primary();
        self.dial_parts_with_primary(relay_only, &primary)
    }

    fn dial_target_with_primary(&self, relay_only: bool, primary: &[RelayUrl]) -> EndpointAddr {
        let (ips, via) = self.dial_parts_with_primary(relay_only, primary);
        net::dial_addr(self.id, &ips, &via)
    }

    fn dial_target(&self, relay_only: bool) -> EndpointAddr {
        let primary = rc_net::select::primary();
        self.dial_target_with_primary(relay_only, &primary)
    }

    /// Merges a refreshed local-node dial plan into this `Link` while honoring
    /// `--no-public` and keeping fallback addresses if the node momentarily has
    /// none (e.g. during a host restart). Returns any newly discovered
    /// self-hosted relay URLs that must be learned + registered on the live
    /// endpoint with our device-proof `auth_token`.
    fn merge_dial(&mut self, plan: DialPlan) -> Vec<RelayUrl> {
        let mut old_known: Vec<RelayUrl> = Vec::new();
        for u in self.relays.own.iter().chain(&self.relays.theirs) {
            if net::public_index(u).is_none() && !old_known.contains(u) {
                old_known.push(u.clone());
            }
        }

        let allow_public = plan.public && !self.no_public;
        self.relays.public = allow_public;

        if !plan.addrs.is_empty() {
            let max_addrs = 8usize.max(plan.addrs.len());
            let mut merged = Vec::with_capacity(plan.addrs.len() + self.addrs.len());
            for a in plan.addrs {
                if !merged.contains(&a) {
                    merged.push(a);
                }
            }
            for &old in &self.addrs {
                if merged.len() >= max_addrs {
                    break;
                }
                if !merged.contains(&old) {
                    merged.push(old);
                }
            }
            self.addrs = merged;
        }

        let mut new_own: Vec<RelayUrl> = Vec::new();
        for u in plan.own {
            if net::public_index(&u).is_none() && !new_own.contains(&u) {
                new_own.push(u);
            }
        }
        if !new_own.is_empty() {
            self.relays.own = new_own;
        }

        let mut new_via: Vec<RelayUrl> = Vec::new();
        for u in plan.via {
            if (!allow_public && net::public_index(&u).is_some()) || new_via.contains(&u) {
                continue;
            }
            new_via.push(u);
        }
        if !new_via.is_empty() {
            // If the node temporarily lost the host's self-hosted relay and only
            // returned public relays, keep previously known self-hosted relays so
            // `relay_only` stays functional.
            if !new_via.iter().any(|u| net::public_index(u).is_none()) {
                for u in &self.via {
                    if net::public_index(u).is_none() && !new_via.contains(u) {
                        new_via.push(u.clone());
                    }
                }
            }
            self.via = new_via.clone();
            self.relays.theirs = new_via;
        } else {
            if !allow_public {
                self.via.retain(|u| net::public_index(u).is_none());
                self.relays.theirs.retain(|u| net::public_index(u).is_none());
            }
            if self.via.is_empty() {
                if !self.relays.own.is_empty() {
                    self.via = self.relays.own.clone();
                } else if allow_public {
                    self.via = net::public_relays();
                }
            }
        }

        let mut newly_discovered = Vec::new();
        for u in self.relays.own.iter().chain(&self.relays.theirs) {
            if net::public_index(u).is_none() && !old_known.contains(u) && !newly_discovered.contains(u) {
                newly_discovered.push(u.clone());
            }
        }
        newly_discovered
    }

    /// A new endpoint and the host's address. An endpoint with IP transports
    /// always finds the direct paths and one without never does, so another
    /// 线路 is another endpoint.
    async fn open(&self, relay_only: bool) -> Result<(Endpoint, EndpointAddr)> {
        let own = self.own();
        let relays = match (relay_only, own.is_empty()) {
            (false, _) => self.relays.clone(),
            (true, true) if self.from_lobby || !self.relays.public => {
                net::Relays { public: false, theirs: Vec::new(), ..self.relays.clone() }
            }
            // --relay-only without a self-hosted relay (tests): the relays it has.
            (true, true) => self.relays.clone(),
            (true, false) => net::Relays { public: false, theirs: own, ..self.relays.clone() },
        };
        let ep = net::endpoint(self.secret.clone(), &relays, !relay_only).await?;
        Ok((ep, self.dial_target(relay_only)))
    }
}

/// How long 只走中转 tries the relay before it goes 自动 again; never with a
/// primary relay set: 只走中转 then tests that relay (see [`testing_relay`]).
const RELAY_TRY: Duration = Duration::from_secs(10);

/// 只走中转 with a primary relay: a test of that relay, which stays on it.
fn testing_relay() -> bool {
    !rc_net::select::primary().is_empty()
}

fn notify_clear_addrs(from_lobby: bool, id: EndpointId) {
    if !from_lobby {
        return;
    }
    let req = format!("clear-addrs\t{id}");
    let _ = std::thread::Builder::new().name("clear-addrs".into()).spawn(move || {
        let _ = crate::node::call_here_with_wait(&req, Duration::from_millis(250));
    });
}

async fn dial_link(ep: &Endpoint, link: &mut Link, relay_only: bool, limit: Duration) -> net::DialResult {
    let (addrs, relays) = link.dial_parts(relay_only);
    rc_relay::tls::learn_all(&relays);
    let outcome = net::connect_with_fallback(ep, link.id, &addrs, &relays, &[], crate::proto::ALPN, limit, || None).await;
    if outcome.poisoned_addrs {
        log!("stale cached direct address caused handshake abort; switched to relay and cleared cached addresses");
        link.addrs.clear();
        notify_clear_addrs(link.from_lobby, link.id);
    }
    outcome.result
}

/// Named-pipe I/O is blocking; never run it on the control/media reader.
async fn local_node_reply(req: String) -> Option<String> {
    tokio::time::timeout(
        Duration::from_millis(500),
        tokio::task::spawn_blocking(move || {
            crate::node::call_here_with_wait(&req, Duration::from_millis(250))
        }),
    )
    .await
    .ok()?
    .ok()?
    .ok()
}

/// Refresh direct candidates and register newly discovered self-hosted relays
/// for the initial recovery retry and mid-session reconnect.
async fn refresh_link_from_node(ep: &Endpoint, link: &mut Link) {
    if !link.from_lobby {
        return;
    }
    let Some(raw) = local_node_reply(format!("dial\t{}", link.id)).await else { return };
    let Some(plan) = parse_dial_reply(&raw) else { return };
    let old_addrs = link.addrs.clone();
    let old_via = link.via.clone();
    let new_relays = link.merge_dial(plan);
    if !new_relays.is_empty() {
        rc_relay::tls::learn_all(&new_relays);
        for url in &new_relays {
            let mut cfg = RelayConfig::from(url.clone());
            if let Some(ref token) = link.relays.token {
                cfg = cfg.with_auth_token(token.clone());
            }
            ep.insert_relay(url.clone(), Arc::new(cfg)).await;
        }
    }
    if link.addrs != old_addrs || link.via != old_via || !new_relays.is_empty() {
        log!(
            "refreshed dial candidates from local node: {} direct, {} relay ({} new self-hosted)",
            link.addrs.len(),
            link.via.len(),
            new_relays.len()
        );
    }
}

fn run_inner(a: &ViewArgs) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let t_start = Instant::now();
    crate::term::set_session(a.id, &a.name.clone().unwrap_or_else(|| a.id.fmt_short().to_string()));
    status("connecting");
    // A window popped out of another one shows that display alone and opens no
    // further windows; the one it came from opens sessions to the same host.
    let (secret, proof) = session_key(a)?;
    let auth_ready = Instant::now();
    log!("viewer startup: session credentials ready at {} ms", t_start.elapsed().as_millis());
    if a.popout_pipe { crate::popout_link::start_reader()?; }
    window::set_parent(a.parent.unwrap_or(0));
    if let Some(display) = a.display.clone() {
        window::set_detached(&display);
    } else {
        let _ = DETACH.set(DetachSpec {
            device: a.id.to_string(),
            key: a.key.clone().unwrap_or_else(net::default_key_path),
            addr: a.addr.clone(),
            via: a.via.clone(),
            relay: a.relay.clone(),
            no_public: a.no_public,
            relay_only: a.relay_only,
            read_only: a.view_only,
            lobby_issuer: if a.proof_stdin {
                if proof.is_empty() { bail!("missing lobby session proof") }
                Some(crate::ident::identify(secret.public(), &proof)?)
            } else { None },
        });
    }
    // Every window of this device takes the picture the others chose: that
    // choice is the device's line, so each window only watches that file.
    crate::quality::follow_shared(a.id.to_string());
    // Whether HEVC (and its 4:4:4) decodes here, found out while connecting.
    #[cfg(windows)]
    let hevc = std::thread::spawn(|| -> Result<u8> {
        mf::init_thread()?;
        let gpu = Gpu::default_adapter()?;
        Decoder::available(&gpu.device, Codec::Hevc)?;
        Ok(CAN_HEVC | if Decoder::can_444(&gpu.device) { CAN_HEVC444 } else { 0 })
    });
    #[cfg(not(windows))]
    let hevc = std::thread::spawn(|| -> Result<u8> {
        let _ = CAN_HEVC444;
        render::hevc_caps()
    });
    crate::cc::set_pacing_gain(a.floor_pacing);
    let mut link = Link::new(a, secret, proof.clone());
    let mut relay_only = a.relay_only || (!link.own().is_empty() && crate::quality::saved(&a.id.to_string()).relay_only);
    let bind_start = Instant::now();
    let (mut ep, _) = rt.block_on(link.open(relay_only))?;
    log!("viewer startup: setup {} ms, endpoint creation {} ms",
        bind_start.duration_since(auth_ready).as_millis(), bind_start.elapsed().as_millis());
    let first_limit = if relay_only && !a.relay_only && !testing_relay() { RELAY_TRY } else { Duration::from_secs(15) };
    let init_parts = link.dial_parts(relay_only);
    log!(
        "initial dial ({}): {} direct addr(s), {} relay(s)",
        if relay_only { "relay-only" } else { "auto" },
        init_parts.0.len(),
        init_parts.1.len()
    );
    let dial_start = Instant::now();
    let mut first = rt.block_on(dial_link(&ep, &mut link, relay_only, first_limit));
    log!("viewer startup: first dial took {} ms", dial_start.elapsed().as_millis());
    if relay_only && !a.relay_only && !testing_relay() && !matches!(first, net::DialResult::Connected(_)) {
        log!("no connection through the relay in {} s: 自动 instead", RELAY_TRY.as_secs());
        rt.block_on(async {
            let _ = tokio::time::timeout(Duration::from_millis(1500), ep.close()).await;
        });
        relay_only = false;
        (ep, _) = rt.block_on(link.open(false))?;
        first = rt.block_on(dial_link(&ep, &mut link, false, Duration::from_secs(15)));
    } else if !relay_only && link.from_lobby && !matches!(first, net::DialResult::Connected(_)) {
        // Cold-start recovery: if the first attempt raced relay/QAD startup or
        // hit a stale direct address, refresh candidates from the local node,
        // clear inactive IP paths in memory, and perform one fast retry.
        let tried_addrs = link.addrs.clone();
        log!("initial dial did not connect; refreshing candidates from local node and retrying once");
        first = rt.block_on(async {
            ep.clear_ip_addrs(link.id).await;
            refresh_link_from_node(&ep, &mut link).await;
            let (_, relays) = link.dial_parts(false);
            if !relays.is_empty() {
                let _ = tokio::time::timeout(Duration::from_millis(1200), ep.online()).await;
            }
            // If the node returned the exact same non-LAN addresses that just failed
            // and relays exist, drop those stale WAN addresses on the recovery retry
            // so the handshake succeeds via relay and upgrades via QNT.
            if link.addrs == tried_addrs && !relays.is_empty() {
                link.addrs.retain(|a| net::is_lan(a.ip()));
            }
            dial_link(&ep, &mut link, false, Duration::from_secs(10)).await
        });
    }
    let target = link.dial_target(relay_only);
    let no_answer = tr(
        "连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）",
        "Cannot connect: no response (remote PC is off, offline, asleep, or unreachable)",
    );
    let connected = match first {
        net::DialResult::Connected(conn) => Ok(conn),
        // The handshake gave up: quinn's idle timeout.
        net::DialResult::Failed(e) if format!("{e:#}").contains("timed out") => Err(anyhow!(no_answer)),
        net::DialResult::Failed(e) => Err(anyhow!("{}{e:#}", tr("连不上对方：", "Cannot connect: "))),
        net::DialResult::TimedOut => Err(anyhow!(no_answer)),
    };
    let r = connected.and_then(|conn| {
        let caps = match hevc.join() {
            Ok(Ok(caps)) => caps,
            Ok(Err(e)) => {
                log!("no HEVC decoding here ({e:#}); asking for H.264");
                0
            }
            Err(_) => 0,
        } | crate::proto::CAN_NO_WINDOWS
            | if a.view_only { 0 } else { crate::proto::CAN_RELATIVE_MOUSE | crate::proto::CAN_LOCK_KEYS }
            | if a.display.is_some() {
                crate::proto::CAN_DETACHED_DISPLAY
            } else {
                crate::proto::CAN_PRIVATE_POPOUT | if a.view_only { 0 } else { crate::proto::CAN_VDISPLAY_MEMORY }
            };
        // The Mac viewer has no game mouse, lock-key sync, pop-out windows or
        // virtual display menu: it never asks for them.
        #[cfg(not(windows))]
        let caps = caps & !(crate::proto::CAN_RELATIVE_MOUSE | crate::proto::CAN_LOCK_KEYS
            | crate::proto::CAN_DETACHED_DISPLAY | crate::proto::CAN_PRIVATE_POPOUT | crate::proto::CAN_VDISPLAY_MEMORY);
        run_connected(&rt, a, Route { link, ep: ep.clone(), target, relay_only }, &conn, t_start, caps, proof)
    });
    rt.block_on(async {
        let _ = tokio::time::timeout(Duration::from_secs(2), ep.close()).await;
    });
    r
}

/// The connection's endpoint and 线路, replaced when 线路 changes.
struct Route {
    link: Link,
    ep: Endpoint,
    target: EndpointAddr,
    relay_only: bool,
}

impl Route {
    /// Manual CLI and an explicitly relay-only route must not initiate direct probes.
    fn public_pause_route(&self, conn: &Connection) -> Option<(Endpoint, Connection)> {
        (self.link.from_lobby && !self.relay_only && !self.link.no_public)
            .then(|| (self.ep.clone(), conn.clone()))
    }

    /// Over to `relay_only`: the old endpoint goes first, so the relays never
    /// see this session key twice.
    async fn switch(&mut self, relay_only: bool) -> Result<()> {
        let _ = tokio::time::timeout(Duration::from_millis(1500), self.ep.close()).await;
        let (ep, target) = self.link.open(relay_only).await?;
        (self.ep, self.target, self.relay_only) = (ep, target, relay_only);
        Ok(())
    }

    async fn dial(&mut self, limit: Duration) -> net::DialResult {
        let res = dial_link(&self.ep, &mut self.link, self.relay_only, limit).await;
        self.target = self.link.dial_target(self.relay_only);
        res
    }

    /// Queries the local node for fresh candidate addresses and relays before
    /// reconnecting. No-op for manual CLI invocations (`!from_lobby`) and
    /// bounded so a stalled/absent pipe never blocks reconnect.
    async fn refresh_from_node(&mut self) {
        refresh_link_from_node(&self.ep, &mut self.link).await;
        self.target = self.link.dial_target(self.relay_only);
    }
}

/// Whether the display a window was pinned to is still one of the host's.
fn still_there(list: &[crate::proto::MonitorDesc], pinned: &str) -> bool {
    list.iter().any(|m| m.id == pinned)
}

fn is_handoff_close(conn: &Connection) -> bool {
    matches!(
        conn.close_reason(),
        Some(ConnectionError::ApplicationClosed(c)) if c.error_code.into_inner() == u64::from(net::CLOSE_HANDOFF)
    )
}

fn terminal_close_code(reason: &ConnectionError) -> Option<u32> {
    if let ConnectionError::ApplicationClosed(c) = reason {
        let code = c.error_code.into_inner() as u32;
        if matches!(
            code,
            net::CLOSE_DENIED
                | net::CLOSE_NOT_MET
                | net::CLOSE_BUSY
                | net::CLOSE_LOCKED
                | net::CLOSE_DISCONNECTED
                | net::CLOSE_STOPPED
                | crate::proto::CLOSE_DISPLAY_UNAVAILABLE
                // Asked its user again and got no answer: asking once more
                // would only pop the question up again.
                | net::CLOSE_NO_ANSWER
        ) {
            return Some(code);
        }
    }
    None
}

async fn check_terminal_refusal(conn: &Connection) -> Option<ConnectionError> {
    if conn.close_reason().is_none() {
        let _ = tokio::time::timeout(Duration::from_millis(300), conn.closed()).await;
    }
    conn.close_reason().filter(|reason| terminal_close_code(reason).is_some())
}

#[derive(Debug, PartialEq, Eq)]
enum ReconnectRefusal {
    CloseImmediately(String),
    NotifyAndClose(String),
}

fn reconnect_refusal_action(
    detached: bool,
    reason: &ConnectionError,
    privacy_err: Option<&str>,
) -> ReconnectRefusal {
    let why = refusal(reason.clone(), privacy_err)
        .unwrap_or_else(|| tr("对方结束了会话", "Session ended by remote PC").to_owned());
    if detached && terminal_close_code(reason) == Some(crate::proto::CLOSE_DISPLAY_UNAVAILABLE) {
        ReconnectRefusal::CloseImmediately(why)
    } else {
        ReconnectRefusal::NotifyAndClose(why)
    }
}

/// Why a running session is dialed again by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rejoin {
    /// The host is moving the session to its background service (`CLOSE_HANDOFF`).
    Handoff,
    /// Old frames have been revoked; this same window waits for its own parent.
    Privacy,
    /// The host went silent or the connection broke without the host saying why.
    Lost,
}

/// Whether a session that ended with `reason` is dialed again. A host that
/// closed with a reason of its own (refused, busy, locked, 断开, stopped,
/// shutting down...) is not, and neither is a close from this side.
fn privacy_rebind(reason: &ConnectionError) -> bool {
    matches!(reason, ConnectionError::ApplicationClosed(c) if c.error_code.into_inner() ==
        u64::from(crate::proto::CLOSE_DISPLAY_UNAVAILABLE) && c.reason.as_ref() == crate::host::POPOUT_REBIND)
}

// A temporary CCD/driver refusal can settle without the parent roster changing. Retry
// twice on the identical authorized route; then park until the parent publishes again.
fn park_refused_scope(reason: &ConnectionError, attempt: u64, bound: &mut u64, retries: &mut (u64,u8)) -> bool {
    if terminal_close_code(reason) != Some(crate::proto::CLOSE_DISPLAY_UNAVAILABLE) { return false; }
    if retries.0 != attempt { *retries = (attempt, 0); }
    if matches!(reason, ConnectionError::ApplicationClosed(c) if c.reason.as_ref() == crate::host::POPOUT_LAYOUT_BUSY)
        && retries.1 < 2 { retries.1 += 1; }
    else { *bound = attempt; }
    true
}

fn rejoin_for(reason: &ConnectionError, silent: bool) -> Option<Rejoin> {
    if terminal_close_code(reason) == Some(crate::proto::CLOSE_DISPLAY_UNAVAILABLE) { return None; }
    if silent {
        return Some(Rejoin::Lost);
    }
    match reason {
        ConnectionError::ApplicationClosed(c) if c.error_code.into_inner() == u64::from(net::CLOSE_HANDOFF) => Some(Rejoin::Handoff),
        ConnectionError::TimedOut | ConnectionError::Reset | ConnectionError::ConnectionClosed(_) | ConnectionError::TransportError(_) => {
            Some(Rejoin::Lost)
        }
        _ => None,
    }
}

/// How long a session is dialed again before the window gives up.
const REJOIN_FOR: Duration = Duration::from_secs(45);

/// Wait before redial `tries` (1-based) after the connection was lost:
/// 0.5, 1, 2, 2... s.
fn rejoin_backoff(tries: u32) -> Duration {
    Duration::from_millis(500u64 << tries.saturating_sub(1).min(2))
}

fn make_sim(a: &ViewArgs) -> Option<crate::lossim::LossSim> {
    (a.sim_loss > 0.0).then(|| crate::lossim::LossSim::new(a.sim_loss, a.sim_burst, now_us() ^ 0x9E37_79B9_7F4A_7C15))
}

const MAX_LIVE_WAN_PROBES: usize = 6;

// Only the dedicated local IPC reply is eligible, never the old dial plan or device name.
fn new_live_wan<'a>(reply: &str, seen: &'a mut Vec<SocketAddr>) -> &'a [SocketAddr] {
    let first = seen.len();
    if let Some(csv) = reply.strip_prefix("ok\t").filter(|s| !s.contains('\t')) {
        for addr in csv.trim().split(',').take(MAX_LIVE_WAN_PROBES).filter_map(|s| s.parse::<SocketAddr>().ok()) {
            if seen.len() == MAX_LIVE_WAN_PROBES {
                break;
            }
            if addr.port() != 0 && !seen.contains(&addr) {
                seen.push(addr);
            }
        }
    }
    &seen[first..]
}

/// Per control stream: idle until the host reports public-only, then at most
/// four local lookups and six distinct probes, all on this viewer's own endpoint.
async fn watch_public_pause(ep: Endpoint, conn: Connection, mut paused: tokio::sync::watch::Receiver<(bool, u64)>) {
    let id = conn.remote_id();
    let mut next_lookup = tokio::time::Instant::now();
    let mut episode = 0;
    // A rapid resume -> pause can coalesce in a watch channel. Keep an episode ID
    // so the second pause still gets a fresh budget even when we never saw false.
    loop {
        episode = match paused.wait_for(|&(on, n)| on && n != episode).await {
            Ok(state) => state.1,
            Err(_) => return,
        };
        let probe = async {
            let mut seen = Vec::new();
            let started = tokio::time::Instant::now();
            for delay in [0, 2, 5, 8] {
                tokio::time::sleep_until(next_lookup.max(started + Duration::from_secs(delay))).await;
                if conn.close_reason().is_some() {
                    break;
                }
                if net::selected_path_kind_rtt(&conn).0 != net::PathKind::Public {
                    continue;
                }
                next_lookup = tokio::time::Instant::now() + Duration::from_secs(1);
                let Some(reply) = local_node_reply(format!("dial-live-wan\t{id}")).await else { continue };
                if conn.close_reason().is_some() || net::selected_path_kind_rtt(&conn).0 != net::PathKind::Public {
                    continue;
                }
                for &addr in new_live_wan(&reply, &mut seen) {
                    ep.try_direct_addr(id, addr);
                }
                if seen.len() >= MAX_LIVE_WAN_PROBES {
                    break;
                }
            }
        };
        // A resume, stream abort (sender dropped), or closed connection cancels
        // outstanding work. The control reader never waits for a local IPC reply.
        tokio::select! {
            biased;
            _ = conn.closed() => return,
            changed = paused.wait_for(|&(on, n)| !on || n != episode) => if changed.is_err() { return },
            _ = probe => {}
        }
    }
}

// Monitors may arrive before this attempt is selected as the control writer.
struct DpiRestore {
    device: Option<String>,
    seen: HashSet<String>,
    early: Option<Vec<MonitorDesc>>,
}

impl DpiRestore {
    fn first_reports<'a>(&mut self, list: &'a [MonitorDesc]) -> Vec<&'a MonitorDesc> {
        if self.device.is_none() { return Vec::new(); }
        if let Some(early) = &mut self.early {
            list.clone_into(early);
            return Vec::new();
        }
        list.iter().filter(|m| m.dpi_percent != 0 && !m.id.is_empty()
            && !self.seen.contains(&m.id) && self.seen.insert(m.id.clone())).collect()
    }

    fn observe(&mut self, list: &[MonitorDesc], ctrl: &CtrlTx) {
        let new = self.first_reports(list);
        if new.is_empty() { return; }
        // Another window can change or clear a preference before this screen appears.
        let pref = crate::quality::vdisp_pref(self.device.as_deref().unwrap());
        if !pref.remember_monitor_dpi { return; }
        for m in new {
            if let Some(&dpi) = pref.monitor_dpi.get(&m.id)
                && dpi != m.dpi_percent && window::supports_dpi(m, dpi)
            {
                let _ = ctrl.send(Msg::SetMonitorDpi { monitor_id: m.id.clone(), dpi_percent: dpi });
            }
        }
    }

    fn connected(&mut self, ctrl: &CtrlTx) {
        if let Some(early) = self.early.take() { self.observe(&early, ctrl); }
    }
}

fn spawn_ctrl_read(
    rt: &tokio::runtime::Handle,
    sh: Arc<Shared>,
    mut recv: RecvStream,
    clip: Option<Arc<ClipSync>>,
    info_tx: mpsc::UnboundedSender<(u32, u32, String)>,
    pause_route: Option<(Endpoint, Connection)>,
    input: bool,
) -> (AbortHandle, Arc<AtomicBool>, Arc<Mutex<DpiRestore>>) {
    let device = input.then(crate::quality::current_device_id).flatten();
    let dpi = Arc::new(Mutex::new(DpiRestore { device, seen: HashSet::new(), early: Some(Vec::new()) }));
    let reader_dpi = dpi.clone();
    // The ack must belong to this exact reader, never a failed/replaced attempt.
    let lock_keys = Arc::new(AtomicBool::new(false));
    let ack = lock_keys.clone();
    let mouse_stream = window::game_mouse::begin_hint_stream();
    let notify_pause = pause_route.map(|(ep, conn)| {
        let (tx, rx) = tokio::sync::watch::channel((false, 0));
        rt.spawn(watch_public_pause(ep, conn, rx));
        tx
    });
    let task = rt.spawn(async move {
        let mut missing_pin = None;
        while let Ok(m) = read_msg(&mut recv).await {
            *sh.last_heard.lock().unwrap() = Instant::now();
            match m {
                Msg::LockKeysReady => ack.store(true, Ordering::Release),
                Msg::Info { width, height, encoder, streaming: s } => {
                    HOST_POPOUTS.store(s.detached_display_supported, Ordering::Release);
                    HOST_PRIVATE_SWITCH.store(s.private_primary_switch, Ordering::Release);
                    log!(
                        "host streams {width}x{height} at up to {} fps and {:.1} Mbps, {}",
                        s.fps,
                        s.max_kbps as f64 / 1000.0,
                        if s.yuv444 { "4:4:4" } else if s.can444 { "4:2:0 (4:4:4 on offer)" } else { "4:2:0" }
                    );
                    crate::quality::set_streaming((width as u32, height as u32), s);
                    let _ = info_tx.send((width as u32, height as u32, encoder));
                }
                Msg::Stats(s) => *sh.host.lock().unwrap() = Some(s),
                Msg::Waiting => {
                    sh.waiting.store(true, Ordering::SeqCst);
                    log!("the host asks its user");
                    status("waiting");
                }
                Msg::Paused { on } => {
                    if let Some(tx) = &notify_pause {
                        tx.send_if_modified(|(old, n)| {
                            if *old == on { return false; }
                            *old = on;
                            if on { *n = n.wrapping_add(1); }
                            true
                        });
                    }
                    sh.paused.store(on, Ordering::SeqCst);
                    log!("picture {}", if on { "paused by the host: only a public relay between us" } else { "goes on" });
                    status(if on { "paused" } else { "resumed" });
                }
                Msg::Hint { what } if what == crate::proto::HINT_NO_SAS => {
                    log!("the host could not press Ctrl+Alt+Del (no service there)");
                    *sh.no_sas.lock().unwrap() = Some(Instant::now());
                }
                Msg::Hint { what } => {
                    log!("host hint: {}", hint_text(what).map_or("picture back", |t| t.0));
                    sh.hint.store(what, Ordering::SeqCst);
                    window::set_no_display(what == crate::proto::HINT_NO_DISPLAY);
                }
                Msg::Pong { t_us } => {
                    sh.input_rtt.lock().unwrap().push(now_us().saturating_sub(t_us) as f64 / 1000.0)
                }
                Msg::ProbeReply { x, y } => sh.probe.lock().unwrap().push((x, y)),
                Msg::Desktop { name } => log!("host desktop: {name}"),
                Msg::Monitors { list, current } => {
                    // Legacy hosts can still send a transitional roster. Ignore it
                    // before changing the menu, saving preferences, or closing a pop-out.
                    // A Mac's privacy screen covers its real displays, so its list stays real.
                    if !crate::monitors::roster_allowed(window::privacy_screen() && !crate::quality::host_mac(), &list) { continue; }
                    let names: Vec<String> = list
                        .iter()
                        .map(|m| format!("{} {}x{} at ({}, {})", m.name, m.width, m.height, m.x, m.y))
                        .collect();
                    log!("host displays: {} (streaming {})", names.join("; "), current as u32 + 1);
                    match window::pinned_display() {
                        Some(pin) if !still_there(&list, &pin) => {
                            // Only the host can distinguish a temporary topology change from deletion.
                            if missing_pin.is_none() && POPOUT_PICTURE_EPOCH.load(Ordering::Acquire) & 1 == 0 {
                                popout_picture_wait(true);
                                missing_pin = Some(POPOUT_PICTURE_EPOCH.load(Ordering::Acquire));
                            }
                            log!("display {pin} is unavailable; waiting for the host to rebind or close");
                            toolbar::update(toolbar::Tone::Fair,
                                tr("窗口已暂停，等待此屏可用", "Window paused until this display is available").into(), vec![], true);
                        }
                        pin => {
                            if pin.as_deref().is_some_and(|id| list.get(current as usize).is_some_and(|m| m.id == id))
                                && !sh.reconnecting.load(Ordering::Acquire)
                                && missing_pin.take() == Some(POPOUT_PICTURE_EPOCH.load(Ordering::Acquire))
                            {
                                popout_picture_wait(false);
                            }
                            reader_dpi.lock().unwrap().observe(&list, &sh.ctrl);
                            window::set_monitors(current as usize, &list);
                        }
                    }
                    publish_popout_scope(false);
                }
                m @ (Msg::CursorShape { .. } | Msg::CursorUse { .. } | Msg::CursorHidden) => window::remote_cursor(m),
                Msg::CursorPos { visible, x, y } => {
                    window::set_host_cursor(if visible { Some((x, y)) } else { None });
                }
                Msg::RelativeMouse { active } => {
                    window::game_mouse::remote_hint(mouse_stream, active);
                }
                Msg::VirtualDisplayDriverStatus { status, error } => {
                    window::set_vdriver_status(status, error);
                }
                Msg::GamepadRumble { slot, large_motor, small_motor } => {
                    if let Some(gp) = sh.gamepad.lock().unwrap().as_ref() {
                        gp.rumble(slot, large_motor, small_motor);
                    }
                }
                Msg::GamepadDriverStatus { status, error } => {
                    sh.gamepad_ready.store(true, Ordering::Release);
                    match status {
                        crate::proto::GDRIVER_NOT_INSTALLED => {
                            log!("gamepad: host ViGEmBus driver not installed ({error})");
                        }
                        crate::proto::GDRIVER_INSTALLING => {
                            log!("gamepad: host is installing ViGEmBus driver");
                        }
                        crate::proto::GDRIVER_INSTALLED => {
                            log!("gamepad: host ViGEmBus driver installed and ready");
                        }
                        crate::proto::GDRIVER_FAILED => {
                            log!("gamepad: host ViGEmBus driver install failed: {error}");
                        }
                        other => {
                            log!("gamepad: host driver status {other}: {error}");
                        }
                    }
                }
                Msg::VirtualDisplayError { message } => {
                    log!("virtual display error: {message}");
                    window::set_vdisplay_error(message);
                }
                Msg::VdisplayMemory(event) if !window::detached() => {
                    window::on_vdisplay_memory(event);
                }
                Msg::PrivatePopout { grant, primary } if !window::detached() && window::privacy_screen() => {
                    *PARENT_GRANT.lock().unwrap() = Some((grant, primary));
                    publish_popout_scope(true);
                    toolbar::refresh();
                }
                Msg::PrivacyScreenState { on, error, allowed } => {
                    if !on { clear_private_popout(); }
                    if !error.is_empty() {
                        log!("privacy screen error: {error}");
                    } else {
                        log!("privacy screen: {} (allowed={allowed})", if on { "on" } else { "off" });
                    }
                    window::set_privacy_screen(on, error, allowed);
                    publish_popout_scope(true);
                    if allowed && !window::detached() {
                        let _ = sh.ctrl.send(Msg::SetLockOnDisconnect {
                            on: crate::quality::lock_on_disconnect(),
                        });
                    }
                }
                Msg::ClipOffer { seq, .. } => {
                    if let Some(c) = &clip {
                        c.on_offer(seq);
                    }
                }
                Msg::HostAudioState { volume, muted } if !window::detached() => {
                    crate::audio::config::on_host_audio_state(volume, muted);
                }
                Msg::Windows { list } => {
                    window::set_remote_windows(list);
                }
                _ => {}
            }
        }
    })
    .abort_handle();
    (task, lock_keys, dpi)
}

fn spawn_watchdog(rt: &tokio::runtime::Handle, sh: Arc<Shared>, conn: Connection) -> AbortHandle {
    rt.spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        while conn.close_reason().is_none() {
            tick.tick().await;
            let quiet = sh.last_heard.lock().unwrap().elapsed();
            if quiet >= HOST_SILENT {
                log!("nothing from the host for {:.1} s: closing", quiet.as_secs_f64());
                sh.silent.store(true, Ordering::SeqCst);
                conn.close(0u32.into(), b"host silent");
            }
        }
    })
    .abort_handle()
}

#[allow(clippy::too_many_arguments)]
fn run_connected(
    rt: &tokio::runtime::Runtime,
    a: &ViewArgs,
    mut route: Route,
    initial_conn: &Connection,
    t_start: Instant,
    caps: u8,
    proof: String,
) -> Result<()> {
    let _timer = crate::audio::TimerPeriodGuard::enter(1);
    let mut conn = initial_conn.clone();
    if let Some(dir) = &a.cursor_dump {
        std::fs::create_dir_all(dir)?;
        window::set_cursor_dump(dir.clone());
    }
    let (k, addr, rtt) = net::selected_path(&conn);
    log!("connected in {} ms via {} {addr} (rtt {rtt:.0} ms)", t_start.elapsed().as_millis(), net::path_label(k));

    let input_epoch = Instant::now();
    let (stamped_tx, mut ctrl_rx) = mpsc::unbounded_channel::<StampedMsg>();
    let ctrl_tx = CtrlTx::new(stamped_tx.clone(), input_epoch);
    let (plain_tx, mut plain_rx) = mpsc::unbounded_channel::<Msg>();
    rt.spawn(async move {
        while let Some(m) = plain_rx.recv().await {
            if stamped_tx.send(StampedMsg::plain(m)).is_err() {
                break;
            }
        }
    });
    let (writer_tx, mut writer_rx) = mpsc::unbounded_channel::<Option<(SendStream, bool)>>();
    rt.spawn(async move {
        // Coalesce high-polling-rate mouse moves (e.g. 500–1000 Hz gaming mice)
        // to ~125 Hz during continuous motion while sending the first move
        // after idle immediately (0 ms) and flushing any pending move right
        // before clicks, keys, or wheels. Prevents both half-duplex Wi-Fi
        // uplink floods and Windows 11 Explorer/WebView2 drag stutter.
        const MOUSE_PACE: Duration = Duration::from_millis(8);
        let mut current: Option<SendStream> = None;
        let mut batch: Vec<StampedMsg> = Vec::with_capacity(16);
        let mut wire: Vec<u8> = Vec::with_capacity(256);
        let mut pending_move: Option<(u16, u16, Option<u32>)> = None;
        let mut last_move_sent: Option<Instant> = None;
        loop {
            tokio::select! {
                biased;
                w = writer_rx.recv() => match w {
                    Some(Some((mut stream, lock_keys))) => {
                        window::enable_lock_keys(false);
                        pending_move = None;
                        last_move_sent = None;
                        // Prioritize input/control ahead of audio and clipboard streams.
                        let _ = stream.set_priority(100);
                        // Drop queued pre-reconnect inputs so stale clicks/keys never
                        // land on a brand-new host InputGuard with no baseline yet,
                        // while preserving non-input control messages (Throttle,
                        // ClipOffer, Quality, RequestKeyframe, etc.).
                        drain_stale_inputs_for_reconnect(&mut ctrl_rx, &mut batch);
                        if !batch.is_empty() {
                            wire.clear();
                            encode_stamped_batch(&mut wire, batch.drain(..));
                            if stream.write_all(&wire).await.is_err() {
                                current = None;
                                continue;
                            }
                        }
                        current = Some(stream);
                        window::enable_lock_keys(lock_keys);
                    }
                    Some(None) => {
                        window::enable_lock_keys(false);
                        pending_move = None;
                        last_move_sent = None;
                        current = None;
                    }
                    None => break,
                },
                m = ctrl_rx.recv() => {
                    let Some(first) = m else { break };
                    batch.clear();
                    batch.push(first);
                    while let Ok(next) = ctrl_rx.try_recv() {
                        batch.push(next);
                    }
                    if current.is_none() {
                        batch.clear();
                        pending_move = None;
                        continue;
                    }
                    let now = input_epoch.elapsed().as_millis() as u64;
                    if pending_move.is_some_and(|(_, _, t)| !window::game_mouse::accepts_motion(false, t, now)) {
                        pending_move = None;
                    }
                    batch.retain(|p| match p.msg {
                        Msg::LockKeys { .. } => window::lock_keys_enabled(),
                        Msg::MouseMove { .. } => window::game_mouse::accepts_motion(false, p.tick_ms, now),
                        Msg::MouseDelta { .. } => window::game_mouse::accepts_motion(true, p.tick_ms, now),
                        _ => true,
                    });
                    if batch.is_empty() { continue; }
                    coalesce_ctrl(&mut batch);
                    if batch.len() == 1
                        && let Msg::MouseMove { x, y } = batch[0].msg
                    {
                        let tick_ms = batch[0].tick_ms;
                        if last_move_sent.is_some_and(|t| t.elapsed() < MOUSE_PACE) {
                            pending_move = Some((x, y, tick_ms));
                            continue;
                        }
                        pending_move = None;
                        last_move_sent = Some(Instant::now());
                    } else {
                        if let Some((px, py, ptick)) = pending_move.take()
                            && !matches!(batch.first().map(|item| &item.msg), Some(Msg::MouseMove { .. }))
                        {
                            batch.insert(0, StampedMsg { msg: Msg::MouseMove { x: px, y: py }, tick_ms: ptick });
                        }
                        if batch.iter().any(|item| matches!(item.msg, Msg::MouseMove { .. })) {
                            last_move_sent = Some(Instant::now());
                        }
                    }
                    if let Some(s) = current.as_mut() {
                        wire.clear();
                        encode_stamped_batch(&mut wire, batch.drain(..));
                        if s.write_all(&wire).await.is_err() {
                            window::enable_lock_keys(false);
                            current = None;
                            pending_move = None;
                        }
                    } else {
                        batch.clear();
                    }
                }
                _ = async {
                    let due = last_move_sent.map_or_else(Instant::now, |t| t + MOUSE_PACE);
                    tokio::time::sleep_until(tokio::time::Instant::from_std(due)).await;
                }, if pending_move.is_some() => {
                    if let Some((x, y, tick_ms)) = pending_move.take()
                        && window::game_mouse::accepts_motion(false, tick_ms, input_epoch.elapsed().as_millis() as u64)
                    {
                        last_move_sent = Some(Instant::now());
                        if let Some(s) = current.as_mut() {
                            wire.clear();
                            encode_stamped_batch(
                                &mut wire,
                                std::iter::once(StampedMsg { msg: Msg::MouseMove { x, y }, tick_ms }),
                            );
                            if s.write_all(&wire).await.is_err() {
                                window::enable_lock_keys(false);
                                current = None;
                            }
                        }
                    }
                }
            }
        }
    });

    let (caps, mut hello_caps) = watch::channel(caps);
    let sh = Arc::new(Shared {
        ctrl: ctrl_tx.clone(),
        caps,
        active_conn: Mutex::new(conn.clone()),
        active_ep: Mutex::new(route.ep.clone()),
        reconnecting: AtomicBool::new(false),
        quit: AtomicBool::new(false),
        render: Mutex::default(),
        host: Mutex::default(),
        input_rtt: Mutex::default(),
        probe: Mutex::default(),
        first_present: Once::new(),
        last_picture: Mutex::default(),
        last_heard: Mutex::new(Instant::now()),
        silent: AtomicBool::new(false),
        shot: Mutex::default(),
        waiting: AtomicBool::new(false),
        paused: AtomicBool::new(false),
        hint: Default::default(),
        no_sas: Mutex::default(),
        gamepad: Mutex::default(),
        gamepad_ready: Arc::new(AtomicBool::new(false)),
    });
    let id = a.id.to_string();
    crate::quality::start(&id, a.fps, a.mbps);
    crate::quality::line_used(route.relay_only, !a.relay_only);
    let (line_tx, mut line_rx) = mpsc::unbounded_channel::<bool>();
    if !route.link.own().is_empty() {
        crate::quality::connect_line(line_tx);
    }
    let init_screen = crate::quality::screen();
    crate::quality::connect(plain_tx.clone());
    let primary = a.display.is_none();
    if primary {
        crate::audio::config::start(&id);
        crate::audio::config::connect(plain_tx.clone());
    }
    let (audio_tx, audio_rx) = mpsc::unbounded_channel::<bytes::Bytes>();
    let audio_stop = Arc::new(AtomicBool::new(false));
    let audio_reset = Arc::new(AtomicBool::new(false));
    let audio_player = if primary {
        let (stop, reset) = (audio_stop.clone(), audio_reset.clone());
        Some(std::thread::Builder::new().name("audio-play".into()).spawn(move || {
            crate::audio::wasapi::Player::run_with_reset(audio_rx, stop, reset);
        })?)
    } else { None };

    let frames = Arc::new(FrameQueue::default());
    let counters = Arc::new(Mutex::new(RxCounters::default()));
    let sim = make_sim(a);
    if let Some(s) = &sim {
        log!("simulated loss: {} of the video datagrams", s.describe());
    }

    // Without a confirmation the picture information comes within a second;
    // with one, after the host's user answered (30 s at most). A host that
    // says why no picture can come (locked, no display) gets the window at
    // once, at a size of its own until the picture comes.
    let mut handoff_deadline: Option<Instant> = None;
    let mut bound_scope = crate::popout_link::revision();
    let (sw, sh_, encoder, mut read_handle, mut video_handle, mut uni_handle) = loop {
        let mut open_err: Option<String> = None;
        let mut privacy_error = None;
        let streams = match rt.block_on(conn.open_bi()) {
            Ok((mut send, recv)) => {
                if primary {
                    window::reset_vdisplay_memory();
                    window::reset_session_monitor_dpi();
                }
                let choice = crate::quality::choice();
                let restore = if primary { crate::quality::restore_vdisplays(&id, a.view_only) } else { Vec::new() };
                let hello = desktop_hello(&mut hello_caps, proof.clone(), choice.quality(init_screen), hello_vdisplay(&id, a.view_only), restore);
                match rt.block_on(async {
                    send.write_all(&hello.encode()).await?;
                    if primary { send.write_all(&Msg::Audio(crate::audio::config::choice()).encode()).await } else { Ok(()) }
                }) {
                    Ok(()) => Some((send, recv)),
                    Err(e) => {
                        open_err = Some(format!("send hello: {e:#}"));
                        None
                    }
                }
            }
            Err(e) => {
                open_err = Some(format!("open control stream: {e:#}"));
                None
            }
        };

        let mut got: Option<(u32, u32, String, AbortHandle, tokio::task::JoinHandle<()>, AbortHandle)> = None;
        if let Some((send, recv)) = streams {
            sh.hint.store(crate::proto::HINT_NONE, Ordering::SeqCst);
            sh.waiting.store(false, Ordering::SeqCst);
            sh.paused.store(false, Ordering::SeqCst);
            window::set_privacy_screen(false, String::new(), true);
            let (info_tx, mut info_rx) = mpsc::unbounded_channel::<(u32, u32, String)>();
            let clip = if !primary { None } else {
                let _rt = rt.enter();
                match ClipSync::start_clip(&conn, plain_tx.clone(), false, false) {
                    Ok(c) => Some(c),
                    Err(e) => {
                        log!("clipboard sharing off: {e:#}");
                        None
                    }
                }
            };
            let u_handle = rt
                .spawn(crate::uni_demux::accept_uni_loop(
                    conn.clone(),
                    clip.as_ref().map(Arc::downgrade),
                    primary.then(|| audio_tx.clone()),
                ))
                .abort_handle();
            let (r_handle, lock_keys, dpi) = spawn_ctrl_read(rt.handle(), sh.clone(), recv, clip, info_tx, route.public_pause_route(&conn), !a.view_only);
            let v_handle = rt
                .spawn(video_rx::run(conn.clone(), frames.clone(), plain_tx.clone(), counters.clone(), make_sim(a), primary.then(|| audio_tx.clone())));
            let asked = Instant::now();
            let res = rt.block_on(async {
                loop {
                    if sh.hint.load(Ordering::SeqCst) != crate::proto::HINT_NONE {
                        break Ok((1280, 720, String::new()));
                    }
                    let limit = if sh.waiting.load(Ordering::SeqCst) { 40 } else { 10 };
                    if conn.close_reason().is_some() || asked.elapsed() > Duration::from_secs(limit) {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        let msg = if is_en() {
                            format!("No video from remote PC within {limit}s")
                        } else {
                            format!("对方 {limit} 秒内没有发来画面")
                        };
                        break Err(msg);
                    }
                    tokio::select! {
                        r = info_rx.recv() => {
                            if let Some(i) = r {
                                break Ok(i);
                            }
                        }
                        _ = conn.closed() => {}
                        _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                    }
                }
            });
            match res {
                Ok((w, h, enc)) => {
                    *sh.active_conn.lock().unwrap() = conn.clone();
                    *sh.last_heard.lock().unwrap() = Instant::now();
                    let _ = writer_tx.send(Some((send, lock_keys.load(Ordering::Acquire))));
                    dpi.lock().unwrap().connected(&sh.ctrl);
                    if window::privacy_allowed() && !window::detached() {
                        let _ = sh.ctrl.send(Msg::SetLockOnDisconnect {
                            on: crate::quality::lock_on_disconnect(),
                        });
                    }
                    window::game_mouse::connected(true);
                    got = Some((w, h, enc, r_handle, v_handle, u_handle));
                }
                Err(fallback_why) => {
                    r_handle.abort();
                    v_handle.abort();
                    u_handle.abort();
                    if conn.close_reason().is_none() {
                        conn.close(0u32.into(), b"timeout");
                    }
                    // This control stream cleared the previous attempt's state before reading.
                    privacy_error = window::privacy_error();
                    open_err = Some(fallback_why);
                }
            }
        } else {
            rt.block_on(async {
                if conn.close_reason().is_none() {
                    let _ = tokio::time::timeout(Duration::from_millis(300), conn.closed()).await;
                }
            });
        }

        if let Some((w, h, enc, r_h, v_h, u_h)) = got {
            break (w, h, enc, r_h, v_h, u_h);
        }

        if is_handoff_close(&conn) {
            let dl = *handoff_deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(45));
            log!("host is handing off during initial connect; retrying...");
            conn = rt.block_on(async {
                loop {
                    let now = Instant::now();
                    if now >= dl {
                        return Err(anyhow!("{}", close_text(net::CLOSE_HANDOFF)));
                    }
                    tokio::time::sleep(Duration::from_secs(1).min(dl - now)).await;
                    route.refresh_from_node().await;
                    match route.dial(Duration::from_secs(5)).await {
                        net::DialResult::Connected(c) => return Ok(c),
                        net::DialResult::Failed(e) => log!("initial handoff reconnect dial failed: {e:#}"),
                        net::DialResult::TimedOut => log!("initial handoff reconnect dial timed out"),
                    }
                }
            })?;
            continue;
        }
        let closed = conn.close_reason();
        if a.private_display && closed.as_ref().is_some_and(|r|
            matches!(r, ConnectionError::ApplicationClosed(c) if c.error_code.into_inner() == u64::from(crate::proto::CLOSE_DISPLAY_UNAVAILABLE)
                && c.reason.as_ref() == crate::host::POPOUT_CAPTURE_UNAVAILABLE)) {
            println!("@popout-capture-failed {}", std::process::id());
        }
        bail!("{}", closed.and_then(|r| refusal(r, privacy_error.as_deref()))
            .or(open_err).unwrap_or_else(|| tr("连接失败", "Connection failed").into()));
    };

    log!("stream {sw}x{sh_}, host encoder {encoder}");
    status("connected");
    let wstate = WindowState::new(ctrl_tx.clone(), (sw, sh_), !a.view_only, a.hook_test);
    if primary && !a.view_only {
        *sh.gamepad.lock().unwrap() = Some(Arc::new(crate::gamepad::GamepadViewer::start(
            ctrl_tx.clone(),
            wstate.focused.clone(),
            sh.gamepad_ready.clone(),
        )));
    }
    let title = a.name.clone().unwrap_or_else(|| a.id.fmt_short().to_string());
    let hwnd = window::create(wstate.clone(), &title, window::initial_client_size((sw, sh_)))?;
    #[cfg(windows)]
    let hwnd_raw = hwnd.0 as isize;
    {
        let frames_wake = frames.clone();
        window::set_resize_wake(Arc::new(move || frames_wake.wake()));
    }
    {
        let frames_wake = frames.clone();
        window::set_cursor_wake(Arc::new(move || frames_wake.wake()));
    }

    let render = {
        let (sh, frames) = (sh.clone(), frames.clone());
        std::thread::Builder::new().name("render".into()).spawn(move || {
            #[cfg(windows)]
            let r = render_loop(&sh, frames, HWND(hwnd_raw as *mut _));
            #[cfg(not(windows))]
            let r = render::render_loop(&sh, frames, hwnd);
            if let Err(e) = r {
                let why = format!("{}: {e:#}", tr("本机无法显示远程画面", "This PC cannot display the remote picture"));
                log!("render: {e:#}");
                sh.quit.store(true, Ordering::Release);
                status(&format!("closed\t{why}"));
                crate::toolbar::closed(&why);
                std::thread::sleep(CLOSED_NOTICE);
                window::close();
            }
        })?
    };
    {
        let sh = sh.clone();
        rt.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(200));
            while !sh.quit.load(Ordering::Relaxed) {
                tick.tick().await;
                let _ = sh.ctrl.send(Msg::Ping { t_us: now_us() });
            }
        });
    }
    {
        let (sh, wstate, counters) = (sh.clone(), wstate.clone(), counters.clone());
        let (csv, seconds, probe, from_lobby) = (a.csv.clone(), a.seconds, a.probe, route.link.from_lobby);
        rt.spawn(async move {
            if let Err(e) = stats_loop(sh, wstate, counters, encoder, csv, seconds, probe, from_lobby).await {
                log!("stats: {e:#}");
            }
        });
    }
    {
        let (sh, wstate, proof, plain_tx, writer_tx, frames, counters, audio_tx, audio_reset) = (
            sh.clone(),
            wstate.clone(),
            proof.clone(),
            plain_tx.clone(),
            writer_tx.clone(),
            frames.clone(),
            counters.clone(),
            audio_tx.clone(),
            audio_reset.clone(),
        );
        let sim_loss = a.sim_loss;
        let sim_burst = a.sim_burst;
        let view_only = a.view_only;
        let paired_child = a.popout_pipe && !primary;
        let dev_id = id.clone();
        let rt_handle = rt.handle().clone();
        rt.spawn(async move {
            let mut watchdog_handle = spawn_watchdog(&rt_handle, sh.clone(), conn.clone());
            loop {
                let mut codec_change = false;
                let switch_to = tokio::select! {
                    biased;
                    reason = conn.closed() => Err(reason),
                    Ok(()) = hello_caps.changed() => {
                        codec_change = true;
                        conn.close(0u32.into(), b"retry");
                        Err(conn.closed().await)
                    }
                    Some(want) = line_rx.recv() => Ok(want),
                };
                let handoff_wait = switch_to.is_err();
                let mut rejoin: Option<Rejoin> = None;
                match switch_to {
                    Ok(want) if want == route.relay_only => continue,
                    Ok(want) => {
                        window::game_mouse::connected(false);
                        log!("route: {}; connecting again", if want { "relay only" } else { "auto" });
                        HOST_POPOUTS.store(false, Ordering::Release);
                        HOST_PRIVATE_SWITCH.store(false, Ordering::Release);
                        clear_private_popout();
                        sh.reconnecting.store(true, Ordering::SeqCst);
                        status("connecting");
                        crate::toolbar::update(
                            crate::toolbar::Tone::Fair,
                            tr("正在切换线路…", "Switching route…").into(),
                            vec![],
                            true,
                        );
                        let _ = writer_tx.send(None);
                        read_handle.abort();
                        video_handle.abort();
                        uni_handle.abort();
                        watchdog_handle.abort();
                        conn.close(0u32.into(), b"route");
                        if let Err(e) = route.switch(want).await {
                            log!("route: {e:#}; back to the one before");
                            let back = !want;
                            if let Err(e) = route.switch(back).await {
                                log!("route: {e:#}");
                                status(&format!("closed\t{}", tr("连接已断开", "Disconnected")));
                                crate::toolbar::closed(tr("连接已断开", "Disconnected"));
                                tokio::time::sleep(CLOSED_NOTICE).await;
                                window::close();
                                return;
                            }
                            crate::quality::line_used(back, true);
                        }
                        *sh.active_ep.lock().unwrap() = route.ep.clone();
                    }
                    Err(reason) => {
                        window::game_mouse::connected(false);
                        let silent = sh.silent.load(Ordering::SeqCst);
                        let leaving = sh.quit.load(Ordering::Relaxed) || wstate.closed.load(Ordering::Relaxed);
                        let why = if leaving { None } else if codec_change && matches!(reason, ConnectionError::LocallyClosed) {
                            Some(Rejoin::Lost)
                        } else if paired_child && privacy_rebind(&reason) {
                            Some(Rejoin::Privacy)
                        } else { rejoin_for(&reason, silent) };
                        let Some(why_rejoin) = why else {
                            if window::detached()
                                && terminal_close_code(&reason) == Some(crate::proto::CLOSE_DISPLAY_UNAVAILABLE)
                            {
                                log!("detached display closed/unavailable; closing window immediately");
                                status(&format!("closed\t{}", why_closed(&reason).unwrap_or_else(|| close_text(crate::proto::CLOSE_DISPLAY_UNAVAILABLE))));
                                window::close();
                                return;
                            }
                            let why = if silent { Some(silent_text()) } else { why_closed(&reason) };
                            let Some(why) = why else { return };
                            let since = sh.last_picture.lock().unwrap().map_or(f64::NAN, |t| t.elapsed().as_secs_f64());
                            log!("connection closed: {reason} ({why}); last picture {since:.2} s before");
                            status(&format!("closed\t{why}"));
                            crate::toolbar::closed(why);
                            tokio::time::sleep(CLOSED_NOTICE).await;
                            window::close();
                            return;
                        };
                        rejoin = Some(why_rejoin);
                        let text = match why_rejoin {
                            Rejoin::Privacy => {
                                popout_picture_wait(true);
                                frames.wake();
                                tr("窗口已暂停，等待此屏可用", "Window paused until this display is available")
                            }
                            Rejoin::Handoff => {
                                log!("host is handing off (CLOSE_HANDOFF); reconnecting...");
                                tr("对方正在切换后台服务，正在重连…", "Remote PC switching to service, reconnecting…")
                            }
                            Rejoin::Lost if codec_change => tr("正切换至 H.264 软件解码…", "Switching to H.264 software decoding…"),
                            Rejoin::Lost => {
                                log!("connection lost ({}); reconnecting...", if silent { "host silent".to_string() } else { reason.to_string() });
                                tr("连接中断，正在重连…", "Connection lost, reconnecting…")
                            }
                        };
                        HOST_POPOUTS.store(false, Ordering::Release);
                        HOST_PRIVATE_SWITCH.store(false, Ordering::Release);
                        clear_private_popout();
                        sh.reconnecting.store(true, Ordering::SeqCst);
                        status("connecting");
                        crate::toolbar::update(crate::toolbar::Tone::Fair, text.into(), vec![], true);
                        let _ = writer_tx.send(None);
                        read_handle.abort();
                        video_handle.abort();
                        uni_handle.abort();
                        watchdog_handle.abort();
                    }
                }

                let rescope = rejoin == Some(Rejoin::Privacy);
                if rescope {
                    // Close the old producer completely before discarding any old queued video.
                    let _ = (&mut video_handle).await;
                    let _ = frames.take_wait(Duration::ZERO);
                }
                let started = Instant::now();
                let deadline = started + REJOIN_FOR;
                let mut tries = 0u32;
                let mut terminal_reason: Option<ConnectionError> = None;
                let mut reconnected = None;
                let mut attempt_scope = bound_scope;
                let mut layout_retries = (bound_scope, 0);
                loop {
                    if sh.quit.load(Ordering::Relaxed) || wstate.closed.load(Ordering::Relaxed) {
                        return;
                    }
                    let now = Instant::now();
                    if !rescope && now >= deadline { break; }
                    if rescope {
                        if crate::popout_link::ended() {
                            crate::toolbar::update(crate::toolbar::Tone::Fair, tr("主窗口已断开，此窗口已暂停", "Parent disconnected; this window is paused").into(), vec![], true);
                            return;
                        }
                        let pin = window::pinned_display().unwrap_or_default();
                        let Some((revision, grant)) = crate::popout_link::next(bound_scope, &pin) else {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            continue;
                        };
                        attempt_scope = revision;
                        *CHILD_GRANT.lock().unwrap() = grant;
                    }
                    if route.relay_only && !testing_relay() && started.elapsed() >= RELAY_TRY {
                        log!("no connection through the relay in {} s: 自动 instead", RELAY_TRY.as_secs());
                        crate::toolbar::update(
                            crate::toolbar::Tone::Fair,
                            tr("中转连不上，改回自动…", "Relay unreachable, back to Auto…").into(),
                            vec![],
                            true,
                        );
                        if let Err(e) = route.switch(false).await {
                            log!("route: {e:#}");
                            break;
                        }
                        *sh.active_ep.lock().unwrap() = route.ep.clone();
                        crate::quality::line_used(false, true);
                    }
                    // The first try at once after a 线路 change or a lost
                    // connection (then 0.5, 1, 2 s apart); the host handing
                    // off needs a moment first.
                    let wait = match rejoin {
                        Some(Rejoin::Lost) => rejoin_backoff(tries),
                        _ => Duration::from_secs(1),
                    };
                    if tries > 0 || rejoin == Some(Rejoin::Handoff) {
                        tokio::time::sleep(if rescope { wait } else { wait.min(deadline.saturating_duration_since(now)) }).await;
                    }
                    tries += 1;
                    if sh.quit.load(Ordering::Relaxed) || wstate.closed.load(Ordering::Relaxed) {
                        return;
                    }

                    route.refresh_from_node().await;
                    if sh.quit.load(Ordering::Relaxed) || wstate.closed.load(Ordering::Relaxed) {
                        return;
                    }

                    let new_conn = match route.dial(Duration::from_secs(5)).await {
                        net::DialResult::Connected(c) => c,
                        net::DialResult::Failed(e) => {
                            log!("reconnect dial failed: {e:#}");
                            continue;
                        }
                        net::DialResult::TimedOut => {
                            log!("reconnect dial timed out");
                            continue;
                        }
                    };
                    let (mut new_send, new_recv) = match tokio::time::timeout(Duration::from_secs(5), new_conn.open_bi()).await {
                        Ok(Ok(s)) => s,
                        Ok(Err(e)) => {
                            log!("reconnect open_bi failed: {e:#}");
                            if let Some(reason) = check_terminal_refusal(&new_conn).await {
                                if rescope && park_refused_scope(&reason, attempt_scope, &mut bound_scope, &mut layout_retries) { continue; }
                                terminal_reason = Some(reason);
                                break;
                            }
                            new_conn.close(0u32.into(), b"retry");
                            continue;
                        }
                        Err(_) => {
                            log!("reconnect open_bi timed out");
                            new_conn.close(0u32.into(), b"retry");
                            continue;
                        }
                    };

                    let choice = crate::quality::choice();
                    let screen = match crate::quality::screen() {
                        s if s.size == (0, 0) => init_screen,
                        s => s,
                    };
                    if primary {
                        window::reset_vdisplay_memory();
                        window::reset_session_monitor_dpi();
                    }
                    let quality = choice.quality(screen);
                    let restore = if primary { crate::quality::restore_vdisplays(&dev_id, view_only) } else { Vec::new() };
                    let hello = desktop_hello(&mut hello_caps, proof.clone(), quality, hello_vdisplay(&dev_id, view_only), restore);
                    if let Err(e) = async {
                        new_send.write_all(&hello.encode()).await?;
                        if primary { new_send.write_all(&Msg::Audio(crate::audio::config::choice()).encode()).await } else { Ok(()) }
                    }
                    .await
                    {
                        log!("reconnect send hello failed: {e:#}");
                        if let Some(reason) = check_terminal_refusal(&new_conn).await {
                            if rescope && park_refused_scope(&reason, attempt_scope, &mut bound_scope, &mut layout_retries) { continue; }
                            terminal_reason = Some(reason);
                            break;
                        }
                        new_conn.close(0u32.into(), b"retry");
                        continue;
                    }

                    sh.hint.store(crate::proto::HINT_NONE, Ordering::SeqCst);
                    sh.waiting.store(false, Ordering::SeqCst);
                    sh.paused.store(false, Ordering::SeqCst);
                    window::set_privacy_screen(false, String::new(), true);
                    let (info_tx, mut info_rx) = mpsc::unbounded_channel::<(u32, u32, String)>();
                    let new_clip = if !primary { None } else { match ClipSync::start_clip(&new_conn, plain_tx.clone(), false, false) {
                        Ok(c) => Some(c),
                        Err(e) => {
                            log!("clipboard sharing off: {e:#}");
                            None
                        }
                    }};
                    let new_uni = tokio::spawn(crate::uni_demux::accept_uni_loop(
                        new_conn.clone(),
                        new_clip.as_ref().map(Arc::downgrade),
                        primary.then(|| audio_tx.clone()),
                    ))
                    .abort_handle();
                    let (new_read, lock_keys, dpi) = spawn_ctrl_read(&rt_handle, sh.clone(), new_recv, new_clip, info_tx, route.public_pause_route(&new_conn), !view_only);
                    let start_video = || tokio::spawn(video_rx::run(new_conn.clone(), frames.clone(), plain_tx.clone(),
                        counters.clone(), (sim_loss > 0.0).then(|| crate::lossim::LossSim::new(sim_loss, sim_burst, now_us() ^ 0x9E37_79B9_7F4A_7C15)),
                        primary.then(|| audio_tx.clone())));
                    // In a privacy handoff do not let a candidate produce pixels before the host accepts the exact display.
                    let mut new_video = (!rescope).then(&start_video);
                    let info_deadline = Instant::now() + Duration::from_secs(10);
                    let ready = loop {
                        if sh.quit.load(Ordering::Relaxed) || wstate.closed.load(Ordering::Relaxed) {
                            new_read.abort();
                            if let Some(v) = &new_video { v.abort(); }
                            new_uni.abort();
                            new_conn.close(0u32.into(), b"bye");
                            return;
                        }
                        if !rescope && sh.hint.load(Ordering::SeqCst) != crate::proto::HINT_NONE {
                            break true;
                        }
                        let rem = info_deadline.saturating_duration_since(Instant::now());
                        // While the host asks its user, its answer (a picture
                        // or a close code) ends the wait, not this timer:
                        // redialing would pop the question up again.
                        if rem.is_zero() && !sh.waiting.load(Ordering::SeqCst) {
                            break false;
                        }
                        tokio::select! {
                            r = info_rx.recv() => {
                                break r.is_some();
                            }
                            _ = new_conn.closed() => {
                                break false;
                            }
                            _ = tokio::time::sleep(if rem.is_zero() { Duration::from_millis(100) } else { rem.min(Duration::from_millis(100)) }) => {}
                        }
                    };
                    let scope_current = !rescope || crate::popout_link::next(bound_scope, &window::pinned_display().unwrap_or_default())
                        .is_some_and(|(v, _)| v == attempt_scope);
                    if ready && scope_current && new_conn.close_reason().is_none() {
                        if rescope {
                            bound_scope = attempt_scope;
                            popout_picture_wait(false);
                            frames.wake();
                        }
                        let running = new_video.take().unwrap_or_else(start_video);
                        reconnected = Some((new_conn, new_send, new_read, running, new_uni, lock_keys.load(Ordering::Acquire), dpi));
                        break;
                    }
                    new_read.abort();
                    if let Some(v) = new_video { v.abort(); let _ = v.await; }
                    new_uni.abort();
                    if let Some(reason) = check_terminal_refusal(&new_conn).await {
                        if rescope && park_refused_scope(&reason, attempt_scope, &mut bound_scope, &mut layout_retries) { continue; }
                        terminal_reason = Some(reason);
                        break;
                    }
                    new_conn.close(0u32.into(), b"retry");
                }

                if let Some(reason) = terminal_reason {
                    match reconnect_refusal_action(window::detached(), &reason, window::privacy_error().as_deref()) {
                        ReconnectRefusal::CloseImmediately(why) => {
                            log!("detached display closed/unavailable during reconnect ({reason}); closing window immediately");
                            status(&format!("closed\t{why}"));
                            window::close();
                        }
                        ReconnectRefusal::NotifyAndClose(why) => {
                            log!("reconnect refused ({reason}): {why}");
                            status(&format!("closed\t{why}"));
                            crate::toolbar::closed(&why);
                            tokio::time::sleep(CLOSED_NOTICE).await;
                            window::close();
                        }
                    }
                    return;
                }
                let Some((new_conn, new_send, new_read, new_video, new_uni, lock_keys, dpi)) = reconnected else {
                    if !sh.quit.load(Ordering::Relaxed) && !wstate.closed.load(Ordering::Relaxed) {
                        log!("reconnect timed out after {} s", REJOIN_FOR.as_secs());
                        status(&format!("closed\t{}", tr("重连超时", "Reconnect timed out")));
                        crate::toolbar::closed(tr("重连超时，连接已断开", "Reconnect timed out; disconnected"));
                        tokio::time::sleep(CLOSED_NOTICE).await;
                        window::close();
                    }
                    return;
                };

                let (k, addr, rtt) = net::selected_path(&new_conn);
                log!("reconnected via {} {addr} (rtt {rtt:.0} ms)", net::path_label(k));
                audio_reset.store(true, Ordering::Release);
                *sh.active_conn.lock().unwrap() = new_conn.clone();
                let _ = writer_tx.send(Some((new_send, lock_keys)));
                dpi.lock().unwrap().connected(&sh.ctrl);
                if window::privacy_allowed() && !window::detached() {
                    let _ = sh.ctrl.send(Msg::SetLockOnDisconnect {
                        on: crate::quality::lock_on_disconnect(),
                    });
                }
                window::game_mouse::connected(true);
                *sh.last_heard.lock().unwrap() = Instant::now();
                sh.silent.store(false, Ordering::SeqCst);
                sh.reconnecting.store(false, Ordering::SeqCst);
                status("connected");
                let done = match (handoff_wait, route.relay_only) {
                    (true, _) => tr("已重连", "Reconnected"),
                    (false, true) => tr("已切到只走中转", "Now relay only"),
                    (false, false) => tr("已切到自动线路", "Now on Auto route"),
                };
                crate::toolbar::update(crate::toolbar::Tone::Good, done.into(), vec![], false);
                let new_watchdog = spawn_watchdog(&rt_handle, sh.clone(), new_conn.clone());

                conn = new_conn;
                read_handle = new_read;
                video_handle = new_video;
                uni_handle = new_uni;
                watchdog_handle = new_watchdog;
            }
        });
    }
    if let Some(path) = a.script.clone() {
        let sh = sh.clone();
        rt.spawn(async move { script_loop(&sh, &path).await });
    }
    window::run_loop();
    sh.quit.store(true, Ordering::SeqCst);
    if let Some(gp) = sh.gamepad.lock().unwrap().take() {
        drop(gp);
    }
    frames.close();
    audio_stop.store(true, Ordering::SeqCst);
    let _ = ctrl_tx.send(Msg::ReleaseAll);
    let _ = render.join();
    if let Some(player) = audio_player { let _ = player.join(); }
    window::close_all_detached(Duration::from_millis(1500));
    let final_conn = sh.active_conn.lock().unwrap().clone();
    let final_ep = sh.active_ep.lock().unwrap().clone();
    rt.block_on(async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        final_conn.close(0u32.into(), b"bye");
        let _ = tokio::time::timeout(Duration::from_secs(2), final_ep.close()).await;
    });
    Ok(())
}

/// How long the window stays open to show why the connection ended.
const CLOSED_NOTICE: Duration = Duration::from_secs(2);

/// The host answers the pings every 200 ms; this long without a word, it is
/// gone. Home WiFi stalls for up to about 1 s (phase 0, P1-1), so 6 s is
/// several stalls back to back. QUIC's idle timeout is longer
/// (`net::IDLE_TIMEOUT`) and comes later still for a killed host: noq restarts
/// the idle timer when a packet goes out on a path that heard something since
/// its last send, and iroh keeps trying paths.
const HOST_SILENT: Duration = Duration::from_secs(6);

fn silent_text() -> &'static str {
    tr("对方没有回应，连接已断开", "Remote PC stopped responding; disconnected")
}

/// Why the host closed the connection, in words.
pub fn close_text(code: u32) -> &'static str {
    match code {
        net::CLOSE_NOT_MET => tr("对方不认识本机，先贴对方的连接码", "Not paired yet — enter their connection code first"),
        crate::proto::CLOSE_DISPLAY_UNAVAILABLE => tr("目标显示器不可用", "Target display unavailable"),
        net::CLOSE_BUSY => tr("对方正被别的设备控制", "Remote PC is being controlled by another device"),
        net::CLOSE_SHUTDOWN => tr("对方在重启或关机", "Remote PC is restarting or shutting down"),
        net::CLOSE_STOPPED => tr("对方关闭了软件", "Remote PC closed the app"),
        net::CLOSE_DENIED => tr("对方拒绝了", "Connection was denied"),
        net::CLOSE_NO_ANSWER => tr("对方没有确认", "No response on remote PC"),
        net::CLOSE_LOCKED => tr("对方锁屏了", "Remote PC is locked"),
        net::CLOSE_NO_DIRECT => tr("找不到直连", "Could not establish direct connection"),
        net::CLOSE_DISCONNECTED => tr("对方点了断开", "Disconnected by remote PC"),
        net::CLOSE_HANDOFF => tr("对方正在切换后台服务", "Remote PC is switching to background service"),
        _ => tr("对方结束了会话", "Session ended by remote PC"),
    }
}

fn capture_unavailable_text() -> &'static str {
    tr("已找到指定的虚拟屏，但被控端未能开始抓取这块屏的画面", "The requested virtual display was found, but the host could not start capturing it")
}

fn peer_close_text(code: u64, reason: &[u8]) -> &'static str {
    if code == u64::from(crate::proto::CLOSE_DISPLAY_UNAVAILABLE) {
        if reason == crate::privacy::RESTORE_INCOMPLETE { return crate::privacy::restore_incomplete(); }
        if reason == crate::host::POPOUT_CAPTURE_UNAVAILABLE { return capture_unavailable_text(); }
    }
    close_text(code as u32)
}

/// Why the connection ended, for the window title; None when this side closed it.
fn why_closed(e: &iroh::endpoint::ConnectionError) -> Option<&'static str> {
    use iroh::endpoint::ConnectionError;
    Some(match e {
        ConnectionError::LocallyClosed => return None,
        ConnectionError::ApplicationClosed(c) => peer_close_text(c.error_code.into_inner(), c.reason.as_ref()),
        ConnectionError::TimedOut => silent_text(),
        _ => tr("连接已断开", "Disconnected"),
    })
}

/// Why the host closed the connection, in words, if it did.
fn refusal(reason: ConnectionError, privacy_error: Option<&str>) -> Option<String> {
    Some(match reason {
        ConnectionError::LocallyClosed => return None,
        ConnectionError::ApplicationClosed(c) => {
            let code = c.error_code.into_inner();
            let why = peer_close_text(code, c.reason.as_ref());
            if code == u64::from(crate::proto::CLOSE_DISPLAY_UNAVAILABLE)
                && let Some(detail) = privacy_error.map(str::trim).filter(|s| !s.is_empty())
            {
                // The lobby reads one @status line; preserve that boundary.
                format!("{why}: {}", detail.replace(['\r', '\n', '\t'], " "))
            } else {
                why.to_owned()
            }
        }
        ConnectionError::TimedOut => silent_text().to_string(),
        e => format!("{}{e}", tr("连接断开：", "Disconnected: ")),
    })
}

#[cfg(windows)]
enum Show {
    Shown,
    Skipped,
    Closed,
}

#[cfg(windows)]
struct DecodedFrame {
    pic: Picture,
    size: (u32, u32),
    complete_at: Instant,
    host_us: u32,
    frame: u32,
}

/// A deferred paint can be the first visible picture, even if no more packets arrive.
fn note_first_present(shown: bool, first: &Once, on_first: impl FnOnce()) {
    if shown {
        first.call_once(on_first);
    }
}

#[cfg(windows)]
/// Presents; `Show::Closed` when the window is already gone (closing), which is not an error.
fn show(pres: &mut Presenter, gpu: &Gpu, p: &Picture, size: (u32, u32), hwnd: HWND) -> Result<Show> {
    match pres.present(gpu, p, size) {
        Ok(Some(())) => Ok(Show::Shown),
        Ok(None) => Ok(Show::Skipped),
        Err(_) if !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd)) }.as_bool() => Ok(Show::Closed),
        Err(e) => Err(e),
    }
}

fn maybe_request_key(sh: &Shared, last_key_req: &mut Option<Instant>, now: Instant) {
    if last_key_req.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(300)) {
        *last_key_req = Some(now);
        let _ = sh.ctrl.send(Msg::RequestKeyframe);
    }
}

#[cfg(windows)]
const MAX_DECODER_INIT_FAILS: u32 = 10;
#[cfg(windows)]
const MAX_HW_DECODE_FAILS: u32 = 5;

#[cfg(windows)]
#[derive(Default)]
struct DecodeState {
    prefer_software: bool,
    use_warp: bool,
    hw_device_losses: u32,
    hw_decode_fails: u32,
    init_fails: u32,
    needs_rebuild: bool,
}

#[cfg(windows)]
impl DecodeState {
    fn present_failed(&mut self, gpu: &Gpu, err: anyhow::Error) -> Result<()> {
        use windows::Win32::{Foundation::{E_NOINTERFACE, E_NOTIMPL},
            Graphics::Dxgi::{DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_UNSUPPORTED}};
        let hr = err.downcast_ref::<windows::core::Error>().map(|e| e.code());
        if !matches!(hr, Some(DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET | DXGI_ERROR_DEVICE_HUNG))
            && gpu.device_removed_reason().is_none()
        {
            if gpu.is_warp || !matches!(hr, Some(DXGI_ERROR_UNSUPPORTED | E_NOINTERFACE | E_NOTIMPL)) {
                return Err(err);
            }
            self.use_warp = true;
        }
        log!("presentation failed ({err:#}); rebuilding renderer (WARP: {})", self.use_warp);
        self.needs_rebuild = true;
        Ok(())
    }

    fn note_decode_ok(&mut self) {
        self.init_fails = 0;
        self.hw_decode_fails = 0;
    }

    /// Records a runtime `decode()` error while running on the hardware decoder.
    /// Returns `true` on the transition that enables `prefer_software`.
    fn note_decode_err(&mut self) -> bool {
        if self.prefer_software {
            return false;
        }
        self.hw_decode_fails += 1;
        if self.hw_decode_fails >= MAX_HW_DECODE_FAILS {
            self.prefer_software = true;
            true
        } else {
            false
        }
    }
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn decode_batch(
    batch: Vec<Delivered>,
    sh: &Shared,
    gpu: &Gpu,
    pres: &mut Option<Presenter>,
    dec: &mut Option<(Decoder, (u32, u32), Codec, bool)>,
    last_size: Option<(u32, u32)>,
    last_key_req: &mut Option<Instant>,
    state: &mut DecodeState,
) -> Option<DecodedFrame> {
    // FrameQueue::take_wait drains a whole batch; a keyframe, if present, is first.
    let mut newest = None;
    for f in batch {
        let size = (f.header.width as u32, f.header.height as u32);
        // Frames from the old HEVC stream can arrive until the new Hello takes effect.
        if state.prefer_software && f.header.hevc { continue; }
        let codec = if f.header.hevc { Codec::Hevc } else { Codec::H264 };
        if dec.as_ref().is_none_or(|d| d.1 != size || d.2 != codec || d.3 != f.header.yuv444) {
            if !f.header.key {
                maybe_request_key(sh, last_key_req, Instant::now());
                continue;
            }
            if let Some(reason) = gpu.device_removed_reason() {
                log!("GPU device lost before decoder init ({reason}); rebuilding renderer");
                state.needs_rebuild = true;
                break;
            }
            *dec = None;
            if let Some(p) = pres.as_mut() {
                p.clear_cache();
            }
            let created = if state.prefer_software {
                Decoder::new_software(gpu, size.0, size.1, codec)
            } else {
                match Decoder::new(&gpu.device, size.0, size.1, codec) {
                    Ok(d) => Ok(d),
                    Err(hw_err) => {
                        if let Some(reason) = gpu.device_removed_reason() {
                            log!("decoder init ({}x{} {codec:?}) failed on lost device ({reason}): {hw_err:#}; rebuilding renderer", size.0, size.1);
                            state.needs_rebuild = true;
                            break;
                        }
                        log!(
                            "hardware decoder init ({}x{} {codec:?}) failed ({hw_err:#}); trying software decoder",
                            size.0,
                            size.1
                        );
                        state.prefer_software = true;
                        require_h264(&sh.caps);
                        if f.header.hevc { break; }
                        Decoder::new_software(gpu, size.0, size.1, Codec::H264)
                            .map_err(|e| e.context(format!("hardware: {hw_err:#}; software")))
                    }
                }
            };
            match created {
                Ok(d) => {
                    state.init_fails = 0;
                    *dec = Some((d, size, codec, f.header.yuv444));
                    if last_size.is_some_and(|l| l != size) {
                        log!("stream now {}x{}", size.0, size.1);
                    }
                    window::set_stream(size);
                }
                Err(e) => {
                    state.init_fails += 1;
                    log!("decoder init ({}x{} {codec:?}, attempt {}/{}): {e:#}", size.0, size.1, state.init_fails, MAX_DECODER_INIT_FAILS);
                    sh.render.lock().unwrap().errors += 1;
                    if gpu.device_removed_reason().is_some() {
                        state.needs_rebuild = true;
                        break;
                    }
                    if state.init_fails >= MAX_DECODER_INIT_FAILS {
                        break;
                    }
                    maybe_request_key(sh, last_key_req, Instant::now());
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
            }
        }
        let t0 = Instant::now();
        let r = dec.as_mut().expect("created above").0.decode(&f.data);
        match r {
            Ok(Some(pic)) => {
                state.note_decode_ok();
                crate::trace::mark(f.frame, "decoded", None);
                let mut rs = sh.render.lock().unwrap();
                rs.decoded += 1;
                rs.decode_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                newest = Some(DecodedFrame { pic, size, complete_at: f.complete_at, host_us: f.header.host_us, frame: f.frame });
            }
            Ok(None) => {}
            Err(e) => {
                log!("decode: {e:#}");
                sh.render.lock().unwrap().errors += 1;
                *dec = None;
                if let Some(p) = pres.as_mut() {
                    p.clear_cache();
                }
                if gpu.device_removed_reason().is_some() {
                    state.needs_rebuild = true;
                    break;
                }
                if state.note_decode_err() {
                    require_h264(&sh.caps);
                    log!(
                        "hardware decoder failed {} consecutive times; switching to software decoder",
                        state.hw_decode_fails
                    );
                }
                maybe_request_key(sh, last_key_req, Instant::now());
            }
        }
    }
    newest
}

#[cfg(windows)]
fn build_renderer(hwnd: HWND, warp_only: bool) -> Result<(Gpu, Presenter)> {
    let with_presenter = |gpu: Gpu| Presenter::new(&gpu, hwnd).map(|p| (gpu, p));
    if !warp_only {
        match Gpu::default_adapter().and_then(with_presenter) {
            Ok(pair) => return Ok(pair),
            Err(e) => log!("hardware renderer unavailable ({e:#}); trying WARP"),
        }
    }
    Gpu::warp().and_then(with_presenter)
}

// A detached window survives a privacy transition, but none of its old pixels may.
pub(crate) static POPOUT_PICTURE_EPOCH: AtomicU64 = AtomicU64::new(0);
static POPOUT_PRESENT: Mutex<()> = Mutex::new(());

pub(crate) fn popout_picture_wait(waiting: bool) {
    let _guard = POPOUT_PRESENT.lock().unwrap();
    let old = POPOUT_PICTURE_EPOCH.load(Ordering::Relaxed);
    if (old & 1 != 0) != waiting {
        POPOUT_PICTURE_EPOCH.store(old.wrapping_add(1), Ordering::Release);
    }
}

// Serialize only the final detached-window pixel consumer against permission changes.
// Checking before decode is not enough: Present can wait and a resize reuses the last image.
fn with_current_picture<T>(detached: bool, epoch: u64, f: impl FnOnce() -> T) -> Option<T> {
    let _guard = detached.then(|| POPOUT_PRESENT.lock().unwrap());
    (!detached || (epoch & 1 == 0 && POPOUT_PICTURE_EPOCH.load(Ordering::Acquire) == epoch)).then(f)
}

#[test]
fn popout_picture_rejects_pre_transition_and_paused_frames_after_reopen() {
    let old = POPOUT_PICTURE_EPOCH.load(Ordering::Acquire);
    assert_eq!(with_current_picture(true, old, || 1), Some(1));
    popout_picture_wait(true);
    let waiting = POPOUT_PICTURE_EPOCH.load(Ordering::Acquire);
    popout_picture_wait(true);
    assert_eq!(POPOUT_PICTURE_EPOCH.load(Ordering::Acquire), waiting);
    assert_eq!(with_current_picture(true, waiting, || 2), None);
    popout_picture_wait(false);
    let new = POPOUT_PICTURE_EPOCH.load(Ordering::Acquire);
    assert_ne!(old, new);
    assert_eq!(with_current_picture(true, old, || 3), None);
    assert_eq!(with_current_picture(true, new, || 4), Some(4));
}

#[cfg(windows)]
/// Decodes every frame (delta frames depend on each other) and presents the newest.
fn render_loop(sh: &Shared, frames: Arc<FrameQueue>, hwnd: HWND) -> Result<()> {
    mf::init_thread()?;
    let _wlan = crate::wlan::LowLatency::enter();
    let (mut gpu, presenter) = build_renderer(hwnd, false)?;
    let mut pres = Some(presenter);
    log!("decoding on {}", gpu.name);
    let mut dstate = DecodeState::default();
    if gpu.is_warp {
        require_h264(&sh.caps);
        dstate.prefer_software = true;
        dstate.use_warp = true;
    }
    let mut dec: Option<(Decoder, (u32, u32), Codec, bool)> = None;
    let mut last: Option<(Picture, (u32, u32))> = None;
    let mut last_shown: Option<Instant> = None;
    let mut last_key_req: Option<Instant> = None;
    let mut pending_present = false;
    const MINIMIZE_THROTTLE_AFTER: Duration = Duration::from_secs(2);
    const MINIMIZE_THROTTLE_FPS: u8 = 5;
    let mut was_minimized = false;
    let mut minimized_since: Option<Instant> = None;
    let mut throttled = false;
    let mut was_reconnecting = false;
    let detached = window::detached();
    let current_epoch = || if detached { POPOUT_PICTURE_EPOCH.load(Ordering::Acquire) } else { 0 };
    let mut epoch = 0;
    let mut blank_pending = false;
    while !sh.quit.load(Ordering::Relaxed) {
        let now = current_epoch();
        if epoch != now {
            epoch = now;
            dec = None;
            last = None;
            pending_present = false;
            last_shown = None;
            *sh.last_picture.lock().unwrap() = None;
            if let Some(p) = pres.as_mut() {
                p.clear_cache();
            }
            blank_pending = true;
            if epoch & 1 == 0 {
                last_key_req = None;
                maybe_request_key(sh, &mut last_key_req, Instant::now());
            }
        }
        if dstate.needs_rebuild {
            let was_hw_dec = dec.as_ref().is_some_and(|d| !d.0.is_software()) || !dstate.prefer_software;
            let device_lost = gpu.device_removed_reason().is_some();
            dec = None;
            last = None;
            pending_present = false;
            dstate.needs_rebuild = false;
            if device_lost {
                if was_hw_dec {
                    dstate.hw_device_losses += 1;
                    if dstate.hw_device_losses >= 2 {
                        dstate.prefer_software = true;
                        log!("repeated GPU device loss; switching to software decoding");
                    }
                } else if !dstate.use_warp {
                    dstate.use_warp = true;
                    log!("GPU device lost in software decode mode; switching renderer to WARP");
                }
            }
            // DXGI allows only one flip-model swap chain per HWND.
            drop(pres.take());
            let (next, presenter) = build_renderer(hwnd, dstate.use_warp)?;
            gpu = next;
            pres = Some(presenter);
            dstate.use_warp = gpu.is_warp;
            dstate.prefer_software |= gpu.is_warp;
            if dstate.prefer_software { require_h264(&sh.caps); }
            maybe_request_key(sh, &mut last_key_req, Instant::now());
            continue;
        }
        if dstate.init_fails >= MAX_DECODER_INIT_FAILS {
            if !dstate.use_warp {
                log!("decoder failed {MAX_DECODER_INIT_FAILS} times; retrying with WARP + software decoding");
                dstate.prefer_software = true;
                dstate.use_warp = true;
                dstate.init_fails = 0;
                dstate.needs_rebuild = true;
                continue;
            }
            let why = tr(
                "本机视频解码失败，请更新显卡驱动后重试",
                "Video decoding failed on this PC; please update your graphics driver",
            );
            log!("fatal: decoder failed {MAX_DECODER_INIT_FAILS} times even on WARP; closing session");
            status(&format!("closed\t{why}"));
            crate::toolbar::closed(why);
            sh.quit.store(true, Ordering::Relaxed);
            std::thread::sleep(CLOSED_NOTICE);
            window::close();
            break;
        }
        if blank_pending {
            match pres.as_mut().expect("present above").blank(&gpu) {
                Ok(shown) => blank_pending = !shown,
                Err(e) => {
                    dstate.present_failed(&gpu, e)?;
                    continue;
                }
            }
        }
        if let Some((p, s)) = &last
            && let Some(path) = sh.shot.lock().unwrap().take()
        {
            let _ = with_current_picture(detached, epoch, || {
                let r = crate::snapshot::save_bmp(&gpu, p, *s, &path);
                log!("shot {}: {r:?}", path.display());
            });
        }
        let Some(batch) = frames.take_wait(Duration::from_millis(50)) else {
            break;
        };
        if epoch & 1 != 0 || current_epoch() != epoch {
            continue;
        }
        let reconnecting = sh.reconnecting.load(Ordering::Relaxed);
        let minimized = is_minimized(hwnd);
        if was_minimized && !minimized && last.is_some() {
            pending_present = true;
        }
        was_minimized = minimized;
        if minimized {
            // Time spent minimized is no gap in the picture.
            last_shown = None;
            let since = *minimized_since.get_or_insert_with(Instant::now);
            if !throttled && since.elapsed() >= MINIMIZE_THROTTLE_AFTER {
                throttled = true;
                let _ = sh.ctrl.send(Msg::Throttle { fps: MINIMIZE_THROTTLE_FPS });
            } else if throttled && was_reconnecting && !reconnecting {
                let _ = sh.ctrl.send(Msg::Throttle { fps: MINIMIZE_THROTTLE_FPS });
            }
        } else {
            minimized_since = None;
            if throttled {
                throttled = false;
                let _ = sh.ctrl.send(Msg::Throttle { fps: 0 });
            }
        }
        was_reconnecting = reconnecting;

        let mut newest = None;
        if !batch.is_empty() {
            newest = decode_batch(
                batch,
                sh,
                &gpu,
                &mut pres,
                &mut dec,
                last.as_ref().map(|l| l.1),
                &mut last_key_req,
                &mut dstate,
            );
            if dstate.needs_rebuild || dstate.init_fails >= MAX_DECODER_INIT_FAILS {
                continue;
            }
        }

        let mut shown = false;
        if let Some(mut f) = newest {
            if minimized {
                last = Some((f.pic, f.size));
                pending_present = true;
                continue;
            }
            if !pres.as_mut().expect("present above").wait_ready(100) {
                last = Some((f.pic, f.size));
                pending_present = true;
                continue;
            }
            // Swapchain is ready now; drain any newer frames that arrived during the wait.
            if let Some(more) = frames.take_wait(Duration::ZERO)
                && !more.is_empty()
                && let Some(n) = decode_batch(
                    more,
                    sh,
                    &gpu,
                    &mut pres,
                    &mut dec,
                    last.as_ref().map(|l| l.1),
                    &mut last_key_req,
                    &mut dstate,
                )
            {
                f = n;
            }
            if dstate.needs_rebuild || dstate.init_fails >= MAX_DECODER_INIT_FAILS {
                continue;
            }
            let Some(result) = with_current_picture(detached, epoch, || {
                show(pres.as_mut().expect("present above"), &gpu, &f.pic, f.size, hwnd)
            }) else { continue };
            match result {
                Ok(Show::Shown) => {
                    blank_pending = false;
                    shown = true;
                    pending_present = false;
                    crate::trace::mark(f.frame, "shown", None);
                    let mut rs = sh.render.lock().unwrap();
                    rs.presented += 1;
                    rs.local_ms.push(f.complete_at.elapsed().as_secs_f64() * 1000.0);
                    rs.host_ms.push(f.host_us as f64 / 1000.0);
                    if let Some(t) = last_shown {
                        rs.max_gap_ms = rs.max_gap_ms.max(t.elapsed().as_secs_f64() * 1000.0);
                    }
                    last_shown = Some(Instant::now());
                    *sh.last_picture.lock().unwrap() = last_shown;
                }
                Ok(Show::Skipped) => {
                    pending_present = true;
                }
                Ok(Show::Closed) => break,
                Err(e) => {
                    sh.render.lock().unwrap().errors += 1;
                    dstate.present_failed(&gpu, e)?;
                    continue;
                }
            }
            last = Some((f.pic, f.size));
        } else if !minimized
            && let Some((p, s)) = &last
            && (pending_present || pres.as_ref().is_some_and(Presenter::resized) || window::take_host_cursor_dirty())
        {
            let Some(result) = with_current_picture(detached, epoch, || {
                show(pres.as_mut().expect("present above"), &gpu, p, *s, hwnd)
            }) else { continue };
            match result {
                Ok(Show::Shown) => {
                    blank_pending = false;
                    shown = true;
                    if pending_present {
                        sh.render.lock().unwrap().presented += 1;
                    }
                    pending_present = false;
                }
                Ok(Show::Skipped) => {
                    pending_present = true;
                }
                Ok(Show::Closed) => break,
                Err(e) => {
                    dstate.present_failed(&gpu, e)?;
                }
            }
        }
        note_first_present(shown, &sh.first_present, || {
            window::mark_frame_shown();
            log!("first picture shown");
        });
    }
    Ok(())
}

const CSV_HEADER: &str = "t_s,fps,mbps,rate_mbps,path,path_rtt_ms,frame_rtt_p50_ms,frame_rtt_p95_ms,host_p50_ms,host_p95_ms,encode_p50_ms,decode_p50_ms,local_p50_ms,local_p95_ms,total_est_ms,input_p50_ms,input_p95_ms,skipped_pct,size_p50_pct,size_max_pct,key_requests,lost,decode_errors,recovered,failed,sim_dropped,fec_pct,max_gap_ms,resend_asked,resend_saved";

/// One outstanding local write per viewer. A stalled helper cannot block stats,
/// decoding, or shutdown. Retry failure at most three times per refresh period.
#[derive(Default)]
struct DirectReport {
    observed: Option<SocketAddr>,
    next: Option<Instant>,
    attempts: u8,
    pending: Option<std::thread::JoinHandle<(SocketAddr, bool)>>,
}

impl DirectReport {
    fn observe(&mut self, conn: &Connection) {
        let now = Instant::now();
        let direct = net::direct_addr(conn);
        if self.observed != direct {
            self.observed = direct;
            self.next = None;
            self.attempts = 0;
        }
        if self.pending.as_ref().is_some_and(|h| h.is_finished()) {
            let outcome = self.pending.take().unwrap().join().ok();
            if let Some((addr, accepted)) = outcome
                && Some(addr) == direct
                && accepted
            {
                self.next = Some(now + crate::node::VIEW_HINT_TTL / 2);
                self.attempts = 0;
            }
        }
        let Some(addr) = direct else { return };
        if self.pending.is_some() || self.next.is_some_and(|due| now < due) {
            return;
        }
        self.attempts += 1;
        let delay = if self.attempts >= 3 {
            self.attempts = 0;
            crate::node::VIEW_HINT_TTL / 2
        } else {
            Duration::from_secs(2u64.pow(self.attempts.into()))
        };
        self.next = Some(now + delay);
        let req = format!("direct-seen\t{}\t{addr}", conn.remote_id());
        self.pending = std::thread::Builder::new().name("view-direct-seen".into()).spawn(move || {
            let accepted = crate::node::call_here_with_wait(&req, Duration::from_millis(250))
                .is_ok_and(|reply| reply == "ok\t");
            (addr, accepted)
        }).ok();
    }
}

#[allow(clippy::too_many_arguments)]
async fn stats_loop(
    sh: Arc<Shared>,
    wstate: Arc<WindowState>,
    counters: Arc<Mutex<RxCounters>>,
    encoder: String,
    csv: Option<PathBuf>,
    seconds: Option<u64>,
    probe: bool,
    from_lobby: bool,
) -> Result<()> {
    use std::io::Write;
    let mut file = match &csv {
        Some(p) => {
            let new = !p.exists();
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p)?;
            if new {
                writeln!(f, "{CSV_HEADER}")?;
            }
            Some(f)
        }
        None => None,
    };
    let mut probe_done = !probe;
    let mut last_path = String::new();
    let mut direct_report = from_lobby.then(DirectReport::default);
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.tick().await;
    for t in 1u64.. {
        tick.tick().await;
        if sh.quit.load(Ordering::Relaxed) || wstate.closed.load(Ordering::Relaxed) {
            return Ok(());
        }
        if sh.reconnecting.load(Ordering::Relaxed) {
            continue;
        }
        let conn = sh.active_conn.lock().unwrap().clone();
        // The task waiting on `closed()` shows why and closes the window, or
        // rejoins: then keep going even if it has not set `reconnecting` yet.
        if let Some(reason) = conn.close_reason() {
            if privacy_rebind(&reason) || rejoin_for(&reason, sh.silent.load(Ordering::SeqCst)).is_some() {
                continue;
            }
            return Ok(());
        }
        let r = std::mem::take(&mut *sh.render.lock().unwrap());
        let host = sh.host.lock().unwrap().take().unwrap_or_default();
        let inp = std::mem::take(&mut *sh.input_rtt.lock().unwrap());
        let k = std::mem::take(&mut *counters.lock().unwrap());
        let (path, path_addr, path_rtt) = net::selected_path(&conn);
        if path_addr != last_path {
            log!("path now {path_addr} ({path_rtt:.0} ms); open: {}", net::describe_paths(&conn));
            last_path = path_addr;
        }
        if let Some(report) = &mut direct_report {
            report.observe(&conn);
        }
        let ms = |us: u32| us as f64 / 1000.0;
        let (host_ms, local_ms) = (percentile(&r.host_ms, 50.0), percentile(&r.local_ms, 50.0));
        // One way for a whole frame: its round trip minus the ack's way back.
        let frame_rtt = ms(host.frame_rtt_p50_us);
        let net_ms = (frame_rtt - path_rtt / 2.0).max(path_rtt / 2.0);
        let total = host_ms + net_ms + local_ms;
        let (in50, in95) = (percentile(&inp, 50.0), percentile(&inp, 95.0));
        let skipped = host.skipped_pm as f64 / 10.0;
        let mbps = k.bytes as f64 * 8.0 / 1e6;
        let rate_mbps = host.rate_kbps as f64 / 1000.0;
        let decode_ms = percentile(&r.decode_ms, 50.0);
        let (sw, sh_) = *wstate.stream.lock().unwrap();
        let path_ui = match path {
            net::PathKind::None => tr("无通路", "No path"),
            net::PathKind::Direct => tr("直连", "Direct"),
            net::PathKind::Relay => tr("中转", "Relay"),
            net::PathKind::Public => tr("公共节点", "Public relay"),
        };
        let rows = vec![
            (
                tr("画面", "Display").to_string(),
                if is_en() {
                    format!("{sw}×{sh_} · {} fps · {mbps:.1} Mbps", r.presented)
                } else {
                    format!("{sw}×{sh_} · {} 帧/秒 · {mbps:.1} Mbps", r.presented)
                },
            ),
            (
                tr("线路", "Route").to_string(),
                if is_en() {
                    format!("{path_ui} · RTT {path_rtt:.0} ms")
                } else {
                    format!("{path_ui} · 往返 {path_rtt:.0} ms")
                },
            ),
            (tr("画面延迟约", "Display latency").to_string(), format!("{total:.0} ms")),
            (
                tr("被控端 + 网络 + 本机", "Host + Net + Local").to_string(),
                format!("{host_ms:.1} + {net_ms:.1} + {local_ms:.1} ms"),
            ),
            (tr("键鼠往返", "Input RTT").to_string(), format!("{in50:.0} ms")),
            (tr("跳帧", "Skipped frames").to_string(), format!("{skipped:.1}%")),
        ];
        let paused = sh.paused.load(Ordering::Relaxed);
        let hint = hint_text(sh.hint.load(Ordering::Relaxed));
        let no_sas = sh.no_sas.lock().unwrap().is_some_and(|t| t.elapsed() < NO_SAS_SHOWN);
        let (tone, badge) = match path {
            _ if paused => (toolbar::Tone::Bad, tr("正在找直连…", "Finding direct path…").to_string()),
            net::PathKind::Direct => (toolbar::Tone::Good, format!("{} · {path_rtt:.0} ms", tr("直连", "Direct"))),
            net::PathKind::Relay => (toolbar::Tone::Fair, format!("{} · {path_rtt:.0} ms", tr("中转", "Relay"))),
            _ => (toolbar::Tone::Bad, path_ui.to_string()),
        };
        let shown = hint.or_else(|| no_sas.then(|| hint_text(crate::proto::HINT_NO_SAS)).flatten());
        match shown {
            Some((text, lines)) => toolbar::update(toolbar::Tone::Bad, text.to_string(), [lines, rows].concat(), true),
            None => toolbar::update(tone, badge, rows, paused),
        }
        let my_window = net::path_congestion(&conn).map_or(0, |c| c.0 / 1000);
        println!(
            "{t:>4}s {:>3} fps {mbps:>5.1}/{rate_mbps:>4.1} Mbps {} {path_rtt:>5.1} ms | host {host_ms:>5.1} (enc {:>4.1}) net {net_ms:>5.1} local {local_ms:>5.1} = {total:>5.1} ms | decode {decode_ms:>4.1} ms | input {in50:>5.1}/{in95:>5.1} ms | skip {skipped:>4.1}% | size {:>3}/{:>4}% | lost {} keyreq {} resent {}/{} | fec {} rec {} fail {} gap {:.0} ms | own window {my_window} KB",
            r.presented,
            net::path_label(path),
            ms(host.encode_p50_us),
            host.size_p50_pct,
            host.size_max_pct,
            k.lost,
            k.key_requests,
            k.resend_saved,
            k.resend_asked,
            k.fec_pct,
            k.recovered,
            k.failed,
            r.max_gap_ms,
        );
        if let Some(f) = file.as_mut() {
            writeln!(
                f,
                "{t},{},{mbps:.2},{rate_mbps:.2},{},{path_rtt:.2},{frame_rtt:.2},{:.2},{host_ms:.2},{:.2},{:.2},{decode_ms:.2},{local_ms:.2},{:.2},{total:.2},{in50:.2},{in95:.2},{skipped:.1},{},{},{},{},{},{},{},{},{},{:.1},{},{}",
                r.presented,
                net::path_label(path),
                ms(host.frame_rtt_p95_us),
                percentile(&r.host_ms, 95.0),
                ms(host.encode_p50_us),
                percentile(&r.local_ms, 95.0),
                host.size_p50_pct,
                host.size_max_pct,
                k.key_requests,
                k.lost,
                r.errors,
                k.recovered,
                k.failed,
                k.sim_dropped,
                k.fec_pct,
                r.max_gap_ms,
                k.resend_asked,
                k.resend_saved,
            )?;
        }
        if t == 1 {
            log!("encoder on host: {encoder}");
        }
        if !probe_done && sh.first_present.is_completed() {
            probe_done = true;
            run_probe(&sh).await;
        }
        if seconds.is_some_and(|s| t >= s) {
            window::close();
            return Ok(());
        }
    }
    bail!("unreachable")
}

/// Moves the host's pointer to a few points and reports where it landed.
async fn run_probe(sh: &Shared) {
    let points = [(0.1, 0.1), (0.5, 0.5), (0.9, 0.2), (0.25, 0.85), (0.999, 0.999)];
    let mut worst: f64 = 0.0;
    for (fx, fy) in points {
        let (x, y) = ((fx * 65535.0) as u16, (fy * 65535.0) as u16);
        sh.probe.lock().unwrap().clear();
        let _ = sh.ctrl.send(Msg::Probe { x, y });
        let mut reply = None;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if let Some(p) = sh.probe.lock().unwrap().first().copied() {
                reply = Some(p);
                break;
            }
        }
        match reply {
            Some((rx, ry)) => {
                let ex = (rx as f64 - x as f64).abs() / 655.35;
                let ey = (ry as f64 - y as f64).abs() / 655.35;
                worst = worst.max(ex).max(ey);
                log!(
                    "probe ({fx:.3}, {fy:.3}) -> ({:.3}, {:.3}), error {ex:.2}% / {ey:.2}%",
                    rx as f64 / 65535.0,
                    ry as f64 / 65535.0
                );
            }
            None => log!("probe ({fx:.3}, {fy:.3}): no reply"),
        }
    }
    log!("probe worst error {worst:.2}% of the picture size");
}

/// Runs the lines of `--script` as they are appended (see `ViewArgs::script`).
async fn script_loop(sh: &Shared, path: &std::path::Path) {
    let mut done = 0usize;
    while !sh.quit.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let lines: Vec<&str> = text.split_inclusive('\n').filter(|l| l.ends_with('\n')).collect();
        for line in lines.iter().skip(done) {
            script_line(sh, line.trim()).await;
        }
        done = done.max(lines.len());
    }
}

/// `picture res auto|native|1440|1080|720`, `picture fps auto|N`, `picture mbps N`
/// (0 = 自动), `picture sharp on|off`: as a click in the 画面 menu.
fn picture_line(f: &[&str]) -> bool {
    use crate::quality::{self, Res};
    let res = match f.get(1).copied() {
        Some("auto") => Some(Res::Auto),
        Some("native") => Some(Res::Native),
        Some(v) => v.parse().ok().filter(|&v| v >= 240).map(Res::Short),
        None => None,
    };
    let num = f.get(1).and_then(|v| v.parse::<u16>().ok());
    match (f.first().copied(), res, num) {
        (Some("res"), Some(r), _) => quality::choose(|c| c.res = r),
        (Some("fps"), Some(Res::Auto), _) => quality::choose(|c| c.fps = 0),
        (Some("fps"), _, Some(n)) if n <= 255 => quality::choose(|c| c.fps = n as u8),
        (Some("mbps"), _, Some(n)) => quality::choose(|c| c.mbps = n),
        (Some("sharp"), _, _) if matches!(f.get(1).copied(), Some("on" | "off")) => {
            quality::choose(|c| c.sharp = f[1] == "on")
        }
        (Some("route"), _, _) if matches!(f.get(1).copied(), Some("auto" | "relay")) => {
            quality::choose(|c| c.relay_only = f[1] == "relay")
        }
        _ => return false,
    }
    true
}

async fn script_line(sh: &Shared, line: &str) {
    let f: Vec<&str> = line.split_whitespace().collect();
    let pos = |i: usize| f.get(i)?.parse::<f64>().ok().map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16);
    let pause = || tokio::time::sleep(Duration::from_millis(40));
    let ok = match f.first().copied() {
        Some(cmd @ ("move" | "click")) => match (pos(1), pos(2)) {
            (Some(x), Some(y)) => {
                let _ = sh.ctrl.send(Msg::MouseMove { x, y });
                if cmd == "click" {
                    pause().await;
                    let _ = sh.ctrl.send(Msg::MouseButton { button: 0, down: true });
                    pause().await;
                    let _ = sh.ctrl.send(Msg::MouseButton { button: 0, down: false });
                }
                true
            }
            _ => false,
        },
        Some("keys") => {
            let scans: Vec<u16> =
                f[1..].iter().filter_map(|s| u16::from_str_radix(s.trim_start_matches("0x"), 16).ok()).collect();
            for &scan in &scans {
                let _ = sh.ctrl.send(Msg::Key { scan, down: true });
                pause().await;
            }
            for &scan in scans.iter().rev() {
                let _ = sh.ctrl.send(Msg::Key { scan, down: false });
                pause().await;
            }
            !scans.is_empty()
        }
        Some("shot") if f.len() >= 2 => {
            // The rest of the line, so the path may contain spaces.
            *sh.shot.lock().unwrap() = Some(PathBuf::from(line["shot".len()..].trim()));
            true
        }
        Some("sas") => {
            let _ = sh.ctrl.send(Msg::ReleaseAll);
            let _ = sh.ctrl.send(Msg::SendSas);
            true
        }
        Some("monitor") => {
            use crate::keys::MonitorKey;
            let key = match f.get(1).copied() {
                Some("next") => Some(MonitorKey::Next),
                Some("prev") => Some(MonitorKey::Prev),
                Some(n) => n.parse::<u16>().ok().filter(|n| (1..=256).contains(n)).map(|n| MonitorKey::Pick((n - 1) as u8)),
                None => None,
            };
            if let Some(k) = key {
                window::pick_monitor(k);
            }
            key.is_some()
        }
        Some("probe") => {
            run_probe(sh).await;
            true
        }
        Some("picture") => picture_line(&f[1..]),
        Some("full") => {
            window::toggle_fullscreen();
            true
        }
        Some("privacy") => match f.get(1).copied() {
            Some("on") => {
                window::request_privacy_screen(true);
                true
            }
            Some("off") => {
                window::request_privacy_screen(false);
                true
            }
            _ => false,
        },
        _ => false,
    };
    log!("script: {line}{}", if ok { "" } else { " (not understood)" });
}

/// Coalesces consecutive `Msg::MouseMove` entries in a queued control batch to
/// the latest pointer coordinate (and its enqueue timestamp) while preserving
/// strict ordering around clicks, keys, wheels, and every other control message.
fn coalesce_ctrl(batch: &mut Vec<StampedMsg>) {
    if batch.len() <= 1 {
        return;
    }
    let mut write = 0usize;
    for read in 0..batch.len() {
        let is_move = matches!(batch[read].msg, Msg::MouseMove { .. });
        if is_move && write > 0 && matches!(batch[write - 1].msg, Msg::MouseMove { .. }) {
            batch.swap(write - 1, read);
        } else {
            if write != read {
                batch.swap(write, read);
            }
            write += 1;
        }
    }
    batch.truncate(write);
}

/// Encodes a batch of stamped control messages into one wire buffer, emitting
/// `Msg::InputTick` before any stamped input message whenever its enqueue
/// timestamp changes (or after `Msg::Throttle`, which may reset `InputGuard`
/// on the host).
fn encode_stamped_batch(wire: &mut Vec<u8>, items: impl IntoIterator<Item = StampedMsg>) {
    let mut last_tick: Option<u32> = None;
    for item in items {
        if let Some(ms) = item.tick_ms {
            if last_tick != Some(ms) {
                Msg::InputTick { ms }.append_encoded(wire);
                last_tick = Some(ms);
            }
        } else if matches!(item.msg, Msg::Throttle { .. }) {
            last_tick = None;
        }
        item.msg.append_encoded(wire);
    }
}

/// Drains `ctrl_rx` on stream reconnect, dropping any stale queued input events
/// while keeping non-input control messages in order.
fn drain_stale_inputs_for_reconnect(
    ctrl_rx: &mut mpsc::UnboundedReceiver<StampedMsg>,
    kept: &mut Vec<StampedMsg>,
) {
    kept.clear();
    while let Ok(item) = ctrl_rx.try_recv() {
        if item.tick_ms.is_none() && !is_input_msg(&item.msg) {
            kept.push(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popout_requires_a_new_session_proof_from_the_parent_device() {
        let owner = SecretKey::from_bytes(&[1; 32]);
        let unrelated = SecretKey::from_bytes(&[2; 32]);
        let parent = SecretKey::from_bytes(&[3; 32]).public();
        let child = SecretKey::from_bytes(&[4; 32]).public();
        let parent_proof = crate::ident::issue(&owner, parent);
        let child_proof = crate::ident::issue(&owner, child);
        assert!(same_popout_issuer(child, &child_proof, owner.public()));
        assert!(!same_popout_issuer(child, &parent_proof, owner.public()));
        assert!(!same_popout_issuer(child, &crate::ident::issue(&unrelated, child), owner.public()));
        assert!(!same_popout_issuer(child, "", owner.public()));
    }

    fn decode_wire(mut buf: &[u8]) -> Vec<Msg> {
        let mut out = Vec::new();
        while !buf.is_empty() {
            let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            out.push(Msg::decode(&buf[4..4 + len]).unwrap());
            buf = &buf[4 + len..];
        }
        out
    }

    #[test]
    fn monitor_dpi_applies_once_after_writer_selection_and_on_hotplug() {
        let mut restore = DpiRestore { device: Some("host".into()), seen: HashSet::new(), early: Some(Vec::new()) };
        let mon = |id: &str, dpi| MonitorDesc {
            id: id.into(), dpi_percent: dpi, dpi_min_percent: 100, dpi_max_percent: 300, ..Default::default()
        };
        assert!(restore.first_reports(&[mon("a", 150)]).is_empty());
        let early = restore.early.take().unwrap();
        assert_eq!(restore.first_reports(&early)[0].id, "a");
        assert!(restore.first_reports(&[mon("a", 125), mon("b", 0)]).is_empty());
        assert_eq!(restore.first_reports(&[mon("a", 150), mon("b", 100)])[0].id, "b");
        restore.device = None;
        assert!(restore.first_reports(&[mon("c", 100)]).is_empty());
    }

    #[test]
    fn a_pinned_window_closes_only_when_its_display_is_gone() {
        let mon = |id: &str| crate::proto::MonitorDesc {
            name: id.into(),
            id: id.into(),
            width: 1920,
            height: 1080,
            hz: 60,
            is_virtual: true,
            slot: 1,
            ..Default::default()
        };
        assert!(still_there(&[mon("\\.\\DISPLAY1"), mon("virt-1")], "virt-1"));
        assert!(!still_there(&[mon("\\.\\DISPLAY1")], "virt-1"));
        assert!(!still_there(&[], "virt-1"));
    }

    #[test]
    fn coalesce_ctrl_merges_adjacent_mouse_moves_and_keeps_latest_tick() {
        let mut batch = vec![
            StampedMsg { msg: Msg::MouseMove { x: 10, y: 10 }, tick_ms: Some(100) },
            StampedMsg { msg: Msg::MouseMove { x: 20, y: 20 }, tick_ms: Some(105) },
            StampedMsg { msg: Msg::MouseMove { x: 30, y: 30 }, tick_ms: Some(112) },
            StampedMsg { msg: Msg::MouseButton { button: 0, down: true }, tick_ms: Some(115) },
            StampedMsg { msg: Msg::MouseMove { x: 40, y: 40 }, tick_ms: Some(200) },
            StampedMsg { msg: Msg::MouseMove { x: 50, y: 50 }, tick_ms: Some(240) },
            StampedMsg { msg: Msg::MouseButton { button: 0, down: false }, tick_ms: Some(245) },
            StampedMsg { msg: Msg::MouseMove { x: 60, y: 60 }, tick_ms: Some(300) },
        ];
        coalesce_ctrl(&mut batch);
        assert_eq!(batch.len(), 5);
        assert!(matches!(batch[0].msg, Msg::MouseMove { x: 30, y: 30 }));
        assert_eq!(batch[0].tick_ms, Some(112));
        assert!(matches!(batch[1].msg, Msg::MouseButton { button: 0, down: true }));
        assert_eq!(batch[1].tick_ms, Some(115));
        assert!(matches!(batch[2].msg, Msg::MouseMove { x: 50, y: 50 }));
        assert_eq!(batch[2].tick_ms, Some(240));
        assert!(matches!(batch[3].msg, Msg::MouseButton { button: 0, down: false }));
        assert_eq!(batch[3].tick_ms, Some(245));
        assert!(matches!(batch[4].msg, Msg::MouseMove { x: 60, y: 60 }));
        assert_eq!(batch[4].tick_ms, Some(300));
    }

    #[test]
    fn public_pause_only_probes_new_live_wan_candidates_within_budget() {
        let mut seen = Vec::new();
        for raw in ["err\tunknown command", "ok\t", "ok\tbad", "ok\t8.8.8.8:0", "ok\t8.8.8.8:1,8.8.8.8:2\tvia\town\t1\tname"] {
            assert!(new_live_wan(raw, &mut seen).is_empty());
        }
        let a: SocketAddr = "8.8.8.8:1".parse().unwrap();
        let b: SocketAddr = "9.9.9.9:2".parse().unwrap();
        assert_eq!(new_live_wan("ok\t8.8.8.8:1,8.8.8.8:1", &mut seen), &[a]);
        assert_eq!(new_live_wan("ok\t8.8.8.8:1,9.9.9.9:2", &mut seen), &[b]);
        assert!(new_live_wan("ok\t8.8.8.8:1", &mut seen).is_empty());
        assert_eq!(new_live_wan("ok\t8.8.8.8:3,8.8.8.8:4,8.8.8.8:5,8.8.8.8:6,8.8.8.8:7", &mut seen).len(), 4);
        assert!(new_live_wan("ok\t8.8.8.8:8", &mut seen).is_empty());
    }

    #[test]
    fn stamped_mouse_frames_match_wire_golden_and_owned_encoding() {
        for (ms, x, y) in [(0, 0, u16::MAX), (u32::MAX, u16::MAX, 0), (0x1020_3040, 0x1234, 0xabcd)] {
            let mut wire = vec![0xfe, 0xed]; // Existing bytes must not be overwritten by a length prefix.
            encode_stamped_batch(&mut wire, [
                StampedMsg { msg: Msg::MouseMove { x, y }, tick_ms: Some(ms) },
                StampedMsg { msg: Msg::MouseButton { button: 1, down: false }, tick_ms: Some(ms) },
            ]);
            let [a, b, c, d] = ms.to_be_bytes();
            let [e, f] = x.to_be_bytes();
            let [g, h] = y.to_be_bytes();
            assert_eq!(wire, [0xfe, 0xed, 0, 0, 0, 5, 18, a, b, c, d,
                              0, 0, 0, 5, 2, e, f, g, h, 0, 0, 0, 3, 3, 1, 0]);
            let mut owned = vec![0xfe, 0xed];
            for msg in [Msg::InputTick { ms }, Msg::MouseMove { x, y }, Msg::MouseButton { button: 1, down: false }] {
                owned.extend_from_slice(&msg.encode());
            }
            assert_eq!(wire, owned);
        }
    }

    #[test]
    fn encode_stamped_batch_emits_ticks_on_change_and_throttle_only() {
        // Mixed-timestamp batch emits two InputTicks (one per distinct tick).
        let mut wire = Vec::new();
        encode_stamped_batch(
            &mut wire,
            vec![
                StampedMsg { msg: Msg::Key { scan: 0x1E, down: true }, tick_ms: Some(1000) },
                StampedMsg { msg: Msg::Key { scan: 0x30, down: true }, tick_ms: Some(3950) },
            ],
        );
        assert_eq!(
            decode_wire(&wire),
            vec![
                Msg::InputTick { ms: 1000 },
                Msg::Key { scan: 0x1E, down: true },
                Msg::InputTick { ms: 3950 },
                Msg::Key { scan: 0x30, down: true },
            ]
        );

        // Same-timestamp consecutive inputs emit only one InputTick.
        wire.clear();
        encode_stamped_batch(
            &mut wire,
            vec![
                StampedMsg { msg: Msg::Key { scan: 0x1E, down: true }, tick_ms: Some(1000) },
                StampedMsg { msg: Msg::Key { scan: 0x30, down: true }, tick_ms: Some(1000) },
            ],
        );
        assert_eq!(
            decode_wire(&wire),
            vec![
                Msg::InputTick { ms: 1000 },
                Msg::Key { scan: 0x1E, down: true },
                Msg::Key { scan: 0x30, down: true },
            ]
        );

        // Throttle resets InputTick tracking so a following input re-emits its tick.
        wire.clear();
        encode_stamped_batch(
            &mut wire,
            vec![
                StampedMsg { msg: Msg::Key { scan: 0x1E, down: true }, tick_ms: Some(1000) },
                StampedMsg::plain(Msg::Throttle { fps: 0 }),
                StampedMsg { msg: Msg::Key { scan: 0x30, down: true }, tick_ms: Some(1000) },
            ],
        );
        assert_eq!(
            decode_wire(&wire),
            vec![
                Msg::InputTick { ms: 1000 },
                Msg::Key { scan: 0x1E, down: true },
                Msg::Throttle { fps: 0 },
                Msg::InputTick { ms: 1000 },
                Msg::Key { scan: 0x30, down: true },
            ]
        );

        // Non-input batch emits no InputTick.
        wire.clear();
        encode_stamped_batch(
            &mut wire,
            vec![
                StampedMsg::plain(Msg::Ping { t_us: 42 }),
                StampedMsg::plain(Msg::RequestKeyframe),
            ],
        );
        assert_eq!(decode_wire(&wire), vec![Msg::Ping { t_us: 42 }, Msg::RequestKeyframe]);
    }

    #[test]
    fn ctrl_tx_stamps_only_input_and_reconnect_drain_drops_stale_inputs() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctrl = CtrlTx::new(tx, Instant::now());
        ctrl.send(Msg::MouseMove { x: 1, y: 2 }).unwrap();
        ctrl.send(Msg::Throttle { fps: 5 }).unwrap();
        ctrl.send(Msg::MouseButton { button: 0, down: true }).unwrap();
        ctrl.send(Msg::Key { scan: 0x1E, down: true }).unwrap();
        ctrl.send(Msg::LockKeys { mask: 2 }).unwrap();
        ctrl.send(Msg::RequestKeyframe).unwrap();
        ctrl.send(Msg::Wheel { delta: 120, horizontal: false }).unwrap();
        ctrl.send(Msg::ReleaseAll).unwrap();

        let mut kept = Vec::new();
        drain_stale_inputs_for_reconnect(&mut rx, &mut kept);
        let msgs: Vec<Msg> = kept.into_iter().map(|s| {
            assert_eq!(s.tick_ms, None);
            s.msg
        }).collect();
        assert_eq!(msgs, vec![Msg::Throttle { fps: 5 }, Msg::RequestKeyframe, Msg::ReleaseAll]);

        // Verify stamping directly on a fresh send.
        ctrl.send(Msg::Key { scan: 0x20, down: false }).unwrap();
        let item = rx.try_recv().unwrap();
        assert!(item.tick_ms.is_some());
        assert_eq!(item.msg, Msg::Key { scan: 0x20, down: false });
    }

    #[test]
    fn parse_and_merge_dial_reply_respects_policy_and_fallback() {
        let pub_relay = net::public_relays()[0].clone();
        let r1: RelayUrl = "https://203.0.113.10:7843/?rc-cert=aaa".parse().unwrap();
        let r2: RelayUrl = "https://203.0.113.20:7843/?rc-cert=bbb".parse().unwrap();
        let own2: RelayUrl = "https://203.0.113.30:7843/?rc-cert=ccc".parse().unwrap();
        let a_old: SocketAddr = "192.168.1.5:1111".parse().unwrap();
        let a_new: SocketAddr = "192.168.1.5:2222".parse().unwrap();
        let a_vpn: SocketAddr = "10.0.0.5:3333".parse().unwrap();

        // Reject error / malformed replies.
        assert!(parse_dial_reply("err\tbad id").is_none());
        assert!(parse_dial_reply("ok\t192.168.1.5:1111").is_none());

        // Parse 5-field reply (including trailing display name).
        let reply = format!("ok\t{a_new},{a_vpn}\t{pub_relay},{r1},{r2}\t{own2}\t1\tHostPC");
        let plan = parse_dial_reply(&reply).unwrap();
        assert_eq!(plan.addrs, vec![a_new, a_vpn]);
        assert_eq!(plan.via, vec![pub_relay.clone(), r1.clone(), r2.clone()]);
        assert_eq!(plan.own, vec![own2.clone()]);
        assert!(plan.public);

        // 1) no_public=true must NEVER re-enable public relays even when node says public=1.
        let secret = SecretKey::from_bytes(&[7; 32]);
        let peer_id = SecretKey::from_bytes(&[9; 32]).public();
        let mut link = Link {
            id: peer_id,
            secret: secret.clone(),
            relays: net::Relays { own: vec![], public: false, theirs: vec![r1.clone()], token: Some("proof".into()), keep: false },
            addrs: vec![a_old],
            via: vec![r1.clone()],
            no_public: true,
            from_lobby: true,
        };
        let new_relays = link.merge_dial(plan.clone());
        assert!(!link.relays.public, "--no-public must never be re-enabled");
        assert!(link.via.iter().all(|u| net::public_index(u).is_none()));
        assert_eq!(link.addrs, vec![a_new, a_vpn, a_old], "fresh addrs come first");
        assert_eq!(new_relays, vec![own2.clone(), r2.clone()]);
        // Repeating the same plan reports no newly discovered relays.
        assert!(link.merge_dial(plan.clone()).is_empty());

        // 2) relay_only=true excludes direct IPs & public relays and honors primary().
        let mut link_ro = Link {
            id: peer_id,
            secret,
            relays: net::Relays { own: vec![], public: true, theirs: vec![r1.clone()], token: Some("proof".into()), keep: false },
            addrs: vec![a_old],
            via: vec![r1.clone()],
            no_public: false,
            from_lobby: true,
        };
        let _ = link_ro.merge_dial(plan);
        let t_primary = link_ro.dial_target_with_primary(true, &[r2.clone()]);
        assert_eq!(t_primary.ip_addrs().count(), 0, "relay_only excludes direct IPs");
        let relays_primary: Vec<RelayUrl> = t_primary.relay_urls().cloned().collect();
        assert_eq!(relays_primary, vec![r2.clone()], "primary relay must be honored");

        let t_any = link_ro.dial_target_with_primary(true, &[]);
        assert_eq!(t_any.ip_addrs().count(), 0);
        assert!(t_any.relay_urls().all(|u| net::public_index(u).is_none()));

        // 3) Empty refreshed addrs during host restart keeps existing addrs as fallback.
        let before_addrs = link_ro.addrs.clone();
        let empty_addrs = parse_dial_reply(&format!("ok\t\t{r1}\t\t0")).unwrap();
        let _ = link_ro.merge_dial(empty_addrs);
        assert_eq!(link_ro.addrs, before_addrs);
        assert!(!link_ro.relays.public);
    }

    #[test]
    fn first_actual_present_is_recorded_once_even_after_a_skip() {
        let first = Once::new();
        let mut count = 0;
        note_first_present(false, &first, || count += 1);
        assert!(!first.is_completed());
        assert_eq!(count, 0);
        note_first_present(true, &first, || count += 1);
        assert!(first.is_completed());
        note_first_present(true, &first, || count += 1);
        assert_eq!(count, 1);
    }

    fn app_close(code: u32) -> ConnectionError {
        ConnectionError::ApplicationClosed(iroh::endpoint::ApplicationClose {
            error_code: code.into(),
            reason: Default::default(),
        })
    }

    #[test]
    fn popout_privacy_transition_is_not_a_user_close_or_a_missing_display() {
        let reason = |code: u32, detail: &'static [u8]| ConnectionError::ApplicationClosed(iroh::endpoint::ApplicationClose {
            error_code: code.into(), reason: bytes::Bytes::from_static(detail)
        });
        assert!(privacy_rebind(&reason(crate::proto::CLOSE_DISPLAY_UNAVAILABLE, crate::host::POPOUT_REBIND)));
        assert!(!privacy_rebind(&reason(crate::proto::CLOSE_DISPLAY_UNAVAILABLE, b"detached display unavailable")));
        assert!(!privacy_rebind(&reason(net::CLOSE_DENIED, crate::host::POPOUT_REBIND)));
        let (mut bound, mut retry) = (4, (4, 0));
        let busy = reason(crate::proto::CLOSE_DISPLAY_UNAVAILABLE, crate::host::POPOUT_LAYOUT_BUSY);
        for expected in [4, 4, 5] {
            assert!(park_refused_scope(&busy, 5, &mut bound, &mut retry));
            assert_eq!(bound, expected);
        }
        assert!(!park_refused_scope(&reason(net::CLOSE_DENIED, b""), 6, &mut bound, &mut retry));
    }

    #[test]
    fn local_close_preserves_startup_error_and_peer_close_reports_its_reason() {
        let detail = Some("driver\nnot ready");
        let display = crate::proto::CLOSE_DISPLAY_UNAVAILABLE;
        assert_eq!(refusal(ConnectionError::LocallyClosed, detail), None);
        assert_eq!(refusal(app_close(net::CLOSE_DENIED), detail).as_deref(), Some(close_text(net::CLOSE_DENIED)));
        assert_eq!(refusal(ConnectionError::TimedOut, detail).as_deref(), Some(silent_text()));
        assert_eq!(refusal(app_close(display), None).as_deref(), Some(close_text(display)));
        assert_eq!(peer_close_text(display.into(), crate::host::POPOUT_CAPTURE_UNAVAILABLE), capture_unavailable_text());
        assert_ne!(peer_close_text(net::CLOSE_DENIED.into(), crate::host::POPOUT_CAPTURE_UNAVAILABLE), capture_unavailable_text());
        let incomplete = ConnectionError::ApplicationClosed(iroh::endpoint::ApplicationClose {
            error_code: display.into(), reason: crate::privacy::RESTORE_INCOMPLETE.into(),
        });
        assert_eq!(why_closed(&incomplete), Some(crate::privacy::restore_incomplete()));
        assert_eq!(refusal(incomplete, None).as_deref(), Some(crate::privacy::restore_incomplete()));
        assert_eq!(refusal(app_close(display), detail), Some(format!("{}: driver not ready", close_text(display))));
    }

    #[test]
    fn rejoins_on_loss_and_handoff_but_not_on_the_hosts_reasons() {
        assert_eq!(rejoin_for(&ConnectionError::TimedOut, false), Some(Rejoin::Lost));
        assert_eq!(rejoin_for(&ConnectionError::Reset, false), Some(Rejoin::Lost));
        // The watchdog closes a silent connection itself.
        assert_eq!(rejoin_for(&ConnectionError::LocallyClosed, true), Some(Rejoin::Lost));
        assert_eq!(rejoin_for(&ConnectionError::LocallyClosed, false), None);
        assert_eq!(rejoin_for(&app_close(net::CLOSE_HANDOFF), false), Some(Rejoin::Handoff));
        for code in [
            net::CLOSE_DENIED,
            net::CLOSE_NOT_MET,
            net::CLOSE_BUSY,
            net::CLOSE_LOCKED,
            net::CLOSE_DISCONNECTED,
            net::CLOSE_STOPPED,
            net::CLOSE_SHUTDOWN,
            net::CLOSE_NO_ANSWER,
            0,
        ] {
            assert_eq!(rejoin_for(&app_close(code), false), None, "code {code}");
        }
        for code in [net::CLOSE_DENIED, net::CLOSE_BUSY, net::CLOSE_LOCKED, net::CLOSE_NO_ANSWER] {
            assert_eq!(terminal_close_code(&app_close(code)), Some(code));
        }
        assert_eq!(terminal_close_code(&app_close(net::CLOSE_HANDOFF)), None);
    }

    #[test]
    fn rejoin_backoff_is_short_and_bounded() {
        let ms: Vec<u128> = (1..=6).map(|t| rejoin_backoff(t).as_millis()).collect();
        assert_eq!(ms, [500, 1000, 2000, 2000, 2000, 2000]);
        assert_eq!(rejoin_backoff(u32::MAX), Duration::from_secs(2));
        assert!(REJOIN_FOR >= Duration::from_secs(30) && REJOIN_FOR <= Duration::from_secs(60));
    }

    #[tokio::test]
    async fn software_fallback_renegotiates_h264_once_and_preserves_noncodec_caps() {
        let kept = crate::proto::CAN_LOCK_KEYS | crate::proto::CAN_PRIVATE_POPOUT;
        let hw = kept | CAN_HEVC | CAN_HEVC444;
        let (caps, mut rx) = watch::channel(hw);
        let send_hello = |rx: &mut watch::Receiver<u8>| {
            let wire = desktop_hello(rx, "proof".into(), Default::default(), Default::default(), vec![]).encode();
            match Msg::decode(&wire[4..]).unwrap() {
                Msg::Hello { caps, proof, .. } | Msg::PrivateHello { caps, proof, .. } => {
                    assert_eq!(proof, "proof");
                    caps
                }
                other => panic!("unexpected hello: {other:?}"),
            }
        };
        assert_eq!(send_hello(&mut rx), hw);
        require_h264(&caps);
        assert!(rx.has_changed().unwrap());
        rx.changed().await.unwrap();
        assert_eq!(send_hello(&mut rx), kept);
        require_h264(&caps);
        assert!(!rx.has_changed().unwrap());
        assert_eq!(send_hello(&mut rx), kept); // Later network reconnect.
    }

    #[cfg(windows)]
    #[test]
    fn consecutive_hw_decode_errors_fall_back_to_software() {
        let mut st = DecodeState::default();
        for _ in 0..(MAX_HW_DECODE_FAILS - 1) {
            assert!(!st.note_decode_err());
            assert!(!st.prefer_software);
        }
        // A successful frame resets the consecutive failure counter.
        st.note_decode_ok();
        assert_eq!(st.hw_decode_fails, 0);

        for _ in 0..(MAX_HW_DECODE_FAILS - 1) {
            assert!(!st.note_decode_err());
        }
        assert!(st.note_decode_err());
        assert!(st.prefer_software);
        // Already on software: subsequent errors do not re-trigger the transition.
        assert!(!st.note_decode_err());
    }

    #[test]
    fn reconnect_refusal_preserves_restore_incomplete_privacy_error_and_detached_fast_exit() {
        let display = crate::proto::CLOSE_DISPLAY_UNAVAILABLE;
        let incomplete = ConnectionError::ApplicationClosed(iroh::endpoint::ApplicationClose {
            error_code: display.into(),
            reason: crate::privacy::RESTORE_INCOMPLETE.into(),
        });
        assert_eq!(
            reconnect_refusal_action(false, &incomplete, None),
            ReconnectRefusal::NotifyAndClose(crate::privacy::restore_incomplete().to_owned())
        );
        assert_eq!(
            reconnect_refusal_action(false, &app_close(display), Some("driver\nnot ready")),
            ReconnectRefusal::NotifyAndClose(format!("{}: driver not ready", close_text(display)))
        );
        assert_eq!(
            reconnect_refusal_action(true, &app_close(display), None),
            ReconnectRefusal::CloseImmediately(close_text(display).to_owned())
        );
        assert_eq!(
            reconnect_refusal_action(true, &app_close(net::CLOSE_DENIED), None),
            ReconnectRefusal::NotifyAndClose(close_text(net::CLOSE_DENIED).to_owned())
        );
    }
}

