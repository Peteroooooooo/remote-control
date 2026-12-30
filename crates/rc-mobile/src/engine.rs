//! Persistent mobile controller engine: LAN discovery, `rc/meet/1` handshakes,
//! connection codes (`rc1...`), self-hosted relay codes (`rcr1...`), and desktop sessions.

use std::{
    collections::{BTreeMap, HashSet},
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow};
use iroh::{Endpoint, EndpointId, RelayUrl, SecretKey, endpoint::Connection};
use rc_ident::{
    conn_code::{ConnCode, Find},
    relay_code::RelayCode,
};
use rc_net::{discovery, read_msg};
use rc_node::peer_book::{Ask, KEEP_WAIT, KeeperState, MeetRtt, Remember, keep_wanted, keeper_state, relay_switch};
use rc_proto::i18n::{is_english, tr, tr_for};
use rc_proto::proto::{
    EVENT_ASK, EVENT_FORGET, EVENT_NO, EVENT_NONE, EVENT_REMEMBER, FORM_PHONE,
    FORM_TABLET, FORM_UNKNOWN, GamepadState, MEET_ALPN, Msg,
    PLATFORM_ANDROID, REFUSE_FORGOTTEN, REFUSE_UNKNOWN, THROTTLE_AWAY, VdisplayHello, VdisplaySpec, form_word,
    normalize_form, MonitorDesc, VDISP_KIND_AUTO,
};
use rc_relay::api::{Guest, Kind as GuestKind};
use serde::Serialize;
use tokio::{
    runtime::Runtime,
    sync::{Notify, watch},
};

use crate::{
    display_spec::DisplaySpec,
    easytier_plugin::{RoomPorts, SharedRoomPorts},
    net_util::{self, PathKind},
    store::Store,
};
use rc_viewer::{
    audio::AudioRuntime,
    session::{ActiveSession, Callback, LobbyEndpoint, NetHook, PeerCandidates, VdisplayHook},
};

mod lobby;
mod session_audio;

use crate::tunables::*;
use lobby::*;
use session_audio::AudioEngineState;

fn pairing_feedback(meet: Result<()>, has_direct: bool) -> Result<&'static str> {
    let mapped = meet.map_err(|e| {
        if e.is::<rc_relay::client::RelayUnreachable>() {
            rc_node::peer_book::PairingMeetError::RelayUnreachable
        } else if e.downcast_ref::<rc_relay::api::Refusal>()
            == Some(&rc_relay::api::Refusal::UnknownInvite)
        {
            rc_node::peer_book::PairingMeetError::UnknownInvite
        } else {
            rc_node::peer_book::PairingMeetError::Other(e)
        }
    });
    rc_node::peer_book::pairing_feedback(mapped, has_direct)
}

/// `Msg::TextInput` carries a u16 byte length. Keep every chunk on a UTF-8
/// boundary so the wire encoder cannot silently truncate a committed string.
fn text_input_chunks(text: &str) -> impl Iterator<Item = &str> {
    let mut start = 0;
    std::iter::from_fn(move || {
        if start == text.len() {
            return None;
        }
        let mut end = (start + u16::MAX as usize).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let chunk = &text[start..end];
        start = end;
        Some(chunk)
    })
}

/// Decides whether a lobby connection stuck on a public relay without a direct
/// path should be closed and redialed over a self-hosted relay.
fn should_upgrade_public_relay(
    kind: PathKind,
    has_direct: bool,
    elapsed: Duration,
    peer_has_self_hosted: bool,
    own_has_self_hosted: bool,
    cooldown_ok: bool,
) -> bool {
    kind == PathKind::Public
        && !has_direct
        && cooldown_ok
        && rc_node::policy::RelayUpgradePolicy::mobile()
            .should_upgrade_public_relay(peer_has_self_hosted, own_has_self_hosted, elapsed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PeerStatus {
    Checking,
    Online { rtt_ms: i32, path: PathKind },
    Unreachable,
    Offline,
    Refused(u8),
}

struct PeerState {
    name: String,
    platform: u8,
    form: u8,
    lan: Option<(SocketAddr, Instant)>,
    /// Last seen in the active EasyTier room.
    et_seen: Option<Instant>,
    /// Found by a LAN scan or EasyTier room while unlisted and without a code:
    /// never dial it via relays (Windows `Met::Lan` / `Met::Room`).
    met_lan: bool,
    saved_addrs: Vec<SocketAddr>,
    code_addrs: Vec<SocketAddr>,
    token: Option<[u8; 8]>,
    invite_relays: Vec<RelayUrl>,
    home_relays: Vec<RelayUrl>,
    reached_at: Option<SocketAddr>,
    remembered: bool,
    tell_remember: bool,
    ask: Ask,
    say_no: bool,
    status: PeerStatus,
    rtt_filter: MeetRtt,
    conn: Option<Connection>,
    /// When `conn` (current `stable_id`) first came up, for `UNREACHABLE_AFTER`.
    conn_since: Option<Instant>,
    /// Last time we closed a public-only lobby connection to upgrade to a self-hosted relay.
    last_relay_upgrade: Option<Instant>,
    /// Last time LAN discovery woke `peer_loop` to upgrade a relay-only lobby connection.
    last_lan_upgrade: Option<Instant>,
    /// Invalidates asynchronous dial and hello results when the code or network changes.
    redial_gen: u64,
    /// Unlike a dial, a pending paste survives network and relay refreshes.
    pairing_gen: u64,
    wake: Arc<Notify>,
    running: bool,
    /// Failed dials in a row; sets the redial wait (`rc_node::peer_book::redial_wait`).
    fails: u32,
    /// The open meet connection (its `stable_id`) and when `keep_loop` first saw it.
    main_since: Option<(usize, Instant)>,
    /// A second meet connection over its self-hosted relay (`keep_loop`).
    keeper: Option<Keeper>,
    /// No new keeper before this: one is on its way, or the last one failed.
    keep_after: Option<Instant>,
    keep_wait: Duration,
}

/// A meet connection that only holds a path through a computer's self-hosted
/// relay (it says no hello), so this phone stays at that relay. Closed when
/// dropped: taken, replaced, or its peer removed.
struct Keeper {
    conn: Connection,
    /// The relay's addresses it was opened for.
    relay: Vec<RelayUrl>,
    since: Instant,
    /// Its path through the relay came up.
    held: bool,
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.conn.close(0u32.into(), b"bye");
    }
}

impl PeerState {
    fn new() -> Self {
        Self {
            name: String::new(),
            platform: rc_proto::proto::PLATFORM_PC,
            form: FORM_UNKNOWN,
            lan: None,
            et_seen: None,
            met_lan: false,
            saved_addrs: Vec::new(),
            code_addrs: Vec::new(),
            token: None,
            invite_relays: Vec::new(),
            home_relays: Vec::new(),
            reached_at: None,
            remembered: false,
            tell_remember: false,
            ask: Ask::None,
            say_no: false,
            status: PeerStatus::Checking,
            rtt_filter: MeetRtt::default(),
            conn: None,
            conn_since: None,
            last_relay_upgrade: None,
            last_lan_upgrade: None,
            redial_gen: 0,
            pairing_gen: 0,
            wake: Arc::new(Notify::new()),
            running: false,
            fails: 0,
            main_since: None,
            keeper: None,
            keep_after: None,
            keep_wait: KEEP_WAIT,
        }
    }

    fn from_saved(d: &crate::store::SavedDevice) -> Self {
        Self {
            name: d.name.clone(),
            form: d.form,
            platform: d.platform,
            saved_addrs: d.addrs.iter().filter_map(|s| s.parse().ok()).collect(),
            home_relays: d.home_relays.iter().filter_map(|s| s.parse().ok()).collect(),
            remembered: d.remembered,
            tell_remember: d.tell_remember,
            ..Self::new()
        }
    }

    fn redial(&mut self) -> Arc<Notify> {
        self.redial_gen = self.redial_gen.wrapping_add(1);
        self.fails = 0;
        self.keep_after = None;
        self.keep_wait = KEEP_WAIT;
        self.wake.clone()
    }

    fn dial_key(&self) -> (Arc<Notify>, u64) {
        (self.wake.clone(), self.redial_gen)
    }

    fn matches_dial(&self, key: &(Arc<Notify>, u64)) -> bool {
        self.redial_gen == key.1 && Arc::ptr_eq(&self.wake, &key.0)
    }

    fn pairing_key(&self) -> (Arc<Notify>, u64) {
        (self.wake.clone(), self.pairing_gen)
    }

    fn paste_superseded(current: Option<&Self>, previous: Option<(Arc<Notify>, u64)>) -> bool {
        match previous {
            Some((wake, generation)) => current.is_none_or(|p| {
                !Arc::ptr_eq(&p.wake, &wake) || p.pairing_gen != generation
            }),
            // A new LAN discovery alone doesn't supersede an in-flight paste.
            None => current.is_some_and(|p| p.pairing_gen != 0),
        }
    }

    fn record_direct(&mut self, addr: SocketAddr) {
        if addr.ip().to_canonical().is_loopback() { return; }
        self.reached_at = Some(addr);
        // A confirmed port supersedes the one supplied by the code for this IP.
        self.code_addrs.retain(|a| a.ip() != addr.ip());
        rc_net::net::remember_direct_addr(&mut self.saved_addrs, addr);
    }

    fn replace_code(&mut self, token: [u8; 8], addrs: Vec<SocketAddr>, invite: Vec<RelayUrl>, home: &[RelayUrl]) -> Arc<Notify> {
        let addrs: Vec<_> = addrs.into_iter().filter(|a| !a.ip().to_canonical().is_loopback()).collect();
        self.pairing_gen = self.pairing_gen.wrapping_add(1);
        if let Some(&first) = addrs.first() {
            // Store::upsert_device keeps the first address from a connection code.
            rc_net::net::remember_direct_addr(&mut self.saved_addrs, first);
            self.reached_at = None;
        }
        self.code_addrs = addrs;
        self.token = Some(token);
        self.met_lan = false;
        self.invite_relays = invite;
        if !home.is_empty() {
            self.home_relays = home.to_vec();
        }
        self.status = PeerStatus::Checking;
        self.ask = Ask::None;
        self.say_no = false;
        self.keeper = None;
        if let Some(old) = self.conn.take() {
            old.close(0u32.into(), b"redial with code");
        }
        self.redial()
    }

    fn lan_addr_with_ttl(&self, ttl: Option<Duration>) -> Option<SocketAddr> {
        self.lan
            .filter(|(_, t)| ttl.is_none_or(|limit| t.elapsed() < limit))
            .map(|(a, _)| a)
    }

    fn lan_addr(&self) -> Option<SocketAddr> {
        self.lan_addr_with_ttl(Some(LAN_FORGET))
    }

    fn candidate_addrs_with_ttl(&self, ttl: Option<Duration>) -> Vec<SocketAddr> {
        let mut out = Vec::new();
        let mut push = |a: SocketAddr| {
            if !out.contains(&a) {
                out.push(a);
            }
        };
        if let Some(a) = self.reached_at {
            push(a);
        }
        for &a in &self.code_addrs {
            push(a);
        }
        for &a in &self.saved_addrs {
            push(a);
        }
        // A remembered home-LAN address is useless on mobile data.
        let mut out = net_util::usable_here(out);
        // Just seen on this LAN: always worth a try.
        if let Some(a) = self.lan_addr_with_ttl(ttl) {
            out.retain(|&b| b != a);
            out.insert(0, a);
        }
        out
    }

    fn candidate_addrs(&self) -> Vec<SocketAddr> {
        self.candidate_addrs_with_ttl(Some(LAN_FORGET))
    }

    fn candidate_relays(&self) -> Vec<RelayUrl> {
        let mut out = Vec::new();
        let mut push = |u: &RelayUrl| {
            if !out.contains(u) {
                out.push(u.clone());
            }
        };
        for u in &self.invite_relays {
            push(u);
        }
        for u in &self.home_relays {
            push(u);
        }
        out
    }

    /// Whether this peer is an unlisted LAN-only temporary computer: stay on LAN,
    /// never dial it via relays (matching Windows `node::dial_plan`).
    fn is_lan_only_temp(&self) -> bool {
        self.met_lan && !self.remembered && self.token.is_none() && self.invite_relays.is_empty()
    }

    /// The relays for a lobby dial, aligned with Windows `node::dial_plan`:
    /// peer's home/invite relays + this phone's own self-hosted relays (`own`),
    /// with every public relay on `net_util::public_round`.
    fn dial_relays(&self, own: &[RelayUrl], st: &Store) -> Vec<RelayUrl> {
        if self.is_lan_only_temp() {
            return Vec::new();
        }
        let home = st.peer_relays(&self.candidate_relays());
        let mut out = Vec::new();
        let mut push = |u: &RelayUrl| {
            if !out.iter().any(|x| net_util::same_relay(x, u)) {
                out.push(u.clone());
            }
        };
        for u in home.iter().chain(own) {
            push(u);
        }
        if st.data.public_relays && net_util::public_round(&home, self.fails) {
            for u in net_util::public_relays() {
                push(&u);
            }
        }
        out
    }
}

#[derive(Serialize)]
struct DeviceItemJson {
    id: String,
    short_id: String,
    unlock_settings: bool,
    name: String,
    form: String,
    status: String,
    rtt_ms: i32,
    path: String,
    on_lan: bool,
    remembered: bool,
    has_self_hosted_relay: bool,
    ask: String,
    error: String,
}

#[derive(Serialize)]
struct OwnRelayJson {
    /// The relay's first URL (what `set_primary_relay` takes).
    url: String,
    host: String,
    primary: bool,
    enabled: bool,
    pending_remove: bool,
    state: &'static str,
    rtt_ms: Option<u32>,
    via: Option<String>,
}

#[derive(Serialize)]
struct DevicesPayloadJson {
    device_id: String,
    public_relays: bool,
    relay_probe_running: bool,
    own_relay_count: usize,
    own_relays: Vec<OwnRelayJson>,
    devices: Vec<DeviceItemJson>,
}

#[derive(Serialize)]
pub struct PasteResult {
    pub ok: bool,
    pub kind: String,
    pub message: String,
    pub device_id: Option<String>,
}

fn paste_input_error_for(empty: bool, en: bool) -> PasteResult {
    let (kind, message) = if empty {
        ("none", tr_for(en, "请先粘贴连接码或自建中转码", "Please paste a connection code or relay code first."))
    } else {
        ("unknown", tr_for(
            en, "未识别到有效的连接码（rc1...）或自建中转码（rcr1...）",
            "No valid connection code (rc1...) or self-hosted relay code (rcr1...) found.",
        ))
    };
    PasteResult { ok: false, kind: kind.into(), message: message.into(), device_id: None }
}

fn relay_timeout_for(en: bool) -> &'static str {
    tr_for(en, "连接自建中转服务器超时", "Timed out connecting to the self-hosted relay.")
}

fn remembered_text_for(name: &str, en: bool) -> String {
    if en { format!("You and “{name}” now remember each other.") } else { format!("已和「{name}」互相记住") }
}

fn forgotten_text_for(name: &str, en: bool) -> String {
    if en { format!("“{name}” removed this device.") } else { format!("「{name}」把这台手机删除了") }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingAutoVdisplay {
    session_token: u64,
    device_id: String,
    known_virtual_ids: HashSet<String>,
    mark_has_auto: bool,
    auto_mode: bool,
    custom_w: u16,
    custom_h: u16,
    custom_hz: u16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Desktop {
    generation: u64,
    target: EndpointId,
    active: bool,
    relay_only: bool,
    direct: bool,
}

fn scan_interval(desktop: Option<Desktop>) -> Option<Duration> {
    match desktop.filter(|s| s.active) {
        None => Some(LAN_SCAN_INTERVAL),
        Some(s) if s.relay_only || s.direct => None,
        Some(_) => Some(LAN_SCAN_ACTIVE_INTERVAL),
    }
}

/// Effective LAN discovery TTL for the current desktop session state.
/// `None` means periodic LAN scans are paused, so existing LAN evidence is
/// retained until network change, explicit refresh, or scan resumption.
fn lan_ttl(desktop: Option<Desktop>) -> Option<Duration> {
    match desktop.filter(|s| s.active) {
        None => Some(LAN_FORGET),
        Some(s) if s.relay_only || s.direct => None,
        Some(_) => Some(LAN_FORGET_ACTIVE),
    }
}

fn other_desktop(desktop: Option<Desktop>, id: EndpointId) -> bool {
    desktop.is_some_and(|s| s.active && s.target != id)
}

// Observe the desktop connection itself, not its independent lobby/meet connection.
// Keep platform callbacks intact, including optional audio, input and clipboard events.
struct DesktopCallback {
    ui: Arc<dyn Callback>,
    activity: watch::Sender<Option<Desktop>>,
    generation: u64,
}

impl DesktopCallback {
    fn current(&self) -> bool { self.activity.borrow().is_some_and(|s| s.generation == self.generation) }

    fn update(&self, edit: impl FnOnce(&mut Desktop)) {
        self.activity.send_if_modified(|slot| {
            let Some(s) = slot.as_mut().filter(|s| s.generation == self.generation) else { return false };
            let before = *s;
            edit(s);
            *s != before
        });
    }
}

macro_rules! forward_ui {
    ($($name:ident($($arg:ident: $ty:ty),*);)*) => {
        $(fn $name(&self, $($arg: $ty),*) { self.ui.$name($($arg),*) })*
    };
}

macro_rules! forward_current_ui {
    ($($name:ident($($arg:ident: $ty:ty),*);)*) => {
        $(fn $name(&self, $($arg: $ty),*) { if self.current() { self.ui.$name($($arg),*) } })*
    };
}

impl Callback for DesktopCallback {
    fn on_session_state(&self, token: u64, state: &str, message: &str) {
        if !self.current() { return; }
        self.update(|s| {
            s.active = matches!(state, "connected" | "paused");
            if !s.active { s.direct = false; }
        });
        self.ui.on_session_state(token, state, message);
    }

    fn on_stats(&self, token: u64, fps: i32, kbps: i32, rtt: i32, path: &str) {
        if !self.current() { return; }
        self.update(|s| s.direct = path == "direct");
        self.ui.on_stats(token, fps, kbps, rtt, path);
    }

    fn on_route_changed(&self, token: u64, relay_only: bool) {
        if !self.current() { return; }
        self.update(|s| { s.relay_only = relay_only; s.direct = false; });
        self.ui.on_route_changed(token, relay_only);
    }

    forward_ui! {
        on_devices_updated(devices_json: &str);
        on_file_pending(json: &str);
        on_file_transfers_updated(json: &str);
        on_app_icon(session_token: u64, app_key: &str, png: &[u8]);
        on_window_thumb(session_token: u64, hwnd: u64, png: &[u8]);
        on_cursor_shape(session_token: u64, id: i32, width: i32, height: i32, disp_w: i32, disp_h: i32, hot_x: i32, hot_y: i32, rgba: &[u8]);
        on_cursor_pos(session_token: u64, visible: bool, x: i32, y: i32);
        on_audio_pcm(session_token: u64, sample_rate: i32, channels: i32, pcm16: &[u8]);
        on_clipboard(session_token: u64, format: u8, data: &[u8]);
        on_video_frame(session_token: u64, codec: i32, key: bool, width: i32, height: i32, host_us: i64, epoch: u32, frame: u32, data: &[u8]);
        on_cursor_use(session_token: u64, id: i32);
        on_cursor_hidden(session_token: u64);
        on_cursor_meta(session_token: u64, kind: i32);
        on_ime_target(token: u64, seq: u32, field: u32);
        on_relative_mouse(session_token: u64, active: bool);
        on_touch_capability(token: u64, supported: bool);
        on_gamepad_rumble(session_token: u64, slot: i32, large_motor: i32, small_motor: i32);
        on_gamepad_driver_status(session_token: u64, status: i32, error: &str);
    }
    forward_current_ui! {
        on_stream_info(session_token: u64, width: i32, height: i32, encoder: &str, fps: i32, max_kbps: i32, software_encoder: bool);
        on_monitors(session_token: u64, monitors_json: &str, current_index: i32);
        on_windows(session_token: u64, windows_json: &str);
        on_hint(session_token: u64, code: i32, message: &str);
        on_notice(session_token: u64, message: &str);
        on_host_mac(token: u64, mac: bool);
        on_host_linux(token: u64, linux: bool);
        on_vdriver_status(session_token: u64, status: i32, error: &str);
        on_vdisplay_error(session_token: u64, message: &str);
        on_vdisplay_pref(session_token: u64, pref_json: &str);
        on_audio_state(session_token: u64, audio_json: &str);
        on_privacy_screen_state(token: u64, on: bool, error: &str, allowed: bool, physical: bool);
        on_lock_state(token: u64, locked: bool, can_unlock: bool);
        on_unlock_result(token: u64, ok: bool, reason: u8);
    }
}

#[derive(Default)]
struct DevicesDispatch {
    sending: bool,
    pending: bool,
    last: Option<Arc<String>>,
}

struct ClipboardSessionState {
    session_token: u64,
    sync_enabled: bool,
    limits: crate::clipboard_policy::ClipboardLimits,
    history: crate::clipboard_policy::ClipboardHistory,
}

impl Default for ClipboardSessionState {
    fn default() -> Self {
        Self {
            session_token: 0,
            sync_enabled: true,
            limits: crate::clipboard_policy::ClipboardLimits::ANDROID_HARMONY,
            history: crate::clipboard_policy::ClipboardHistory::default(),
        }
    }
}

struct Inner {
    app_state: Mutex<crate::state::app_state::AppState>,
    et_room: watch::Sender<Option<rc_net::easytier_room::RoomSpec>>,
    et_ports: SharedRoomPorts,
    secret: SecretKey,
    me: EndpointId,
    device_name: Mutex<String>,
    self_form: AtomicU8,
    store: Mutex<Store>,
    relay_active: Mutex<BTreeMap<String, RelayUrl>>,
    fallback: AtomicBool,
    endpoint: Mutex<Option<Endpoint>>,
    rebuild_lock: tokio::sync::Mutex<()>,
    network_gen: AtomicU64,
    peers: Mutex<BTreeMap<EndpointId, PeerState>>,
    broadcasts: Mutex<Vec<Ipv4Addr>>,
    last_lan_ifaces: Mutex<Option<Vec<(Ipv4Addr, u8)>>>,
    session: Mutex<Option<ActiveSession>>,
    session_gen: AtomicU64,
    hevc_supported: AtomicBool,
    display_save_revision: AtomicU64,
    confirmed_display_writes: Mutex<BTreeMap<String, (u64, String)>>,
    known_virtual_ids: Mutex<HashSet<String>>,
    /// The host takes `Msg::SetVirtualMain`; one that does not would end the session.
    can_physical_off: AtomicBool,
    pending_vdisplay: Mutex<Option<PendingAutoVdisplay>>,
    session_monitor_dpi: Mutex<BTreeMap<String, u16>>,
    audio: Mutex<AudioEngineState>,
    audio_runtime: Arc<AudioRuntime>,
    clipboard: Arc<Mutex<ClipboardSessionState>>,
    cb: Arc<dyn Callback>,
    desktop: watch::Sender<Option<Desktop>>,
    devices_dispatch: Mutex<DevicesDispatch>,
    fallback_wake: Notify,
    relay_changes: watch::Sender<()>,
    /// The lobby endpoint was built without IPv6 (`net_util::ipv6_detour`).
    detoured: AtomicBool,
    /// `net_util::ohos_dns_gen()` snapshot active when the lobby endpoint was bound.
    dns_gen: AtomicU64,
    /// The app is in the background (Android blocks its network unless a
    /// session's foreground service runs): no LAN scans, redials or keepers.
    /// `background_gen` tells which time (a timer from an earlier one does
    /// nothing).
    bg_tx: watch::Sender<bool>,
    background_gen: AtomicU64,
    guests_wake: Arc<Notify>,
    file_manager: Arc<files::FileManager>,
}

impl Inner {
    fn is_background(&self) -> bool {
        *self.bg_tx.borrow()
    }

    fn lan_ttl(&self) -> Option<Duration> {
        lan_ttl(*self.desktop.borrow())
    }

    // Serialize invalidation with scan commits and endpoint swaps under the peers lock.
    fn invalidate_network(&self) {
        net_util::invalidate_ipv6_detour_cache();
        let mut peers = self.peers.lock().unwrap();
        self.network_gen.fetch_add(1, Ordering::SeqCst);
        for p in peers.values_mut() {
            p.lan = None;
        }
    }

    fn current_network(&self, generation: u64) -> bool {
        !self.is_background() && self.network_gen.load(Ordering::SeqCst) == generation
    }
}

fn display_setting_matches(id: &str, token: u64, target: EndpointId, active_token: u64) -> bool {
    token != 0 && token == active_token && id.trim().parse::<EndpointId>().is_ok_and(|id| id == target)
}

/// Overlay accepted choices while their disk writes are still queued.
fn current_vdisplay_pref(inner: &Inner, store: &Store, device_id: &str) -> crate::store::VdisplayPref {
    let mut pref = store.vdisplay_pref(device_id);
    if let Some((_, id)) = inner.confirmed_display_writes.lock().unwrap().get(device_id) {
        pref.last_display_id.clone_from(id);
    }
    pref
}

/// A normal monitor report may refresh the preference, but must not race a pending commit.
fn save_active_display(inner: &Inner, device_id: &str, generation: u64, disp_id: &str, still_current: impl FnOnce() -> bool) -> Option<crate::store::VdisplayPref> {
    let mut store = inner.store.lock().unwrap();
    let writes = inner.confirmed_display_writes.lock().unwrap();
    if inner.session_gen.load(Ordering::SeqCst) != generation
        || !still_current()
        || writes.contains_key(device_id)
        || store.vdisplay_pref(device_id).last_display_id == disp_id
    {
        return None;
    }
    drop(writes);
    Some(store.save_vdisplay_pref(device_id, |p| p.last_display_id = disp_id.to_owned()))
}

/// Persist an accepted display even if the connection has since closed. Each device's
/// newest confirmation supersedes its older workers, not confirmations for other devices.
fn save_confirmed_display(inner: &Inner, device_id: &str, revision: u64) -> Option<crate::store::VdisplayPref> {
    let mut store = inner.store.lock().unwrap();
    let id = {
        let writes = inner.confirmed_display_writes.lock().unwrap();
        let (latest, id) = writes.get(device_id)?;
        if *latest != revision { return None; }
        id.clone()
    };
    // Keep the pending entry visible during disk I/O without holding its mutex across fsync.
    let pref = store.save_vdisplay_pref(device_id, |p| p.last_display_id = id);
    let mut writes = inner.confirmed_display_writes.lock().unwrap();
    if writes.get(device_id).is_some_and(|(latest, _)| *latest == revision) {
        writes.remove(device_id);
        Some(pref)
    } else {
        None
    }
}

fn room_port(desktop: Option<Desktop>, ports: &RoomPorts, target: EndpointId) -> Option<u16> {
    if desktop.is_some_and(|d| d.relay_only) {
        return None;
    }
    ports.get(&target).map(|f| f.port)
}

#[cfg(any(test, target_os = "android", target_env = "ohos", target_os = "ios"))]
fn desired_room(inner: &Inner) -> Option<(rc_net::easytier_room::RoomSpec, bool)> {
    let desktop = *inner.desktop.borrow();
    if desktop.is_some_and(|d| d.relay_only) {
        return None;
    }
    if inner.is_background() && desktop.is_none() {
        return None;
    }
    let room = inner.et_room.borrow().clone()?;
    let ipv6 = inner.store.lock().unwrap().data.mobile_prefs.as_ref().is_none_or(|p| p.easytier_ipv6);
    Some((room, ipv6))
}

#[cfg(any(test, target_os = "android", target_env = "ohos", target_os = "ios"))]
fn sync_room_peers(inner: &Arc<Inner>, seen: &BTreeMap<EndpointId, Option<crate::easytier_plugin::Forward>>, spawn_loops: bool) {
    let now = Instant::now();
    let ports = seen.iter().filter_map(|(&id, f)| f.map(|v| (id, v))).collect();
    let prev_ports = std::mem::replace(&mut *inner.et_ports.lock().unwrap(), ports);
    let mut new_ids = Vec::new();
    let mut try_direct = Vec::new();
    let mut changed = false;
    {
        let st = inner.store.lock().unwrap();
        let mut peers = inner.peers.lock().unwrap();
        let desktop = *inner.desktop.borrow();
        for (&id, &forward) in seen {
            let forgotten = st.is_forgotten(&id);
            let p = peers.entry(id).or_insert_with(|| {
                if !forgotten {
                    changed = true;
                }
                PeerState { met_lan: !forgotten, ..PeerState::new() }
            });
            let was_seen = p.et_seen.is_some();
            let previous = prev_ports.get(&id).copied();
            let port_changed = previous.map(|f| f.port) != forward.map(|f| f.port);
            // Reclassify the selected socket without redialing an unchanged forward.
            if !port_changed && previous != forward
                && let PeerStatus::Online { path, rtt_ms } = &mut p.status
                && let Some(conn) = &p.conn
            {
                let (kind, rtt) = p.rtt_filter.sample(net_util::room_path_sample(&inner.et_ports, conn));
                changed |= *path != kind;
                *path = kind;
                *rtt_ms = rtt.round() as i32;
            }
            p.et_seen = Some(now);
            let probe = !other_desktop(desktop, id);
            if let Some(f) = forward
                && let Some(conn) = p.conn.as_ref().filter(|c| c.close_reason().is_none())
                && probe && (!was_seen || port_changed || !net_util::has_direct_path(conn))
            {
                try_direct.push((id, SocketAddr::from((Ipv4Addr::LOCALHOST, f.port))));
            }
            if !was_seen || port_changed || (forward.is_some() && (forgotten || probe && matches!(p.status, PeerStatus::Offline))) {
                if (!was_seen || port_changed) && !forgotten {
                    changed = true;
                }
                p.fails = 0;
                p.wake.notify_one();
            }
            if !p.running && spawn_loops {
                p.running = true;
                new_ids.push((id, p.wake.clone()));
            }
        }
        for (id, p) in peers.iter_mut() {
            if !seen.contains_key(id)
                && p.et_seen.is_some_and(|t| seen.is_empty() || t.elapsed() >= ET_FORGET)
            {
                p.et_seen = None;
                changed = true;
            }
        }
        peers.retain(|_, p| {
            let gone = p.is_lan_only_temp()
                && p.lan.is_none()
                && p.et_seen.is_none()
                && matches!(p.ask, Ask::None)
                && p.conn.as_ref().is_none_or(|c| c.close_reason().is_some());
            if gone {
                p.wake.notify_one();
                changed = true;
            }
            !gone
        });
        if !try_direct.is_empty()
            && let Some(ep) = inner.endpoint.lock().unwrap().as_ref()
        {
            for (id, addr) in try_direct {
                ep.try_direct_addr(id, addr);
            }
        }
    }
    for (id, wake) in new_ids {
        tokio::spawn(peer_loop(inner.clone(), id, wake));
    }
    if changed {
        emit_devices(inner);
    }
}

#[cfg(any(test, target_os = "android", target_env = "ohos", target_os = "ios"))]
fn room_start_config(room: &rc_net::easytier_room::RoomSpec, me: EndpointId, ipv6: bool) -> serde_json::Value {
    serde_json::json!({"room_name":room.name, "room_secret":room.secret, "peers":room.peer_urls(), "relay_peer":room.relay_peer_url(),
        "hostname":format!("rc-{me}"), "host_udp_port":null, "secure_mode":room.secure_mode, "enable_ipv6":ipv6})
}

#[cfg(any(test, target_os = "android", target_env = "ohos", target_os = "ios"))]
fn room_runtime_status(peers: &crate::easytier_plugin::RoomPeers) -> rc_net::RoomRuntimeStatus {
    use rc_net::select::EasyTierTransport::*;
    let mut status = rc_net::RoomRuntimeStatus::from_counts(peers.len(), 0, 0);
    for path in peers.values().flatten() {
        match path {
            Udp | Tcp => status.direct += 1,
            SelfHostedRelay => status.relayed += 1,
        }
    }
    status
}

// One owner serializes start/stop, never on the UI or the normal RC dialing path.
#[cfg(any(target_os = "android", target_env = "ohos", target_os = "ios"))]
async fn room_worker(inner: Arc<Inner>, path: PathBuf) {
    use crate::easytier_plugin::Api;
    let mut desktops = inner.desktop.subscribe();
    let mut rooms = inner.et_room.subscribe();
    let mut bg_rx = inner.bg_tx.subscribe();
    let mut previous = None;
    let mut last_status = None;
    let mut loaded: Option<&'static Api> = None;
    let mut poll = tokio::time::interval(ET_POLL_EVERY);
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        rooms.borrow_and_update();
        desktops.borrow_and_update();
        bg_rx.borrow_and_update();
        let desired = desired_room(&inner);
        if desired != previous {
            last_status = None;
            sync_room_peers(&inner, &BTreeMap::new(), true);
            if let Some(api) = loaded.take() {
                if !matches!(tokio::task::spawn_blocking(move || api.stop()).await, Ok(Ok(()))) {
                    inner.cb.on_notice(0, "EasyTier: stop failed; restart the app.");
                    return;
                }
            }
            // Stop may block: reconcile again rather than starting a superseded room.
            if desired_room(&inner) != desired { previous = None; continue; }
            previous = desired.clone();
            if let Some((room, ipv6)) = desired {
                let path = path.clone();
                let me = inner.me;
                let started = tokio::task::spawn_blocking(move || {
                    let cfg = room_start_config(&room, me, ipv6);
                    let api = Api::load(&path)?;
                    Ok::<_, anyhow::Error>((api, api.start(&cfg.to_string())))
                }).await;
                match started {
                    Ok(Ok((api, Ok(())))) => {
                        loaded = Some(api);
                        poll.reset();
                    }
                    Ok(Ok((api, Err(e)))) => {
                        inner.cb.on_notice(0, &format!("EasyTier: room unavailable ({e:#}); using normal routes."));
                        if !matches!(tokio::task::spawn_blocking(move || api.stop()).await, Ok(Ok(()))) {
                            inner.cb.on_notice(0, "EasyTier: stop failed; restart the app.");
                            return;
                        }
                    }
                    Ok(Err(e)) => inner.cb.on_notice(0, &format!("EasyTier: plugin unavailable ({e:#}); using normal routes.")),
                    Err(e) => { inner.cb.on_notice(0, &format!("EasyTier: worker failed ({e}); restart the app.")); return; }
                }
            }
        }
        if let Some(api) = loaded {
            tokio::select! {
                _ = desktops.changed() => {}
                _ = rooms.changed() => {}
                _ = bg_rx.changed() => {}
                _ = poll.tick() => {
                    if desired_room(&inner) != previous {
                        continue;
                    }
                    let me = inner.me;
                    let cached = inner.et_ports.lock().unwrap().clone();
                    let polled = tokio::task::spawn_blocking(move || {
                        let peers = api.status_peers(me)?;
                        let status = room_runtime_status(&peers);
                        let forwards = crate::easytier_plugin::room_forwards(peers, &cached, |id| {
                            api.ensure_forward(&format!("rc-{id}")).ok()
                        });
                        Ok::<_, anyhow::Error>((status, forwards))
                    }).await;
                    match polled {
                        Ok(Ok((status, active))) if desired_room(&inner) == previous => {
                            if last_status.replace(status) != Some(status) {
                                tracing::info!(?status, "EasyTier room");
                            }
                            sync_room_peers(&inner, &active, true);
                        }
                        Ok(Ok(_)) => {}
                        Ok(Err(_)) => {
                            sync_room_peers(&inner, &BTreeMap::new(), true);
                            loaded = None;
                            if !matches!(tokio::task::spawn_blocking(move || api.stop()).await, Ok(Ok(()))) {
                                inner.cb.on_notice(0, "EasyTier: stop failed; restart the app.");
                                return;
                            }
                        }
                        Err(_) => {
                            inner.cb.on_notice(0, "EasyTier: worker failed; restart the app.");
                            return;
                        }
                    }
                }
            }
        } else {
            tokio::select! {
                _ = desktops.changed() => {}
                _ = rooms.changed() => {}
                _ = bg_rx.changed() => {}
            }
        }
    }
}

fn take_session(inner: &Inner, generation: Option<u64>) -> Option<ActiveSession> {
    let mut session = inner.session.lock().unwrap();
    if generation.is_some_and(|g| session.as_ref().is_none_or(|s| s.generation != g)) {
        return None;
    }
    let old = session.take();
    if old.is_some() { inner.desktop.send_replace(None); }
    *inner.pending_vdisplay.lock().unwrap() = None;
    inner.known_virtual_ids.lock().unwrap().clear();
    inner.can_physical_off.store(false, Ordering::SeqCst);
    inner.session_monitor_dpi.lock().unwrap().clear();
    inner.audio.lock().unwrap().end_session();
    {
        let mut clip = inner.clipboard.lock().unwrap();
        clip.session_token = 0;
        clip.history.reset();
    }
    old
}


#[path = "files.rs"]
pub mod files;

pub struct Engine {
    rt: Runtime,
    inner: Arc<Inner>,
}

impl Engine {
    pub fn start(files_dir: PathBuf, device_name: String, cb: Arc<dyn Callback>) -> Result<Self> {
        Self::start_with_audio_allowed(files_dir, device_name, cb, true)
    }

    pub fn start_with_audio_allowed(
        files_dir: PathBuf,
        device_name: String,
        cb: Arc<dyn Callback>,
        audio_allowed: bool,
    ) -> Result<Self> {
        let (eng, notices) = Self::start_deferred(files_dir, device_name, cb.clone(), audio_allowed)?;
        for msg in notices {
            cb.on_notice(0, &msg);
        }
        emit_devices(&eng.inner);
        Ok(eng)
    }

    pub fn start_deferred(
        files_dir: PathBuf,
        device_name: String,
        cb: Arc<dyn Callback>,
        audio_allowed: bool,
    ) -> Result<(Self, Vec<String>)> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(if std::thread::available_parallelism().is_ok_and(|n| n.get() >= 8) { 3 } else { 2 })
            .thread_name("rc-android-rt")
            .build()?;

        let mut startup_notices = Vec::new();
        let (secret, store) = Store::load_with_notice(&files_dir, |message| {
            startup_notices.push(message.to_string());
        })?;
        let me = secret.public();
        let clipboard_enabled = store.data.mobile_prefs.as_ref().is_none_or(|p| p.clipboard_sync_enabled);
        let own_relays = store.own_relay_map_urls(&BTreeMap::new());
        rc_net::select::set_primary(store.primary_group().unwrap_or_default());

        let mut initial_peers = BTreeMap::new();
        for d in &store.data.devices {
            if let Ok(id) = d.id.parse::<EndpointId>() {
                let ps = PeerState::from_saved(d);
                rc_relay::tls::learn_all(&store.peer_relays(&ps.home_relays));
                initial_peers.insert(id, ps);
            }
        }

        let detoured = net_util::ipv6_detour().is_some();
        let initial_dns_gen = net_util::ohos_dns_gen();
        let et_ports = SharedRoomPorts::default();
        let ep = rt.block_on(net_util::create_endpoint(
            secret.clone(),
            &own_relays,
            detoured,
            store.data.public_relays,
            et_ports.clone(),
        ))?;

        let inner = Arc::new(Inner {
            et_room: watch::channel(None).0, et_ports,
            secret,
            me,
            device_name: Mutex::new(device_name),
            self_form: AtomicU8::new(FORM_PHONE),
            store: Mutex::new(store),
            relay_active: Mutex::new(BTreeMap::new()),
            fallback: AtomicBool::new(false),
            endpoint: Mutex::new(Some(ep.clone())),
            rebuild_lock: tokio::sync::Mutex::new(()),
            peers: Mutex::new(initial_peers),
            broadcasts: Mutex::new(Vec::new()),
            network_gen: AtomicU64::new(0),
            last_lan_ifaces: Mutex::new(None),
            session: Mutex::new(None),
            session_gen: AtomicU64::new(0),
            app_state: Mutex::default(),
            hevc_supported: AtomicBool::new(true),
            display_save_revision: AtomicU64::new(0),
            confirmed_display_writes: Mutex::new(BTreeMap::new()),
            known_virtual_ids: Mutex::new(HashSet::new()),
            can_physical_off: AtomicBool::new(false),
            pending_vdisplay: Mutex::new(None),
            session_monitor_dpi: Mutex::new(BTreeMap::new()),
            audio: Mutex::new(AudioEngineState::new(audio_allowed)),
            audio_runtime: Arc::new(AudioRuntime::new(audio_allowed, 100)),
            clipboard: Arc::new(Mutex::new(ClipboardSessionState { sync_enabled: clipboard_enabled, ..Default::default() })),
            cb,
            detoured: AtomicBool::new(detoured),
            dns_gen: AtomicU64::new(initial_dns_gen),
            desktop: watch::channel(None).0,
            devices_dispatch: Mutex::default(),
            fallback_wake: Notify::new(),
            relay_changes: watch::channel(()).0,
            bg_tx: watch::channel(false).0,
            background_gen: AtomicU64::new(0),
            guests_wake: Arc::new(Notify::new()),
            file_manager: Arc::new(files::FileManager::new(files_dir.join("RemoteControl"))),
        });

        spawn_endpoint_loops(&rt, inner.clone(), ep);

        // Start peer loops for already-saved computers.
        let ids: Vec<EndpointId> = inner.peers.lock().unwrap().keys().copied().collect();
        for id in ids {
            ensure_peer_loop(&rt, inner.clone(), id);
        }

        // Start background LAN discovery, keeper, guest-sync, and fallback loops.
        let lan_inner = inner.clone();
        rt.spawn(async move {
            lan_discovery_loop(lan_inner).await;
        });
        #[cfg(any(target_os = "android", target_env = "ohos", target_os = "ios"))]
        rt.spawn(room_worker(inner.clone(), files_dir.join("easytier/librc_easytier.so")));
        rt.spawn(keep_loop(inner.clone()));
        rt.spawn(guests_loop(inner.clone()));
        rt.spawn(fallback_loop(inner.clone()));

        Ok((Self { rt, inner }, startup_notices))
    }

    pub(crate) fn prefs_store(&self) -> std::sync::MutexGuard<'_, Store> { self.inner.store.lock().unwrap() }

    pub(crate) fn room_pref_changed(&self) { self.inner.et_room.send_modify(|_| {}); }

    pub fn input_scales(&self) -> (f32, f32) {
        self.prefs_store().data.mobile_prefs.as_ref()
            .map_or((1., 1.), |p| (p.scroll_scale(), p.trackpad_sensitivity()))
    }

    pub fn app_state(&self) -> std::sync::MutexGuard<'_, crate::state::app_state::AppState> {
        self.inner.app_state.lock().unwrap()
    }

    pub fn set_easytier(&self, code: &str) -> Result<()> {
        let room = if code.is_empty() { None } else { Some(crate::easytier_plugin::decode_room(code)?) };
        self.inner.et_room.send_if_modified(|r| if *r == room { false } else { *r = room; true });
        Ok(())
    }

    pub fn emit_notice(&self, message: &str) {
        self.inner.cb.on_notice(0, message);
    }

    /// A recreated ViewModel took over the callback. It starts on the device
    /// list and cannot show a session the old one left running in the
    /// background (the app was swiped away and reopened), so that session ends.
    pub fn callback_replaced(&self) {
        if self.inner.session.lock().unwrap().is_some() {
            tracing::info!("the app was reopened: ending the session its old screen left running");
        }
        self.disconnect();
        {
            let mut app = self.app_state();
            let visibility = app.visibility();
            *app = Default::default();
            app.set_visibility(visibility);
        }
        self.refresh_devices();
        self.inner.file_manager.emit_now(&self.inner);
    }


    /// The app came back to the foreground: redial now instead of waiting out
    /// the backoff. Android blocks a background app's network (no foreground
    /// service), so the relays have been failing and backing off up to 16 s;
    /// they retry at once too, and the DNS resolver forgets its timeouts.
    pub fn on_foreground(&self) {
        if self.inner.is_background() {
            // A network switch while suspended need not have delivered a callback.
            self.inner.invalidate_network();
        }
        self.app_state().set_visibility(crate::state::shell_state::Visibility::Foreground);
        let was_background = self.inner.bg_tx.send_replace(false);
        self.inner.background_gen.fetch_add(1, Ordering::SeqCst);
        self.inner.audio_runtime.set_away(false);
        if was_background && let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::Throttle { fps: 0 });
            s.send(Msg::NeedKey { epoch: 0 });
        }
        self.rt.spawn(refresh_network(self.inner.clone(), true));
    }

    /// The app left the screen (or the screen went off): the host pauses the
    /// picture at once; after `BACKGROUND_LIMIT` the session ends.
    pub fn on_background(&self) {
        let inner = self.inner.clone();
        self.app_state().set_visibility(crate::state::shell_state::Visibility::Background);
        inner.bg_tx.send_replace(true);
        commit_pending_relays(&inner, None);
        inner.audio_runtime.set_away(true);
        let generation = inner.background_gen.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(s) = inner.session.lock().unwrap().as_ref() {
            s.send(Msg::Throttle { fps: THROTTLE_AWAY });
        }
        let mut bg_rx = inner.bg_tx.subscribe();
        let bg_sess_gen = inner.session.lock().unwrap().as_ref().map(|s| s.generation);
        self.rt.spawn(async move {
            tokio::select! {
                _ = tokio::time::sleep(BACKGROUND_LIMIT) => {}
                _ = bg_rx.wait_for(|&bg| !bg) => return,
            }
            if !inner.is_background()
                || inner.background_gen.load(Ordering::SeqCst) != generation
            {
                return;
            }
            if let Some(sess) = bg_sess_gen.and_then(|g| take_session(&inner, Some(g))) {
                let token = sess.token;
                tracing::info!("in the background for {} s: ending the session", BACKGROUND_LIMIT.as_secs());
                sess.close();
                inner
                    .cb
                    .on_session_state(token, "disconnected", tr("手机在后台超过 3 分钟，已断开连接", "Disconnected after the app was in the background for 3 minutes."));
            }
        });
    }

    pub fn diagnose_network(&self, env: crate::doctor::AndroidNetInfo, platform: crate::doctor::MobilePlatform<'_>) -> crate::doctor::DoctorReport {
        let (own, public) = {
            let st = self.inner.store.lock().unwrap();
            (st.own_relay_groups(), st.data.public_relays)
        };
        self.rt.block_on(crate::doctor::diagnose(env, platform, own, public))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn connect_with_watch_windows_token(
        &self,
        id_hex: &str,
        fit_w: u16,
        fit_h: u16,
        fps: u8,
        relay_only: bool,
        relay_tcp: bool,
        screen_w: u16,
        screen_h: u16,
        screen_hz: u16,
        watch_windows: u8,
        session_token: u64,
    ) -> Result<()> {
        self.connect_with_initial_display(
            id_hex, fit_w, fit_h, fps, relay_only, relay_tcp, screen_w, screen_h, screen_hz,
            watch_windows, session_token, None,
        )
    }

    /// Use a per-connection override instead of changing the saved display before it is confirmed.
    #[allow(clippy::too_many_arguments)]
    pub fn connect_with_initial_display(
        &self,
        id_hex: &str,
        fit_w: u16,
        fit_h: u16,
        fps: u8,
        relay_only: bool,
        relay_tcp: bool,
        screen_w: u16,
        screen_h: u16,
        screen_hz: u16,
        watch_windows: u8,
        session_token: u64,
        display_override: Option<String>,
    ) -> Result<()> {
        let target: EndpointId = id_hex
            .trim()
            .parse()
            .map_err(|_| anyhow!(tr("无效的设备 ID", "Invalid device ID.")))?;
        if display_override.as_ref().is_some_and(|id| id.is_empty() || session_token == 0) {
            return Err(anyhow!(tr("指定显示器时必须提供有效的显示器 ID 和非零会话标识", "An explicit display requires a nonempty ID and a nonzero session token")));
        }
        let (generation, old) = {
            let token = std::num::NonZeroU64::new(session_token).ok_or_else(|| anyhow!("zero session token"))?;
            let peer_id = target.to_string();
            let mut app = self.app_state();
            let layer = app.session().filter(|s| s.peer_id == peer_id).map(|s| s.layer).unwrap_or_default();
            if !app.begin(token, peer_id, layer) { return Err(anyhow!("stale session token")); }
            (self.inner.session_gen.fetch_add(1, Ordering::SeqCst) + 1, take_session(&self.inner, None))
        };
        // Replacing a session must not schedule the idle-only IPv6 endpoint rebuild.
        let _guard = self.rt.enter();
        if let Some(old) = old {
            old.close();
        }
        let target_str = target.to_string();
        let (initial_pref, initial_audio) = {
            let st = self.inner.store.lock().unwrap();
            (
                current_vdisplay_pref(&self.inner, &st, &target_str),
                st.audio_pref(&target_str),
            )
        };
        if let Ok(json) = serde_json::to_string(&initial_pref) {
            self.inner.cb.on_vdisplay_pref(session_token, &json);
        }
        // A state callback may synchronously disconnect or start a different peer.
        if self.inner.session_gen.load(Ordering::SeqCst) != generation { return Err(anyhow!("session superseded")); }
        self.start_session_audio(session_token, &target_str, &initial_audio);

        {
            let mut peers = self.inner.peers.lock().unwrap();
            if let Some(p) = peers.get_mut(&target) {
                // A tap is a manual retry: the card should not sit out a long backoff.
                p.fails = 0;
                if matches!(p.status, PeerStatus::Offline | PeerStatus::Unreachable) {
                    p.wake.notify_one();
                }
            }
        }

        let DisplaySpec { width, height, hz } =
            DisplaySpec::following_controller(screen_w.into(), screen_h.into(), screen_hz.into());
        let auto_spec = VdisplaySpec { width, height, hz, dpi_percent: 100 };
        let inner_hello = self.inner.clone();
        let target_hello = target_str.clone();
        let inner_active = self.inner.clone();
        let inner_dpi = self.inner.clone();
        let target_dpi = target_str.clone();
        let target_mon = target_str.clone();
        let target_active = target_str;
        let inner_mon = self.inner.clone();
        let inner_vd_err = self.inner.clone();
        let vdisplay = VdisplayHook {
            save_monitor_dpi: Arc::new(move |id, dpi| {
                {
                    let mut sess_dpi = inner_dpi.session_monitor_dpi.lock().unwrap();
                    if inner_dpi.session_gen.load(Ordering::SeqCst) != generation { return; }
                    if dpi == 0 {
                        sess_dpi.remove(id);
                    } else {
                        sess_dpi.insert(id.to_owned(), dpi);
                    }
                }
                let updated = {
                    let mut st = inner_dpi.store.lock().unwrap();
                    if inner_dpi.session_gen.load(Ordering::SeqCst) != generation { return; }
                    let cur = st.vdisplay_pref(&target_dpi);
                    if cur.remember_monitor_dpi || dpi == 0 {
                        let before = cur.monitor_dpi.get(id).copied();
                        let pref = st.save_vdisplay_pref(&target_dpi, |p| {
                            if dpi == 0 {
                                p.monitor_dpi.remove(id);
                            } else {
                                p.monitor_dpi.insert(id.to_owned(), dpi);
                            }
                        });
                        if pref.monitor_dpi.get(id).copied() != before {
                            Some(pref)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                if let Some(pref) = updated
                    && let Ok(json) = serde_json::to_string(&pref)
                {
                    inner_dpi.cb.on_vdisplay_pref(session_token, &json);
                }
            }),
            build_hello: Arc::new(move || {
                let pref = current_vdisplay_pref(&inner_hello, &inner_hello.store.lock().unwrap(), &target_hello);
                let auto_mode = if !pref.has_auto {
                    0
                } else if pref.auto_mode {
                    1
                } else {
                    2
                };
                VdisplayHello {
                    auto_spec,
                    auto_mode,
                    saved_spec: VdisplaySpec {
                        width: pref.custom_w,
                        height: pref.custom_h,
                        hz: pref.custom_hz,
                        dpi_percent: 100,
                    },
                    last_display_id: pref.last_display_id,
                    read_only: false,
                    auto_privacy: pref.auto_privacy,
                    rejoin: false,
                    prefer_physical: !pref.privacy_overlay,
                }
            }),
            on_active_display_id: Arc::new(move |disp_id| {
                let revision = {
                    let session = inner_active.session.lock().unwrap();
                    if !session.as_ref().is_some_and(|s| s.generation == generation && s.can_commit_display()) {
                        return;
                    }
                    inner_active.display_save_revision.fetch_add(1, Ordering::SeqCst) + 1
                };
                if let Some(pref) = save_active_display(&inner_active, &target_active, generation, disp_id, || {
                    inner_active.display_save_revision.load(Ordering::SeqCst) == revision
                }) && let Ok(json) = serde_json::to_string(&pref)
                {
                    inner_active.cb.on_vdisplay_pref(session_token, &json);
                }
            }),
            on_monitors: Arc::new(move |list| {
                apply_vdisplay_monitors(&inner_mon, session_token, list);
                let pref = inner_mon.store.lock().unwrap().vdisplay_pref(&target_mon);
                if pref.remember_monitor_dpi {
                    pref.monitor_dpi
                } else {
                    BTreeMap::new()
                }
            }),
            on_vdisplay_error: Arc::new(move || {
                let mut pending = inner_vd_err.pending_vdisplay.lock().unwrap();
                if pending.as_ref().is_some_and(|p| p.session_token == session_token) {
                    *pending = None;
                }
            }),
        };

        let audio = self.session_audio_hook(session_token);

        // Weak: the session lives in `inner`.
        let weak = Arc::downgrade(&self.inner);
        let lobby: LobbyEndpoint = Arc::new(move || weak.upgrade().and_then(|i| i.endpoint.lock().unwrap().clone()));
        // Read again on every dial: after a network change the session redials
        // with the addresses and relay addresses that work on the new network.
        let weak = Arc::downgrade(&self.inner);
        let dial_key = Arc::new(Mutex::new(None));
        let key_for_dial = dial_key.clone();
        let candidates: PeerCandidates = Arc::new(move || {
            let Some(i) = weak.upgrade() else {
                return (Vec::new(), Vec::new(), Vec::new(), false);
            };
            let (addrs, extra) = match i.peers.lock().unwrap().get(&target) {
                Some(p) => {
                    *key_for_dial.lock().unwrap() = Some(p.dial_key());
                    let live = p
                        .conn
                        .as_ref()
                        .filter(|c| c.close_reason().is_none())
                        .and_then(net_util::direct_addr);
                    let ttl = i.lan_ttl();
                    let existing = p.candidate_addrs_with_ttl(ttl);
                    let addrs = if live.is_some() {
                        rc_net::net::merge_live_addrs(live, p.lan_addr_with_ttl(ttl), &existing)
                    } else {
                        existing
                    };
                    (addrs, p.candidate_relays())
                }
                None => (Vec::new(), Vec::new()),
            };
            let mut addrs = addrs;
            // A shared lobby connection can still describe the previous room's local path.
            addrs.retain(|a| !a.ip().to_canonical().is_loopback());
            if let Some(port) = room_port(*i.desktop.borrow(), &i.et_ports.lock().unwrap(), target) {
                addrs.push((Ipv4Addr::LOCALHOST, port).into());
            }
            let active = i.relay_active.lock().unwrap().clone();
            let st = i.store.lock().unwrap();
            (addrs, st.own_relay_map_urls(&active), st.peer_relays(&extra), st.data.public_relays)
        });
        let weak_purge = Arc::downgrade(&self.inner);
        let on_poisoned_addrs: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if let Some(i) = weak_purge.upgrade()
                && i.session_gen.load(Ordering::SeqCst) == generation
            {
                let key = dial_key.lock().unwrap().take();
                if let Some(key) = key {
                    purge_cached_addrs(&i, &target, &key);
                }
            }
        });
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let weak = Arc::downgrade(&self.inner);
        let on_finished = move || {
            if let Some(inner) = weak.upgrade()
                && take_session(&inner, Some(generation)).is_some()
            {
                tokio::spawn(async move { recheck_v6(&inner).await; });
            }
        };
        let session_owner = Arc::downgrade(&self.inner);
        let ports = self.inner.et_ports.clone();
        let net = NetHook {
            selected_path: Box::new(move |conn| net_util::room_path_sample(&ports, conn)
                .map_or((PathKind::None, 0.0), |(_, kind, rtt)| (kind, rtt))),
            create_session_endpoint: Arc::new(move |secret, own, extra, relay_only, relay_tcp, public, token| {
                let owner = session_owner.clone();
                Box::pin(async move {
                    let (mut changes, ports) = {
                        let inner = owner.upgrade().ok_or_else(|| anyhow!("engine stopped"))?;
                        (inner.relay_changes.subscribe(), inner.et_ports.clone())
                    };
                    let (ep, routes) = net_util::create_session_endpoint(secret, &own, &extra, relay_only, relay_tcp, public, &token, ports).await?;
                    // A dedicated session endpoint is independent of the lobby rebuild.
                    let prohibited = move |_: &()| owner.upgrade().is_none_or(|inner| {
                        inner.store.lock().unwrap().peer_relays(&routes).len() != routes.len()
                    });
                    if prohibited(&()) {
                        ep.close().await;
                        return Err(anyhow!("relay configuration changed"));
                    }
                    let line = ep.clone();
                    tokio::spawn(async move {
                        tokio::select! {
                            _ = line.closed() => return,
                            _ = changes.wait_for(prohibited) => {}
                        }
                        line.close().await;
                    });
                    Ok(ep)
                })
            }),
            learn_relays: Arc::new(|relays| {
                rc_relay::tls::learn_all(relays);
            }),
        };
        let sess = ActiveSession::start(
            self.inner.secret.clone(),
            target,
            candidates,
            on_poisoned_addrs,
            fit_w,
            fit_h,
            fps,
            relay_only,
            relay_tcp,
            self.inner.hevc_supported.load(Ordering::Relaxed),
            lobby,
            vdisplay,
            audio,
            net,
            Arc::new(DesktopCallback {
                ui: self.inner.cb.clone(), activity: self.inner.desktop.clone(), generation,
            }),
            watch_windows,
            session_token,
            generation,
            display_override,
            on_finished,
            ready_rx,
        );
        {
            let mut slot = self.inner.session.lock().unwrap();
            if self.inner.session_gen.load(Ordering::SeqCst) != generation {
                sess.close();
                return Err(anyhow!(tr("已发起新的连接", "The connection was superseded")));
            }
            let away = self.inner.is_background();
            sess.send(Msg::Throttle { fps: if away { THROTTLE_AWAY } else { 0 } });
            self.inner.desktop.send_replace(Some(Desktop { generation, target, active: false, relay_only, direct: false }));
            {
                let mut clip = self.inner.clipboard.lock().unwrap();
                clip.session_token = session_token;
                clip.history.reset();
                // Older hosts reject unknown tag 21 (`SetClipboardSync`) and default to sync on;
                // only send on initial connect when the user has disabled sync.
                if !clip.sync_enabled {
                    sess.send(Msg::SetClipboardSync { enabled: false });
                }
            }
            *slot = Some(sess);
        }
        let inner = self.inner.clone();
        // If a rebuild was already in progress, get the endpoint only after it finishes.
        self.rt.spawn(async move {
            let _rebuild_guard = inner.rebuild_lock.lock().await;
            let _ = ready_tx.send(());
        });
        Ok(())
    }

    pub fn set_hevc_supported(&self, supported: bool) {
        self.inner.hevc_supported.store(supported, Ordering::Relaxed);
    }

    pub fn fallback_to_h264(&self, session_token: u64) -> bool {
        self.inner.session.lock().unwrap().as_ref()
            .is_some_and(|s| s.token == session_token && s.fallback_to_h264())
    }

    pub fn set_relay_only(&self, relay_only: bool) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            self.inner.desktop.send_if_modified(|slot| {
                let Some(active) = slot.as_mut() else { return false };
                if active.relay_only == relay_only { return false; }
                active.relay_only = relay_only;
                active.direct = false;
                true
            });
            s.set_relay_only(relay_only);
        }
    }

    pub fn set_relay_tcp(&self, relay_tcp: bool) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.set_relay_tcp(relay_tcp);
        }
    }

    pub fn disconnect(&self) { self.disconnect_current(None); }

    pub fn disconnect_current(&self, expected: Option<u64>) -> bool {
        let _guard = self.rt.enter();
        let old = {
            let mut app = self.app_state();
            let token = app.session().map(|s| s.token.get());
            if expected.is_some() && expected != token { return false; }
            if let Some(token) = token { app.dismiss(token); }
            self.inner.session_gen.fetch_add(1, Ordering::SeqCst);
            take_session(&self.inner, None)
        };
        if let Some(sess) = old {
            sess.close();
            // An IPv6 change seen during the session waited for it to end.
            let inner = self.inner.clone();
            self.rt.spawn(async move {
                recheck_v6(&inner).await;
            });
        }
        true
    }

    pub fn set_monitor_dpi(&self, id: String, dpi: u16) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::SetMonitorDpi { monitor_id: id, dpi_percent: dpi });
        }
    }

    pub fn set_remember_monitor_dpi(&self, id_hex: &str, token: u64, enabled: bool) {
        let dpi = enabled.then(|| self.inner.session_monitor_dpi.lock().unwrap().clone());
        self.save_display_setting(id_hex, token, |p| {
            p.remember_monitor_dpi = enabled;
            if let Some(dpi) = dpi {
                p.monitor_dpi.extend(dpi);
            } else {
                p.monitor_dpi.clear();
            }
        });
    }

    /// Commit the explicit target only once the caller has presented the new picture.
    pub fn confirm_initial_display(&self, token: u64) -> bool {
        let (device_id, revision) = {
            let session = self.inner.session.lock().unwrap();
            let Some(s) = session.as_ref().filter(|s| s.token == token && token != 0 && s.generation == self.inner.session_gen.load(Ordering::SeqCst)) else { return false };
            let Some(id) = s.confirm_initial_display() else { return false };
            let device_id = s.target.to_string();
            let revision = self.inner.display_save_revision.fetch_add(1, Ordering::SeqCst) + 1;
            self.inner.confirmed_display_writes.lock().unwrap().insert(device_id.clone(), (revision, id));
            (device_id, revision)
        };
        let inner = self.inner.clone();
        self.rt.spawn_blocking(move || {
            let updated = save_confirmed_display(&inner, &device_id, revision);
            if let Some(pref) = updated && let Ok(json) = serde_json::to_string(&pref) {
                inner.cb.on_vdisplay_pref(token, &json);
            }
        });
        true
    }

    pub fn select_monitor(&self, index: u8) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::SelectMonitor { index });
        }
    }

    pub fn focus_window_for_preview(&self, token: u64, hwnd: u64) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref().filter(|s| s.token == token) {
            s.focus_window_for_preview(hwnd);
        }
    }

    pub fn finish_live_preview_focus(&self, token: u64) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref().filter(|s| s.token == token) {
            s.finish_live_preview_focus();
        }
    }

    pub fn focus_window(&self, hwnd: u64) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::FocusWindow { hwnd });
        }
    }

    pub fn move_window_to_monitor(&self, hwnd: u64, monitor: u8) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::MoveWindowToMonitor { hwnd, monitor });
        }
    }

    pub fn set_watch_windows(&self, mode: u8) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::WatchWindows { mode });
        }
    }

    pub fn send_text(&self, text: &str) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            for chunk in text_input_chunks(text) {
                s.send_input(Msg::TextInput { text: chunk.to_owned() });
            }
        }
    }

    pub fn send_unlock(&self, secret: String, is_pin: bool, auto: bool) {
        if secret.is_empty() {
            return;
        }
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::Unlock { secret, is_pin, auto });
        }
    }

    pub fn request_keyframe(&self) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::NeedKey { epoch: 0 });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_quality(
        &self,
        fit_w: u16,
        fit_h: u16,
        short: u16,
        fps: u8,
        kbps: u32,
        yuv444: bool,
        auto_fps: bool,
    ) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::Quality(rc_proto::proto::Quality {
                fit_w,
                fit_h,
                short,
                fps,
                kbps,
                yuv444,
                auto_fps,
            }));
        }
    }

    pub fn send_mouse_move(&self, x: u16, y: u16) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send_input(Msg::MouseMove { x, y });
        }
    }

    pub fn send_mouse_button(&self, button: u8, down: bool) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send_input(Msg::MouseButton { button, down });
        }
    }

    pub fn ime_tap_up(&self, token: u64, seq: u32) {
        if seq == 0 { return; }
        if let Some(s) = self.inner.session.lock().unwrap().as_ref().filter(|s| s.token == token) {
            s.send_input(Msg::ImeTapUp { seq });
        }
    }

    pub fn ime_probe(&self, token: u64, seq: u32, x: f32, y: f32) {
        if seq == 0 || !x.is_finite() || !y.is_finite() { return; }
        let x = (x.clamp(0.0, 1.0) * 65535.0).round() as u16;
        let y = (y.clamp(0.0, 1.0) * 65535.0).round() as u16;
        if let Some(s) = self.inner.session.lock().unwrap().as_ref().filter(|s| s.token == token) {
            s.send_input(Msg::ImeProbe { seq, x, y });
        }
    }

    // Resolve the token and enqueue under the same lock. A late release must never
    // cancel a new session's fingers or unplug its controllers.
    fn with_input_session(&self, token: u64, f: impl FnOnce(&ActiveSession)) -> bool {
        let session = self.inner.session.lock().unwrap();
        if let Some(s) = session.as_ref().filter(|s| {
            token != 0
                && s.token == token
                && s.generation == self.inner.session_gen.load(Ordering::SeqCst)
        }) {
            f(s);
            true
        } else {
            false
        }
    }

    pub fn in_foreground(&self) -> bool { !self.inner.is_background() }

    pub fn session_generation(&self, token: u64) -> Option<u64> {
        let mut generation = None;
        self.with_input_session(token, |s| generation = Some(s.generation));
        generation
    }

    pub fn send_session_touch_frame(&self, token: u64, frame: rc_proto::proto::TouchFrame) {
        self.with_input_session(token, |s| s.send_input(Msg::TouchFrame(frame)));
    }

    pub fn send_session_gamepad_state(&self, token: u64, state: GamepadState) -> bool {
        self.with_input_session(token, |s| s.send_input(Msg::GamepadState(state)))
    }

    pub fn install_session_gamepad_driver(&self, token: u64) {
        self.with_input_session(token, |s| s.send(Msg::GamepadDriverInstall));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn send_session_pen(
        &self,
        token: u64,
        phase: u8,
        x: u16,
        y: u16,
        pressure: u16,
        tilt_x: i8,
        tilt_y: i8,
        flags: u8,
    ) -> bool {
        self.with_input_session(token, |s| {
            s.send_input(Msg::Pen {
                phase,
                x,
                y,
                pressure,
                tilt_x,
                tilt_y,
                flags,
            });
        })
    }

    pub fn send_session_mouse_move(&self, token: u64, x: u16, y: u16) -> bool {
        self.with_input_session(token, |s| s.send_input(Msg::MouseMove { x, y }))
    }

    pub fn send_session_mouse_button(&self, token: u64, button: u8, down: bool) -> bool {
        self.with_input_session(token, |s| s.send_input(Msg::MouseButton { button, down }))
    }

    pub fn send_session_magnify(&self, token: u64, phase: u8, delta: i16) -> bool {
        self.with_input_session(token, |s| s.send_input(Msg::Magnify { phase, delta }))
    }

    pub fn send_session_wheel(&self, token: u64, delta: i16, horizontal: bool) -> bool {
        self.with_input_session(token, |s| {
            s.send_input(Msg::Wheel { delta, horizontal });
        })
    }

    pub fn send_session_mouse_delta(&self, token: u64, dx: i16, dy: i16) -> bool {
        self.with_input_session(token, |s| s.send_input(Msg::MouseDelta { dx, dy }))
    }

    pub fn send_session_key(&self, token: u64, scan: u16, down: bool) -> bool {
        self.with_input_session(token, |s| s.send_input(Msg::Key { scan, down }))
    }

    pub fn send_session_text(&self, token: u64, text: &str) -> bool {
        self.with_input_session(token, |s| {
            for chunk in text_input_chunks(text) {
                s.send_input(Msg::TextInput {
                    text: chunk.to_owned(),
                });
            }
        })
    }

    pub fn release_session_input(&self, token: u64) -> bool {
        self.with_input_session(token, |s| s.send_input(Msg::ReleaseAll))
    }

    pub fn request_session_keyframe(&self, token: u64) -> bool {
        self.with_input_session(token, |s| s.send(Msg::NeedKey { epoch: 0 }))
    }

    pub fn send_touch_frame(&self, frame: rc_proto::proto::TouchFrame) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send_input(Msg::TouchFrame(frame));
        }
    }

    pub fn send_pen(&self, phase: u8, x: u16, y: u16, pressure: u16, tilt_x: i8, tilt_y: i8, flags: u8) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send_input(Msg::Pen {
                phase,
                x,
                y,
                pressure,
                tilt_x,
                tilt_y,
                flags,
            });
        }
    }

    pub fn send_gamepad_state(&self, state: GamepadState) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send_input(Msg::GamepadState(state));
        }
    }

    pub fn send_mouse_delta(&self, dx: i16, dy: i16) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send_input(Msg::MouseDelta { dx, dy });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_virtual_display(
        &self,
        id_hex: &str,
        follow_controller: bool,
        width: u16,
        height: u16,
        hz: u16,
        mark_has_auto: bool,
        is_auto_kind: bool,
    ) {
        let spec = if follow_controller {
            DisplaySpec::following_controller(width.into(), height.into(), hz.into())
        } else {
            let Some(custom) = DisplaySpec::custom(width.into(), height.into(), hz.into()) else {
                return;
            };
            custom
        };
        let (w, h, hz) = (spec.width, spec.height, spec.hz);
        let sess = self.inner.session.lock().unwrap();
        let Some(s) = sess.as_ref() else {
            return;
        };
        if (mark_has_auto || is_auto_kind)
            && let Ok(target) = id_hex.trim().parse::<EndpointId>()
        {
            let known = self.inner.known_virtual_ids.lock().unwrap().clone();
            *self.inner.pending_vdisplay.lock().unwrap() = Some(PendingAutoVdisplay {
                session_token: s.token,
                device_id: target.to_string(),
                known_virtual_ids: known,
                mark_has_auto,
                auto_mode: follow_controller,
                custom_w: w,
                custom_h: h,
                custom_hz: hz,
            });
        }
        // Only Macs say they can switch their physical displays off.
        let mac = self.inner.can_physical_off.load(Ordering::SeqCst);
        s.send(Msg::VirtualDisplayCreate {
            width: w,
            height: h,
            hz,
            dpi_percent: if mac { rc_proto::proto::mac_default_dpi(w, h) } else { 100 },
            auto: is_auto_kind,
        });
    }

    pub fn close_virtual_display(&self, id: &str) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::VirtualDisplayClose { id: id.to_string() });
        }
    }

    /// The host's virtual displays as its whole desktop, with the physical ones
    /// off (`on`), or next to them. Without a virtual display one like this screen
    /// is created first; the host handles the two in order.
    pub fn set_virtual_main(&self, on: bool, width: u16, height: u16, hz: u16) {
        let sess = self.inner.session.lock().unwrap();
        let Some(s) = sess.as_ref() else {
            return;
        };
        let has_virtual = !self.inner.known_virtual_ids.lock().unwrap().is_empty();
        let can = self.inner.can_physical_off.load(Ordering::SeqCst);
        for msg in virtual_main_requests(on, can, has_virtual, (width, height, hz)) {
            s.send(msg);
        }
    }

    pub fn install_virtual_display_driver(&self) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::VirtualDisplayDriverInstall);
        }
    }

    pub fn install_gamepad_driver(&self) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::GamepadDriverInstall);
        }
    }

    pub fn set_privacy_screen(&self, on: bool) {
        let target = {
            let guard = self.inner.session.lock().unwrap();
            guard.as_ref().map(|s| s.target)
        };
        let Some(target) = target else { return };
        let prefer_physical = !self.inner.store.lock().unwrap().vdisplay_pref(&target.to_string()).privacy_overlay;
        if let Some(s) = self.inner.session.lock().unwrap().as_ref().filter(|s| s.target == target) {
            s.send(Msg::SetPrivacyScreen { on, prefer_physical });
        }
    }

    fn save_display_setting(&self, id: &str, token: u64, update: impl FnOnce(&mut crate::store::VdisplayPref)) {
        let (target, generation) = {
            let guard = self.inner.session.lock().unwrap();
            let Some(s) = guard.as_ref().filter(|s| display_setting_matches(id, token, s.target, s.token)) else {
                return;
            };
            (s.target, s.generation)
        };
        let pref = {
            let mut store = self.inner.store.lock().unwrap();
            if self.inner.session_gen.load(Ordering::SeqCst) != generation { return; }
            store.save_vdisplay_pref(&target.to_string(), update)
        };
        if let Ok(json) = serde_json::to_string(&pref) {
            self.inner.cb.on_vdisplay_pref(token, &json);
        }
    }

    pub fn set_session_auto_privacy(&self, id_hex: &str, token: u64, on: bool) {
        self.save_display_setting(id_hex, token, |p| p.auto_privacy = on);
    }

    /// Explicit recovery after an auto-privacy connection failed. Never drop privacy or
    /// apply a preference change to a running session.
    pub fn retry_privacy_with_overlay(&self, id_hex: &str) -> bool {
        let Ok(target) = id_hex.trim().parse::<EndpointId>() else { return false };
        let generation = self.inner.session_gen.load(Ordering::SeqCst);
        if self.inner.session.lock().unwrap().is_some() { return false; }
        let mut store = self.inner.store.lock().unwrap();
        if self.inner.session_gen.load(Ordering::SeqCst) != generation { return false; }
        let id = target.to_string();
        let pref = store.vdisplay_pref(&id);
        if !pref.auto_privacy || pref.privacy_overlay { return false; }
        store.save_vdisplay_pref(&id, |p| p.privacy_overlay = true);
        true
    }

    pub fn set_privacy_overlay(&self, id_hex: &str, overlay: bool) {
        let Some(token) = self.inner.session.lock().unwrap().as_ref().map(|s| s.token) else { return };
        self.set_session_privacy_overlay(id_hex, token, overlay);
    }

    pub fn set_session_privacy_overlay(&self, id_hex: &str, token: u64, overlay: bool) {
        self.save_display_setting(id_hex, token, |p| p.privacy_overlay = overlay);
    }

    pub fn set_lock_on_disconnect(&self, id_hex: &str, token: u64, on: bool) {
        self.save_display_setting(id_hex, token, |p| p.lock_on_disconnect = on);
        self.send_lock_on_disconnect(id_hex, token, on);
    }

    pub fn send_lock_on_disconnect(&self, id_hex: &str, token: u64, on: bool) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref()
            && display_setting_matches(id_hex, token, s.target, s.token)
            && s.generation == self.inner.session_gen.load(Ordering::SeqCst)
        {
            s.send(Msg::SetLockOnDisconnect { on });
        }
    }

    pub fn send_wheel(&self, delta: i16, horizontal: bool) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send_input(Msg::Wheel { delta, horizontal });
        }
    }

    pub fn send_key(&self, scan: u16, down: bool) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send_input(Msg::Key { scan, down });
        }
    }

    pub fn send_release_all(&self) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send_input(Msg::ReleaseAll);
        }
    }

    pub fn open_file_transfer_dir(&self) {
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send(Msg::OpenFileTransferDir);
        }
    }

    pub fn send_clipboard(&self, format: u8, data: Vec<u8>) {
        if !rc_viewer::clipboard::validate_payload(format, data.len()) {
            return;
        }
        if let Some(s) = self.inner.session.lock().unwrap().as_ref() {
            s.send_clipboard(format, data);
        }
    }

    pub fn set_clipboard_sync_enabled(&self, enabled: bool) {
        let session = self.inner.session.lock().unwrap();
        let mut clip = self.inner.clipboard.lock().unwrap();
        if clip.sync_enabled != enabled {
            clip.sync_enabled = enabled;
            clip.history.reset();
            if let Some(s) = session.as_ref() {
                s.send(Msg::SetClipboardSync { enabled });
            }
        }
    }

    pub fn set_clipboard_limits(&self, limits: crate::clipboard_policy::ClipboardLimits) {
        self.inner.clipboard.lock().unwrap().limits = limits;
    }

    /// Evaluates `clipboard_policy` and submits the offer to the active session.
    /// Commits `last_sent` only after the session's local control queue accepts `Msg::ClipOffer`.
    pub fn send_clipboard_checked(&self, session_token: u64, format: u8, data: Vec<u8>, manual: bool) -> bool {
        let fp = {
            let clip = self.inner.clipboard.lock().unwrap();
            let Some(fp) = clip.limits.fingerprint(format, &data) else {
                return false;
            };
            if !clip.history.should_offer(fp, clip.sync_enabled, manual) {
                return false;
            }
            fp
        };
        let sess = self.inner.session.lock().unwrap();
        let Some(s) = sess.as_ref().filter(|s| session_token == 0 || s.token == session_token) else {
            return false;
        };
        let active_token = s.token;
        let clip_arc = self.inner.clipboard.clone();
        s.send_clipboard_with_ack(format, data, move |accepted| {
            if accepted {
                let mut clip = clip_arc.lock().unwrap();
                if clip.session_token == active_token {
                    clip.history.record_sent(fp);
                }
            }
        })
    }

    /// Returns the policy fingerprint if `(format, data)` is valid under current platform limits.
    pub fn clipboard_fingerprint(&self, format: u8, data: &[u8]) -> Option<u64> {
        self.inner.clipboard.lock().unwrap().limits.fingerprint(format, data)
    }

    /// Returns the payload fingerprint if an incoming remote clipboard payload should be staged for the platform.
    pub fn should_stage_remote_clipboard(
        &self,
        session_token: u64,
        format: u8,
        data: &[u8],
    ) -> Option<u64> {
        let clip = self.inner.clipboard.lock().unwrap();
        if session_token != 0 && clip.session_token != session_token {
            return None;
        }
        clip.limits
            .fingerprint(format, data)
            .filter(|&fp| clip.history.should_stage_remote(fp, clip.sync_enabled))
    }

    /// Records that the platform successfully applied a remote clipboard item to the OS pasteboard.
    pub fn record_remote_clipboard_applied(&self, session_token: u64, format: u8, data: &[u8]) -> bool {
        let mut clip = self.inner.clipboard.lock().unwrap();
        if session_token != 0 && clip.session_token != session_token {
            return false;
        }
        let Some(fp) = clip.limits.fingerprint(format, data) else {
            return false;
        };
        clip.history.record_applied(fp);
        true
    }

    /// Records that the platform applied a remote clipboard item identified by its session fingerprint.
    pub fn record_remote_clipboard_applied_fp(&self, session_token: u64, fingerprint: u64) -> bool {
        let mut clip = self.inner.clipboard.lock().unwrap();
        if session_token != 0 && clip.session_token != session_token {
            return false;
        }
        clip.history.record_applied(fingerprint);
        true
    }
}

/// What `Engine::set_virtual_main` sends; nothing to a host that does not know it.
fn virtual_main_requests(on: bool, can: bool, has_virtual: bool, (w, h, hz): (u16, u16, u16)) -> Vec<Msg> {
    let mut requests = Vec::new();
    if !can {
        return requests;
    }
    if on && !has_virtual {
        let spec = DisplaySpec::following_controller(w.into(), h.into(), hz.into());
        requests.push(Msg::VirtualDisplayCreate {
            width: spec.width,
            height: spec.height,
            hz: spec.hz,
            dpi_percent: rc_proto::proto::mac_default_dpi(spec.width, spec.height),
            auto: false,
        });
    }
    requests.push(Msg::SetVirtualMain { on });
    requests
}

/// Tracks virtual display IDs on the session and commits a pending headless auto-display
/// preference only once the host confirms a new `Auto` virtual display in `Msg::Monitors`.
fn apply_vdisplay_monitors(inner: &Inner, session_token: u64, list: &[MonitorDesc]) {
    let current_virtual_ids: HashSet<String> = list
        .iter()
        .filter(|m| m.is_virtual && !m.id.is_empty())
        .map(|m| m.id.clone())
        .collect();
    *inner.known_virtual_ids.lock().unwrap() = current_virtual_ids;
    inner.can_physical_off.store(list.iter().any(|m| m.can_physical_off), Ordering::SeqCst);

    let confirmed = {
        let mut pending_slot = inner.pending_vdisplay.lock().unwrap();
        match pending_slot.as_ref() {
            Some(pending)
                if pending.session_token == session_token
                    && list.iter().any(|m| {
                        m.is_virtual
                            && m.kind == VDISP_KIND_AUTO
                            && !m.id.is_empty()
                            && !pending.known_virtual_ids.contains(&m.id)
                    }) =>
            {
                pending_slot.take()
            }
            _ => None,
        }
    };
    let Some(pending) = confirmed else {
        return;
    };
    let pref = inner
        .store
        .lock()
        .unwrap()
        .save_vdisplay_pref(&pending.device_id, |p| {
            if pending.mark_has_auto {
                p.has_auto = true;
            }
            p.auto_mode = pending.auto_mode;
            if !pending.auto_mode {
                p.custom_w = pending.custom_w;
                p.custom_h = pending.custom_h;
                p.custom_hz = pending.custom_hz;
            }
        });
    if let Ok(json) = serde_json::to_string(&pref) {
        inner.cb.on_vdisplay_pref(session_token, &json);
    }
}

#[cfg(test)]
mod keep_tests {
    use super::*;

    #[test]
    fn text_input_chunks_preserve_utf8_beyond_wire_length() {
        let text = format!("{}🙂", "a".repeat(u16::MAX as usize - 1));
        let chunks: Vec<_> = text_input_chunks(&text).collect();
        assert!(chunks.len() >= 2);
        assert!(chunks.iter().all(|chunk| chunk.len() <= u16::MAX as usize));
        assert!(chunks.iter().all(|chunk| std::str::from_utf8(chunk.as_bytes()).is_ok()));
        assert_eq!(chunks.concat(), text);
    }

    fn url(s: &str) -> RelayUrl {
        s.parse().unwrap()
    }

    #[test]
    fn paste_and_timeout_errors_follow_the_selected_language() {
        for (en, paste, invalid, timeout) in [
            (false, "请先粘贴", "未识别到有效", "连接自建中转服务器超时"),
            (true, "Please paste", "No valid", "Timed out connecting to the self-hosted relay."),
        ] {
            for (empty, kind, prefix) in [(true, "none", paste), (false, "unknown", invalid)] {
                let error = paste_input_error_for(empty, en);
                assert!(!error.ok);
                assert!(error.device_id.is_none());
                assert_eq!(error.kind, kind);
                assert!(error.message.starts_with(prefix));
                if !empty {
                    assert!(error.message.contains("rc1...") && error.message.contains("rcr1..."));
                }
            }
            assert_eq!(relay_timeout_for(en), timeout);
            assert!(remembered_text_for("Test", en).contains(if en { "“Test”" } else { "「Test」" }));
            assert!(forgotten_text_for("Test", en).contains(if en { "removed" } else { "删除" }));
        }
    }

    #[tokio::test]
    async fn pairing_with_an_unreachable_relay_needs_a_direct_candidate() {
        // 只完成 TCP 建连，不应答 TLS；验证真实 HTTP 超时经过 race 之后仍可分类。
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let relay = url(&format!("https://{}/", socket.local_addr().unwrap()));
        let device = SecretKey::generate();
        let error = rc_relay::client::meet(&[relay], &device, "test", &rc_relay::tls::ca(),
            SecretKey::generate().public(), [0; 8]).await.unwrap_err();
        assert!(error.is::<rc_relay::client::RelayUnreachable>(), "{error:#}");
        assert!(pairing_feedback(Err(error), true).unwrap().contains("尝试直连"));
        assert!(pairing_feedback(Err(rc_relay::client::RelayUnreachable.into()), false).is_err());
    }

    #[test]
    fn pairing_does_not_override_a_relay_answer() {
        assert!(pairing_feedback(Ok(()), false).is_ok());
        for error in [rc_relay::api::Refusal::UnknownInvite.into(), rc_relay::api::Refusal::NotOwner.into(), anyhow!("unexpected response")] {
            assert!(pairing_feedback(Err(error), true).is_err());
        }
    }

    #[test]
    fn their_relay_only_self_hosted() {
        assert_eq!(their_relay(&[]), None);
        assert_eq!(their_relay(&net_util::public_relays()), None);
        let own = url("https://relay.example.com/");
        let mut home = net_util::public_relays();
        home.push(own.clone());
        assert_eq!(their_relay(&home), Some(vec![own]));
    }

    #[test]
    fn guest_roster_distinguishes_corrupt_data_from_last_revocation() {
        let id = SecretKey::generate().public();
        let dir = std::env::temp_dir().join(format!("rc-guest-{id}"));
        let (_, mut st) = Store::load(&dir).unwrap();
        st.upsert_device(&id, None, None, &[], Some(true), FORM_UNKNOWN);
        assert_eq!(guest_roster(&st).unwrap()[0].id, id);
        st.data.devices[0].id.clear();
        assert!(guest_roster(&st).is_none());
        st.data.devices[0].id = id.to_string();
        st.mark_forgotten(&id);
        assert!(guest_roster(&st).unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn confirmed_ports_replace_code_and_saved_candidates_across_buckets() {
        let mut p = PeerState::new();
        let old: SocketAddr = "203.0.113.4:1111".parse().unwrap();
        let code: SocketAddr = "203.0.113.4:2222".parse().unwrap();
        let fresh: SocketAddr = "203.0.113.4:3333".parse().unwrap();
        let overlay: SocketAddr = "100.90.1.2:4444".parse().unwrap();
        p.record_direct(old);
        p.replace_code([1; 8], vec![code, overlay], Vec::new(), &[]);
        assert_eq!(p.candidate_addrs(), [code, overlay]);
        p.record_direct(fresh);
        assert_eq!(p.candidate_addrs(), [fresh, overlay]);
        p.record_direct(overlay);
        assert_eq!(p.saved_addrs, [overlay, fresh]);
        assert_eq!(p.candidate_addrs(), [overlay, fresh]);
    }

    #[test]
    fn room_lifecycle_runs_in_foreground_and_active_session() {
        let dir = std::env::temp_dir().join(format!("rc-et-session-{}", SecretKey::generate().public()));
        let inner = offline_inner(&dir);
        let engine = Engine { inner: inner.clone(), rt: tokio::runtime::Builder::new_current_thread().build().unwrap() };
        let set_room = |code: &str| {
            let raw = serde_json::json!({"op":"set_easytier","code":code}).to_string();
            serde_json::from_str::<serde_json::Value>(&crate::rpc::dispatch_json(&engine,&raw)).unwrap()["ok"] == true
        };
        let long_room = serde_json::json!({"name":"synthetic","secret":"x".repeat(600),"peers":[{"uri":"ws://host"}],"secure_mode":true});
        assert!(set_room(&long_room.to_string()));
        assert_eq!(desired_room(&inner).unwrap().0.secret, long_room["secret"]);
        assert!(!set_room("bad"));
        assert!(desired_room(&inner).unwrap().0.secure_mode);
        assert!(set_room(""));
        assert!(desired_room(&inner).is_none());
        assert!(set_room("rcet1:eyJuIjoiYSIsInMiOiJiIiwicCI6WyJ0Y3A6Ly94OjEiXX0"));
        let active = || desired_room(&inner).map(|(_, ipv6)| ipv6);
        let target = SecretKey::generate().public();
        let a = Desktop { generation: 7, target, active: false, relay_only: false, direct: false };
        let old = DesktopCallback { ui: inner.cb.clone(), activity: inner.desktop.clone(), generation: 7 };
        // Foreground without desktop session auto-joins the room.
        assert_eq!(active(), Some(true));
        // Background without desktop session stops the room to save battery.
        inner.bg_tx.send_replace(true);
        assert_eq!(active(), None);
        // Active desktop session keeps the room running even when backgrounded.
        inner.desktop.send_replace(Some(a));
        assert_eq!(active(), Some(true));
        // Relay-only session disables the room.
        old.on_route_changed(1, true);
        assert_eq!(active(), None);
        // Newer generation ignores stale callback from generation 7.
        inner.desktop.send_replace(Some(Desktop { generation: 8, ..a }));
        old.on_route_changed(1, true);
        assert_eq!(active(), Some(true));
        // Own-relay settings no longer restart the plugin. Only plugin settings do.
        inner.store.lock().unwrap().add_own_relay(&["https://self.example".parse().unwrap()]);
        assert_eq!(active(), Some(true));
        let mut changes = inner.et_room.subscribe();
        let pref = |req| serde_json::from_str::<crate::rpc::PrefsCommand>(req).unwrap().run(&engine).unwrap();
        pref(r#"{"op":"clear_mobile_prefs"}"#);
        assert!(!changes.has_changed().unwrap());
        let (_, patch) = pref(r#"{"op":"set_mobile_pref","setting":{"easytier_ipv6":false}}"#);
        assert_eq!(patch.unwrap()["prefs"]["easytier_ipv6"], false);
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        pref(r#"{"op":"set_mobile_pref","setting":{"easytier_ipv6":false}}"#);
        assert!(!changes.has_changed().unwrap());
        assert_eq!(active(), Some(false));
        let (mut room, ipv6) = desired_room(&inner).unwrap();
        assert!(room_start_config(&room, inner.me, ipv6)["relay_peer"].is_null());
        room.secure_mode = true;
        room.peers[0].public_key = Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into());
        room.relay_peer = Some(room.peers[0].clone());
        assert_eq!(room_start_config(&room, inner.me, ipv6), serde_json::json!({
            "relay_peer":"tcp://x:1#pubkey=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            "room_name":"a", "room_secret":"b", "peers":["tcp://x:1#pubkey=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="],
            "hostname":format!("rc-{}", inner.me), "host_udp_port":null, "secure_mode":true, "enable_ipv6":false
        }));
        // Ending session while backgrounded stops the room; returning to foreground restarts it.
        inner.desktop.send_replace(None);
        assert_eq!(active(), None);
        inner.bg_tx.send_replace(false);
        assert_eq!(active(), Some(false));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn loopback_is_ephemeral_and_room_discovery_handles_unpaired_peers() {
        let mut p = PeerState::new();
        let addr = "127.0.0.1:88".parse().unwrap();
        let normal = "192.168.1.7:1122".parse().unwrap();
        p.record_direct(normal);
        p.record_direct(addr);
        assert_eq!(p.reached_at, Some(normal));
        assert_eq!(p.saved_addrs, [normal]);

        let dir = std::env::temp_dir().join(format!("rc-et-disc-{}", SecretKey::generate().public()));
        let inner = offline_inner(&dir);
        let target = SecretKey::from_bytes(&[7; 32]).public();
        use rc_net::select::EasyTierTransport::{SelfHostedRelay, Tcp, Udp};
        let forward = crate::easytier_plugin::Forward { port: 88, transport: Tcp };
        sync_room_peers(&inner, &BTreeMap::from([(target,Some(forward))]), false);
        assert_eq!(room_port(None, &inner.et_ports.lock().unwrap(), target), Some(88));
        {
            let peers = inner.peers.lock().unwrap();
            let peer = peers.get(&target).expect("unpaired room peer discovered");
            assert!(peer.is_lan_only_temp());
            assert!(peer.et_seen.is_some());
        }
        let mut d = Desktop { generation: 8, target, active: false, relay_only: false, direct: false };
        assert_eq!(room_port(Some(d), &inner.et_ports.lock().unwrap(), target), Some(88));
        d.relay_only = true;
        assert_eq!(room_port(Some(d), &inner.et_ports.lock().unwrap(), target), None);
        // An underlay switch reuses the socket, but selection and reporting see the new kind.
        for (transport, kind) in [(SelfHostedRelay, PathKind::Relay), (Udp, PathKind::Direct)] {
            let next = crate::easytier_plugin::Forward { transport, ..forward };
            sync_room_peers(&inner, &BTreeMap::from([(target, Some(next))]), false);
            let classify = |sa| net_util::room_transport(&inner.et_ports, target, sa);
            assert_eq!(classify(addr), Some(transport));
            assert_eq!(net_util::path_kind_with(&iroh::TransportAddr::Ip(addr), classify), kind);
            assert_eq!(classify(SocketAddr::new(normal.ip(), forward.port)), None);
            assert_eq!(classify(SocketAddr::new(addr.ip(), 89)), None);
            assert_eq!(net_util::room_transport(&inner.et_ports, inner.me, addr), None);
        }
        let observed = [Some(Udp), Some(Tcp), Some(SelfHostedRelay), None].into_iter()
            .enumerate().map(|(i, path)| (SecretKey::from_bytes(&[i as u8; 32]).public(), path)).collect();
        assert_eq!(room_runtime_status(&observed), rc_net::RoomRuntimeStatus::from_counts(4, 2, 1));
        // Data path loss withdraws the candidate in the same poll, but the member remains visible.
        sync_room_peers(&inner, &BTreeMap::from([(target,None)]), false);
        assert_eq!(room_port(None, &inner.et_ports.lock().unwrap(), target), None);
        assert!(inner.peers.lock().unwrap()[&target].et_seen.is_some());
        // Stopping the room also removes the temporary unpaired member.
        sync_room_peers(&inner, &BTreeMap::new(), false);
        assert_eq!(room_port(None, &inner.et_ports.lock().unwrap(), target), None);
        assert!(!inner.peers.lock().unwrap().contains_key(&target));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn session_stats_follow_the_room_underlay_on_one_live_socket() {
        use crate::easytier_plugin::{parse_status_peers, room_forwards};

        let dir = std::env::temp_dir().join(format!("rc-et-route-{}", SecretKey::generate().public()));
        let (tx, mut events) = tokio::sync::mpsc::unbounded_channel();
        let inner = offline_inner_with_events(&dir, Some(tx));
        inner.store.lock().unwrap().data.public_relays = false;
        let engine = Engine { inner: inner.clone(), rt: tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap() };
        engine.rt.block_on(async {
            let endpoint = || Endpoint::builder(iroh::endpoint::presets::Minimal)
                .relay_mode(iroh::RelayMode::Disabled).clear_ip_transports()
                .bind_addr("127.0.0.1:0").unwrap();
            let host = endpoint().alpns(vec![rc_proto::proto::ALPN.to_vec()]).bind().await.unwrap();
            let lobby = endpoint().bind().await.unwrap();
            *inner.endpoint.lock().unwrap() = Some(lobby.clone());
            let target = host.id();
            let port = host.bound_sockets()[0].port();
            let poll = |kind| {
                let status = serde_json::json!({"running":true,"peers":[{"hostname":format!("rc-{target}"),"path_kind":kind}]});
                let cached = inner.et_ports.lock().unwrap().clone();
                let active = room_forwards(parse_status_peers(&status, inner.me).unwrap(), &cached, |_| Some(port));
                sync_room_peers(&inner, &active, false);
            };
            poll("self_hosted_relay");
            engine.connect_with_watch_windows_token(&target.to_string(), 0, 0, 60, false, false, 640, 480, 60, 0, 7).unwrap();
            tokio::time::timeout(Duration::from_secs(10), async {
                let conn = host.accept().await.unwrap().await.unwrap();
                let (mut send, mut recv) = conn.accept_bi().await.unwrap();
                assert!(matches!(read_msg(&mut recv).await.unwrap(), Msg::Hello { .. }));
                for (kind, expected) in [("self_hosted_relay", "relay"), ("direct_udp", "direct"), ("self_hosted_relay", "relay")] {
                    poll(kind);
                    send.write_all(&Msg::Stats(Default::default()).encode()).await.unwrap();
                    loop {
                        let (event, value) = events.recv().await.unwrap();
                        if event == "stats" { assert_eq!(value, expected); break; }
                    }
                }
                engine.disconnect();
            }).await.unwrap();
            host.close().await;
            lobby.close().await;
        });
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn paste_survives_redial_but_not_replacement_or_deletion() {
        let mut p = PeerState::new();
        let before = p.pairing_key();
        p.redial();
        assert!(!PeerState::paste_superseded(Some(&p), None));
        assert!(!PeerState::paste_superseded(Some(&p), Some(before.clone())));
        p.replace_code([1; 8], Vec::new(), Vec::new(), &[]);
        assert!(PeerState::paste_superseded(Some(&p), None));
        assert!(PeerState::paste_superseded(Some(&p), Some(before)));
        let before = p.pairing_key();
        reset_peer_for_lan(&mut p);
        assert!(PeerState::paste_superseded(Some(&p), Some(before.clone())));
        assert!(PeerState::paste_superseded(None, Some(before.clone())));
        assert!(PeerState::paste_superseded(Some(&PeerState::new()), Some(before)));
    }

    #[test]
    fn relay_rpc_snapshot_undo_timer_and_background_flush() {
        use serde_json::{Value, json};
        let dir = std::env::temp_dir().join(format!("rc-relay-rpc-{}", SecretKey::generate().public()));
        let inner = offline_inner(&dir);
        let one = url("http://127.0.0.1:17991/");
        let two = url("http://127.0.0.1:17992/");
        {
            let mut st = inner.store.lock().unwrap();
            st.data.public_relays = false;
            st.add_own_relay(std::slice::from_ref(&one));
            st.add_own_relay(std::slice::from_ref(&two));
        }
        let engine = Engine { rt: tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap(), inner };
        let run = |q: Value| -> Value { serde_json::from_str(&crate::rpc::dispatch_json(&engine, &q.to_string())).unwrap() };
        let snap = || -> Value { serde_json::from_str(&devices_json(&engine.inner)).unwrap() };
        let peer_code = ConnCode { device: SecretKey::generate().public(), token: [7; 8],
            find: Find::Nowhere, addrs: vec![] }.encode();
        assert_eq!(run(json!({"op":"claim_own_relay","code":peer_code}))["ok"], false);
        assert!(engine.inner.peers.lock().unwrap().is_empty());
        assert_eq!(run(json!({"op":"set_public_relays","enabled":false}))["ok"], true);
        assert_eq!(run(json!({"op":"set_primary_relay","url":one.as_str()}))["ok"], true);
        assert_eq!(run(json!({"op":"set_own_relay_enabled","url":two.as_str(),"enabled":false}))["ok"], true);
        assert_eq!(run(json!({"op":"set_primary_relay","url":two.as_str()}))["ok"], false);
        {
            let mut st = engine.inner.store.lock().unwrap();
            st.data.own_relays[1].rtt = Some(Some(7));
        }
        let v = snap();
        assert_eq!(v["public_relays"], false);
        assert_eq!(v["relay_probe_running"], false);
        assert_eq!(v["own_relay_count"], 1);
        assert_eq!(v["own_relays"][0]["state"], "off");
        assert_eq!(v["own_relays"][1]["state"], "home");
        assert_eq!(v["own_relays"][1]["rtt_ms"], 7);
        assert_eq!(run(json!({"op":"probe_own_relays","watch":true}))["ok"], true);
        assert_eq!(run(json!({"op":"remove_own_relay","url":one.as_str()}))["ok"], true);
        assert_eq!(snap()["own_relay_count"], 0);
        assert_eq!(snap()["own_relays"][1]["pending_remove"], true);
        assert_eq!(run(json!({"op":"undo_remove_own_relay","url":one.as_str()}))["ok"], true);
        assert_eq!(snap()["own_relays"][1]["primary"], true);
        assert_eq!(run(json!({"op":"remove_own_relay","url":two.as_str()}))["ok"], true);
        let end = Instant::now() + Duration::from_secs(10);
        while snap()["own_relays"].as_array().unwrap().len() != 1 {
            assert!(Instant::now() < end, "6.5 s commit did not run");
            std::thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(snap()["own_relays"][0]["url"], one.as_str());
        assert_eq!(run(json!({"op":"remove_own_relay","url":one.as_str()}))["ok"], true);
        assert_eq!(run(json!({"op":"on_background"}))["ok"], true);
        assert!(snap()["own_relays"].as_array().unwrap().is_empty());
        assert!(Store::load(&dir).unwrap().1.data.own_relays.is_empty());

        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let relay = url(&format!("http://{}/", server.local_addr().unwrap()));
        let claim_url = relay.clone();
        let reply = std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Write};
            let mut io = BufReader::new(server.accept().unwrap().0);
            let mut line = String::new();
            io.read_line(&mut line).unwrap();
            assert!(line.starts_with(&format!("POST {} ", rc_relay::api::CLAIM_PATH)));
            loop {
                line.clear();
                assert!(io.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" { break; }
            }
            io.get_mut().write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let code = RelayCode { urls: vec![claim_url], claim_key: [0x5a; 16] }.encode();
        assert_eq!(run(json!({"op":"claim_own_relay","code":code})), json!({"ok":true,"url":relay.as_str(),"host":"127.0.0.1"}));
        reply.join().unwrap();
        assert!(engine.inner.peers.lock().unwrap().is_empty());
        drop(engine);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn fallback_without_groups_has_no_periodic_wakeup() {
        use std::task::{Context, Wake, Waker};
        struct WakeFlag(AtomicBool);
        impl Wake for WakeFlag {
            fn wake(self: Arc<Self>) { self.0.store(true, Ordering::SeqCst); }
        }
        let dir = std::env::temp_dir().join(format!("rc-fallback-idle-{}", SecretKey::generate().public()));
        let inner = offline_inner(&dir);
        let flag = Arc::new(WakeFlag(AtomicBool::new(false)));
        let waker = Waker::from(flag.clone());
        let mut task = Box::pin(fallback_loop(inner.clone()));
        assert!(task.as_mut().poll(&mut Context::from_waker(&waker)).is_pending());
        tokio::time::sleep(FALLBACK_EVERY + Duration::from_millis(100)).await;
        assert!(!flag.0.load(Ordering::SeqCst), "empty relay configuration armed the polling timer");
        inner.store.lock().unwrap().add_own_relay(&[url("https://127.0.0.1:7843/")]);
        inner.fallback_wake.notify_one();
        assert!(flag.0.load(Ordering::SeqCst), "adding a relay must wake the parked loop");
        drop(task);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn manual_probe_wakes_now_and_discards_result_after_disable() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let dir = std::env::temp_dir().join(format!("rc-probe-change-{}", SecretKey::generate().public()));
        let inner = offline_inner(&dir);
        let ep = Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled).bind().await.unwrap();
        *inner.endpoint.lock().unwrap() = Some(ep.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = url(&format!("http://{}/", listener.local_addr().unwrap()));
        inner.store.lock().unwrap().add_own_relay(std::slice::from_ref(&relay));
        let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let (seen, gate) = (started.clone(), release.clone());
        let server = tokio::spawn(async move {
            for (i, path) in ["/ping", "/ping", "/relay", "/ping", "/ping"].iter().enumerate() {
                let mut io = BufReader::new(listener.accept().await.unwrap().0);
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") { assert!(io.read_line(&mut head).await.unwrap() > 0); }
                assert!(head.starts_with(&format!("GET {path} ")));
                if i == 3 { seen.notify_one(); gate.notified().await; }
                let reply = if *path == "/relay" {
                    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n"
                } else { "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n" };
                io.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let task = tokio::spawn(fallback_loop(inner.clone()));
        tokio::time::timeout(FALLBACK_EVERY, async {
            while inner.store.lock().unwrap().data.own_relays[0].rtt.flatten().is_none() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.unwrap();
        inner.fallback_wake.notify_one();
        tokio::time::timeout(FALLBACK_EVERY / 2, started.notified()).await.expect("wake slept another polling interval");
        {
            let mut st = inner.store.lock().unwrap();
            assert!(st.probe_running);
            st.set_own_relay_enabled(relay.as_str(), false).unwrap();
        }
        release.notify_one();
        server.await.unwrap();
        tokio::time::timeout(FALLBACK_EVERY, async {
            while inner.store.lock().unwrap().probe_running {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.unwrap();
        assert_eq!(inner.store.lock().unwrap().data.own_relays[0].rtt, None);
        task.abort();
        ep.close().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn device_patch_only_lists_known_paired_windows_for_native_vault_settings() {
        let dir = std::env::temp_dir().join(format!("rc-unlock-list-{}", SecretKey::generate().public()));
        let inner = offline_inner(&dir);
        use rc_proto::proto::{PLATFORM_PC, PLATFORM_WINDOWS, PLATFORM_MACOS, FORM_DESKTOP};
        for (platform, remembered) in [(PLATFORM_PC,true),(PLATFORM_WINDOWS,true),(PLATFORM_WINDOWS,false),(PLATFORM_MACOS,true)] {
            let p = PeerState { name: format!("{platform}:{remembered}"), platform, form: FORM_DESKTOP, remembered, ..PeerState::new() };
            inner.peers.lock().unwrap().insert(SecretKey::generate().public(),p);
        }
        let patch: serde_json::Value = serde_json::from_str(&devices_json(&inner)).unwrap();
        let matches: Vec<_> = patch["devices"].as_array().unwrap().iter().filter(|d|d["unlock_settings"]==true).collect();
        assert_eq!(matches.len(),1);
        assert_eq!(matches[0]["name"],format!("{PLATFORM_WINDOWS}:true"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cold_offline_device_patch_restores_only_reported_windows() {
        use rc_proto::proto::{FORM_DESKTOP, FORM_LAPTOP, PLATFORM_MACOS, PLATFORM_PC, PLATFORM_WINDOWS};
        let dir = std::env::temp_dir().join(format!("rc-cold-platform-{}", SecretKey::generate().public()));
        std::fs::create_dir(&dir).unwrap();
        let legacy = SecretKey::generate().public();
        let (win, mac, guest) = (SecretKey::generate().public(), SecretKey::generate().public(), SecretKey::generate().public());
        std::fs::write(dir.join("store.json"), serde_json::json!({"devices":[
            {"id":legacy.to_string(),"name":"Windows","remembered":true,"form":FORM_DESKTOP}
        ]}).to_string()).unwrap();
        // Dropping the runtime waits for background metadata saves, just as on a clean restart.
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
            let (_, mut store) = Store::load(&dir).unwrap();
            assert_eq!(store.data.devices[0].platform, PLATFORM_PC);
            for (id, os, paired) in [(win,PLATFORM_WINDOWS,true),(mac,PLATFORM_MACOS,true),(guest,PLATFORM_WINDOWS,false)] {
                store.upsert_device(&id, Some("Windows"), None, &[], Some(paired), FORM_DESKTOP);
                store.refresh_metadata(&id, None, None, &[], FORM_DESKTOP, Some(os));
                store.refresh_metadata(&id, None, None, &[], FORM_LAPTOP, None);
            }
        });
        let inner = offline_inner(&dir);
        for d in &inner.store.lock().unwrap().data.devices {
            inner.peers.lock().unwrap().insert(d.id.parse().unwrap(), PeerState::from_saved(d));
        }
        let patch: serde_json::Value = serde_json::from_str(&devices_json(&inner)).unwrap();
        let rows = patch["devices"].as_array().unwrap();
        assert!(rows.iter().any(|d| d["id"] == legacy.to_string() && d["unlock_settings"] == false));
        let visible: Vec<_> = rows.iter().filter(|d| d["unlock_settings"] == true).map(|d| &d["id"]).collect();
        assert_eq!(visible, [&serde_json::json!(win.to_string())]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unchanged_device_list_skips_callback_but_rebind_replays_it() {
        let dir = std::env::temp_dir().join(format!("rc-devices-replay-{}", SecretKey::generate().public()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let engine = Engine {
            inner: offline_inner_with_events(&dir, Some(tx)),
            rt: tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap(),
        };
        emit_devices(&engine.inner);
        let initial = rx.try_recv().unwrap();
        assert_eq!(initial.0, "devices");
        emit_devices(&engine.inner);
        assert!(rx.try_recv().is_err());
        engine.refresh_devices();
        assert_eq!(rx.try_recv().unwrap(), initial);
        engine.inner.peers.lock().unwrap().insert(SecretKey::generate().public(), PeerState::new());
        emit_devices(&engine.inner);
        assert_ne!(rx.try_recv().unwrap(), initial);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn desktop_route_gates_scans_and_release_wakes_other_peers() {
        let dir = std::env::temp_dir().join(format!("rc-desktop-gate-{}", SecretKey::generate().public()));
        let inner = offline_inner(&dir);
        let cb = DesktopCallback { ui: inner.cb.clone(), activity: inner.desktop.clone(), generation: 7 };
        let target = inner.me;
        let other = SecretKey::generate().public();
        let mut rx = inner.desktop.subscribe();
        inner.desktop.send_replace(Some(Desktop { generation: 7, target, active: false, relay_only: false, direct: false }));
        let interval = || scan_interval(*inner.desktop.borrow());
        cb.on_session_state(1, "connected", "");
        cb.on_stats(1, 60, 1000, 10, "direct");
        assert_eq!(interval(), None);
        cb.on_stats(1, 60, 1000, 10, "relay");
        assert_eq!(interval(), Some(Duration::from_secs(20)));
        cb.on_route_changed(1, true);
        assert_eq!(interval(), None);
        cb.on_route_changed(1, false);
        assert_eq!(interval(), Some(Duration::from_secs(20)));
        let stale = DesktopCallback { generation: 6, ..cb };
        stale.on_stats(0, 60, 1000, 10, "direct");
        assert_eq!(interval(), Some(Duration::from_secs(20)));
        assert!(!peer_tick(&mut rx, target, Duration::ZERO).await);
        let tick = peer_tick(&mut rx, other, Duration::ZERO);
        tokio::pin!(tick);
        assert!(tokio::time::timeout(Duration::from_millis(25), &mut tick).await.is_err());
        inner.desktop.send_replace(None);
        assert!(!tokio::time::timeout(Duration::from_secs(1), tick).await.unwrap());
        assert_eq!(interval(), Some(LAN_SCAN_INTERVAL));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn network_snapshot_advances_once_and_same_ip_wake_is_not_suppressed() {
        use serde_json::{Value, json};
        let dir = std::env::temp_dir().join(format!("rc-net-snapshot-{}", SecretKey::generate().public()));
        let engine = Engine {
            inner: offline_inner(&dir),
            rt: tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap(),
        };
        let run = |q: Value| -> Value {
            serde_json::from_str(&crate::rpc::dispatch_json(&engine, &q.to_string())).unwrap()
        };
        let generation = || engine.inner.network_gen.load(Ordering::SeqCst);
        let subnet = |csv| run(json!({"op":"set_local_subnets","csv":csv}))["changed"].clone();
        let dns = |csv| run(json!({"op":"set_dns_servers","csv":csv}))["changed"].clone();
        let notify = || assert_eq!(run(json!({"op":"network_changed"}))["ok"], true);

        // Android/iOS publish hints before the explicit snapshot notification.
        assert_eq!(subnet("192.168.51.2/24"), true);
        assert_eq!(generation(), 0);
        notify();
        assert_eq!(generation(), 1);

        // HarmonyOS uses changed DNS instead of an explicit notification.
        let dns_gen = net_util::ohos_dns_gen();
        assert_eq!(subnet("192.168.52.2/24"), true);
        assert_eq!(dns("127.0.0.53"), true);
        assert_eq!(generation(), 2);
        assert_eq!(subnet("192.168.52.2/24"), false);
        assert_eq!(dns("127.0.0.54"), true); // DNS-only
        assert_eq!(dns("127.0.0.54"), false);
        assert_eq!((generation(), net_util::ohos_dns_gen()), (3, dns_gen + 2));

        notify(); // Same addresses, independent explicit refresh.
        assert_eq!(generation(), 4);
        assert_eq!(run(json!({"op":"on_background"}))["ok"], true);
        assert_eq!(run(json!({"op":"on_foreground"}))["ok"], true);
        assert_eq!(generation(), 5);
        subnet("");
        dns("");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn recheck_recovers_missing_endpoint_and_rejects_old_network() {
        let dir = std::env::temp_dir().join(format!("rc-recheck-{}", SecretKey::generate().public()));
        let inner = offline_inner(&dir);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let relay = url(&format!("https://{}/", listener.local_addr().unwrap()));
        inner.store.lock().unwrap().add_own_relay(&[relay]);
        inner.bg_tx.send_replace(true);
        assert!(!recheck_v6(&inner).await);
        assert!(inner.endpoint.lock().unwrap().is_none());
        inner.bg_tx.send_replace(false);
        let detoured = net_util::ipv6_detour().is_some();
        inner.detoured.store(detoured, Ordering::SeqCst);
        assert!(recheck_v6(&inner).await);
        // A live endpoint and unchanged IP route still need a new resolver after DNS-only change.
        let before_dns = inner.endpoint.lock().unwrap().clone().unwrap();
        inner.dns_gen.store(u64::MAX, Ordering::SeqCst);
        assert!(recheck_v6(&inner).await);
        assert!(before_dns.is_closed());
        let live = inner.endpoint.lock().unwrap().clone().unwrap();
        let generation = inner.network_gen.load(Ordering::SeqCst);
        let id = SecretKey::generate().public();
        let mut peer = PeerState::new();
        peer.lan = Some(("192.168.1.2:47820".parse().unwrap(), Instant::now()));
        inner.peers.lock().unwrap().insert(id, peer);
        inner.invalidate_network();
        assert!(inner.peers.lock().unwrap()[&id].lan.is_none());
        assert!(!inner.current_network(generation));
        let _guard = inner.rebuild_lock.lock().await;
        inner.fallback.store(true, Ordering::SeqCst);
        assert!(!rebuild_endpoint_locked(&inner, !detoured, Some(generation)).await.unwrap());
        assert!(inner.fallback.load(Ordering::SeqCst));
        assert_eq!(inner.detoured.load(Ordering::SeqCst), detoured);
        assert!(!live.is_closed());
        assert_eq!(inner.endpoint.lock().unwrap().as_ref().unwrap().bound_sockets(), live.bound_sockets());
        let current = inner.network_gen.load(Ordering::SeqCst);
        assert!(rebuild_endpoint_locked(&inner, !detoured, Some(current)).await.unwrap());
        assert!(live.is_closed());
        assert!(!inner.fallback.load(Ordering::SeqCst));
        assert_eq!(inner.detoured.load(Ordering::SeqCst), !detoured);
        let latest = inner.endpoint.lock().unwrap().take().unwrap();
        latest.close().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn relay_health_requires_upgrade_not_http_success() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = url(&format!("http://{}/", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move {
            let ping = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";
            for (path, reply) in [
                ("/ping", ping), ("/ping", ping), ("/relay", ping),
                ("/ping", ping), ("/ping", ping),
                ("/relay", "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
                 Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n"),
                ("/ping", ping), ("/ping", ping),
            ] {
                let (socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(socket);
                let mut request = String::new();
                while !request.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut request).await.unwrap(), 0);
                }
                assert!(request.starts_with(&format!("GET {path} HTTP/1.1")));
                if path == "/relay" { assert!(request.to_ascii_lowercase().contains("upgrade: websocket")); }
                reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let urls = std::slice::from_ref(&relay);
        assert!(probe_relay_group(urls, None).await.is_none());
        let (winner, ms) = probe_relay_group(urls, None).await.unwrap();
        assert_eq!(winner, relay);
        assert!(ms >= 1);
        assert_eq!(probe_relay_group(urls, Some(&winner)).await.unwrap().0, relay);
        tokio::time::timeout(Duration::from_secs(2), server).await.unwrap().unwrap();
    }

    #[test]
    fn new_code_rejects_late_results_even_for_the_same_peer() {
        let mut p = PeerState::new();
        p.replace_code([1; 8], Vec::new(), Vec::new(), &[]);
        let stale = p.dial_key();
        let fresh_lan = "192.168.1.23:47820".parse().unwrap();
        p.lan = Some((fresh_lan, Instant::now()));
        p.replace_code([2; 8], vec![fresh_lan], Vec::new(), &[]);
        assert!(!p.matches_dial(&stale));
        assert!(p.matches_dial(&p.dial_key()));
        assert_eq!(p.token, Some([2; 8]));
        assert_eq!(p.lan_addr(), Some(fresh_lan));
        let replaced = PeerState::new();
        assert!(!p.matches_dial(&(replaced.wake, p.redial_gen)));
    }

    #[test]
    fn meet_rtt_does_not_mix_two_direct_paths() {
        let mut p = PeerState::new();
        let sample = |id: u32, ms| Some((rc_net::net::PathId::from(id), PathKind::Direct, ms));
        p.rtt_filter.sample(sample(1, 2.0));
        assert_eq!(p.rtt_filter.sample(sample(2, 120.0)).1, 120.0);
        assert_eq!(p.rtt_filter.sample(None), (PathKind::None, 0.0));
    }

    #[test]
    fn keeper_wanted_after_keep_open_without_relay_path() {
        let s = Duration::from_secs;
        assert!(!keep_wanted(false, None), "no main connection");
        assert!(!keep_wanted(false, Some(s(9))), "main connection still coming up");
        assert!(keep_wanted(false, Some(s(10))));
        assert!(!keep_wanted(true, Some(s(60))), "main connection holds the relay");
    }

    #[test]
    fn keeper_state_by_path_and_age() {
        let s = Duration::from_secs;
        assert_eq!(keeper_state(true, true, s(1)), KeeperState::Holds);
        assert_eq!(keeper_state(true, true, s(100)), KeeperState::Holds);
        assert_eq!(keeper_state(true, false, s(9)), KeeperState::Opening);
        assert_eq!(keeper_state(true, false, s(10)), KeeperState::Failed);
        assert_eq!(keeper_state(false, true, s(1)), KeeperState::Failed);
    }

    #[test]
    fn keep_wait_doubles_to_cap() {
        let mut w = KEEP_WAIT;
        let mut seen = vec![w.as_secs()];
        for _ in 0..6 {
            w = rc_node::peer_book::keep_wait(w);
            seen.push(w.as_secs());
        }
        assert_eq!(seen, [15, 30, 60, 120, 240, 300, 300]);
    }

    #[test]
    fn dial_relays_follow_windows_dial_plan() {
        let dir = std::env::temp_dir().join(format!("rc-dial-plan-{}", SecretKey::generate().public()));
        let (_, mut st) = Store::load(&dir).unwrap();
        let own = vec![url("https://sg-relay.example.com:7843/")];
        let pub_u = url("https://use1-1.relay.n0.iroh.link./");
        let mut p = PeerState::new();
        p.remembered = true;
        p.home_relays = vec![pub_u.clone()];

        // Its home and the phone's own relays every round; a public-only home
        // adds every public relay every 2nd round.
        p.fails = 0;
        assert_eq!(p.dial_relays(&own, &st), vec![pub_u.clone(), own[0].clone()]);
        p.fails = 1;
        let r1 = p.dial_relays(&own, &st);
        assert!(r1.starts_with(&[pub_u.clone(), own[0].clone()]));
        assert_eq!(r1.len(), net_util::PUBLIC_RELAYS.len() + 1);

        // A self-hosted home: the public relays every 4th round only.
        p.home_relays = vec![own[0].clone()];
        for fails in 0..3 {
            p.fails = fails;
            assert_eq!(p.dial_relays(&[], &st), own);
        }
        p.fails = 3;
        assert_eq!(p.dial_relays(&[], &st).len(), net_util::PUBLIC_RELAYS.len() + 1);

        // Met only on the LAN: never dialed over relays, also once off the LAN.
        let mut lan_temp = PeerState { met_lan: true, ..PeerState::new() };
        lan_temp.home_relays = vec![pub_u];
        assert!(lan_temp.dial_relays(&own, &st).is_empty());
        // A code makes it an ordinary computer.
        lan_temp.token = Some([0; 8]);
        assert!(!lan_temp.dial_relays(&own, &st).is_empty());
        st.data.public_relays = false;
        st.add_own_relay(&own);
        st.set_own_relay_enabled(own[0].as_str(), false).unwrap();
        p.home_relays.extend(net_util::public_relays());
        assert!(p.dial_relays(&[], &st).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn wait_foreground_parks_only_while_backgrounded() {
        let (tx, mut rx) = watch::channel(false);
        assert_eq!(wait_foreground(&mut rx).await, Some(false));

        tx.send_replace(true);
        let resumed = tokio::spawn(async move { wait_foreground(&mut rx).await });
        tokio::time::sleep(Duration::from_millis(15)).await;
        assert!(!resumed.is_finished());
        tx.send_replace(false);
        assert_eq!(resumed.await.unwrap(), Some(true));

        let (tx2, mut rx2) = watch::channel(true);
        drop(tx2);
        assert_eq!(wait_foreground(&mut rx2).await, None);
    }

    #[tokio::test]
    async fn sleep_while_foreground_completes_or_interrupts_on_background() {
        let (tx, mut rx) = watch::channel(false);
        assert_eq!(
            sleep_while_foreground(Duration::from_millis(15), &mut rx).await,
            Some(true)
        );

        // Already backgrounded: returns immediately without sleeping.
        tx.send_replace(true);
        assert_eq!(
            sleep_while_foreground(Duration::from_secs(60), &mut rx).await,
            Some(false)
        );

        // Backgrounded mid-sleep: interrupts promptly.
        tx.send_replace(false);
        let tx_bg = tx.clone();
        let bg_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            tx_bg.send_replace(true);
        });
        assert_eq!(
            sleep_while_foreground(Duration::from_secs(60), &mut rx).await,
            Some(false)
        );
        bg_task.await.unwrap();

        // Channel closed while foreground: returns None promptly.
        tx.send_replace(false);
        drop(tx);
        assert_eq!(
            sleep_while_foreground(Duration::from_secs(60), &mut rx).await,
            None
        );
    }

    #[test]
    fn public_relay_upgrade_waits_3s_for_peer_relay_and_10s_for_own_only() {
        let s2 = Duration::from_secs(2);
        let s3 = Duration::from_secs(3);
        let s9 = Duration::from_secs(9);
        let s10 = Duration::from_secs(10);

        // Peer advertises self-hosted relay: upgrades at 3 s (not before).
        assert!(!should_upgrade_public_relay(PathKind::Public, false, s2, true, false, true));
        assert!(should_upgrade_public_relay(PathKind::Public, false, s3, true, false, true));

        // Only this phone has self-hosted relay: waits 10 s for peer's keep_loop.
        assert!(!should_upgrade_public_relay(PathKind::Public, false, s9, false, true, true));
        assert!(should_upgrade_public_relay(PathKind::Public, false, s10, false, true, true));

        // Never upgrades when direct, not on public relay, in cooldown, or no self-hosted relay.
        assert!(!should_upgrade_public_relay(PathKind::Public, true, s10, true, true, true));
        assert!(!should_upgrade_public_relay(PathKind::Relay, false, s10, true, true, true));
        assert!(!should_upgrade_public_relay(PathKind::Public, false, s10, true, true, false));
        assert!(!should_upgrade_public_relay(PathKind::Public, false, s10, false, false, true));
    }

    #[test]
    fn failed_physical_privacy_retry_preserves_auto_privacy_and_other_settings() {
        let dir = std::env::temp_dir().join(format!("rc-privacy-retry-{}", SecretKey::generate().public()));
        let engine = Engine {
            inner: offline_inner(&dir),
            rt: tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap(),
        };
        let id = SecretKey::generate().public().to_string();
        assert!(!engine.retry_privacy_with_overlay(&id));
        let mut expected = engine.inner.store.lock().unwrap().save_vdisplay_pref(&id, |p| {
            p.privacy_overlay = false;
            p.auto_privacy = true;
            p.lock_on_disconnect = true;
            p.last_display_id = "B".to_owned();
        });
        assert!(!engine.retry_privacy_with_overlay("invalid"));
        assert!(engine.retry_privacy_with_overlay(&id));
        assert!(!engine.retry_privacy_with_overlay(&id));
        expected.privacy_overlay = true;
        assert_eq!(engine.inner.store.lock().unwrap().vdisplay_pref(&id), expected);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn delayed_display_settings_cannot_follow_a_reconnect_or_switch_device() {
        let a = SecretKey::generate().public();
        let b = SecretKey::generate().public();
        let id = a.to_string();
        assert!(display_setting_matches(&id, 7, a, 7));
        assert!(!display_setting_matches(&id, 7, a, 8));
        assert!(!display_setting_matches(&id, 7, b, 7));
        assert!(!display_setting_matches(&id, 0, a, 0));
    }

    #[test]
    fn virtual_main_creates_a_display_only_when_there_is_none_and_never_asks_an_old_host() {
        let size = (3000, 2000, 120);
        assert!(virtual_main_requests(true, false, true, size).is_empty());
        assert!(matches!(virtual_main_requests(true, true, true, size)[..], [Msg::SetVirtualMain { on: true }]));
        assert!(matches!(virtual_main_requests(false, true, false, size)[..], [Msg::SetVirtualMain { on: false }]));
        assert!(matches!(
            virtual_main_requests(true, true, false, size)[..],
            [
                Msg::VirtualDisplayCreate { width: 3000, height: 2000, hz: 120, dpi_percent: 200, auto: false },
                Msg::SetVirtualMain { on: true },
            ]
        ));
    }

    #[test]
    fn temporary_virtual_display_does_not_overwrite_headless_auto_pref() {
        let dir = std::env::temp_dir().join(format!("rc-vdisp-pref-{}", SecretKey::generate().public()));
        let (tx, mut events) = tokio::sync::mpsc::unbounded_channel();
        let inner = offline_inner_with_events(&dir, Some(tx));
        let dev_id = SecretKey::generate().public().to_string();
        inner.store.lock().unwrap().save_vdisplay_pref(&dev_id, |p| {
            p.has_auto = true;
            p.auto_mode = true;
        });

        // Temporary display creation does not stage or save headless preferences.
        let temp_mon = MonitorDesc {
            name: "TEMP".into(),
            id: "virtual-temp".into(),
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
            primary: false,
            rotation: 0,
            hz: 60,
            is_virtual: true,
            kind: rc_proto::proto::VDISP_KIND_TEMP,
            slot: 1,
            ..Default::default()
        };
        apply_vdisplay_monitors(&inner, 10, &[temp_mon]);
        let saved = inner.store.lock().unwrap().vdisplay_pref(&dev_id);
        assert!(saved.auto_mode && saved.has_auto);
        assert!(events.try_recv().is_err());

        // Pending custom auto-display stays uncommitted until host confirms a new Auto monitor.
        *inner.pending_vdisplay.lock().unwrap() = Some(PendingAutoVdisplay {
            session_token: 10,
            device_id: dev_id.clone(),
            known_virtual_ids: HashSet::from(["virtual-temp".to_string()]),
            mark_has_auto: true,
            auto_mode: false,
            custom_w: 1080,
            custom_h: 1920,
            custom_hz: 90,
        });
        // Unrelated monitor list or error leaves saved pref untouched.
        apply_vdisplay_monitors(&inner, 10, &[]);
        assert!(inner.store.lock().unwrap().vdisplay_pref(&dev_id).auto_mode);
        // Confirmed new Auto monitor persists the staged custom spec.
        let auto_mon = MonitorDesc {
            name: "AUTO".into(),
            id: "virtual-auto".into(),
            x: 0,
            y: 0,
            width: 1080,
            height: 1920,
            primary: false,
            rotation: 0,
            hz: 90,
            is_virtual: true,
            kind: VDISP_KIND_AUTO,
            slot: 2,
            ..Default::default()
        };
        apply_vdisplay_monitors(&inner, 10, &[auto_mon]);
        let committed = inner.store.lock().unwrap().vdisplay_pref(&dev_id);
        assert!(committed.has_auto && !committed.auto_mode);
        assert_eq!((committed.custom_w, committed.custom_h, committed.custom_hz), (1080, 1920, 90));
        assert_eq!(events.try_recv().unwrap(), ("vdisplay_pref", serde_json::to_string(&committed).unwrap()));
        assert!(events.try_recv().is_err());

        // The next Hello sees a confirmed selection even before the worker runs.
        inner.confirmed_display_writes.lock().unwrap().insert(dev_id.clone(), (1, "B".into()));
        inner.session_gen.store(2, Ordering::SeqCst); // A subsequent disconnect/reconnect.
        {
            let st = inner.store.lock().unwrap();
            assert!(st.vdisplay_pref(&dev_id).last_display_id.is_empty());
            assert_eq!(current_vdisplay_pref(&inner, &st, &dev_id).last_display_id, "B");
        }
        assert!(save_active_display(&inner, &dev_id, 2, "A", || true).is_none());
        // A newer choice for the same host supersedes an older worker, without losing
        // a separate accepted choice for another host.
        let other = SecretKey::generate().public().to_string();
        {
            let mut writes = inner.confirmed_display_writes.lock().unwrap();
            writes.insert(dev_id.clone(), (2, "C".into()));
            writes.insert(other.clone(), (3, "X".into()));
        }
        assert!(save_confirmed_display(&inner, &dev_id, 1).is_none());
        let saved = save_confirmed_display(&inner, &dev_id, 2).unwrap();
        assert_eq!(saved.last_display_id, "C");
        assert!(saved.has_auto && !saved.auto_mode);
        assert_eq!(save_confirmed_display(&inner, &other, 3).unwrap().last_display_id, "X");
        assert!(inner.confirmed_display_writes.lock().unwrap().is_empty());
        let (_, reloaded) = Store::load(&dir).unwrap();
        assert_eq!(reloaded.vdisplay_pref(&dev_id).last_display_id, "C");
        assert_eq!(reloaded.vdisplay_pref(&other).last_display_id, "X");
        let _ = std::fs::remove_dir_all(&dir);
    }

    pub(super) fn offline_inner(dir: &std::path::Path) -> Arc<Inner> {
        offline_inner_with_events(dir, None)
    }

    pub(super) fn offline_inner_with_events(
        dir: &std::path::Path,
        events: Option<tokio::sync::mpsc::UnboundedSender<(&'static str, String)>>,
    ) -> Arc<Inner> {
        struct NoopCb(Option<tokio::sync::mpsc::UnboundedSender<(&'static str, String)>>);
        impl Callback for NoopCb {
            fn on_file_pending(&self, json: &str) {
                if let Some(tx) = &self.0 { let _ = tx.send(("pending", json.to_owned())); }
            }
            fn on_file_transfers_updated(&self, json: &str) {
                if let Some(tx) = &self.0 { let _ = tx.send(("jobs", json.to_owned())); }
            }
            fn on_devices_updated(&self, json: &str) {
                if let Some(tx) = &self.0 { let _ = tx.send(("devices", json.to_owned())); }
            }
            fn on_session_state(&self, _: u64, _: &str, _: &str) {}
            fn on_stream_info(&self, _: u64, _: i32, _: i32, _: &str, _: i32, _: i32, _: bool) {}
            fn on_monitors(&self, _: u64, _: &str, _: i32) {}
            fn on_windows(&self, _: u64, _: &str) {}
            fn on_app_icon(&self, _: u64, _: &str, _: &[u8]) {}
            fn on_window_thumb(&self, _: u64, _: u64, _: &[u8]) {}
            fn on_stats(&self, _: u64, _: i32, _: i32, _: i32, path: &str) {
                if let Some(tx) = &self.0 { let _ = tx.send(("stats", path.to_owned())); }
            }
            fn on_hint(&self, _: u64, _: i32, _: &str) {}
            fn on_notice(&self, token: u64, message: &str) {
                if token == 0 && let Some(tx) = &self.0 { let _ = tx.send(("notice", message.to_owned())); }
            }
            fn on_cursor_shape(&self, _: u64, _: i32, _: i32, _: i32, _: i32, _: i32, _: i32, _: i32, _: &[u8]) {}
            fn on_cursor_use(&self, _: u64, _: i32) {}
            fn on_cursor_hidden(&self, _: u64) {}
            fn on_cursor_meta(&self, _: u64, _: i32) {}
            fn on_cursor_pos(&self, _: u64, _: bool, _: i32, _: i32) {}
            fn on_vdriver_status(&self, _: u64, _: i32, _: &str) {}
            fn on_vdisplay_error(&self, _: u64, _: &str) {}
            fn on_vdisplay_pref(&self, _: u64, json: &str) {
                if let Some(tx) = &self.0 { let _ = tx.send(("vdisplay_pref", json.to_owned())); }
            }
            fn on_audio_state(&self, _: u64, _: &str) {}
            fn on_audio_pcm(&self, _: u64, _: i32, _: i32, _: &[u8]) {}
            fn on_route_changed(&self, _: u64, _: bool) {}
            fn on_video_frame(&self, _: u64, _: i32, _: bool, _: i32, _: i32, _: i64, _: u32, _: u32, _: &[u8]) {}
        }

        let (secret, store) = Store::load(dir).unwrap();
        Arc::new(Inner {
            et_room: watch::channel(None).0, et_ports: SharedRoomPorts::default(),
            secret: secret.clone(),
            me: secret.public(),
            device_name: Mutex::new("Tablet".into()),
            self_form: AtomicU8::new(FORM_TABLET),
            network_gen: AtomicU64::new(0),
            last_lan_ifaces: Mutex::new(None),
            store: Mutex::new(store),
            relay_active: Mutex::new(BTreeMap::new()),
            fallback: AtomicBool::new(false),
            endpoint: Mutex::new(None),
            rebuild_lock: tokio::sync::Mutex::new(()),
            peers: Mutex::new(BTreeMap::new()),
            broadcasts: Mutex::new(Vec::new()),
            session: Mutex::new(None),
            session_gen: AtomicU64::new(0),
            app_state: Mutex::default(),
            hevc_supported: AtomicBool::new(true),
            known_virtual_ids: Mutex::new(HashSet::new()),
            can_physical_off: AtomicBool::new(false),
            pending_vdisplay: Mutex::new(None),
            display_save_revision: AtomicU64::new(0),
            confirmed_display_writes: Mutex::new(BTreeMap::new()),
            session_monitor_dpi: Mutex::new(BTreeMap::new()),
            audio: Mutex::new(AudioEngineState::default()),
            audio_runtime: Arc::new(AudioRuntime::new(false, 100)),
            clipboard: Arc::new(Mutex::new(ClipboardSessionState::default())),
            cb: Arc::new(NoopCb(events)),
            detoured: AtomicBool::new(false),
            dns_gen: AtomicU64::new(0),
            desktop: watch::channel(None).0,
            devices_dispatch: Mutex::default(),
            fallback_wake: Notify::new(),
            relay_changes: watch::channel(()).0,
            bg_tx: watch::channel(false).0,
            background_gen: AtomicU64::new(0),
            guests_wake: Arc::new(Notify::new()),
            file_manager: Arc::new(files::FileManager::new(dir.join("RemoteControl"))),
        })
    }

    #[tokio::test]
    async fn mobile_meet_hi_is_refused_and_does_not_trigger_ask_in() {
        let dir = std::env::temp_dir().join(format!("rc-mobile-hi-{}", SecretKey::generate().public()));
        let inner = offline_inner(&dir);
        let server_ep = Endpoint::builder(iroh::endpoint::presets::Minimal)
            .alpns(vec![MEET_ALPN.to_vec()])
            .relay_mode(iroh::RelayMode::Disabled)
            .bind()
            .await
            .unwrap();
        let client_ep = Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled)
            .bind()
            .await
            .unwrap();
        let client_id = client_ep.id();
        let port = server_ep
            .bound_sockets()
            .into_iter()
            .find(|addr| addr.is_ipv4())
            .unwrap()
            .port();
        let server_addr = iroh::EndpointAddr::new(server_ep.id())
            .with_ip_addr(SocketAddr::from(([127, 0, 0, 1], port)));
        let (server_conn, client_conn) = tokio::join!(
            async { server_ep.accept().await.unwrap().await.unwrap() },
            client_ep.connect(server_addr, MEET_ALPN),
        );
        let _client_conn = client_conn.unwrap();

        let reply = on_hi(
            &inner,
            client_id,
            &server_conn,
            "OtherPhone".into(),
            String::new(),
            EVENT_REMEMBER,
            PLATFORM_ANDROID,
            rc_proto::proto::FORM_PHONE,
            false,
        );
        assert!(matches!(reply, Msg::MeetRefuse { reason: REFUSE_UNKNOWN }));
        assert!(inner.peers.lock().unwrap().get(&client_id).is_none());

        server_ep.close().await;
        client_ep.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
