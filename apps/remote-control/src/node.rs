//! The node: this computer on the network. It owns the one endpoint with
//! the device key and keeps everything about other devices: the device list,
//! the devices met this run (on the LAN or with a connection code),
//! connection codes, LAN discovery, and who may control this computer (with
//! the confirmation popup). Without the service the lobby runs it in its own
//! process; with the service the service's helper runs it and the lobby
//! talks to it over a pipe (`ipc`). Either way the lobby only uses
//! `request`: a line of text in, a text answer out.
//!
//! Each device with a card gets a task (`peer_loop`) that keeps a meet
//! connection to it, says hello, and keeps its status: online with the
//! round trip and the kind of way, offline, or "cannot get through" (only a
//! public relay after 10 s, so no video could flow).
//!
//! With an own relay, the node also keeps this computer's part of the
//! relay's roster: who may use the relay to reach it (`guests_loop`), and
//! its connection codes not used yet (invites). A code then points at the
//! own relay; a new device brings the code's token there first (`meet` in
//! `rc_relay::client`), and the relay lets the two reach each other until
//! this computer puts it on the guest list. The new device does not make
//! the relay its home. When no own relay answers for a while, the public
//! relays help instead, if allowed (`fallback_loop`).
//!
//! A computer with no own relay in use stays at the self-hosted relay of
//! each device online there (`keep_loop`), so that device can reach it
//! through its relay when no direct way works; the relay is still not its
//! home and not told to others.
//!
//! A relay is this computer's own once it joined it with one of the relay's
//! codes; nothing hands a relay on to other computers.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use std::collections::HashMap;
use anyhow::{Context, Result, anyhow, bail};
use iroh::{Endpoint, EndpointId, RelayConfig, RelayUrl, SecretKey, Watcher, endpoint::Connection};
use rc_ident::{
    batch_code::BatchCode,
    conn_code::{ConnCode, Find},
    relay_code::RelayCode,
};
use rc_relay::api::{Guest, Invite, Kind as GuestKind, Refusal};
use tokio::sync::{Notify, watch};

use crate::{
    consent::{self, Answer, Kind},
    ctlbar, desktop, discovery, host, ident, log, meet, net,
    net::PathKind,
    pipeline::PipeConfig,
    proto::{self, Msg, read_msg},
    store::{self, Settings, Store, clean, relay_urls, url_list},
    term,
};

pub struct Options {
    pub key: PathBuf,
    /// In the service's helper: the lobby window is another process that
    /// may be closed (see `lobby_open`).
    pub service: bool,
    /// Put in the device list as "my computer" (tests).
    pub allow: Vec<EndpointId>,
    /// Answer LAN discovery and look for devices on the LAN.
    pub lan: bool,
    pub pipe: PipeConfig,
    /// Own the SudoVDA virtual display manager (true for helper/lobby/host; false for short-lived CLI/tests).
    pub manage_vdisplays: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Met {
    Lan,
    Code,
}

/// A request to remember each other (`devices-and-relay.md` 3.3), until
/// the other side answers or one of the two windows closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    None,
    /// This computer asked; waiting for the other side.
    Out,
    /// The other side asked; waiting for this computer's user.
    In,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Checking,
    Online { rtt_ms: f64, path: PathKind },
    Offline,
    /// Only a public relay between the two: they meet, but no video can flow.
    Unreachable,
    Refused(u8),
}

/// Smooth samples only while the same path stays selected on this meet
/// connection. Zero in the snapshot means "no RTT measurement".
#[derive(Default)]
struct MeetRtt {
    route: Option<(iroh::endpoint::PathId, PathKind)>,
    filter: net::FastRtt,
}

impl MeetRtt {
    fn reset(&mut self) {
        self.route = None;
        self.filter.reset();
    }

    fn sample(&mut self, sample: Option<(iroh::endpoint::PathId, PathKind, f64)>) -> (PathKind, f64) {
        let Some((id, kind, ms)) = sample else {
            self.reset();
            return (PathKind::None, 0.0);
        };
        if !ms.is_finite() || ms <= 0.0 {
            self.reset();
            return (kind, 0.0);
        }
        if self.route != Some((id, kind)) {
            self.filter.reset();
            self.route = Some((id, kind));
        }
        (kind, self.filter.push(ms))
    }
}

struct Peer {
    /// What it calls itself.
    name: String,
    /// Met this run, so known while the lobby is open even if not listed.
    met: Option<Met>,
    lan: Option<(SocketAddr, Instant)>,
    code_addrs: Vec<SocketAddr>,
    /// The token of its connection code, which this computer redeems.
    token: Option<[u8; 8]>,
    /// The other side's own relay its connection code points at, where the
    /// token is still to be brought (see the module comment).
    invite: Option<Vec<RelayUrl>>,
    /// Where it said it is reachable: its home relay's addresses.
    home: Vec<RelayUrl>,
    /// The direct address it was last connected at, either way: tried too,
    /// e.g. after this computer's endpoint changed ports (`renew`).
    reached_at: Option<SocketAddr>,
    /// Remote hints from a saved peer's current authenticated Meet, never written to Store.
    wan_hints: Option<MeetWanHints>,
    // Observed on independent viewer sockets, not validated by this node.
    view_hints: Vec<(SocketAddr, Instant)>,
    status: Status,
    rtt_filter: MeetRtt,
    /// When the current meet connection came up.
    since: Option<Instant>,
    conn: Option<Connection>,
    wake: Arc<Notify>,
    running: bool,
    ask: Ask,
    /// Its request was refused here; the next hello or welcome says so.
    say_no: bool,
    /// A second meet connection to it, over its self-hosted relay (`keep_loop`).
    keeper: Option<Keeper>,
    /// No new keeper before this: one is on its way, or the last one failed.
    keep_after: Option<Instant>,
    keep_wait: Duration,
    /// Bumped when a freshly pasted code supplies new addresses/relay/token so
    /// an in-flight dial or stale connection is dropped and redialed at once.
    redial: u64,
    /// It said it is a mobile device (phone or tablet) in its last hello or welcome.
    phone: bool,
    /// Hardware form factor (`proto::FORM_*`), from hello/welcome or LAN discovery.
    form: u8,
    /// App version reported in the peer's last hello or welcome (empty for older peers).
    version: String,
    /// When its newest own meet connection to this computer was welcomed:
    /// one later than the last answer on this computer's connection means it
    /// may have given that one up (`talk`).
    called: Option<Instant>,
    /// Last time we redialed a public-only lobby connection to move onto the
    /// peer's self-hosted relay.
    last_relay_upgrade: Option<Instant>,
    /// Last time LAN discovery kicked `peer_loop` to upgrade a relay-only
    /// (e.g. incoming server-side) lobby connection onto LAN direct.
    last_lan_upgrade: Option<Instant>,
}

/// A meet connection that only holds a path through a device's self-hosted
/// relay (it says no hello), so this computer stays at that relay.
struct Keeper {
    conn: Connection,
    /// The relay's addresses it was opened for.
    relay: Vec<RelayUrl>,
    since: Instant,
    /// Its path through the relay came up.
    held: bool,
}

impl Peer {
    fn new() -> Peer {
        Peer {
            name: String::new(),
            met: None,
            lan: None,
            code_addrs: Vec::new(),
            token: None,
            invite: None,
            home: Vec::new(),
            reached_at: None,
            wan_hints: None,
            view_hints: Vec::new(),
            status: Status::Checking,
            rtt_filter: MeetRtt::default(),
            since: None,
            conn: None,
            wake: Arc::new(Notify::new()),
            running: false,
            ask: Ask::None,
            say_no: false,
            keeper: None,
            keep_after: None,
            keep_wait: KEEP_WAIT,
            redial: 0,
            phone: false,
            form: proto::FORM_UNKNOWN,
            version: String::new(),
            called: None,
            last_relay_upgrade: None,
            last_lan_upgrade: None,
        }
    }

    fn on_lan(&self) -> bool {
        self.lan.is_some_and(|(_, t)| t.elapsed() < LAN_FORGET)
    }

    fn on_lan_conn(&self) -> bool {
        self.conn.as_ref().is_some_and(is_lan_conn)
    }

    fn lan_active(&self) -> bool {
        self.on_lan() || self.on_lan_conn()
    }
}

// Refreshed by the normal ten-second hello. A stale or replaced Meet is never a source.
const MEET_WAN_HINT_TTL: Duration = Duration::from_secs(30);
pub(crate) const VIEW_HINT_TTL: Duration = Duration::from_secs(120);

struct MeetWanHints {
    source: iroh::endpoint::WeakConnectionHandle,
    received: Instant,
    last_probe: Option<(Instant, Vec<SocketAddr>)>,
    addrs: Vec<SocketAddr>,
}

fn public_wan_socket(a: SocketAddr) -> bool {
    a.port() != 0 && match a {
        SocketAddr::V4(sa) => {
            let ip = sa.ip();
            !ip.is_private() && !ip.is_loopback() && !ip.is_link_local() && !ip.is_documentation()
                && !matches!(ip.octets(), [0 | 224..=255, ..] | [100, 64..=127, ..] | [192, 0, 0, _]
                    | [192, 88, 99, _] | [198, 18..=19, ..])
        }
        SocketAddr::V6(sa) => {
            let s = sa.ip().segments();
            sa.scope_id() == 0 && net::is_public_v6(sa.ip())
                && !matches!((s[0], s[1]), (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff))
        }
    }
}

fn bounded_wan_candidates(addrs: impl IntoIterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    let mut out = Vec::new();
    for a in addrs {
        if public_wan_socket(a) && !out.contains(&a) {
            out.push(a);
            if out.len() == proto::MAX_MEET_WAN_CANDIDATES { break; }
        }
    }
    out
}

fn fresh_wan_hints<'a>(st: &'a St, id: &EndpointId) -> Option<&'a [SocketAddr]> {
    let d = st.store.get(id).filter(|d| !d.tell)?;
    let p = st.peers.get(id)?;
    let h = p.wan_hints.as_ref()?;
    let active = p.conn.as_ref()?;
    let source = h.source.upgrade()?;
    (h.received.elapsed() < MEET_WAN_HINT_TTL && source.stable_id() == active.stable_id()
        && active.remote_id() == *id && active.close_reason().is_none()
        && h.addrs.iter().all(|a| d.addrs.iter().any(|s| s.ip() == a.ip())))
        .then_some(h.addrs.as_slice())
}

fn is_lan_conn(c: &Connection) -> bool {
    c.close_reason().is_none() && net::lan_addr(c).is_some()
}

struct Issued {
    token: [u8; 8],
    text: String,
    made: Instant,
    /// Unix seconds; told to the own relays.
    expires: u64,
    /// The device that used it; only that one may use it again.
    by: Option<EndpointId>,
}

impl Issued {
    fn expired(&self) -> bool {
        self.by.is_none() && self.made.elapsed() > CODE_LIFETIME
    }
}

/// A device controlling this computer: desktop sessions, shells, commands,
/// file copies, all under one permission and one bar. It ends when the last
/// one does; after a command or copy only once nothing more came for
/// `LINGER`, so an agent's commands one after another ask once.
struct Hosting {
    id: EndpointId,
    name: String,
    _bar: ctlbar::Bar,
    uses: u32,
    idle_since: Option<Instant>,
    /// 【断开】 was clicked: it ends as soon as nothing is running.
    cut: Arc<std::sync::atomic::AtomicBool>,
}

const LINGER: Duration = Duration::from_secs(60);

struct St {
    settings: Settings,
    store: Store,
    peers: BTreeMap<EndpointId, Peer>,
    codes: Vec<Issued>,
    batch: Option<crate::batch::ActiveBatch>,
    pending_enrolls: crate::batch::PendingEnrolls,
    /// The confirmation popup is up, for this device.
    asking: Option<String>,
    hosting: Option<Hosting>,
    /// Service mode: when the lobby last asked for a snapshot.
    lobby_seen: Option<Instant>,
    lobby_window: Option<String>,
    /// A lobby window that said it closes: its last snapshots do not count.
    closed_window: Option<String>,
    /// `lobby_open` as last acted on (`lobby_check`).
    lobby_was_open: bool,
    notice: Option<(u64, String)>,
    notice_seq: u64,
    /// Made "my computer" while no service is installed: suggest installing it.
    suggest: Option<String>,
    /// Per-relay outcome of the last guest-list send: true = ok, false = fail
    /// (by the relay's first address).
    relay_ok: BTreeMap<String, bool>,
    /// Per own relay (by its first address): whether it answered its last probe
    /// (`relay_watch_loop`): its round trip in ms, None when it did not answer.
    /// Missing: not probed yet.
    relay_up: BTreeMap<String, Option<u32>>,
    /// Active reachable address for each multi-address own relay group (keyed
    /// by `g[0].to_string()`), so when `g[0]` (e.g. IPv6) fails we fail over to
    /// a working alternate address (e.g. `g[1]` IPv4) while keeping one
    /// endpoint connection per relay.
    relay_active: BTreeMap<String, RelayUrl>,
    /// Active hosting authorization carried across service handoff.
    handoff_host: Option<(EndpointId, String, Instant)>,
}

struct Shared {
    opts: Options,
    pending_update: tokio::sync::Semaphore,
    secret: SecretKey,
    me: EndpointId,
    /// Replaced when IPv6 comes or goes (`renew`); see `ep()`.
    ep: std::sync::RwLock<Endpoint>,
    /// What `net::ipv6_detour` said when the endpoint was made.
    detoured: std::sync::atomic::AtomicBool,
    /// Meet connections open in either direction, to say goodbye on.
    meets: Mutex<Vec<Connection>>,
    lan_visibility: watch::Sender<bool>,
    st: Mutex<St>,
    repaint: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    rt: tokio::runtime::Handle,
    lock: Mutex<Option<net::IdLock>>,
    /// `Node::stop` was called: every loop ends.
    stopped: std::sync::atomic::AtomicBool,
    /// Going away: temporary devices are off the relay's guest list.
    leaving: std::sync::atomic::AtomicBool,
    /// One guest list on its way to the relay at a time, in order.
    sending_guests: tokio::sync::Mutex<()>,
    /// Something changed: `guests_loop` looks at once.
    guests_wake: Notify,
    /// The own relays whose watch asked for the guest list (`guests_loop`
    /// sends it even when unchanged).
    resync: Mutex<BTreeSet<Vec<RelayUrl>>>,
    /// The own relays with a watch open: they say when to send the guest
    /// list; the others get it every `GUEST_SYNC_EVERY` to hear of kicks.
    watching: Mutex<BTreeSet<Vec<RelayUrl>>>,
    /// No own relay answers: the public relays are in the endpoint's map.
    fallback: std::sync::atomic::AtomicBool,
    /// Wakes `fallback_loop` to probe the relays now (re-test, relay list changed).
    fallback_wake: Notify,
    /// Host virtual display manager (present when `opts.manage_vdisplays` is true).
    vdisplay: Option<crate::vdisplay::VirtualDisplayManager>,
    /// Host privacy screen controller (exclusive virtual display + physical displays off).
    privacy: crate::privacy::PrivacyController,
    /// Local loopback proxy for pooled `rc/term/1` CLI connections (`(addr, token)`).
    term_proxy: Mutex<Option<(SocketAddr, [u8; 32])>>,
    /// Pooled outbound `rc/term/1` QUIC connections keyed by target device, with last-used timestamp.
    term_pool: Arc<tokio::sync::Mutex<HashMap<EndpointId, (Connection, Instant)>>>,
}

#[derive(Clone)]
pub struct Node {
    sh: Arc<Shared>,
}

const DISCOVERY_EVERY: Duration = Duration::from_secs(2);
/// A device not seen on the LAN for this long loses its LAN card (if not listed).
const LAN_FORGET: Duration = Duration::from_secs(10);
/// How often the status of a connected device is refreshed.
const STATUS_EVERY: Duration = Duration::from_secs(2);
/// A connected device is said hello to again every this many `STATUS_EVERY`.
const HELLO_AGAIN: u32 = 5;
/// A LAN-only temporary peer is probed more often with a shorter wait so a
/// silent disconnect on the LAN is detected in ~4-6 s instead of ~10-15 s.
const LAN_HELLO_AGAIN: u32 = 2;
const LAN_ASK_WAIT: Duration = Duration::from_secs(2);
/// After it refused this computer, a device is tried again this much later.
const REFIND_EVERY: Duration = Duration::from_secs(15);
/// A device that is not connected is tried again `REDIAL_FIRST` after the
/// first failed try, twice as long after each one more, up to `REDIAL_CAP`
/// (`redial_wait`). Any wake-up (another network, the device on the LAN or
/// calling in, a retry, the lobby window opening) starts over.
const REDIAL_FIRST: Duration = Duration::from_secs(4);
const REDIAL_CAP: Duration = Duration::from_secs(120);
/// A deleted device that was not told yet is tried this many times per run.
const FORGOTTEN_TRIES: u32 = 2;
/// At start, the devices are tried this far apart, not all at once.
const START_STAGGER: Duration = Duration::from_millis(250);
/// Hello on a connection while the device has a newer one to this computer:
/// this long for the answer before the newer one shows the card.
const RIVAL_ASK_WAIT: Duration = Duration::from_secs(2);
/// An incoming connection's path is logged once selected, or after this.
const PATH_LOG_WAIT: Duration = Duration::from_secs(1);
/// Going away: guest lists and codes on the own relays get this long, and
/// everything including the endpoint's close `GOODBYE_BUDGET` (the service
/// kills its helper 3 s after asking it to stop).
const GOODBYE_RELAYS_WAIT: Duration = Duration::from_millis(1000);
const GOODBYE_BUDGET: Duration = Duration::from_millis(2500);
/// Handing off: kept strictly below `goaway::GRACE` (2 s) and `service::STOP_WAIT`
/// (3 s) so `WM_ENDSESSION` logoff handoffs finish before Windows terminates the helper.
const HANDOFF_CLOSE_WAIT: Duration = Duration::from_millis(1500);
const CONNECT_WAIT: Duration = Duration::from_secs(10);
/// Connected only through a public relay for this long: "cannot get through".
const UNREACHABLE_AFTER: Duration = Duration::from_secs(10);
/// Connected only through a public relay while the peer has a self-hosted relay:
/// give direct hole-punching this long before redialing over the peer's relay.
const RELAY_UPGRADE_AFTER: Duration = Duration::from_secs(3);
/// Cooldown before upgrading a public-only lobby connection to the peer's
/// self-hosted relay.
const RELAY_UPGRADE_COOLDOWN: Duration = Duration::from_secs(20);
/// Cooldown before LAN discovery wakes `peer_loop` again to upgrade a
/// relay-only / server-side lobby connection onto LAN direct.
const LAN_UPGRADE_COOLDOWN: Duration = Duration::from_secs(20);
const CODE_LIFETIME: Duration = Duration::from_secs(3600);
/// Expired codes are kept this long to tell their users so.
const CODE_KEEP: Duration = Duration::from_secs(24 * 3600);
const ASK_WAIT: Duration = Duration::from_secs(30);
/// Service mode: the lobby polls several times a second; this long without
/// a poll, its window is closed.
const LOBBY_GONE: Duration = Duration::from_secs(4);
/// No own relay connected for this long: the public relays help (if allowed).
const FALLBACK_AFTER: Duration = Duration::from_secs(10);
/// How often each own relay is asked for its round trip (`fallback_loop`),
/// and how long it has to answer.
const RELAY_PROBE_EVERY: Duration = Duration::from_secs(5);
const RELAY_PROBE_WAIT: Duration = Duration::from_secs(3);
/// How often `keep_loop` looks at the devices.
const KEEP_EVERY: Duration = Duration::from_secs(5);
/// A new connection gets this long for its path through the relay to come up.
const KEEP_OPEN: Duration = Duration::from_secs(10);
/// After a keeper that did not get through, the next one waits this long,
/// twice as long after each one more, up to `KEEP_WAIT_MAX`.
const KEEP_WAIT: Duration = Duration::from_secs(15);
const KEEP_WAIT_MAX: Duration = Duration::from_secs(300);

/// Whether a lobby connection stuck on a public relay without a direct path
/// should upgrade onto the peer's self-hosted relay (after giving direct
/// hole-punching `RELAY_UPGRADE_AFTER` = 3 s).
fn should_upgrade_public_relay(
    kind: PathKind,
    has_direct: bool,
    elapsed: Duration,
    peer_has_self_hosted: bool,
    cooldown_ok: bool,
) -> bool {
    kind == PathKind::Public
        && !has_direct
        && peer_has_self_hosted
        && cooldown_ok
        && elapsed >= RELAY_UPGRADE_AFTER
}

/// Wait before the next try after `fails` failed tries in a row: 4, 8, 16,
/// 32, 64, then 120 s.
fn redial_wait(fails: u32) -> Duration {
    REDIAL_FIRST.saturating_mul(1 << fails.saturating_sub(1).min(16)).min(REDIAL_CAP)
}

fn short(id: &EndpointId) -> String {
    format!("{} {}", crate::i18n::tr("设备", "Device"), &id.to_string()[..6])
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex8(s: &str) -> Option<[u8; 8]> {
    let s = s.trim();
    if s.len() != 16 {
        return None;
    }
    let mut out = [0u8; 8];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// The own relay `url` is an address of.
fn group_of<'a>(s: &'a Settings, url: &RelayUrl) -> Option<&'a Vec<RelayUrl>> {
    s.relays.iter().find(|g| g.contains(url))
}

/// `group` with `first` first.
fn first_of(group: &[RelayUrl], first: &RelayUrl) -> Vec<RelayUrl> {
    let mut v = vec![first.clone()];
    v.extend(group.iter().filter(|u| *u != first).cloned());
    v
}

/// The address currently used for relay group `g`: the last reachable
/// override from `relay_watch_loop` if still in `g`, else `g[0]`.
fn active_url(g: &[RelayUrl], active: &BTreeMap<String, RelayUrl>) -> Option<RelayUrl> {
    let key = g.first()?.to_string();
    if let Some(u) = active.get(&key)
        && g.contains(u)
    {
        return Some(u.clone());
    }
    g.first().cloned()
}

/// The own relays the endpoint stays connected to: every one, at its active
/// reachable address (one connection per relay: a second one from the same key
/// would push the first off). Others reach this computer through any of them.
fn own_map(s: &Settings, active: &BTreeMap<String, RelayUrl>) -> Option<Vec<RelayUrl>> {
    let v: Vec<RelayUrl> = s.relays.iter().filter_map(|g| active_url(g, active)).collect();
    (!v.is_empty()).then_some(v)
}

/// The primary relay, if one is set: the first of the list.
fn primary_of(s: &Settings) -> Option<&Vec<RelayUrl>> {
    s.relays.first().filter(|_| s.primary)
}

/// Every own relay gets the guest list (`guests_loop`), and the endpoint is
/// at all of them.
fn relays_of(s: &Settings, active: &BTreeMap<String, RelayUrl>) -> net::Relays {
    net::Relays { own: own_map(s, active).unwrap_or_default(), public: s.public_relays, theirs: Vec::new(), token: None, keep: true }
}

/// The relays in the endpoint's map for `r` (public fallback aside).
fn map_urls(r: &net::Relays) -> Vec<RelayUrl> {
    if !r.own.is_empty() {
        r.own.clone()
    } else if r.public {
        net::public_relays()
    } else {
        Vec::new()
    }
}

/// Up to three addresses for a connection code (`target-plan` 4.3): public
/// IPv6 first, then the IPv4 of a network with a default gateway, then
/// other IPv4 (virtual LANs); never loopback, link-local, temporary IPv6 or
/// networks that only reach virtual machines on this computer.
fn code_addrs(ep: &Endpoint) -> Vec<SocketAddr> {
    let socks = ep.bound_sockets();
    let port4 = socks.iter().find(|a| a.is_ipv4()).map(|a| a.port());
    let port6 = socks.iter().find(|a| a.is_ipv6()).map(|a| a.port());
    let (mut v6, mut gw4, mut other4) = (Vec::new(), Vec::new(), Vec::new());
    for i in netdev::get_interfaces() {
        if !i.is_up() || i.is_loopback() {
            continue;
        }
        let label = format!("{} {} {}", i.name, i.friendly_name.clone().unwrap_or_default(), i.description.clone().unwrap_or_default())
            .to_lowercase();
        if ["vethernet", "wsl", "hyper-v", "vmware", "virtualbox", "docker"].iter().any(|k| label.contains(k)) {
            continue;
        }
        if let Some(p) = port6 {
            let global = i.ipv6.iter().zip(i.ipv6_addr_flags.iter().map(Some).chain(std::iter::repeat(None))).find(|(n, f)| {
                let a = n.addr();
                (a.segments()[0] & 0xe000) == 0x2000 && f.is_none_or(|f| !f.temporary && !f.deprecated && !f.tentative)
            });
            if let Some((n, _)) = global {
                v6.push(SocketAddr::new(IpAddr::V6(n.addr()), p));
            }
        }
        if let Some(p) = port4
            && let Some(n) = i.ipv4.iter().find(|n| !n.addr().is_link_local() && !n.addr().is_loopback())
        {
            let a = SocketAddr::new(IpAddr::V4(n.addr()), p);
            if i.gateway.is_some() { gw4.push(a) } else { other4.push(a) }
        }
    }
    v6.into_iter().chain(gw4).chain(other4).take(rc_ident::conn_code::MAX_ADDRS).collect()
}

impl Shared {
    fn is_stopped(&self) -> bool {
        self.stopped.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn changed(&self) {
        self.guests_wake.notify_one();
        if let Some(f) = self.repaint.lock().unwrap().as_ref() {
            f();
        }
    }

    /// Whether the lobby window shows. Without a lobby that reports (the
    /// `host` command), it counts as open.
    fn lobby_open(&self, st: &St) -> bool {
        (!self.opts.service && st.lobby_window.is_none()) || st.lobby_seen.is_some_and(|t| t.elapsed() < LOBBY_GONE)
    }

    /// Opening the lobby does not opt in to automatic discovery of strangers.
    fn lan_open(&self, st: &St) -> bool {
        st.settings.lan_visible
    }

    /// Acts on the lobby window opening or closing (or going to the tray).
    fn lobby_check(&self, st: &mut St) -> bool {
        let open = self.lobby_open(st);
        if open == st.lobby_was_open {
            return false;
        }
        st.lobby_was_open = open;
        if open {
            log!("the lobby window is open");
            // Someone looks at the list: devices waiting to be tried again are tried now.
            for p in st.peers.values() {
                if p.conn.is_none() {
                    p.wake.notify_one();
                }
            }
        } else {
            log!("the lobby window closed: connection codes void, temporary devices forgotten");
            self.forget_strangers(st);
        }
        true
    }

    /// Codes void, temporary devices forgotten (`lobby_closed`), and their
    /// meet connections closed now, so their cards go at once over there.
    fn forget_strangers(&self, st: &mut St) {
        lobby_closed(st);
        for c in self.meets.lock().unwrap().iter() {
            let id = c.remote_id();
            let lan_kept = st.peers.get(&id).is_some_and(|p| p.met == Some(Met::Lan));
            if st.store.get(&id).is_none() && !lan_kept {
                c.close(0u32.into(), b"forgotten");
            }
        }
    }

    /// The endpoint now. Cheap: a handle.
    fn ep(&self) -> Endpoint {
        self.ep.read().unwrap().clone()
    }

    /// Keeps `conn` to close with a reason when this computer goes away.
    fn track(&self, conn: &Connection) {
        let mut m = self.meets.lock().unwrap();
        m.retain(|c| c.close_reason().is_none());
        m.push(conn.clone());
    }

    /// A live meet connection to `id` other than `conn`, the newest (the
    /// device called again, so it may have given `conn` up).
    fn rival(&self, id: &EndpointId, conn: &Connection) -> Option<Connection> {
        let m = self.meets.lock().unwrap();
        m.iter()
            .rev()
            .find(|c| c.remote_id() == *id && c.stable_id() != conn.stable_id() && c.close_reason().is_none())
            .cloned()
    }

    /// Closes every meet connection (keepers too) with `code`, so the other
    /// sides know at once and the endpoint's close does not wait for them.
    fn close_meets(&self, code: u32, reason: &[u8]) {
        for c in std::mem::take(&mut *self.meets.lock().unwrap()) {
            c.close(code.into(), reason);
        }
        for p in self.st.lock().unwrap().peers.values_mut() {
            if let Some(k) = p.keeper.take() {
                k.conn.close(code.into(), reason);
            }
            if let Some(c) = &p.conn {
                c.close(code.into(), reason);
            }
        }
    }

    /// Closes the endpoint, waiting at most `wait`: after the connections
    /// have said goodbye, iroh closes its relay connections.
    async fn close_endpoint(&self, wait: Duration) {
        let t = Instant::now();
        let ep = self.ep();
        match tokio::time::timeout(wait, ep.close()).await {
            Ok(()) => log!("endpoint closed in {} ms", t.elapsed().as_millis()),
            Err(_) => log!("endpoint not closed within {} ms: its relay connections may linger", wait.as_millis()),
        }
    }

    fn notice(&self, st: &mut St, text: impl Into<String>) {
        let t = text.into();
        log!("notice: {t}");
        st.notice_seq += 1;
        st.notice = Some((st.notice_seq, t));
    }

    fn save(&self, st: &mut St) {
        if let Err(e) = st.store.save() {
            log!("{e:#}");
            let prefix = crate::i18n::tr("设备列表保存失败：", "Failed to save device list: ");
            self.notice(st, format!("{prefix}{e:#}"));
        }
    }

    /// Whether `id` should have a card and a meet connection.
    fn wanted(&self, st: &St, id: &EndpointId) -> bool {
        if self.is_stopped() {
            return false;
        }
        if st.store.devices.iter().any(|d| d.id == *id) || st.pending_enrolls.entries.contains_key(id) {
            return true;
        }
        let Some(p) = st.peers.get(id) else { return false };
        match p.met {
            Some(Met::Code) => self.lobby_open(st),
            Some(Met::Lan) => self.lan_open(st) && p.lan_active(),
            None => false,
        }
    }

    /// The devices this computer lets use its own relay (`target-plan` 5.2):
    /// the device list (我的电脑 or 信任设备), and the devices met with a
    /// connection code while the lobby is open and the software is not going
    /// away (temporary: forgotten when the window closes).
    fn guests(&self, st: &St) -> Vec<Guest> {
        let mut m: BTreeMap<EndpointId, Guest> = st
            .store
            .listed()
            .map(|d| (d.id, Guest::new(d.id, d.name.clone(), if d.auto_accept { GuestKind::Mine } else { GuestKind::Trusted }).with_phone(d.phone).with_form(d.form)))
            .collect();
        if self.lobby_open(st) && !self.is_stopped() && !self.leaving.load(std::sync::atomic::Ordering::SeqCst) {
            for (id, p) in &st.peers {
                if p.met == Some(Met::Code) {
                    m.entry(*id).or_insert_with(|| Guest::new(*id, p.name.clone(), GuestKind::Temp).with_phone(p.phone).with_form(p.form));
                }
            }
        }
        m.into_values().collect()
    }

    /// Settings changed in `st` (the relays were `before`): saved, every
    /// device hears of it, and the endpoint uses the relays now in them.
    /// Another relay in use voids the connection codes not used yet: they
    /// point at where this computer no longer is.
    fn settings_changed(&self, st: &mut St, before: net::Relays) {
        let visible = self.lan_open(st);
        let toggled = self.lan_visibility.send_if_modified(|old| {
            if *old == visible { return false; }
            *old = visible;
            true
        });
        if toggled && !visible {
            let closed = clear_lan_discovery_peers(&mut st.peers, &st.store, &st.pending_enrolls);
            for conn in self.meets.lock().unwrap().iter() {
                if closed.contains(&conn.remote_id()) {
                    // This is only the lobby connection, not an authorized remote session.
                    conn.close(0u32.into(), b"lan discovery disabled");
                }
            }
        }
        if let Err(e) = st.settings.save(&store::settings_path(&self.opts.key)) {
            let prefix = crate::i18n::tr("设置保存失败：", "Failed to save settings: ");
            let msg = format!("{prefix}{e:#}");
            self.notice(st, msg);
        }
        for p in st.peers.values() {
            p.wake.notify_one();
        }
        st.relay_active.retain(|k, u| st.settings.relays.iter().any(|g| g.first().is_some_and(|f| f.to_string() == *k) && g.contains(u)));
        let after = relays_of(&st.settings, &st.relay_active);
        net::set_primary(primary_of(&st.settings).cloned().unwrap_or_default());
        let (old, new) = (map_urls(&before), map_urls(&after));
        if old.iter().any(|u| !new.contains(u)) {
            let n = st.codes.iter().filter(|c| c.by.is_none()).count();
            st.codes.retain(|c| c.by.is_some());
            if n > 0 {
                log!("a relay was removed: {n} connection code(s) not used yet are void");
            }
        }
        if before != after {
            let ep = self.ep();
            tokio::spawn(async move { apply_relays(&ep, &before, &after).await });
            self.fallback_wake.notify_one();
        }
    }

    /// The connection codes not used yet, for the own relays (none while
    /// the lobby is closed or the software is going away).
    fn invites(&self, st: &St) -> Vec<Invite> {
        if !self.lobby_open(st) || self.is_stopped() || self.leaving.load(std::sync::atomic::Ordering::SeqCst) {
            return Vec::new();
        }
        st.codes.iter().filter(|c| c.by.is_none() && !c.expired()).map(|c| Invite { token: c.token, expires: c.expires }).collect()
    }

    /// Replaces this computer's invites on `relay` (its addresses).
    async fn send_invites(&self, relay: &[RelayUrl], invites: &[Invite]) -> Result<()> {
        let _one = self.sending_guests.lock().await;
        rc_relay::client::set_invites(relay, &self.secret, &rc_relay::tls::ca(), invites).await.map_err(relay_error)?;
        log!("connection codes on {}: {} not used yet", relay[0], invites.len());
        Ok(())
    }

    /// Removes `id` from the device list or active temporary peers and tells
    /// it to forget this computer too.
    fn drop_guest(self: &Arc<Self>, id: EndpointId, why: &str) -> Result<bool> {
        let mut st = self.st.lock().unwrap();
        let cancelled = self.clear_pending(&mut st, &id)?;
        let deleted = if st.store.forget(&id) {
            log!("{why}: deleted {} from the device list", id.fmt_short());
            true
        } else if let Some(name) = st.peers.get(&id).filter(|p| p.met == Some(Met::Code)).map(|p| p.name.clone()) {
            // Kept as deleted until it knows, like a device of the list.
            st.store.add(id).name = name;
            st.store.forget(&id);
            log!("{why}: deleted {} (met with a code)", id.fmt_short());
            true
        } else {
            false
        };
        if deleted {
            self.save(&mut st);
            if let Some(p) = st.peers.get_mut(&id) {
                p.wan_hints = None;
                p.met = None;
                p.token = None;
                p.invite = None;
                p.ask = Ask::None;
                p.say_no = false;
                // A connection it opened: closed now, so it calls again, is
                // refused and drops its card. Over this computer's own
                // connection the woken task tells it instead.
                if let Some(c) = p.conn.take_if(|c| c.side().is_server()) {
                    c.close(0u32.into(), b"forgotten");
                    p.status = Status::Offline;
                    p.since = None;
                }
            }
            self.ensure(&mut st, id);
        }
        Ok(deleted || cancelled)
    }

    /// Replaces this computer's guest list on `relay` (its addresses),
    /// returning any guest IDs the relay kicked and asked this computer to drop.
    /// The error is the relay's own (a `Refusal`, see `relay_error`).
    async fn send_guests(&self, relay: &[RelayUrl], guests: &[Guest]) -> Result<Vec<EndpointId>> {
        let _one = self.sending_guests.lock().await;
        let dropped = rc_relay::client::set_guests(relay, &self.secret, &rc_relay::tls::ca(), guests).await?;
        log!("guest list on {}: {} device(s)", relay[0], guests.len());
        Ok(dropped)
    }

    /// Pushes the current connection codes to every own relay in parallel on
    /// the background runtime, without blocking `issue_code` or letting one
    /// unreachable relay stall the others. `guests_loop` still retries if any
    /// push fails.
    fn send_invites_now(self: &Arc<Self>) {
        let (groups, list) = {
            let st = self.st.lock().unwrap();
            (st.settings.relays.clone(), self.invites(&st))
        };
        for g in groups {
            let sh = self.clone();
            let list = list.clone();
            self.rt.spawn(async move {
                let r = tokio::time::timeout(Duration::from_secs(3), sh.send_invites(&g, &list)).await;
                if let Err(e) = r.unwrap_or_else(|_| Err(anyhow!("no answer within 3 s"))) {
                    log!("connection codes on {}: {e:#}", g[0]);
                }
            });
        }
    }

    /// Brings the token of `owner`'s connection code to the owner's relay,
    /// so the relay lets the two reach each other (see the module comment).
    /// Done once the relay answers; tried again with the next dial if not.
    async fn bring_code(&self, owner: EndpointId, relay: &[RelayUrl], token: [u8; 8], round: u32) {
        let ca = rc_relay::tls::ca();
        let name = self.st.lock().unwrap().settings.shown_name();
        let meet = rc_relay::client::meet(relay, &self.secret, &name, &ca, owner, token);
        let r = tokio::time::timeout(Duration::from_secs(5), meet).await.unwrap_or_else(|_| Err(anyhow!("no answer within 5 s")));
        let done = match r {
            Ok(()) => {
                log!("brought the connection code of {} to its relay {}", owner.fmt_short(), relay[0]);
                true
            }
            Err(e) if e.downcast_ref::<Refusal>().is_some() => {
                log!("the connection code of {} at its relay {}: {e:#}", owner.fmt_short(), relay[0]);
                true
            }
            Err(e) => {
                if round <= 1 {
                    log!("the connection code of {} at its relay {}: {e:#}", owner.fmt_short(), relay[0]);
                }
                false
            }
        };
        if done && let Some(p) = self.st.lock().unwrap().peers.get_mut(&owner) {
            p.invite = None;
        }
    }

    /// Where this computer is reachable now: its home relay, with the other
    /// addresses of the same own relay.
    /// Where others find this computer: every own relay (the one it is home
    /// at first, then the rest in list order), else the home relay (public).
    fn home_list(&self, st: &St) -> Vec<RelayUrl> {
        let home = net::home_relay(&self.ep());
        let own = &st.settings.relays;
        if own.is_empty() {
            return home.into_iter().collect();
        }
        let at = home.as_ref().and_then(|h| own.iter().position(|g| g.contains(h)));
        let mut v = Vec::new();
        match (at, home.as_ref()) {
            (Some(i), Some(h)) => v.extend(first_of(&own[i], h)),
            // At a public relay while no own one answers (`fallback_loop`).
            (None, Some(h)) => v.push(h.clone()),
            _ => {}
        }
        for (j, g) in own.iter().enumerate() {
            if Some(j) != at {
                v.extend(g.iter().cloned());
            }
        }
        v
    }

    /// Makes sure `id` has a peer entry and a running task.
    fn ensure(self: &Arc<Self>, st: &mut St, id: EndpointId) {
        self.ensure_after(st, id, Duration::ZERO);
    }

    /// `ensure`, a new task making its first try `delay` from now (or when woken).
    fn ensure_after(self: &Arc<Self>, st: &mut St, id: EndpointId, delay: Duration) {
        if id == self.me {
            return;
        }
        let p = st.peers.entry(id).or_insert_with(Peer::new);
        if !p.running {
            p.running = true;
            let wake = p.wake.clone();
            tokio::spawn(peer_loop(self.clone(), id, wake, delay));
        } else {
            p.wake.notify_one();
        }
    }

    fn shown_name(&self, st: &St, id: &EndpointId) -> String {
        if let Some(d) = st.store.get(id)
            && !d.name.is_empty()
        {
            return d.name.clone();
        }
        match st.peers.get(id) {
            Some(p) if !p.name.is_empty() => p.name.clone(),
            _ => short(id),
        }
    }

    /// Who an incoming connection is from, for the log: the device when the
    /// relay says or the address is one it was seen at, else the address.
    fn incoming_from(&self, addr: &iroh::endpoint::IncomingAddr) -> String {
        use iroh::endpoint::IncomingAddr;
        let st = self.st.lock().unwrap();
        match addr {
            IncomingAddr::Relay { url, endpoint_id } => {
                format!("{} ({}) via {url}", endpoint_id.fmt_short(), self.shown_name(&st, endpoint_id))
            }
            IncomingAddr::Ip(sa) => {
                let seen = |id: &EndpointId| {
                    st.peers.get(id).is_some_and(|p| {
                        p.lan.is_some_and(|(a, _)| a == *sa) || p.reached_at == Some(*sa) || p.code_addrs.contains(sa)
                    }) || st.store.get(id).is_some_and(|d| d.addrs.contains(sa))
                };
                let ids = st.peers.keys().chain(st.store.devices.iter().map(|d| &d.id));
                match ids.into_iter().find(|id| seen(id)) {
                    Some(id) => format!("{sa} ({}, {})", id.fmt_short(), self.shown_name(&st, id)),
                    None => sa.to_string(),
                }
            }
            other => format!("{other:?}"),
        }
    }

    /// Where to look for `id`: its addresses, and relays (its home, this
    /// computer's own relay, and the public ones every other round when its
    /// home is unknown or did not work; only every `net::PUBLIC_EVERY_SELF_HOSTED`
    /// rounds when its home is a self-hosted relay).
    fn dial_plan(&self, st: &St, id: &EndpointId, round: u32) -> (Vec<SocketAddr>, Vec<RelayUrl>) {
        let p = st.peers.get(id);
        let d = st.store.devices.iter().find(|d| d.id == *id);
        let pending = st.pending_enrolls.code(id);
        let mut addrs: Vec<SocketAddr> = pending.map(|c| c.addrs.clone()).unwrap_or_default();
        if let Some(p) = p {
            if let Some((a, _)) = p.lan.filter(|_| p.on_lan()) {
                addrs.push(a);
            }
            addrs.extend(p.reached_at);
            addrs.extend(p.code_addrs.iter().copied());
        }
        if let Some(d) = d {
            addrs.extend(d.addrs.iter().copied());
        }
        let mut seen = BTreeSet::new();
        addrs.retain(|a| seen.insert(*a));
        // A LAN-only temporary peer stays on the LAN; never dial it via relays.
        if pending.is_none() && d.is_none() && p.is_some_and(|p| p.met == Some(Met::Lan)) {
            addrs.retain(|a| net::is_lan(a.ip()));
            return (addrs, Vec::new());
        }
        let public_ok = st.settings.public_relays;
        let mut relays: Vec<RelayUrl> = Vec::new();
        if let Some(c) = pending {
            match &c.find {
                Find::Relay(urls) => relays.extend(urls.iter().filter(|u| public_ok || net::public_index(u).is_none()).cloned()),
                Find::Public(n) if public_ok => relays.extend(net::public_relay(*n)),
                _ => {}
            }
        }
        let home: Vec<RelayUrl> = match p.map(|p| &p.home).filter(|h| !h.is_empty()) {
            Some(h) => h.clone(),
            None => d.map(|d| d.relays.clone()).unwrap_or_default(),
        };
        relays.extend(home.iter().filter(|h| public_ok || net::public_index(h).is_none()).cloned());
        relays.extend(own_map(&st.settings, &st.relay_active).unwrap_or_default());
        if public_ok && net::public_round(&home, round) {
            relays.extend(net::public_relays());
        }
        let mut seen = BTreeSet::new();
        relays.retain(|r| seen.insert(r.to_string()));
        (addrs, relays)
    }

    /// Where `id` stands in this computer's device list, for its hello or
    /// welcome (`meet::EVENT_*`).
    fn wish(&self, st: &St, id: &EndpointId) -> u8 {
        let p = st.peers.get(id);
        if st.store.is_forgotten(id) {
            meet::EVENT_FORGET
        } else if st.store.get(id).is_some_and(|d| d.tell) {
            meet::EVENT_REMEMBER
        } else if st.store.get(id).is_some() {
            meet::EVENT_NONE
        } else if p.is_some_and(|p| p.say_no) {
            meet::EVENT_NO
        } else if p.is_some_and(|p| p.ask == Ask::Out) {
            meet::EVENT_ASK
        } else {
            meet::EVENT_NONE
        }
    }

    /// `id` and this computer remember each other now: in the device list as
    /// a trusted device. `tell`: it does not list this computer yet.
    fn befriend(self: &Arc<Self>, st: &mut St, id: EndpointId, tell: bool) {
        let name = st.peers.get(&id).map(|p| p.name.clone()).unwrap_or_default();
        let phone = st.peers.get(&id).map(|p| p.phone);
        let form = st.peers.get(&id).map(|p| p.form).unwrap_or(proto::FORM_UNKNOWN);
        let d = st.store.add(id);
        if d.name.is_empty() {
            d.name = name;
        }
        if let Some(phone) = phone {
            d.phone = phone;
        }
        if form != proto::FORM_UNKNOWN {
            d.form = form;
        }
        d.tell = tell;
        if let Some(p) = st.peers.get_mut(&id) {
            p.ask = Ask::None;
            p.say_no = false;
        }
        self.save(st);
        log!("{} and this computer remember each other now (trusted)", id.fmt_short());
        self.ensure(st, id);
    }

    /// What `id` said it is in its hello or welcome (`proto::PLATFORM_*` and optional `proto::FORM_*`),
    /// on every meet connection: kept with it and in the device list, so the
    /// guest list for this computer's relay tells desktops/laptops/phones/tablets apart.
    fn said_platform(&self, st: &mut St, id: &EndpointId, platform: u8, raw_form: u8) {
        let form = proto::normalize_form(platform, raw_form);
        let phone = proto::is_mobile(platform, form);
        if let Some(p) = st.peers.get_mut(id) {
            p.phone = phone;
            if form != proto::FORM_UNKNOWN {
                p.form = form;
            }
        }
        let dirty = match st.store.get_mut(id) {
            Some(d) => {
                let mut changed = false;
                if d.phone != phone {
                    d.phone = phone;
                    changed = true;
                }
                if form != proto::FORM_UNKNOWN && d.form != form {
                    d.form = form;
                    changed = true;
                }
                changed
            }
            None => false,
        };
        if dirty {
            self.save(st);
        }
    }

    /// What `from` said of this computer's place in its list, in a hello or
    /// a welcome: remembering takes both sides (`devices-and-relay.md` 3.3).
    fn heard(self: &Arc<Self>, st: &mut St, from: EndpointId, event: u8) {
        let listed = st.store.get(&from).is_some();
        let ask = st.peers.get(&from).map_or(Ask::None, |p| p.ask);
        let refusing = st.peers.get(&from).is_some_and(|p| p.say_no);
        let name = self.shown_name(st, &from);
        match event {
            // Asked again before it heard the refusal (which goes back now).
            meet::EVENT_ASK | meet::EVENT_REMEMBER if !listed && refusing => {}
            // It asks though this computer lists it: it lost this one; it is told again.
            meet::EVENT_ASK if listed => {
                if let Some(d) = st.store.get_mut(&from)
                    && !d.tell
                {
                    d.tell = true;
                    self.save(st);
                    self.ensure(st, from);
                }
            }
            meet::EVENT_ASK | meet::EVENT_REMEMBER if !listed && ask == Ask::Out => {
                self.befriend(st, from, event == meet::EVENT_ASK);
                let text = if crate::i18n::is_en() {
                    if event == meet::EVENT_ASK {
                        format!("You and \"{name}\" remembered each other")
                    } else {
                        format!("\"{name}\" agreed; you remembered each other")
                    }
                } else if event == meet::EVENT_ASK {
                    format!("已和「{name}」互相记住")
                } else {
                    format!("「{name}」同意了，已互相记住")
                };
                self.notice(st, text);
            }
            // Listing this computer without being asked (an older version, or
            // a request that lapsed here) counts as a request.
            meet::EVENT_ASK | meet::EVENT_REMEMBER if !listed && ask == Ask::None => {
                if let Some(p) = st.peers.get_mut(&from) {
                    p.ask = Ask::In;
                    log!("{} ({name}) asks to remember each other", from.fmt_short());
                }
                let lobby_ui_visible = st.lobby_seen.is_some_and(|t| t.elapsed() < LOBBY_GONE);
                if !cfg!(test)
                    && should_prompt_remember_popup(lobby_ui_visible, st.asking.is_some(), desktop::user_desktop_shown())
                {
                    st.asking = Some(name.clone());
                    let sh = Arc::clone(self);
                    let req_name = name.clone();
                    let mut visibility = st.peers.get(&from).filter(|p| p.met == Some(Met::Lan))
                        .map(|_| self.lan_visibility.subscribe());
                    self.rt.spawn(async move {
                        let mut asking = consent::ask(&req_name, Kind::Remember, ASK_WAIT);
                        let answer = tokio::select! {
                            a = &mut asking.rx => a.unwrap_or(Answer::Cancelled),
                            _ = lan_visibility_changed(&mut visibility) => {
                                asking.cancel();
                                Answer::Cancelled
                            }
                            _ = tokio::time::sleep(ASK_WAIT + Duration::from_secs(2)) => {
                                asking.cancel();
                                Answer::NoAnswer
                            }
                        };
                        log!("headless remember answer for {req_name}: {answer:?}");
                        {
                            let mut st = sh.st.lock().unwrap();
                            if st.asking.as_deref() == Some(req_name.as_str()) {
                                st.asking = None;
                            }
                            let still_pending = !lan_consent_expired(st.settings.lan_visible, visibility.as_ref())
                                && st.store.get(&from).is_none() && st.peers.get(&from).is_some_and(|p| p.ask == Ask::In);
                            if still_pending {
                                match answer {
                                    Answer::Allow | Answer::AllowAlways => sh.befriend(&mut st, from, true),
                                    Answer::Deny => {
                                        if let Some(p) = st.peers.get_mut(&from) {
                                            p.ask = Ask::None;
                                            p.say_no = true;
                                        }
                                        sh.ensure(&mut st, from);
                                    }
                                    // Timeout / missed popup: keep `Ask::In` pending for the lobby
                                    // UI without sending EVENT_NO, so batch-deployed hosts are not
                                    // rejected when nobody is at the controller screen.
                                    Answer::NoAnswer | Answer::Cancelled => {}
                                }
                            }
                        }
                        sh.changed();
                    });
                }
            }
            meet::EVENT_NO => {
                if let Some(p) = st.peers.get_mut(&from) {
                    p.ask = Ask::None;
                }
                if let Some(p) = st.peers.get_mut(&from) { p.wan_hints = None; }
                let auto_allowed = st.store.get(&from).is_some_and(|d| d.auto_accept);
                if auto_allowed {
                    // Preserve pre-authorized ("My PC" / deploy.toml `allow`) entries
                    // even if the peer declined a remember prompt; only stop pushing
                    // EVENT_REMEMBER. Explicit removal still goes through revoke/forget.
                    if let Some(d) = st.store.get_mut(&from)
                        && d.tell
                    {
                        d.tell = false;
                        self.save(st);
                    }
                    log!(
                        "{} ({name}) declined remember prompt; keeping local auto-accept authorization",
                        from.fmt_short()
                    );
                } else if ask == Ask::Out || listed {
                    log!("{} ({name}) did not agree to remember each other", from.fmt_short());
                    if listed && st.store.remove(&from) {
                        self.save(st);
                    }
                    let msg = if crate::i18n::is_en() {
                        format!("\"{name}\" declined")
                    } else {
                        format!("「{name}」没有同意")
                    };
                    self.notice(st, msg);
                }
            }
            meet::EVENT_FORGET => {
                let mut had = st.store.get(&from).is_some();
                if st.store.devices.iter().any(|d| d.id == from) {
                    st.store.remove(&from);
                    self.save(st);
                }
                if let Some(p) = st.peers.get_mut(&from) {
                    had |= p.met.is_some();
                    p.lan = None;
                    p.met = None;
                    p.wan_hints = None;
                    p.ask = Ask::None;
                    p.say_no = false;
                    p.wake.notify_one();
                }
                if had {
                    let msg = if crate::i18n::is_en() {
                        format!("\"{name}\" removed this computer")
                    } else {
                        format!("「{name}」把这台电脑删除了")
                    };
                    self.notice(st, msg);
                }
            }
            _ => {}
        }
    }

    fn local_meet_wan(&self, st: &St, id: &EndpointId, regular: bool) -> Vec<SocketAddr> {
        if !regular || st.store.get(id).is_none_or(|d| d.tell) { return Vec::new(); }
        let ep = self.ep();
        let addr = ep.addr();
        let report = ep.net_report().get();
        // Prefer current QAD mappings, not a stale report after a network change.
        let observed = report.as_ref().into_iter().flat_map(|r| {
            [r.global_v4.map(SocketAddr::V4), r.global_v6.map(SocketAddr::V6)].into_iter().flatten()
        }).filter(|sa| addr.ip_addrs().any(|current| current == sa));
        bounded_wan_candidates(observed.chain(addr.ip_addrs().copied()))
    }

    /// Only a port refresh, never a license to try a new WAN IP. A listed
    /// entry can include a user-supplied address, not only validated paths.
    fn receive_meet_wan(&self, st: &mut St, conn: &Connection, advertised: Vec<SocketAddr>) {
        let id = conn.remote_id();
        let Some(device) = st.store.get(&id).filter(|d| !d.tell) else { return };
        let Some(p) = st.peers.get_mut(&id) else { return };
        if conn.close_reason().is_some() || p.conn.as_ref().is_some_and(|other|
            other.stable_id() != conn.stable_id() && other.close_reason().is_none()) {
            return;
        }
        let addrs = bounded_wan_candidates(advertised.into_iter()
            .filter(|a| device.addrs.iter().any(|old| old.ip() == a.ip())));
        let old = p.wan_hints.as_ref().filter(|h|
            h.source.upgrade().is_some_and(|c| c.stable_id() == conn.stable_id()));
        if old.is_none() && addrs.is_empty() { return; }
        // Track the actual probe, not just the last hello: if a new mapping arrived
        // during cooldown or before Public was selected, the next hello can still try it.
        let mut last_probe = old.and_then(|h| h.last_probe.clone());
        if !addrs.is_empty() && conn.side().is_client()
            && last_probe.as_ref().is_none_or(|(t, tried)| t.elapsed() >= Duration::from_secs(3) && *tried != addrs)
            && net::selected_path_kind_rtt(conn).0 == PathKind::Public && !net::has_direct_path(conn)
        {
            let ep = self.ep();
            for &a in &addrs { ep.try_direct_addr(id, a); }
            last_probe = Some((Instant::now(), addrs.clone()));
        }
        p.wan_hints = Some(MeetWanHints { source: conn.weak_handle(), received: Instant::now(), last_probe, addrs });
    }

    fn clear_pending(&self, st: &mut St, id: &EndpointId) -> Result<bool> {
        if !st.pending_enrolls.entries.contains_key(id) { return Ok(false); }
        let mut next = st.pending_enrolls.clone();
        next.remove(id);
        next.save(&crate::batch::pending_path(&self.opts.key))?;
        st.pending_enrolls = next;
        Ok(true)
    }

    // Only called for the authenticated reply to the exact BatchEnroll request.
    fn confirm_pending(&self, st: &mut St, id: EndpointId) -> Result<()> {
        let code = st.pending_enrolls.code(&id).context("no pending enrollment")?;
        let addrs = code.addrs.clone();
        let relays: Vec<RelayUrl> = match &code.find {
            Find::Relay(urls) => urls.iter().filter(|u| st.settings.public_relays || net::public_index(u).is_none()).cloned().collect(),
            Find::Public(n) if st.settings.public_relays => net::public_relay(*n).into_iter().collect(),
            _ => vec![],
        };
        let previous = st.store.devices.iter().find(|d| d.id == id).cloned();
        let d = st.store.add(id);
        d.auto_accept = true;
        d.tell = false;
        for a in addrs { if !d.addrs.contains(&a) { d.addrs.push(a); } }
        for u in relays { if !d.relays.contains(&u) { d.relays.push(u); } }
        if let Err(e) = st.store.save() {
            st.store.remove(&id);
            if let Some(d) = previous { st.store.devices.push(d); }
            return Err(e);
        }
        self.clear_pending(st, &id)?;
        Ok(())
    }

    fn hello(&self, st: &St, id: &EndpointId) -> (Msg, u8) {
        if let Some(token) = st.pending_enrolls.get(id) {
            return (
                Msg::BatchEnroll {
                    name: st.settings.shown_name(),
                    home: url_list(&self.home_list(st)),
                    token,
                    platform: proto::PLATFORM_PC,
                    form: discovery::local_device_form(),
                    version: crate::update::APP_VERSION.to_string(),
                },
                meet::EVENT_NONE,
            );
        }
        let event = self.wish(st, id);
        let home = url_list(&self.home_list(st));
        let token = st.peers.get(id).and_then(|p| p.token);
        (
            Msg::MeetHi {
                name: st.settings.shown_name(),
                home,
                token,
                event,
                platform: proto::PLATFORM_PC,
                form: discovery::local_device_form(),
                version: crate::update::APP_VERSION.to_string(),
                direct_wan_candidates: self.local_meet_wan(st, id, event == meet::EVENT_NONE && token.is_none()),
            },
            event,
        )
    }

    /// Status of a connected device from its connection's selected path.
    fn path_status(&self, st: &mut St, id: &EndpointId) {
        let Some(p) = st.peers.get_mut(id) else { return };
        let Some(conn) = &p.conn else { return };
        let (kind, shown_rtt) = p.rtt_filter.sample(net::selected_path_sample(conn));
        let stuck = kind == PathKind::Public
            && !net::has_direct_path(conn)
            && p.since.is_some_and(|t| t.elapsed() > UNREACHABLE_AFTER);
        p.status = if stuck { Status::Unreachable } else { Status::Online { rtt_ms: shown_rtt, path: kind } };
        let direct = net::direct_addr(conn);
        if direct.is_some() {
            p.reached_at = direct;
        }
        // A listed device: remember where it was reached directly (at most one
        // latest entry per bucket: LAN IPv4, WAN IPv4, IPv6).
        if let Some(a) = direct
            && let Some(d) = st.store.get_mut(id)
            && net::remember_direct_addr(&mut d.addrs, a)
        {
            self.save(st);
        }
    }

    /// Drops stale cached direct addresses for `id` after an active QUIC
    /// handshake abort (e.g. `CRYPTO_ERROR 120` from an unrelated QUIC service
    /// on an expired IP) while preserving any fresh live LAN discovery address.
    fn purge_cached_addrs(&self, st: &mut St, id: &EndpointId) -> bool {
        let mut changed = false;
        if let Some(d) = st.store.get_mut(id)
            && !d.addrs.is_empty()
        {
            d.addrs.clear();
            changed = true;
        }
        if let Some(p) = st.peers.get_mut(id) {
            p.view_hints.clear();
            if p.reached_at.take().is_some() {
                changed = true;
            }
            if !p.code_addrs.is_empty() {
                p.code_addrs.clear();
                changed = true;
            }
        }
        if changed {
            self.save(st);
        }
        changed
    }

    /// `event`: where this computer stands in its list (see `heard`).
    #[allow(clippy::too_many_arguments)]
    fn welcomed(self: &Arc<Self>, st: &mut St, id: &EndpointId, conn: &Connection, name: String, home: String, sent: u8, event: u8, platform: u8, form: u8, version: String) {
        if sent == meet::EVENT_FORGET {
            // Re-added (e.g. a freshly pasted connection code) while this delete
            // was in flight: keep the new peer state intact.
            if !st.store.is_forgotten(id) {
                return;
            }
            log!("{} knows it was deleted here", id.fmt_short());
            st.store.remove(id);
            self.save(st);
            if let Some(p) = st.peers.get_mut(id) {
                p.lan = None;
                p.met = None;
                p.conn = None;
                p.since = None;
                p.status = Status::Offline;
            }
            return;
        }
        let name = clean(&name);
        let home = relay_urls(&home);
        self.said_platform(st, id, platform, form);
        if let Some(p) = st.peers.get_mut(id) {
            // Met: the code has done its work. Shown again after the other side
            // forgot this computer, it would only read as a void code.
            p.token = None;
            p.invite = None;
            if !name.is_empty() {
                p.name = name.clone();
            }
            if !home.is_empty() {
                p.home = home.clone();
            }
            if !version.is_empty() {
                p.version = version;
            }
            if p.conn.as_ref().is_none_or(|c| c.stable_id() != conn.stable_id()) {
                p.conn = Some(conn.clone());
                p.rtt_filter.reset();
                p.since = Some(Instant::now());
            }
        }
        match sent {
            meet::EVENT_REMEMBER => {
                if let Some(d) = st.store.get_mut(id) {
                    d.tell = false;
                }
                self.save(st);
            }
            meet::EVENT_NO => {
                if let Some(p) = st.peers.get_mut(id) {
                    p.say_no = false;
                }
            }
            _ => {}
        }
        self.heard(st, *id, event);
        if let Some(d) = st.store.get_mut(id) {
            let mut dirty = false;
            if d.name.is_empty() && !name.is_empty() {
                d.name = name;
                dirty = true;
            }
            if !home.is_empty() && d.relays != home {
                d.relays = home;
                dirty = true;
            }
            if dirty {
                self.save(st);
            }
        }
        self.path_status(st, id);
    }

    fn refused(&self, st: &mut St, id: &EndpointId, reason: u8, sent: u8) {
        log!("{} refused: {}", id.fmt_short(), meet::refusal_text(reason));
        let name = self.shown_name(st, id);
        if sent == meet::EVENT_FORGET {
            st.store.remove(id);
            self.save(st);
        }
        match reason {
            meet::REFUSE_FORGOTTEN => {
                if st.store.remove(id) {
                    self.save(st);
                    let msg = if crate::i18n::is_en() {
                        format!("\"{name}\" removed this PC")
                    } else {
                        format!("「{name}」已将本机从设备列表移除")
                    };
                    self.notice(st, msg);
                }
                if let Some(p) = st.peers.get_mut(id) {
                    p.met = None;
                }
            }
            meet::REFUSE_CODE_EXPIRED | meet::REFUSE_CODE_USED | meet::REFUSE_CODE_UNKNOWN => {
                let prefix = crate::i18n::tr("连接失败：", "Connection failed: ");
                self.notice(st, format!("{prefix}{}", meet::refusal_text(reason)));
                if let Some(p) = st.peers.get_mut(id) {
                    p.token = None;
                    if p.met == Some(Met::Code) {
                        p.met = None;
                    }
                }
            }
            meet::REFUSE_BATCH_EXPIRED | meet::REFUSE_BATCH_FULL | meet::REFUSE_BATCH_INVALID => {
                let prefix = crate::i18n::tr("批量注册失败：", "Batch enrollment failed: ");
                self.notice(st, format!("{prefix}{}", meet::refusal_text(reason)));
            }
            _ => {
                if st.store.get(id).is_none()
                    && let Some(p) = st.peers.get_mut(id)
                {
                    // A LAN device that does not take strangers now (its window is closed).
                    p.met = None;
                }
            }
        }
        if let Some(p) = st.peers.get_mut(id) {
            p.status = Status::Refused(reason);
            p.conn = None;
            p.since = None;
        }
    }

    /// Whether a hello from `id` is welcome without a code: it is in the
    /// device list, or it was met while the lobby is open.
    fn knows(&self, st: &St, id: &EndpointId) -> bool {
        st.store.get(id).is_some()
            || st.peers.get(id).is_some_and(|p| match p.met {
                Some(Met::Code) => self.lobby_open(st),
                Some(Met::Lan) => self.lan_open(st) && p.lan_active(),
                None => false,
            })
    }

    /// The answer to a hello from `from` (see `meet`).
    #[allow(clippy::too_many_arguments)]
    fn on_hi(self: &Arc<Self>, from: EndpointId, conn: &Connection, name: String, home: String, token: Option<[u8; 8]>, event: u8, platform: u8, form: u8, version: String, direct_wan_candidates: Vec<SocketAddr>) -> Msg {
        let mut st = self.st.lock().unwrap();
        // Capture the trust state before heard() can add a device. No disclosure on pairing,
        // forgetting or refusal, even if the response itself says EVENT_NONE.
        let regular = event == meet::EVENT_NONE && token.is_none() && conn.remote_id() == from
            && st.store.get(&from).is_some_and(|d| !d.tell);
        let welcome = |st: &St, event: u8| Msg::MeetWelcome {
            name: st.settings.shown_name(),
            home: url_list(&self.home_list(st)),
            event,
            platform: proto::PLATFORM_PC,
            form: discovery::local_device_form(),
            version: crate::update::APP_VERSION.to_string(),
            direct_wan_candidates: self.local_meet_wan(st, &from, regular && event == meet::EVENT_NONE),
        };
        let name = clean(&name);
        if event == meet::EVENT_FORGET && token.is_none() {
            if !self.lan_open(&st) && !self.knows(&st, &from) && !st.store.is_forgotten(&from) {
                return Msg::MeetRefuse { reason: meet::REFUSE_UNKNOWN };
            }
            log!("{} deleted this computer: deleting it too", from.fmt_short());
            let shown = self.shown_name(&st, &from);
            let mut had = st.store.get(&from).is_some();
            if st.store.devices.iter().any(|d| d.id == from) {
                st.store.remove(&from);
                self.save(&mut st);
            }
            if let Some(p) = st.peers.get_mut(&from) {
                had |= p.met.is_some();
                p.lan = None;
                p.met = None;
                p.wan_hints = None;
                p.ask = Ask::None;
                p.say_no = false;
                // Its own connection ends now, not at its next status round.
                p.wake.notify_one();
            }
            if had {
                let msg = if crate::i18n::is_en() {
                    format!("\"{shown}\" removed this computer")
                } else {
                    format!("「{shown}」把这台电脑删除了")
                };
                self.notice(&mut st, msg);
            }
            let w = welcome(&st, meet::EVENT_NONE);
            drop(st);
            self.changed();
            return w;
        }
        let open = self.lobby_open(&st);
        let known = |st: &St| self.knows(st, &from);
        // A device met on the LAN takes its code too: then it stays when the
        // LAN no longer shows it.
        let lan_met = st.peers.get(&from).is_some_and(|p| p.met == Some(Met::Lan));
        if let Some(t) = token
            && st.store.get(&from).is_none()
            && (lan_met || !known(&st))
        {
            let refuse = match st.codes.iter().find(|c| c.token == t) {
                _ if !open => Some(meet::REFUSE_CODE_UNKNOWN),
                None => Some(meet::REFUSE_CODE_UNKNOWN),
                Some(c) if c.by.is_some_and(|b| b != from) => Some(meet::REFUSE_CODE_USED),
                Some(c) if c.expired() => Some(meet::REFUSE_CODE_EXPIRED),
                Some(_) => None,
            };
            if let Some(r) = refuse {
                // Welcome without it all the same when known on the LAN.
                if !known(&st) {
                    log!("{} ({name}) brought a code: refused ({})", from.fmt_short(), meet::refusal_text(r));
                    return Msg::MeetRefuse { reason: r };
                }
            } else {
                if let Some(c) = st.codes.iter_mut().find(|c| c.token == t) {
                    c.by = Some(from);
                }
                log!("{} ({name}) used a connection code", from.fmt_short());
                if st.store.is_forgotten(&from) {
                    st.store.remove(&from);
                    self.save(&mut st);
                }
                st.peers.entry(from).or_insert_with(Peer::new).met = Some(Met::Code);
            }
        }
        if st.store.is_forgotten(&from) {
            return Msg::MeetRefuse { reason: meet::REFUSE_FORGOTTEN };
        }
        if !known(&st) {
            let lan_direct = net::lan_addr(conn);
            let lan = st.peers.get(&from).is_some_and(|p| p.on_lan()) || lan_direct.is_some();
            if !(lan && st.settings.lan_visible) {
                return Msg::MeetRefuse { reason: meet::REFUSE_UNKNOWN };
            }
            let p = st.peers.entry(from).or_insert_with(Peer::new);
            p.met = Some(Met::Lan);
            if let Some(a) = lan_direct {
                p.reached_at = Some(a);
                // Or its peer task, started below, finds it off the LAN and drops it.
                p.lan = Some((a, Instant::now()));
            }
        }
        {
            let p = st.peers.entry(from).or_insert_with(Peer::new);
            if !name.is_empty() {
                p.name = name;
            }
            let h = relay_urls(&home);
            if !h.is_empty() {
                p.home = h;
            }
            if !version.is_empty() {
                p.version = version;
            }
        }
        self.said_platform(&mut st, &from, platform, form);
        self.heard(&mut st, from, event);
        // Waking a connected peer task here would make the two sides' hellos wake
        // each other forever; only an idle one (not connected) needs it.
        if st.peers.get(&from).is_none_or(|p| !p.running || p.conn.is_none()) {
            self.ensure(&mut st, from);
        }
        let mine = self.wish(&st, &from);
        if mine == meet::EVENT_NO
            && let Some(p) = st.peers.get_mut(&from)
        {
            p.say_no = false;
        }
        if regular && mine == meet::EVENT_NONE {
            self.receive_meet_wan(&mut st, conn, direct_wan_candidates);
        }
        let w = welcome(&st, mine);
        drop(st);
        self.changed();
        w
    }

    #[allow(clippy::too_many_arguments)]
    fn on_batch_enroll(
        self: &Arc<Self>,
        from: EndpointId,
        name: String,
        home: String,
        token: [u8; 16],
        platform: u8,
        form: u8,
        version: String,
    ) -> Result<Msg> {
        let mut st = self.st.lock().unwrap();
        let clean_name = clean(&name);
        let refuse = |reason| Ok(Msg::MeetRefuse { reason });
        if from == self.me || st.store.is_forgotten(&from) {
            return refuse(meet::REFUSE_BATCH_INVALID);
        }
        let path = crate::batch::batch_path(&self.opts.key);
        let recover_listed = st.batch.as_ref().and_then(|b| b.in_flight).is_some_and(|id| st.store.get(&id).is_some());
        let known = st.store.get(&from).is_some();
        let Some(batch) = st.batch.as_mut() else { return refuse(meet::REFUSE_BATCH_INVALID) };
        batch.reconcile(&path, recover_listed)?;
        let newly_enrolled = match batch.try_redeem(from, &token, rc_ident::proof::unix_now()) {
            Ok(false) if !known => return refuse(meet::REFUSE_BATCH_INVALID), // deleted after successful enrollment
            Ok(newly) => newly,
            Err(reason) => return refuse(reason),
        };
        if newly_enrolled {
            batch.in_flight = Some(from);
            if let Err(e) = batch.save(&path) {
                batch.enrolled.pop();
                batch.in_flight = None;
                return Err(e);
            }
        }
        let home_urls = relay_urls(&home);
        let previous = st.store.get(&from).cloned();
        let d = st.store.add(from); // new devices require consent; do not overwrite existing manual grants or nicknames
        if d.name.is_empty() { d.name.clone_from(&clean_name); }
        if !home_urls.is_empty() { d.relays.clone_from(&home_urls); }
        if previous.as_ref() != Some(d)
            && let Err(e) = st.store.save()
        {
            st.store.remove(&from);
            if let Some(d) = previous { st.store.devices.push(d); }
            return Err(e); // no ACK: the journal repairs the incomplete reservation on the next attempt
        }
        if let Some(batch) = st.batch.as_mut() { batch.reconcile(&path, true)?; }
        {
            let p = st.peers.entry(from).or_insert_with(Peer::new);
            if !clean_name.is_empty() {
                p.name = clean_name.clone();
            }
            if !home_urls.is_empty() {
                p.home = home_urls;
            }
            if !version.is_empty() {
                p.version = version;
            }
            p.ask = Ask::None;
            p.say_no = false;
        }
        self.said_platform(&mut st, &from, platform, form);
        if st.peers.get(&from).is_none_or(|p| !p.running || p.conn.is_none()) {
            self.ensure(&mut st, from);
        }
        log!("{} ({clean_name}) batch-enrolled (newly={newly_enrolled})", from.fmt_short());
        let w = Msg::MeetWelcome {
            name: st.settings.shown_name(),
            home: url_list(&self.home_list(&st)),
            event: meet::EVENT_NONE,
            platform: proto::PLATFORM_PC,
            form: discovery::local_device_form(),
            version: crate::update::APP_VERSION.to_string(),
            direct_wan_candidates: Vec::new(),
        };
        drop(st);
        self.changed();
        Ok(w)
    }
}

const HANDOFF_TTL_SECS: u64 = 90;

struct HandoffData {
    hosting: Option<(EndpointId, String, u64)>,
    peers: Vec<(EndpointId, Peer)>,
    codes: Vec<Issued>,
}

fn handoff_path(key: &Path) -> PathBuf {
    key.with_file_name("handoff.txt")
}

fn save_handoff(path: &Path, st: &St) -> Result<()> {
    save_handoff_at(path, st, rc_ident::proof::unix_now())
}

fn save_handoff_at(path: &Path, st: &St, now_unix: u64) -> Result<()> {
    let hosting = st
        .hosting
        .as_ref()
        .filter(|h| !h.cut.load(std::sync::atomic::Ordering::SeqCst))
        .map(|h| (h.id, h.name.as_str()));
    write_handoff(path, hosting, &st.peers, &st.store, &st.codes, now_unix)
}

fn write_handoff(
    path: &Path,
    hosting: Option<(EndpointId, &str)>,
    peers: &BTreeMap<EndpointId, Peer>,
    store: &Store,
    codes: &[Issued],
    now_unix: u64,
) -> Result<()> {
    let expires_unix = now_unix.saturating_add(HANDOFF_TTL_SECS);
    let mut text = format!("# remote-control handoff v1\nexpires\t{expires_unix}\n");
    if let Some((id, name)) = hosting {
        text += &format!("hosting\t{id}\t{}\t{expires_unix}\n", clean(name));
    }
    for (id, p) in peers {
        if p.met != Some(Met::Code) || store.get(id).is_some() || store.is_forgotten(id) {
            continue;
        }
        let mut addrs: Vec<SocketAddr> = Vec::new();
        if let Some(a) = p.reached_at {
            addrs.push(a);
        }
        for &a in &p.code_addrs {
            if !addrs.contains(&a) {
                addrs.push(a);
            }
        }
        let addrs_str: Vec<String> = addrs.iter().map(|a| a.to_string()).collect();
        let token = p.token.map(|t| hex(&t)).unwrap_or_default();
        let invite = p.invite.as_deref().map(url_list).unwrap_or_default();
        text += &format!(
            "peer\t{id}\t{}\t{}\t{}\t{token}\t{invite}\n",
            clean(&p.name),
            url_list(&p.home),
            addrs_str.join(",")
        );
    }
    for c in codes {
        if c.expired() {
            continue;
        }
        let code_text = c.text.replace(['\t', '\r', '\n'], "");
        let by = c.by.map(|id| id.to_string()).unwrap_or_default();
        text += &format!("code\t{}\t{code_text}\t{}\t{}\t{by}\n", hex(&c.token), c.expires, c.made.elapsed().as_secs());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("write {}", path.display()))
}

fn load_handoff(path: &Path) -> Option<HandoffData> {
    load_handoff_at(path, rc_ident::proof::unix_now())
}

fn load_handoff_at(path: &Path, now_unix: u64) -> Option<HandoffData> {
    let text = std::fs::read_to_string(path).ok()?;
    let _ = std::fs::remove_file(path);
    parse_handoff(&text, now_unix)
}

fn parse_handoff(text: &str, now_unix: u64) -> Option<HandoffData> {
    let mut expires: Option<u64> = None;
    let mut hosting: Option<(EndpointId, String, u64)> = None;
    let mut peers: Vec<(EndpointId, Peer)> = Vec::new();
    let mut codes: Vec<Issued> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        match f[0] {
            "expires" => {
                let exp: u64 = f.get(1)?.trim().parse().ok()?;
                expires = Some(exp);
            }
            "hosting" => {
                if f.len() < 4 {
                    return None;
                }
                let id: EndpointId = f[1].trim().parse().ok()?;
                let name = clean(f[2]);
                let h_exp: u64 = f[3].trim().parse().ok()?;
                if now_unix < h_exp {
                    let rem = (h_exp - now_unix).min(HANDOFF_TTL_SECS);
                    hosting = Some((id, name, rem));
                }
            }
            "peer" => {
                if f.len() < 7 {
                    return None;
                }
                let id: EndpointId = f[1].trim().parse().ok()?;
                let mut p = Peer::new();
                p.name = clean(f[2]);
                p.met = Some(Met::Code);
                p.home = relay_urls(f[3]);
                p.code_addrs = f[4]
                    .split(',')
                    .filter(|s| !s.trim().is_empty())
                    .filter_map(|s| s.trim().parse::<SocketAddr>().ok())
                    .collect();
                p.token = if f[5].trim().is_empty() { None } else { Some(unhex8(f[5])?) };
                p.invite = if f[6].trim().is_empty() {
                    None
                } else {
                    let inv = relay_urls(f[6]);
                    (!inv.is_empty()).then_some(inv)
                };
                peers.push((id, p));
            }
            "code" => {
                if f.len() < 6 {
                    return None;
                }
                let token = unhex8(f[1])?;
                let code_text = f[2].trim().to_string();
                if code_text.is_empty() {
                    return None;
                }
                let code_expires: u64 = f[3].trim().parse().ok()?;
                let age_s: u64 = f[4].trim().parse().ok()?;
                let by = if f[5].trim().is_empty() {
                    None
                } else {
                    Some(f[5].trim().parse::<EndpointId>().ok()?)
                };
                let made = Instant::now().checked_sub(Duration::from_secs(age_s)).unwrap_or_else(Instant::now);
                let issued = Issued { token, text: code_text, made, expires: code_expires, by };
                if !issued.expired() {
                    codes.push(issued);
                }
            }
            _ => return None,
        }
    }
    let exp = expires?;
    if now_unix >= exp {
        return None;
    }
    Some(HandoffData { hosting, peers, codes })
}

impl Node {
    /// Goes online with the device key at `opts.key`.
    pub async fn start(opts: Options) -> Result<Node> {
        let secret = net::load_key(&opts.key)?;
        let wait = if opts.service { Duration::from_secs(10) } else { Duration::ZERO };
        let key = opts.key.clone();
        let lock = tokio::task::spawn_blocking(move || net::IdLock::acquire(&key, wait)).await??;
        let settings = Settings::load(&store::settings_path(&opts.key));
        crate::i18n::set_pref(settings.language);
        crate::theme::set_pref(settings.theme);
        crate::theme::set_axes(settings.theme_axes);
        let mut store = Store::load(&store::devices_path(&opts.key)).unwrap_or_else(|e| {
            log!("{e:#}; starting with an empty device list");
            Store::empty(&store::devices_path(&opts.key))
        });
        let mut dirty = false;
        // Phase 1 kept test viewers in allowed.txt.
        let allowed = opts.key.with_file_name("allowed.txt");
        let mut allow = opts.allow.clone();
        if let Ok(text) = std::fs::read_to_string(&allowed) {
            allow.extend(text.lines().filter_map(|l| l.trim().parse::<EndpointId>().ok()));
            let _ = std::fs::remove_file(&allowed);
            dirty = true;
        }
        for id in allow {
            let d = store.add(id);
            if !d.auto_accept {
                d.auto_accept = true;
                dirty = true;
            }
        }
        for f in ["lobby-id.txt", "service-id.txt"] {
            let _ = std::fs::remove_file(opts.key.with_file_name(f));
        }
        if dirty {
            store.save()?;
        }
        let handoff = load_handoff(&handoff_path(&opts.key));
        let detoured = net::ipv6_detour().is_some();
        net::set_primary(primary_of(&settings).cloned().unwrap_or_default());
        let ep = net::node_endpoint(secret.clone(), &relays_of(&settings, &BTreeMap::new())).await?;
        let me = ep.id();
        log!("node: device id {me}{}", if opts.service { " (service)" } else { "" });
        for a in ep.bound_sockets() {
            log!("node: listening on {a}");
        }
        crate::power::STAY_AWAKE.store(settings.stay_awake, std::sync::atomic::Ordering::SeqCst);
        if opts.service
            && let Err(e) = crate::install::set_auto_start(settings.boot_online)
        {
            log!("set auto start: {e:#}");
        }
        let mut peers = BTreeMap::new();
        let mut codes = Vec::new();
        let mut handoff_host = None;
        let (mut lobby_seen, mut lobby_was_open) = (None, !opts.service);
        if let Some(h) = handoff {
            log!(
                "node: loaded handoff state ({} peer(s), {} code(s), hosting: {})",
                h.peers.len(),
                h.codes.len(),
                h.hosting.is_some()
            );
            for (id, p) in h.peers {
                if store.get(&id).is_none() && !store.is_forgotten(&id) {
                    peers.insert(id, p);
                }
            }
            codes = h.codes;
            handoff_host = h.hosting.map(|(id, name, rem)| (id, name, Instant::now() + Duration::from_secs(rem)));
            if !peers.is_empty() || !codes.is_empty() {
                lobby_seen = Some(Instant::now());
                lobby_was_open = true;
            }
        }
        let batch_path = crate::batch::batch_path(&opts.key);
        let batch = crate::batch::ActiveBatch::load(&batch_path).filter(|b|
            BatchCode::decode(&b.code_text).is_ok_and(|c| c.controller == me && b.token_matches(&c.token))
        );
        let pending_enrolls = crate::batch::PendingEnrolls::load(&crate::batch::pending_path(&opts.key));
        let st = St {
            settings,
            store,
            peers,
            codes,
            batch,
            pending_enrolls,
            asking: None,
            hosting: None,
            lobby_seen,
            lobby_window: None,
            closed_window: None,
            lobby_was_open,
            notice: None,
            notice_seq: 0,
            suggest: None,
            relay_ok: BTreeMap::new(),
            relay_up: BTreeMap::new(),
            relay_active: BTreeMap::new(),
            handoff_host,
        };
        let vdisplay = opts.manage_vdisplays.then(|| {
            crate::vdisplay::VirtualDisplayManager::new(
                me.to_string(),
                crate::vdisplay::config_path(&opts.key),
                None,
            )
        });
        let privacy = crate::privacy::PrivacyController::new(
            opts.key.clone(),
            opts.service,
            vdisplay.clone(),
        );
        let lan_visibility = watch::channel(st.settings.lan_visible).0;
        let sh = Arc::new(Shared { opts, secret, me, ep: std::sync::RwLock::new(ep.clone()), st: Mutex::new(st), repaint: Mutex::default(), rt: tokio::runtime::Handle::current(),
            lan_visibility,
            detoured: detoured.into(),
            meets: Mutex::default(),
            lock: Mutex::new(Some(lock)),
            pending_update: tokio::sync::Semaphore::new(1),
            stopped: Default::default(),
            leaving: Default::default(),
            sending_guests: Default::default(),
            guests_wake: Notify::new(),
            resync: Mutex::default(),
            watching: Mutex::default(),
            fallback: Default::default(),
            fallback_wake: Notify::new(),
            vdisplay,
            privacy,
            term_proxy: Mutex::default(),
            term_pool: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        });
        if let Some(vd) = &sh.vdisplay {
            let weak = Arc::downgrade(&sh);
            vd.set_on_change(Arc::new(move || {
                if let Some(sh) = weak.upgrade() {
                    sh.changed();
                }
            }));
            let vd_restore = vd.clone();
            let _ = std::thread::Builder::new()
                .name("vdisplay-restore".into())
                .spawn(move || vd_restore.restore_persistent());
        }
        {
            // One after the other, not all at once (public relays rate-limit
            // a burst): devices met before first, deleted ones last.
            let mut st = sh.st.lock().unwrap();
            let mut ids: Vec<EndpointId> = st.peers.keys().copied().collect();
            ids.extend(st.pending_enrolls.entries.keys().copied());
            ids.extend(st.store.devices.iter().map(|d| d.id).filter(|id| !st.store.is_forgotten(id)));
            ids.extend(st.store.devices.iter().map(|d| d.id).filter(|id| st.store.is_forgotten(id)));
            let mut seen = BTreeSet::new();
            ids.retain(|id| seen.insert(*id));
            for (i, id) in ids.into_iter().enumerate() {
                sh.ensure_after(&mut st, id, START_STAGGER * i as u32);
            }
        }
        serve_endpoint(&sh, &ep);
        if sh.opts.lan {
            tokio::spawn(discovery_loop(sh.clone()));
        }
        tokio::spawn(housekeeping(sh.clone()));
        tokio::spawn(guests_loop(sh.clone()));
        tokio::spawn(fallback_loop(sh.clone()));
        tokio::spawn(keep_loop(sh.clone()));
        tokio::spawn(v6_loop(sh.clone()));
        tokio::spawn(resume_loop(sh.clone()));
        Ok(Node { sh })
    }

    /// Returns the host's virtual display manager when enabled on this node.
    #[allow(dead_code)]
    pub fn vdisplay(&self) -> Option<crate::vdisplay::VirtualDisplayManager> {
        self.sh.vdisplay.clone()
    }

    /// Goes offline for good (the service takes over): sessions end, the
    /// endpoint closes, the device key is free for another process.
    pub async fn stop(&self) {
        self.sh.stopped.store(true, std::sync::atomic::Ordering::SeqCst);
        for p in self.sh.st.lock().unwrap().peers.values() {
            p.wake.notify_one();
        }
        self.goodbye(net::CLOSE_STOPPED).await;
        self.sh.st.lock().unwrap().hosting = None;
        self.sh.lock.lock().unwrap().take();
        log!("node stopped");
    }

    /// Goes offline temporarily to hand off to the background service: saves
    /// transient state to `handoff.txt`, closes peers/sessions with
    /// `CLOSE_HANDOFF`, keeps own-relay guests/invites, and frees `IdLock`.
    pub async fn stop_for_handoff(&self) {
        {
            let st = self.sh.st.lock().unwrap();
            if let Err(e) = save_handoff(&handoff_path(&self.sh.opts.key), &st) {
                log!("handoff save failed: {e:#}");
            }
        }
        // First, with the handoff code (a closed connection keeps its first code).
        self.sh.close_meets(net::CLOSE_HANDOFF, b"handoff");
        self.sh.stopped.store(true, std::sync::atomic::Ordering::SeqCst);
        // Their dials in flight go too (`peer_loop`).
        for p in self.sh.st.lock().unwrap().peers.values() {
            p.wake.notify_one();
        }
        let n = host::session_count();
        log!("node handing off (close code {}): closing {n} session(s)", net::CLOSE_HANDOFF);
        host::close_sessions(net::CLOSE_HANDOFF);
        // The device key stays taken until the endpoint and its relay
        // connections are gone: the helper waits for it before it goes online.
        self.sh.close_endpoint(HANDOFF_CLOSE_WAIT).await;
        // After the sessions on them are gone, and before the service may
        // start: it would not know the controllers' displays (they would
        // never expire), and the persistent ones need pings until it does.
        // Restore physical displays BEFORE tearing down virtual displays on handoff.
        self.sh.privacy.shutdown(false);
        if let Some(vd) = &self.sh.vdisplay {
            vd.shutdown(true);
        }
        self.sh.st.lock().unwrap().hosting = None;
        self.sh.lock.lock().unwrap().take();
        log!("node stopped for handoff");
    }

    /// Ends hosted sessions with `code` and closes the endpoint. The own
    /// relay's guest list loses the temporary devices first, and the
    /// connection codes not used yet go.
    pub async fn goodbye(&self, code: u32) {
        let deadline = Instant::now() + GOODBYE_BUDGET;
        self.sh.leaving.store(true, std::sync::atomic::Ordering::SeqCst);
        // First, so the cards on the other side go at once (`departed`).
        self.sh.close_meets(net::CLOSE_STOPPED, b"leaving");
        // No new dials, and those in flight go (`peer_loop`).
        self.sh.stopped.store(true, std::sync::atomic::Ordering::SeqCst);
        for p in self.sh.st.lock().unwrap().peers.values() {
            p.wake.notify_one();
        }
        let n = host::session_count();
        log!("node going away (close code {code}): closing {n} session(s)");
        host::close_sessions(code);
        let (relays, list, codes) = {
            let st = self.sh.st.lock().unwrap();
            (st.settings.relays.clone(), self.sh.guests(&st), st.codes.iter().any(|c| c.by.is_none() && !c.expired()))
        };
        // The own relays lose the temporary devices and unused codes; one
        // that does not answer cannot hold up the rest.
        let mut handles = Vec::new();
        for relay in relays {
            let sh = self.sh.clone();
            let list = list.clone();
            handles.push(tokio::spawn(async move {
                let _ = sh.send_guests(&relay, &list).await;
                if codes {
                    let _ = sh.send_invites(&relay, &[]).await;
                }
            }));
        }
        let all = async {
            for h in handles.iter_mut() {
                let _ = h.await;
            }
        };
        if tokio::time::timeout(GOODBYE_RELAYS_WAIT, all).await.is_err() {
            log!("own relays: not all told within {} ms", GOODBYE_RELAYS_WAIT.as_millis());
        }
        for h in handles {
            h.abort();
        }
        let left = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(500));
        self.sh.close_endpoint(left).await;
        // Always restore physical displays BEFORE closing SudoVDA virtual displays.
        self.sh.privacy.shutdown(code == net::CLOSE_SHUTDOWN);
        if let Some(vd) = &self.sh.vdisplay {
            // In service mode, helper stops on user switch / logoff are followed
            // by a new helper within ~0.5s: keeping the persistent displays
            // avoids flicker and lets the new helper renew the 3s watchdog; on
            // real service stop SudoVDA's 3s watchdog auto-cleans them. The
            // controllers' displays go at once (the new helper would not know
            // them). On shutdown or non-service exit, all go.
            let keep = self.sh.opts.service && code != net::CLOSE_SHUTDOWN;
            vd.shutdown(keep);
        }
    }

    /// One request from the lobby (see the module comment and `lobby`).
    pub fn request(&self, line: &str) -> String {
        let f: Vec<&str> = line.split('\t').collect();
        let parse_id = |i: usize| f.get(i).and_then(|s| s.trim().parse::<EndpointId>().ok());
        match f[0] {
            "version" => return format!("ok\n{}\n", crate::update::APP_VERSION),
            "prepare-update" => {
                self.sh.rt.block_on(self.stop_for_handoff());
                return "ok\n".into();
            }
            "admin-get-config" => {
                return match parse_id(1) {
                    Some(id) => self.format_admin_res(self.admin_call(id, proto::ADMIN_GET_CONFIG, String::new(), Duration::from_secs(10))),
                    None => "err\tbad id\n".into(),
                };
            }
            "admin-set-config" => {
                let payload = f.get(2).copied().unwrap_or("").replace("\\n", "\n");
                return match parse_id(1) {
                    Some(id) => self.format_admin_res(self.admin_call(id, proto::ADMIN_SET_CONFIG, payload, Duration::from_secs(15))),
                    None => "err\tbad id\n".into(),
                };
            }
            "admin-check-update" => {
                return match parse_id(1) {
                    Some(id) => self.format_admin_res(self.admin_call(id, proto::ADMIN_CHECK_UPDATE, String::new(), Duration::from_secs(20))),
                    None => "err\tbad id\n".into(),
                };
            }
            "admin-trigger-update" => {
                return match parse_id(1) {
                    Some(id) => {
                        let request = if f.get(2) == Some(&"receipt-v1") { "receipt-v1" } else { "" };
                        let result = self.admin_call(id, proto::ADMIN_TRIGGER_UPDATE, request.into(), Duration::from_secs(190));
                        match result {
                            Err(e) if e.is::<meet::AdminAnswerUnknown>() => {
                                format!("ok\nunknown\t{}", format!("{e:#}").replace(['\t', '\r', '\n'], " "))
                            }
                            other => self.format_admin_res(other),
                        }
                    }
                    None => "err\tbad id\n".into(),
                };
            }
            _ => {}
        }
        let _rt = self.sh.rt.enter();
        let id = |i: usize| f.get(i).and_then(|s| s.trim().parse::<EndpointId>().ok());
        let r = match f[0] {
            "snapshot" => Ok(self.snapshot(true, f.get(1).copied())),
            "peek" => Ok(self.snapshot(false, None)),
            "relay-probe" => {
                let failed: Vec<Vec<RelayUrl>> = {
                    let st = self.sh.st.lock().unwrap();
                    st.settings
                        .relays
                        .iter()
                        .filter(|g| st.relay_ok.get(&g[0].to_string()) == Some(&false))
                        .cloned()
                        .collect()
                };
                if !failed.is_empty() {
                    let mut resync = self.sh.resync.lock().unwrap();
                    for g in failed {
                        resync.insert(g);
                    }
                    drop(resync);
                    self.sh.guests_wake.notify_one();
                }
                self.sh.fallback_wake.notify_one();
                Ok(String::new())
            }
            "lobby-closed" => Ok(self.lobby_closing(f.get(1).copied().unwrap_or(""))),
            "log" => self.log_tail(f.get(1).and_then(|n| n.parse().ok()).unwrap_or(200)),
            // A new CLI must not fall back to the old, unguarded `code` request.
            "code" | "code-cli" => self.issue_code(),
            "batch-code" => (|| -> Result<String> {
                let ttl_hours: u64 = f
                    .get(1)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.parse().context("bad ttl_hours"))
                    .transpose()?
                    .unwrap_or(crate::batch::DEFAULT_TTL_HOURS);
                let max_devices: usize = f
                    .get(2)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.parse().context("bad max_devices"))
                    .transpose()?
                    .unwrap_or(crate::batch::DEFAULT_MAX_DEVICES);
                self.issue_batch_code(ttl_hours, max_devices, false)
            })(),
            "batch-code-reuse" => self.issue_batch_code(crate::batch::DEFAULT_TTL_HOURS, crate::batch::DEFAULT_MAX_DEVICES, true),
            "batch-revoke" => self.revoke_batch_code(),
            "revoke" => self.revoke(f.get(1).copied().unwrap_or("")),
            "paste" => self.paste(f.get(1).copied().unwrap_or("")),
            "rename" => id(1).ok_or_else(|| anyhow!("bad id")).map(|i| self.rename(i, f.get(2).copied().unwrap_or(""))),
            "remove" => id(1).ok_or_else(|| anyhow!("bad id")).and_then(|i| self.remove(i)),
            "batch-capable" => Ok(String::new()),
            "allow-batch" if f.len() == 2 => self.allow_batch(f[1]),
            "allow-device" if f.len() <= 4 => id(1).ok_or_else(|| anyhow!("bad id")).and_then(|i|
                self.allow_device(i, f.get(2).copied().unwrap_or(""), f.get(3).copied().unwrap_or(""))
            ),
            "revoke-device" => id(1).ok_or_else(|| anyhow!("bad id")).and_then(|i| self.revoke_device(i)),
            "auto" => id(1).ok_or_else(|| anyhow!("bad id")).and_then(|i| self.set_auto(i, f.get(2) == Some(&"1"))),
            "remember" => id(1).ok_or_else(|| anyhow!("bad id")).and_then(|i| self.remember(i)),
            "agree" => id(1).ok_or_else(|| anyhow!("bad id")).and_then(|i| self.agree(i)),
            "refuse" => id(1).ok_or_else(|| anyhow!("bad id")).map(|i| self.refuse(i)),
            "cancel-remember" => id(1).ok_or_else(|| anyhow!("bad id")).map(|i| self.cancel_remember(i)),
            "retry" => id(1).ok_or_else(|| anyhow!("bad id")).map(|i| self.retry(i)),
            "proof" => id(1).ok_or_else(|| anyhow!("bad id")).map(|i| ident::issue(&self.sh.secret, i)),
            "dial" => id(1).ok_or_else(|| anyhow!("bad id")).map(|i| self.dial(i)),
            "dial-live-wan" => id(1).ok_or_else(|| anyhow!("bad id")).map(|i| {
                let st = self.sh.st.lock().unwrap();
                fresh_wan_hints(&st, &i).unwrap_or_default().iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
            }),
            "direct-seen" => match (id(1), f.get(2).and_then(|s| s.parse::<SocketAddr>().ok())) {
                (Some(i), Some(addr)) => self.direct_seen(i, addr),
                (None, _) => Err(anyhow!("bad id")),
                (_, None) => Err(anyhow!("bad addr")),
            },
            "term-proxy" => self.ensure_term_proxy(),
            "clear-addrs" => id(1).ok_or_else(|| anyhow!("bad id")).map(|i| self.clear_addrs(i)),
            "set" => {
                let key = f.get(1).copied().unwrap_or("");
                let on = f.get(2) == Some(&"1");
                match key {
                    "public" => Ok(self.settings(|s| s.public_relays = on)),
                    "lan" => Ok(self.settings(|s| s.lan_visible = on)),
                    "boot" => Ok(self.settings(|s| s.boot_online = on)),
                    "lock" => Ok(self.settings(|s| s.lock_control = on)),
                    "awake" => Ok(self.settings(|s| s.stay_awake = on)),
                    "host-only" => Ok(self.settings(|s| s.host_only = on)),
                    "hide-trans-tip" => Ok(self.settings(|s| s.hide_trans_tip = on)),
                    "fleet" => Ok(self.settings(|s| s.fleet_mode = on)),
                    "ai-admin" => Ok(self.settings(|s| s.ai_admin = on)),
                    _ => Err(anyhow!("unknown settings key {key}")),
                }
            }
            "set-name" => Ok(self.settings(|s| s.name = clean(f.get(1).copied().unwrap_or("")))),
            "set-language" => Ok(self.settings(|s| s.language = crate::i18n::LangPref::parse(f.get(1).copied().unwrap_or("")))),
            "set-theme" => Ok(self.settings(|s| s.theme = crate::theme::ThemePref::parse(f.get(1).copied().unwrap_or("")))),
            "set-theme-axes" => Ok(self.settings(|s| {
                if let Some(a) = crate::theme::ThemeAxes::parse(f.get(1).copied().unwrap_or("")) {
                    s.theme_axes = a;
                }
            })),
            "set-public" => Ok(self.settings(|s| s.public_relays = f.get(1) == Some(&"1"))),
            "relay-claim" => self.claim_relay(f.get(1).copied().unwrap_or("")),
            "relay-use" => self.use_relay(f.get(1).copied().unwrap_or("")),
            "relay-no-primary" => Ok(self.no_primary()),
            "relay-remove" => self.remove_relay(f.get(1).copied().unwrap_or("")),
            "disconnect" => {
                if let Some(h) = &self.sh.st.lock().unwrap().hosting {
                    h.cut.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                host::close_sessions(net::CLOSE_DISCONNECTED);
                let privacy = self.sh.privacy.clone();
                if privacy.is_active() {
                    let _ = std::thread::Builder::new()
                        .name("privacy-disconnect".into())
                        .spawn(move || privacy.on_host_disconnect());
                }
                Ok(String::new())
            }
            "dismiss" => {
                let mut st = self.sh.st.lock().unwrap();
                if st.notice.as_ref().is_some_and(|(n, _)| f.get(1) == Some(&n.to_string().as_str())) {
                    st.notice = None;
                }
                Ok(String::new())
            }
            "unsuggest" => {
                self.sh.st.lock().unwrap().suggest = None;
                Ok(String::new())
            }
            "vdisplay-status" => self.vdisplay_status(),
            "vdisplay-list" => self.vdisplay_list(),
            "vdisplay-add" => match (
                f.get(1).and_then(|s| s.parse::<u16>().ok()),
                f.get(2).and_then(|s| s.parse::<u16>().ok()),
            ) {
                (Some(w), Some(h)) => {
                    let hz: u16 = f.get(3).and_then(|s| s.parse().ok()).unwrap_or(crate::vdisplay::DEFAULT_HZ);
                    self.vdisplay_add(w, h, hz)
                }
                _ => Err(anyhow!("bad dimensions")),
            },
            "vdisplay-close" => self.vdisplay_close(f.get(1).copied().unwrap_or("")),
            "vdisplay-recover" => self.sh.privacy.recover_local_layout().map(|()| String::new()),
            "vdisplay-install" => self.vdisplay_install(),
            "vdisplay-uninstall" => self.vdisplay_uninstall(),
            other => Err(anyhow!("unknown request {other}")),
        };
        self.sh.changed();
        match r {
            Ok(s) => format!("ok\t{s}"),
            Err(e) => format!("err\t{e:#}"),
        }
    }

    /// The last `lines` lines of the service's log, which only admins can
    /// open directly. It holds no keys or tokens.
    fn log_tail(&self, lines: usize) -> Result<String> {
        if !self.sh.opts.service {
            return Err(anyhow!("only the service keeps its log out of reach"));
        }
        let text = std::fs::read(crate::service::data_dir().join("helper.log"))?;
        let text = String::from_utf8_lossy(&text);
        let all: Vec<&str> = text.lines().collect();
        Ok(all[all.len().saturating_sub(lines.min(5000))..].join("\n"))
    }

    /// The lobby window `window` closes or goes to the tray: that takes
    /// effect now, not `LOBBY_GONE` after its last snapshot.
    fn lobby_closing(&self, window: &str) -> String {
        let sh = &self.sh;
        let mut st = sh.st.lock().unwrap();
        if st.lobby_window.as_deref() == Some(window) {
            st.closed_window = Some(window.to_string());
            st.lobby_seen = None;
            sh.lobby_check(&mut st);
        }
        String::new()
    }

    /// Everything the lobby shows. `seen`: from the lobby window, which is
    /// open then; `window` names that window (its process and showing,
    /// `pid-n`), so a window closed and opened again within `LOBBY_GONE`
    /// still counts as closed.
    fn snapshot(&self, seen: bool, window: Option<&str>) -> String {
        let sh = &self.sh;
        let mut st = sh.st.lock().unwrap();
        if seen && (window.is_none() || window != st.closed_window.as_deref()) {
            if let Some(w) = window {
                if st.lobby_window.as_deref().is_some_and(|old| old != w && !process_alive(old)) && sh.lobby_open(&st) {
                    log!("the lobby window was opened again: connection codes void, temporary devices forgotten");
                    sh.forget_strangers(&mut st);
                }
                st.lobby_window = Some(w.to_string());
            }
            st.lobby_seen = Some(Instant::now());
            sh.lobby_check(&mut st);
        }
        let mut out = String::new();
        out += &format!(
            "me\t{}\t{}\t{}\n",
            sh.me,
            sh.opts.service as u8,
            crate::discovery::local_device_form()
        );
        let s = &st.settings;
        out += &format!(
            "settings\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            s.shown_name(),
            s.name,
            s.public_relays as u8,
            s.lan_visible as u8,
            s.boot_online as u8,
            s.lock_control as u8,
            s.stay_awake as u8,
            s.language.as_str(),
            s.host_only as u8,
            s.theme.as_str(),
            s.hide_trans_tip as u8,
            s.theme_axes.as_str(),
            s.fleet_mode as u8,
        );
        // In the order of the list. home: the primary, answering; pdown: the
        // primary, not answering (the 4th field: the relay with the shortest
        // round trip that answers, carrying the data meanwhile); on / down:
        // another relay answering or not; wait: not probed yet; fail: the
        // last guest list did not go through.
        let up = |g: &Vec<RelayUrl>| st.relay_up.get(&g[0].to_string()).copied();
        let stand_in = s.relays.iter().skip(1).filter_map(|g| up(g).flatten().map(|ms| (ms, g))).min_by_key(|(ms, _)| *ms).map(|(_, g)| g[0].to_string());
        for (i, g) in s.relays.iter().enumerate() {
            let ok = st.relay_ok.get(&g[0].to_string()).copied();
            let primary = i == 0 && s.primary;
            let (state, via) = match (ok, up(g)) {
                (Some(false), _) => ("fail", None),
                (_, None) => ("wait", None),
                (_, Some(Some(_))) => (if primary { "home" } else { "on" }, None),
                (_, Some(None)) if primary => ("pdown", stand_in.clone()),
                (_, Some(None)) => ("down", None),
            };
            let ms = up(g).flatten().map_or_else(String::new, |m| m.to_string());
            out += &format!("relay\t{}\t{state}\t{}\t{ms}\n", url_list(g), via.unwrap_or_default());
        }
        if let Some(h) = &st.hosting {
            out += &format!("hosting\t{}\t{}\n", h.id, h.name);
        }
        if let Some(a) = &st.asking {
            out += &format!("asking\t{a}\n");
        }
        if let Some((n, t)) = &st.notice {
            out += &format!("notice\t{n}\t{}\n", t.replace(['\t', '\n'], " "));
        }
        if let Some(n) = &st.suggest {
            out += &format!("suggest\t{n}\n");
        }
        for c in st.codes.iter().filter(|c| c.by.is_none() && !c.expired()) {
            out += &format!("code\t{}\t{}\t{}\n", hex(&c.token), c.made.elapsed().as_secs(), c.text);
        }
        if let Some(b) = &st.batch {
            let now = rc_ident::proof::unix_now();
            out += &format!(
                "batch\t{}\t{}\t{}\t{}\n",
                b.enrolled.len(),
                b.max_devices,
                b.remaining_secs(now),
                b.is_usable(now) as u8,
            );
        }
        let open = sh.lobby_open(&st);
        let mut rows: Vec<String> = Vec::new();
        for d in st.store.listed() {
            rows.push(row(&st, &d.id, true, d.auto_accept, &self.sh.shown_name(&st, &d.id)));
        }
        for (id, p) in &st.peers {
            if st.store.get(id).is_some() || st.store.is_forgotten(id) || !open {
                continue;
            }
            let shown = match p.met {
                Some(Met::Code) => !matches!(p.status, Status::Refused(_)),
                Some(Met::Lan) => sh.lan_open(&st) && p.lan_active(),
                None => false,
            };
            if shown {
                rows.push(row(&st, id, false, false, &self.sh.shown_name(&st, id)));
            }
        }
        for r in rows {
            out += &r;
        }
        if sh.privacy.is_recovering() {
            out += "vdisplay-recovery\n";
        }
        if let Some(vd) = &sh.vdisplay {
            let (state, err) = format_driver_state(&vd.driver_state(false));
            let (lw, lh, lhz) = vd.last_local_spec();
            out += &format!("vdriver\t{state}\t{lw}\t{lh}\t{lhz}\t{err}\n");
            for d in vd.list() {
                out += &format_vdisp_row(&d);
            }
        }
        out
    }

    fn vdisplay_mgr(&self) -> Result<&crate::vdisplay::VirtualDisplayManager> {
        self.sh
            .vdisplay
            .as_ref()
            .ok_or_else(|| anyhow!("virtual display manager is disabled on this node"))
    }

    fn vdisplay_status(&self) -> Result<String> {
        let vd = self.vdisplay_mgr()?;
        let (state, err) = format_driver_state(&vd.driver_state(true));
        let count = vd.list().len();
        let (lw, lh, lhz) = vd.last_local_spec();
        Ok(format!("{state}\t{count}\t{lw}\t{lh}\t{lhz}\t{err}"))
    }

    fn vdisplay_list(&self) -> Result<String> {
        let vd = self.vdisplay_mgr()?;
        let mut out = String::new();
        for d in vd.list() {
            out += &format_vdisp_row(&d);
        }
        Ok(out)
    }

    fn vdisplay_add(&self, w: u16, h: u16, hz: u16) -> Result<String> {
        let vd = self.vdisplay_mgr()?;
        let info = self.sh.privacy.create_local_display(vd, w, h, hz)?;
        Ok(format!(
            "{}\t{}\t{}\t{}\t{}\t{}",
            info.slot, info.id, info.device_name, info.width, info.height, info.hz
        ))
    }

    fn vdisplay_close(&self, target: &str) -> Result<String> {
        let vd = self.vdisplay_mgr()?;
        let target = target.trim();
        if target.is_empty() {
            return Err(anyhow!("missing virtual display slot or id"));
        }
        let removed = if let Ok(slot) = target.parse::<u8>() {
            self.sh.privacy.close_display_by_slot(vd, slot)?
        } else {
            self.sh.privacy.close_local_display(vd, target)?
        };
        Ok(format!("{}\t{}", removed.slot, removed.id))
    }

    fn vdisplay_install(&self) -> Result<String> {
        let vd = self.vdisplay_mgr()?;
        vd.install_driver()?;
        Ok(String::new())
    }

    fn vdisplay_uninstall(&self) -> Result<String> {
        let vd = self.vdisplay_mgr()?;
        vd.uninstall_driver()?;
        Ok(String::new())
    }

    fn issue_code(&self) -> Result<String> {
        let (text, own) = {
            let mut st = self.sh.st.lock().unwrap();
            // A code issued while the lobby is closed cannot admit a guest.
            if !self.sh.lobby_open(&st) {
                return Err(anyhow!("{}", crate::i18n::tr(
                    "请先打开 Remote Control 大厅，再生成连接码",
                    "Open the Remote Control lobby before generating a connection code",
                )));
            }
            let mut token = [0u8; 8];
            getrandom::fill(&mut token).map_err(|e| anyhow!("random: {e}"))?;
            let home = net::home_relay(&self.sh.ep());
            // Every own relay (the primary first, it is first in the list):
            // the computer is on all of them, the receiver tries all at once.
            let own: Vec<RelayUrl> = st.settings.relays.iter().flatten().cloned().collect();
            let find = match home {
                _ if !own.is_empty() => Find::Relay(own),
                Some(h) => net::public_index(&h).map_or_else(|| Find::Relay(vec![h.clone()]), Find::Public),
                None => Find::Nowhere,
            };
            let code = ConnCode { device: self.sh.me, token, find, addrs: code_addrs(&self.sh.ep()) };
            let text = code.encode();
            log!("issued a connection code ({} addresses, {:?})", code.addrs.len(), code.find);
            let expires = rc_ident::proof::unix_now() + CODE_LIFETIME.as_secs();
            st.codes.push(Issued { token, text: text.clone(), made: Instant::now(), expires, by: None });
            (text, !st.settings.relays.is_empty())
        };
        if own {
            self.sh.send_invites_now();
        }
        Ok(text)
    }

    fn issue_batch_code(&self, ttl_hours: u64, max_devices: usize, reuse: bool) -> Result<String> {
        if !(1..=crate::batch::MAX_TTL_HOURS).contains(&ttl_hours) {
            bail!("ttl must be between 1 and {} hours", crate::batch::MAX_TTL_HOURS);
        }
        if !(1..=crate::batch::MAX_DEVICES_CAP).contains(&max_devices) {
            bail!("max-devices must be between 1 and {}", crate::batch::MAX_DEVICES_CAP);
        }
        let mut st = self.sh.st.lock().unwrap();
        let now = rc_ident::proof::unix_now();
        let recover_listed = st.batch.as_ref().and_then(|b| b.in_flight).is_some_and(|id| st.store.get(&id).is_some());
        if let Some(batch) = st.batch.as_mut() { batch.reconcile(&crate::batch::batch_path(&self.sh.opts.key), recover_listed)?; }
        let existing = st.batch.as_ref().filter(|b| reuse && b.is_usable(now));
        let token = if let Some(b) = existing { b.token } else {
            let mut fresh = [0u8; 16];
            getrandom::fill(&mut fresh).map_err(|e| anyhow!("random: {e}"))?;
            fresh
        };
        let home = net::home_relay(&self.sh.ep());
        let own: Vec<RelayUrl> = st.settings.relays.iter().flatten().cloned().collect();
        let find = match home {
            _ if !own.is_empty() => Find::Relay(own),
            Some(h) if st.settings.public_relays || net::public_index(&h).is_none() => {
                net::public_index(&h).map_or_else(|| Find::Relay(vec![h.clone()]), Find::Public)
            }
            _ => Find::Nowhere,
        };
        let code = BatchCode {
            controller: self.sh.me,
            token,
            find,
            addrs: code_addrs(&self.sh.ep()),
        };
        let text = code.encode();
        if let Some(b) = existing {
            if b.code_text != text {
                let mut refreshed = b.clone();
                refreshed.code_text.clone_from(&text);
                refreshed.save(&crate::batch::batch_path(&self.sh.opts.key))?;
                st.batch = Some(refreshed);
            }
            return Ok(text);
        }
        let batch = crate::batch::ActiveBatch {
            token,
            created_at: now,
            expires_at: now + ttl_hours * 3600,
            max_devices,
            enrolled: Vec::new(),
            in_flight: None,
            code_text: text.clone(),
        };
        batch.save(&crate::batch::batch_path(&self.sh.opts.key))?;
        st.batch = Some(batch);
        log!("issued a batch enrollment code (ttl={ttl_hours}h, max_devices={max_devices}, {} addresses)", code.addrs.len());
        Ok(text)
    }

    fn revoke_batch_code(&self) -> Result<String> {
        let mut st = self.sh.st.lock().unwrap();
        crate::batch::ActiveBatch::clear(&crate::batch::batch_path(&self.sh.opts.key))?;
        st.batch = None;
        log!("revoked active batch enrollment code");
        Ok(String::new())
    }

    fn revoke(&self, token: &str) -> Result<String> {
        let t = unhex8(token).ok_or_else(|| anyhow!("bad token"))?;
        let own = {
            let mut st = self.sh.st.lock().unwrap();
            st.codes.retain(|c| c.token != t);
            !st.settings.relays.is_empty()
        };
        self.sh.guests_wake.notify_one();
        if own {
            self.sh.send_invites_now();
        }
        Ok(String::new())
    }

    /// A connection code someone sent: meet its sender.
    fn paste(&self, text: &str) -> Result<String> {
        let Some((code, _)) = ConnCode::find(text) else {
            if BatchCode::find(text).is_some() || text.contains("rcb1") {
                return Err(anyhow!("{}", crate::i18n::tr(
                    "这是批量注册码，请通过 `remote-control set allow <注册码>` 或 deploy.toml 使用",
                    "This is a batch enrollment code; use `remote-control set allow <code>` or deploy.toml",
                )));
            }
            if RelayCode::find(text).is_some() {
                return Err(anyhow!("{}", crate::i18n::tr(
                    "这是中转码，请贴到「设置 → 自建中转」里",
                    "This is a relay code; paste it under Settings → Private Relay",
                )));
            }
            return Err(anyhow!("{}", if text.contains("rc1") {
                crate::i18n::tr(
                    "连接码不完整或者有错字，请对方重新复制一次",
                    "Connection code is incomplete or has a typo; ask them to copy it again",
                )
            } else {
                crate::i18n::tr("这不是连接码", "This is not a connection code")
            }));
        };
        if code.device == self.sh.me {
            return Err(anyhow!("{}", crate::i18n::tr(
                "这是本机发出的连接码，要发给对方用",
                "This connection code is from this computer; send it to the other device",
            )));
        }
        let mut st = self.sh.st.lock().unwrap();
        // A fresh code cancels any undelivered delete of this device; otherwise
        // our next hello would send EVENT_FORGET instead of redeeming the token.
        if st.store.is_forgotten(&code.device) {
            st.store.remove(&code.device);
            self.sh.save(&mut st);
        }
        let p = st.peers.entry(code.device).or_insert_with(Peer::new);
        p.token = Some(code.token);
        p.code_addrs = code.addrs.clone();
        p.home = match &code.find {
            Find::Relay(u) => u.clone(),
            Find::Public(n) => net::public_relay(*n).into_iter().collect(),
            Find::Nowhere => p.home.clone(),
        };
        p.invite = match &code.find {
            Find::Relay(u) if u.iter().all(|u| net::public_index(u).is_none()) => Some(u.clone()),
            _ => None,
        };
        rc_relay::tls::learn_all(&p.home);
        // Found on the LAN before: its code makes it a device met with a code
        // (it stays when the LAN no longer shows it).
        p.met = Some(Met::Code);
        p.redial = p.redial.wrapping_add(1);
        // Drop any stale connection so peer_loop dials the new code's addresses
        // and relay right away instead of waiting for `hello` to time out.
        if let Some(old) = p.conn.take() {
            p.since = None;
            old.close(0u32.into(), b"redial");
        }
        p.status = Status::Checking;
        log!("pasted a connection code of {}", code.device.fmt_short());
        self.sh.ensure(&mut st, code.device);
        Ok(code.device.to_string())
    }

    fn rename(&self, id: EndpointId, name: &str) -> String {
        let mut st = self.sh.st.lock().unwrap();
        if let Some(d) = st.store.get_mut(&id) {
            d.name = clean(name);
            self.sh.save(&mut st);
        }
        String::new()
    }

    /// Deletes a device from the list, or a device met with a code; it is
    /// told (now, or when next reached) and forgets this computer too.
    fn remove(&self, id: EndpointId) -> Result<String> {
        self.sh.drop_guest(id, "deleted")?;
        Ok(String::new())
    }

    /// Authorizes `id` to control this computer without confirmation ("My PC"),
    /// optionally seeding relay URLs / direct addresses parsed from an `rc1…` code.
    fn allow_device(&self, id: EndpointId, relays_csv: &str, addrs_csv: &str) -> Result<String> {
        if id == self.sh.me {
            return Err(anyhow!("cannot allow this device itself"));
        }
        let mut st = self.sh.st.lock().unwrap();
        self.sh.clear_pending(&mut st, &id)?;
        let d = st.store.add(id);
        d.auto_accept = true;
        d.tell = true;
        for u in relay_urls(relays_csv) {
            if !d.relays.contains(&u) {
                d.relays.push(u);
            }
        }
        for a in addrs_csv.split(',').filter_map(|s| s.trim().parse::<SocketAddr>().ok()) {
            if !d.addrs.contains(&a) {
                d.addrs.push(a);
            }
        }
        if let Some(p) = st.peers.get_mut(&id) {
            p.ask = Ask::None;
            p.say_no = false;
        }
        self.sh.save(&mut st);
        log!("CLI allow: authorized {} as auto-accept (My PC)", id.fmt_short());
        self.sh.ensure(&mut st, id);
        Ok(id.fmt_short().to_string())
    }


    fn allow_batch(&self, text: &str) -> Result<String> {
        let code = BatchCode::decode(text).map_err(|_| anyhow!("invalid batch enrollment code"))?;
        let id = code.controller;
        if id == self.sh.me { bail!("cannot allow this device itself"); }
        let mut st = self.sh.st.lock().unwrap();
        let mut next = st.pending_enrolls.clone();
        next.insert_code(code);
        next.save(&crate::batch::pending_path(&self.sh.opts.key))?;
        st.pending_enrolls = next;
        if let Some(p) = st.peers.get_mut(&id) {
            p.redial = p.redial.wrapping_add(1);
            if let Some(old) = p.conn.take() {
                p.since = None;
                old.close(0u32.into(), b"redial");
            }
        }
        self.sh.ensure(&mut st, id);
        Ok(id.fmt_short().to_string())
    }

    /// Revokes `id` from the device list, disconnecting any active session from it.
    fn revoke_device(&self, id: EndpointId) -> Result<String> {
        let active_match = {
            let st = self.sh.st.lock().unwrap();
            if let Some(h) = st.hosting.as_ref().filter(|h| h.id == id) {
                h.cut.store(true, std::sync::atomic::Ordering::SeqCst);
                true
            } else {
                false
            }
        };
        if active_match {
            host::close_sessions(net::CLOSE_DISCONNECTED);
            let privacy = self.sh.privacy.clone();
            if privacy.is_active() {
                let _ = std::thread::Builder::new()
                    .name("privacy-revoke".into())
                    .spawn(move || privacy.on_host_disconnect());
            }
        }
        let removed = self.sh.drop_guest(id, "revoked")?;
        Ok(if removed { id.fmt_short().to_string() } else { format!("{} (not listed)", id.fmt_short()) })
    }

    /// A relay code (`rcr1…`) pasted in the settings: this computer becomes
    /// an owner of that relay and uses it from now on. Waits for the relay.
    fn claim_relay(&self, text: &str) -> Result<String> {
        let Some(code) = RelayCode::find(text) else {
            return Err(anyhow!(
                "{}",
                if text.contains(rc_ident::relay_code::PREFIX) {
                    crate::i18n::tr(
                        "中转码不完整或者有错字，请重新复制一次",
                        "Relay code is incomplete or has a typo; please copy it again",
                    )
                } else {
                    crate::i18n::tr(
                        "这不是中转码（中转码以 rcr1 开头）",
                        "This is not a relay code (relay codes start with rcr1)",
                    )
                }
            ));
        };
        let ca = rc_relay::tls::ca();
        let name = self.sh.st.lock().unwrap().settings.shown_name();
        let claim = rc_relay::client::claim(&code, &self.sh.secret, &name, &ca);
        let urls = self.sh.rt.block_on(claim).map_err(relay_error)?;
        log!("joined the relay {}", url_list(&urls));
        self.put_relay(urls.clone(), false);
        Ok(url_list(&urls))
    }

    /// The own relay one of `urls` belongs to (all its addresses).
    fn own_relay(&self, urls: &str) -> Result<Vec<RelayUrl>> {
        let urls = relay_urls(urls);
        let st = self.sh.st.lock().unwrap();
        urls.iter().find_map(|u| group_of(&st.settings, u).cloned()).ok_or_else(|| {
            anyhow!("{}", crate::i18n::tr("还没有这个自建中转", "This private relay has not been added"))
        })
    }

    fn remove_relay(&self, urls: &str) -> Result<String> {
        let relay = self.own_relay(urls)?;
        self.settings(|s| {
            // The next one does not become the primary by moving up.
            s.primary &= s.relays.first() != Some(&relay);
            s.relays.retain(|g| *g != relay);
        });
        Ok(String::new())
    }

    /// 「设为首选」 on a relay of the list: the primary one from now on.
    fn use_relay(&self, urls: &str) -> Result<String> {
        let relay = self.own_relay(urls)?;
        log!("the relay {} is the primary one from now on", url_list(&relay));
        self.put_relay(relay, true);
        Ok(String::new())
    }

    /// 「取消首选」: no primary relay; every connection takes the best one.
    fn no_primary(&self) -> String {
        log!("no primary relay from now on: each connection takes the best one");
        self.settings(|s| s.primary = false)
    }

    /// Puts `relay` in the list: first and the primary one with `primary`,
    /// else last (where it is when already listed). The same relay at other
    /// addresses gives way to it.
    fn put_relay(&self, relay: Vec<RelayUrl>, primary: bool) {
        let mut st = self.sh.st.lock().unwrap();
        let before = relays_of(&st.settings, &st.relay_active);
        let at = st.settings.relays.iter().position(|g| *g == relay || g.iter().any(|u| relay.contains(u) || same_relay(u, &relay)));
        st.settings.relays.retain(|g| *g != relay && !g.iter().any(|u| relay.contains(u) || same_relay(u, &relay)));
        if primary {
            st.settings.relays.insert(0, relay);
            st.settings.primary = true;
        } else {
            let at = at.unwrap_or(st.settings.relays.len()).min(st.settings.relays.len());
            st.settings.relays.insert(at, relay);
        }
        self.sh.settings_changed(&mut st, before);
    }

    /// 我的电脑 (`on`) or 信任设备: only what this computer lets it do.
    fn set_auto(&self, id: EndpointId, on: bool) -> Result<String> {
        let mut st = self.sh.st.lock().unwrap();
        // The user's later "ask me" wins even if the controller's batch ACK is in flight.
        if !on { self.sh.clear_pending(&mut st, &id)?; }
        if let Some(d) = st.store.get_mut(&id) {
            d.auto_accept = on;
            self.sh.save(&mut st);
            // The Mac has no service to install (the lobby is the host).
            if on && !self.sh.opts.service && !cfg!(target_os = "macos") && crate::install::service_running().is_none() {
                st.suggest = Some(self.sh.shown_name(&st, &id));
            }
            self.sh.ensure(&mut st, id);
        }
        Ok(String::new())
    }

    /// 「记住」 on a temporary device: asks it; the two remember each other
    /// once it agrees (or asked too). "both" when that is now.
    fn remember(&self, id: EndpointId) -> Result<String> {
        let mut st = self.sh.st.lock().unwrap();
        if st.store.get(&id).is_some() {
            return Ok("both".into());
        }
        let available = self.sh.lan_open(&st) || self.sh.knows(&st, &id);
        let Some(p) = st.peers.get_mut(&id).filter(|_| available) else {
            return Err(anyhow!("{}", crate::i18n::tr("对方已经不在了", "The other device is no longer available")));
        };
        if p.ask == Ask::In {
            self.sh.befriend(&mut st, id, true);
            return Ok("both".into());
        }
        p.ask = Ask::Out;
        p.say_no = false;
        log!("asked {} to remember each other", id.fmt_short());
        self.sh.ensure(&mut st, id);
        Ok(String::new())
    }

    fn agree(&self, id: EndpointId) -> Result<String> {
        let mut st = self.sh.st.lock().unwrap();
        if st.peers.get(&id).is_none_or(|p| p.ask != Ask::In) {
            return Err(anyhow!("{}", crate::i18n::tr("对方的请求已经没了", "The request is no longer active")));
        }
        self.sh.befriend(&mut st, id, true);
        Ok(String::new())
    }

    fn refuse(&self, id: EndpointId) -> String {
        let mut st = self.sh.st.lock().unwrap();
        if let Some(p) = st.peers.get_mut(&id).filter(|p| p.ask == Ask::In) {
            p.ask = Ask::None;
            p.say_no = true;
            log!("did not agree to remember {}", id.fmt_short());
            self.sh.ensure(&mut st, id);
        }
        String::new()
    }

    fn cancel_remember(&self, id: EndpointId) -> String {
        let mut st = self.sh.st.lock().unwrap();
        if let Some(p) = st.peers.get_mut(&id).filter(|p| p.ask == Ask::Out) {
            p.ask = Ask::None;
            p.say_no = true;
            log!("cancelled remember request to {}", id.fmt_short());
            self.sh.ensure(&mut st, id);
        }
        String::new()
    }

    fn retry(&self, id: EndpointId) -> String {
        let mut st = self.sh.st.lock().unwrap();
        if let Some(p) = st.peers.get_mut(&id) {
            // Wake alone is intentionally ignored during a dial unless its
            // generation changed. A user's Retry must abandon that attempt.
            p.redial = p.redial.wrapping_add(1);
            if let Some(c) = p.conn.take() {
                c.close(0u32.into(), b"retry");
            }
            p.status = Status::Checking;
            p.since = None;
        }
        self.sh.ensure(&mut st, id);
        String::new()
    }

    /// Clears stale cached direct addresses for `id` (both on disk and in the
    /// running endpoint's remote state) when a viewer/terminal detects an active
    /// QUIC handshake abort from a poisoned IP.
    fn clear_addrs(&self, id: EndpointId) -> String {
        let purged = {
            let mut st = self.sh.st.lock().unwrap();
            self.sh.purge_cached_addrs(&mut st, &id)
        };
        let ep = self.sh.ep();
        self.sh.rt.spawn(async move {
            ep.clear_ip_addrs(id).await;
        });
        if purged {
            log!("{}: purged stale cached direct addresses on session request", id.fmt_short());
        }
        String::new()
    }

    /// How a session window reaches `id`: addresses, relays to try, this
    /// computer's own relay, whether public relays are on.
    fn dial(&self, id: EndpointId) -> String {
        let st = self.sh.st.lock().unwrap();
        let (mut addrs, mut relays) = self.sh.dial_plan(&st, &id, 0);
        // Prefer the lobby's live direct path and fresh LAN address first, while
        // keeping distinct saved buckets (OverlayV4, IPv6, LAN) so a session
        // window on a fresh ephemeral UDP port still has fallback routes if a
        // restricted WAN NAT pinhole does not accept packets from the new port.
        let live = st
            .peers
            .get(&id)
            .and_then(|p| p.conn.as_ref())
            .filter(|c| c.close_reason().is_none())
            .and_then(net::direct_addr);
        let lan = st.peers.get(&id).and_then(|p| p.lan.filter(|_| p.on_lan()).map(|(a, _)| a));
        if live.is_some() || lan.is_some() {
            addrs = net::merge_live_addrs(live, lan, &addrs);
        }
        // Only seed an otherwise cold viewer. Never displace or mix a socket-specific
        // NAT mapping with addresses that the node itself has reached.
        if addrs.is_empty() && st.store.get(&id).is_some_and(|d| !d.tell)
            && let Some(peer) = st.peers.get(&id)
        {
            addrs.extend(peer.view_hints.iter().filter(|(_, t)| t.elapsed() < VIEW_HINT_TTL).map(|(a, _)| *a));
        }
        let list = |v: Vec<String>| v.join(",");
        // Video never goes through a public relay: when the other side is at
        // a self-hosted relay, a session has no use for them.
        let home = st.peers.get(&id).map(|p| p.home.clone()).filter(|h| !h.is_empty());
        let home = home.or_else(|| st.store.get(&id).map(|d| d.relays.clone())).unwrap_or_default();
        if home.iter().any(|r| net::public_index(r).is_none()) {
            relays.retain(|r| net::public_index(r).is_none());
        } else if st.settings.public_relays {
            // Peer has no self-hosted relay: keep its reported public home first
            // and include the remaining public relays so a cold session window
            // does not time out if the peer switched public home relays.
            for u in net::public_relays() {
                if !relays.iter().any(|r| rc_proto::select::same_relay(r, &u)) {
                    relays.push(u);
                }
            }
        }
        let own_relays: Vec<String> =
            own_map(&st.settings, &st.relay_active).unwrap_or_default().iter().map(|r| r.to_string()).collect();
        format!(
            "{}\t{}\t{}\t{}\t{}",
            list(addrs.iter().map(|a| a.to_string()).collect()),
            list(relays.iter().map(|r| r.to_string()).collect()),
            list(own_relays),
            st.settings.public_relays as u8,
            self.sh.shown_name(&st, &id),
        )
    }

    /// A viewer's selected direct path is a hint for a different local socket.
    /// Only path_status on this node's own connection may promote it to Store.
    fn direct_seen(&self, id: EndpointId, addr: SocketAddr) -> Result<String> {
        let ip = addr.ip().to_canonical();
        let usable = addr.port() != 0
            && !ip.is_unspecified()
            && !ip.is_loopback()
            && !ip.is_multicast()
            && match ip {
                std::net::IpAddr::V4(v4) => !v4.is_link_local() && !v4.is_broadcast(),
                std::net::IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) != 0xfe80,
            };
        if !usable {
            return Err(anyhow!("unusable direct addr"));
        }
        let probe = {
            let mut st = self.sh.st.lock().unwrap();
            if st.store.get(&id).is_none_or(|d| d.tell) {
                return Ok(String::new());
            }
            let p = st.peers.entry(id).or_insert_with(Peer::new);
            let recent = p.view_hints.iter().any(|(a, t)| *a == addr && t.elapsed() < Duration::from_secs(5));
            p.view_hints.retain(|(a, t)| *a != addr && t.elapsed() < VIEW_HINT_TTL);
            p.view_hints.insert(0, (addr, Instant::now()));
            p.view_hints.truncate(2);
            !recent && p.conn.as_ref().is_some_and(|conn| {
                conn.close_reason().is_none() && net::selected_path_kind_rtt(conn).0 == PathKind::Public
                    && !net::has_direct_path(conn)
            })
        };
        if probe {
            self.sh.ep().try_direct_addr(id, addr);
        }
        Ok(String::new())
    }

    fn settings(&self, f: impl FnOnce(&mut Settings)) -> String {
        let mut st = self.sh.st.lock().unwrap();
        let before = relays_of(&st.settings, &st.relay_active);
        let before_boot = st.settings.boot_online;
        f(&mut st.settings);
        crate::power::STAY_AWAKE.store(st.settings.stay_awake, std::sync::atomic::Ordering::SeqCst);
        crate::i18n::set_pref(st.settings.language);
        crate::theme::set_pref(st.settings.theme);
        crate::theme::set_axes(st.settings.theme_axes);
        if self.sh.opts.service
            && before_boot != st.settings.boot_online
            && let Err(e) = crate::install::set_auto_start(st.settings.boot_online)
        {
            log!("set auto start: {e:#}");
        }
        self.sh.settings_changed(&mut st, before);
        String::new()
    }

    fn format_admin_res(&self, r: Result<String>) -> String {
        match r {
            Ok(body) => format!("ok\n{body}"),
            Err(e) => format!("err\t{}\n", format!("{e:#}").replace(['\t', '\n'], " ")),
        }
    }

    fn ensure_term_proxy(&self) -> Result<String> {
        let mut guard = self.sh.term_proxy.lock().unwrap();
        if let Some((addr, token)) = *guard {
            return Ok(format!("{addr}\t{}", term::encode_hex_32(&token)));
        }
        let mut token = [0u8; 32];
        getrandom::fill(&mut token).map_err(|e| anyhow!("getrandom: {e}"))?;
        let listener = self
            .sh
            .rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .context("bind term-proxy")?;
        let addr = listener.local_addr()?;
        *guard = Some((addr, token));
        let sh = self.sh.clone();
        self.sh.rt.spawn(async move {
            term_proxy_loop(sh, listener, token).await;
        });
        // Periodic idle evictor for pooled term connections (3 min idle TTL).
        let sh_reap = self.sh.clone();
        self.sh.rt.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            loop {
                tick.tick().await;
                if sh_reap.is_stopped() {
                    return;
                }
                let mut pool = sh_reap.term_pool.lock().await;
                pool.retain(|_, (conn, last)| {
                    let alive = conn.close_reason().is_none() && last.elapsed() < Duration::from_secs(180);
                    if !alive {
                        conn.close(0u32.into(), b"idle");
                    }
                    alive
                });
            }
        });
        Ok(format!("{addr}\t{}", term::encode_hex_32(&token)))
    }

    fn admin_call(&self, id: EndpointId, kind: u8, payload: String, wait: Duration) -> Result<String> {
        let conn = {
            let st = self.sh.st.lock().unwrap();
            st.peers
                .get(&id)
                .and_then(|p| p.conn.as_ref().filter(|c| c.close_reason().is_none()).cloned())
        }
        .ok_or_else(|| anyhow!("{}", crate::i18n::tr("目标设备当前不在线", "Target device is offline")))?;
        let (ok, resp) = self.sh.rt.block_on(meet::ask_admin(&conn, kind, payload, wait))?;
        if ok {
            Ok(resp)
        } else {
            Err(anyhow!("{resp}"))
        }
    }
}

impl Shared {
    fn admin_config_text(&self) -> String {
        let st = self.st.lock().unwrap();
        let s = &st.settings;
        let mut out = String::new();
        out += &format!("version={}\n", crate::update::APP_VERSION);
        out += &format!("service={}\n", self.opts.service as u8);
        out += &format!("name={}\n", clean(&s.name));
        out += &format!("shown_name={}\n", s.shown_name());
        for r in &s.relays {
            out += &format!("relay={}\n", url_list(r));
        }
        out += &format!("relay_primary={}\n", s.primary as u8);
        out += &format!("public_relays={}\n", s.public_relays as u8);
        out += &format!("lan_visible={}\n", s.lan_visible as u8);
        out += &format!("boot_online={}\n", s.boot_online as u8);
        out += &format!("lock_control={}\n", s.lock_control as u8);
        out += &format!("stay_awake={}\n", s.stay_awake as u8);
        out += &format!("host_only={}\n", s.host_only as u8);
        if let Some(dir) = self.opts.key.parent()
            && let Some(res) = crate::update::read_update_result(dir)
        {
            out += &format!("update_target={}\n", res.target_version);
            out += &format!("update_status={}\n", res.status);
            if let Some(attempt) = res.attempt_id {
                out += &format!("update_attempt={attempt}\n");
            }
            if !res.error.is_empty() {
                out += &format!("update_error={}\n", res.error);
            }
        }
        out
    }

    async fn apply_admin_config(self: &Arc<Self>, payload: &str) -> Result<String> {
        let mut relay_codes: Vec<String> = Vec::new();
        let mut clear_relays = false;
        {
            let mut st = self.st.lock().unwrap();
            let before = relays_of(&st.settings, &st.relay_active);
            let before_boot = st.settings.boot_online;
            for line in payload.lines() {
                let Some((k, v)) = line.split_once('=') else { continue };
                let v = v.trim();
                match k.trim() {
                    "name" => st.settings.name = clean(v),
                    "public_relays" => st.settings.public_relays = v != "0" && v != "false",
                    "lan_visible" => st.settings.lan_visible = v != "0" && v != "false",
                    "boot_online" => st.settings.boot_online = v != "0" && v != "false",
                    "lock_control" => st.settings.lock_control = v != "0" && v != "false",
                    "stay_awake" => st.settings.stay_awake = v != "0" && v != "false",
                    "host_only" => st.settings.host_only = v == "1" || v == "true",
                    "relay_primary" => st.settings.primary = v == "1" || v == "true",
                    "clear_relays" if v == "1" || v == "true" => clear_relays = true,
                    "relay_code" if !v.is_empty() => relay_codes.push(v.to_string()),
                    "relay" => {
                        let urls = relay_urls(v);
                        if !urls.is_empty() && !st.settings.relays.iter().flatten().any(|u| urls.contains(u)) {
                            st.settings.relays.push(urls);
                        }
                    }
                    _ => {}
                }
            }
            if clear_relays {
                st.settings.relays.clear();
                st.settings.primary = false;
            }
            crate::power::STAY_AWAKE.store(st.settings.stay_awake, std::sync::atomic::Ordering::SeqCst);
            if self.opts.service
                && before_boot != st.settings.boot_online
                && let Err(e) = crate::install::set_auto_start(st.settings.boot_online)
            {
                log!("remote admin set_auto_start: {e:#}");
            }
            self.settings_changed(&mut st, before);
        }
        // Join any supplied `rcr1...` relay codes asynchronously.
        for code in relay_codes {
            let parsed = rc_ident::relay_code::RelayCode::decode(&code).context("invalid relay code")?;
            let urls: Vec<RelayUrl> = parsed.urls;
            if urls.is_empty() {
                return Err(anyhow!("relay code has no valid URLs"));
            }
            rc_relay::tls::learn_all(&urls);
            let mut st = self.st.lock().unwrap();
            let before = relays_of(&st.settings, &st.relay_active);
            if !st.settings.relays.iter().flatten().any(|u| urls.contains(u)) {
                st.settings.relays.push(urls);
            }
            self.settings_changed(&mut st, before);
        }
        Ok(self.admin_config_text())
    }

    async fn handle_admin(self: &Arc<Self>, from: EndpointId, kind: u8, payload: String) -> Msg {
        let authorized = {
            let st = self.st.lock().unwrap();
            st.store.get(&from).is_some_and(|d| d.auto_accept)
        };
        if !authorized {
            return Msg::AdminResp {
                ok: false,
                payload: crate::i18n::tr(
                    "无权限：仅允许「我的电脑」（免确认）设备执行远程管理",
                    "Unauthorized: only auto-accept (My PC) controllers may run remote management",
                )
                .into(),
            };
        }
        match kind {
            proto::ADMIN_GET_CONFIG => Msg::AdminResp { ok: true, payload: self.admin_config_text() },
            proto::ADMIN_SET_CONFIG => match self.apply_admin_config(&payload).await {
                Ok(cfg) => Msg::AdminResp { ok: true, payload: cfg },
                Err(e) => Msg::AdminResp { ok: false, payload: format!("{e:#}") },
            },
            proto::ADMIN_CHECK_UPDATE => match crate::update::check().await {
                Ok(crate::update::CheckResult::UpToDate { current }) => {
                    Msg::AdminResp { ok: true, payload: format!("up_to_date\t{current}") }
                }
                Ok(crate::update::CheckResult::Available(m)) => {
                    let note = m.notes.lines().next().unwrap_or("").trim();
                    Msg::AdminResp { ok: true, payload: format!("available\t{}\t{note}", m.version) }
                }
                Err(e) => Msg::AdminResp { ok: false, payload: format!("{e:#}") },
            },
            proto::ADMIN_TRIGGER_UPDATE => {
                let Ok(permit) = self.pending_update.try_acquire() else {
                    return Msg::AdminResp { ok: false, payload: crate::i18n::tr("更新正在进行", "An update is already in progress").into() };
                };
                let svc = self.opts.service;
                if let Err(e) = crate::update::can_apply_unattended(svc) {
                    return Msg::AdminResp { ok: false, payload: format!("{e:#}") };
                }
                match crate::update::check().await {
                    Ok(crate::update::CheckResult::UpToDate { current }) => {
                        Msg::AdminResp { ok: true, payload: format!("up_to_date\t{current}") }
                    }
                    Ok(crate::update::CheckResult::Available(manifest)) => {
                        let next_ver = manifest.version.trim().trim_start_matches('v').to_string();
                        match crate::update::download_and_stage(&manifest, |_, _| {}).await {
                            Ok(stage) => {
                                let mut nonce = [0; 16];
                                if let Err(e) = getrandom::fill(&mut nonce) {
                                    return Msg::AdminResp { ok: false, payload: format!("update receipt: {e}") };
                                }
                                let attempt = hex(&nonce);
                                let open_lobby = !svc || {
                                    let st = self.st.lock().unwrap();
                                    self.lobby_open(&st)
                                };
                                // The updater waits for this PID. A spawn error must leave the current node online.
                                if let Err(e) = crate::update::spawn_apply_for_attempt(
                                    &stage, svc, open_lobby, Some(&next_ver), self.opts.key.parent(), Some(&attempt),
                                ) {
                                    return Msg::AdminResp { ok: false, payload: format!("{e:#}") };
                                }
                                permit.forget();
                                let node = Node { sh: self.clone() };
                                tokio::spawn(async move {
                                    tokio::time::sleep(Duration::from_millis(250)).await;
                                    node.stop_for_handoff().await;
                                    crate::goaway::done();
                                    std::process::exit(0);
                                });
                                let reply = if payload == "receipt-v1" {
                                    format!("updating\t{next_ver}\t{attempt}")
                                } else {
                                    format!("updating\t{next_ver}")
                                };
                                Msg::AdminResp { ok: true, payload: reply }
                            }
                            Err(e) => Msg::AdminResp { ok: false, payload: format!("{e:#}") },
                        }
                    }
                    Err(e) => Msg::AdminResp { ok: false, payload: format!("{e:#}") },
                }
            }
            _ => Msg::AdminResp { ok: false, payload: format!("unknown admin kind {kind}") },
        }
    }
}

async fn apply_relays(ep: &Endpoint, before: &net::Relays, after: &net::Relays) {
    let (old, new) = (map_urls(before), map_urls(after));
    for u in old.iter().filter(|u| !new.contains(u)) {
        ep.remove_relay(u).await;
    }
    for u in new.iter().filter(|u| !old.contains(u)) {
        let c = RelayConfig::from(u.clone());
        let c = if after.keep && after.own.contains(u) { c.keep_connected() } else { c };
        ep.insert_relay(u.clone(), Arc::new(c)).await;
    }
    log!("relays now: {}", new.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(", "));
}

/// Whether `u` is an address of the relay at `urls`: the same certificate pin.
fn same_relay(u: &RelayUrl, urls: &[RelayUrl]) -> bool {
    rc_relay::tls::pin_of(u).is_some_and(|p| urls.iter().any(|v| rc_relay::tls::pin_of(v) == Some(p)))
}

/// What a failed call to the own relay means to the user.
fn relay_error(e: anyhow::Error) -> anyhow::Error {
    match e.downcast_ref::<Refusal>() {
        Some(Refusal::UnknownKey) => anyhow!("{}", crate::i18n::tr(
            "这个中转码已经在中转上删掉了，请向中转的管理者要一个新的",
            "This relay code was deleted on the relay; ask the relay admin for a new one",
        )),
        Some(Refusal::NotOwner) => anyhow!("{}", crate::i18n::tr(
            "这台电脑已经被移出这台中转，请重新贴一次中转码",
            "This computer was removed from this relay; please paste a relay code again",
        )),
        Some(Refusal::Clock) => anyhow!("{}", crate::i18n::tr(
            "这台电脑的时间和中转相差太多，请先校准时间",
            "This computer's clock differs too much from the relay; please sync your clock",
        )),
        Some(r) => {
            if crate::i18n::is_en() {
                anyhow!("Relay refused ({})", r.word())
            } else {
                anyhow!("中转拒绝了（{}）", r.word())
            }
        }
        None => {
            let prefix = crate::i18n::tr("连不上中转：", "Cannot reach relay: ");
            anyhow!("{prefix}{e:#}")
        }
    }
}

fn format_driver_state(s: &crate::vdisplay::DriverState) -> (&'static str, String) {
    match s {
        crate::vdisplay::DriverState::Installed => ("installed", String::new()),
        crate::vdisplay::DriverState::NotInstalled => ("not_installed", String::new()),
        crate::vdisplay::DriverState::Installing => ("installing", String::new()),
        crate::vdisplay::DriverState::Failed(msg) => ("failed", msg.replace(['\t', '\r', '\n'], " ")),
    }
}

fn format_vdisp_row(d: &crate::vdisplay::VirtualDisplayInfo) -> String {
    let (src_kind, src_name) = match &d.source {
        crate::vdisplay::DisplaySource::Local => ("local", String::new()),
        crate::vdisplay::DisplaySource::Remote { peer_name, .. } => {
            ("remote", peer_name.replace(['\t', '\r', '\n'], " "))
        }
    };
    let expires = d.expires_in_secs().map(|s| s.to_string()).unwrap_or_default();
    format!(
        "vdisp\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        d.slot,
        d.id,
        d.device_name,
        d.width,
        d.height,
        d.hz,
        d.dpi_percent,
        d.kind.as_str(),
        src_kind,
        src_name,
        expires,
    )
}

/// One `dev` line of the snapshot.
fn row(st: &St, id: &EndpointId, listed: bool, auto: bool, name: &str) -> String {
    let p = st.peers.get(id);
    let (status, rtt, path) = match p.map_or(Status::Checking, |p| p.status) {
        Status::Checking => ("checking".to_string(), 0.0, 0),
        Status::Online { rtt_ms, path } => ("online".to_string(), rtt_ms, path.code()),
        Status::Offline => ("offline".to_string(), 0.0, 0),
        Status::Unreachable => ("unreachable".to_string(), 0.0, 0),
        Status::Refused(r) => (format!("refused:{r}"), 0.0, 0),
    };
    let met = match p.and_then(|p| p.met) {
        Some(Met::Lan) => "lan",
        Some(Met::Code) => "code",
        None => "-",
    };
    let lan = p.is_some_and(|p| p.on_lan()) as u8;
    let ask = match p.map_or(Ask::None, |p| p.ask) {
        Ask::Out => "out",
        Ask::In => "in",
        Ask::None => "-",
    };
    let phone = (st.store.get(id).is_some_and(|d| d.phone) || p.is_some_and(|p| p.phone)) as u8;
    let form = p
        .map(|p| p.form)
        .filter(|&f| f != proto::FORM_UNKNOWN)
        .or_else(|| st.store.get(id).map(|d| d.form))
        .unwrap_or(proto::FORM_UNKNOWN);
    let version = p.map(|p| p.version.as_str()).unwrap_or("");
    format!("dev\t{id}\t{}\t{}\t{met}\t{status}\t{rtt:.1}\t{path}\t{lan}\t{name}\t{ask}\t{phone}\t{form}\t{version}\n", listed as u8, auto as u8)
}

/// Only a listed, idle peer may use this fallback. A new paste changes redial.
/// Code addresses/tokens can outlive an incoming meet, so don't use them as
/// a freshness signal after the ordinary dial has already timed out.
fn saved_refresh_addrs<'a>(
    store: &'a Store, peer: Option<&Peer>, id: &EndpointId, redial: u64,
) -> Option<&'a [SocketAddr]> {
    let p = peer?;
    if p.redial != redial || p.on_lan()
        || p.conn.as_ref().is_some_and(|c| c.close_reason().is_none()) {
        return None;
    }
    Some(&store.get(id)?.addrs)
}

impl Shared {
    fn saved_port_targets(&self, id: &EndpointId, redial: u64) -> Vec<std::net::Ipv4Addr> {
        if self.is_stopped() || !self.opts.lan { return Vec::new(); }
        let st = self.st.lock().unwrap();
        // No relay configured, not just a round that happened to skip public relays.
        if st.settings.public_relays || !self.dial_plan(&st, id, 0).1.is_empty() {
            return Vec::new();
        }
        saved_refresh_addrs(&st.store, st.peers.get(id), id, redial)
            .map(discovery::saved_query_ips).unwrap_or_default()
    }
}

const SAVED_PORT_REFRESH_EVERY: Duration = Duration::from_secs(30);

fn saved_refresh_due(
    usable: bool, has_fallback: bool, outcome: &net::DialOutcome,
    last: Option<Instant>, now: Instant,
) -> bool {
    // The transport can report its own timeout before the outer dial budget
    // expires. Active handshake/authentication failures are not stale ports.
    let timed_out = match &outcome.result {
        net::DialResult::TimedOut => true,
        net::DialResult::Failed(err) => net::is_connect_timeout(err),
        net::DialResult::Connected(_) => false,
    };
    usable && !has_fallback && timed_out && !outcome.poisoned_addrs
        && last.is_none_or(|t| now.saturating_duration_since(t) >= SAVED_PORT_REFRESH_EVERY)
}

async fn dial_saved_port(
    sh: &Shared, id: EndpointId, redial: u64, ips: &[std::net::Ipv4Addr], tried: &[SocketAddr],
) -> Option<Connection> {
    let hint = discovery::saved_port_hint(&sh.me, &id, ips, tried).await?;
    let SocketAddr::V4(hint_v4) = hint else { return None };
    let current = || sh.saved_port_targets(&id, redial).contains(hint_v4.ip());
    if !current() { return None; }
    // Keep the hint separate from the normal round and its cache-purge path.
    // Only the ordinary authenticated meet/hello may report presence or save a route.
    let target = net::dial_addr(id, &[hint], &[]);
    let conn = tokio::time::timeout(Duration::from_secs(2), sh.ep().connect(target, meet::ALPN))
        .await.ok()?.ok()?;
    current().then_some(conn)
}

/// Keeps a meet connection to `id` while it should have a card (see the module comment).
/// The first try is `delay` from now, or sooner when woken.
async fn peer_loop(sh: Arc<Shared>, id: EndpointId, wake: Arc<Notify>, delay: Duration) {
    if !delay.is_zero() {
        let _ = tokio::time::timeout(delay, wake.notified()).await;
    }
    // Failed tries in a row (`redial_wait`); any wake-up starts over.
    let mut round = 0u32;
    let mut last_refresh = None;
    loop {
        let (addrs, relays, lan_fallback, invite, redial) = {
            let mut st = sh.st.lock().unwrap();
            if !sh.wanted(&st, &id) {
                if let Some(p) = st.peers.get_mut(&id) {
                    p.running = false;
                    if p.met == Some(Met::Lan) {
                        p.met = None;
                    }
                    if let Some(c) = p.conn.take() {
                        c.close(0u32.into(), b"forgotten");
                    }
                }
                st.peers.retain(|k, p| *k != id || p.met.is_some() || p.on_lan());
                drop(st);
                sh.changed();
                return;
            }
            let (addrs, relays) = sh.dial_plan(&st, &id, round);
            let lan_fallback = if relays.is_empty() {
                st.peers
                    .get(&id)
                    .and_then(|p| p.lan.filter(|_| p.on_lan()).map(|(a, _)| a))
                    .into_iter()
                    .collect()
            } else {
                Vec::new()
            };
            (
                addrs,
                relays,
                lan_fallback,
                st.peers.get(&id).and_then(|p| Some((p.invite.clone()?, p.token?))),
                st.peers.get(&id).map_or(0, |p| p.redial),
            )
        };
        if let Some((relay, token)) = invite {
            sh.bring_code(id, &relay, token, round).await;
        }
        round += 1;
        rc_relay::tls::learn_all(&relays);
        #[cfg(test)]
        let blocked = live::NO_DIAL.lock().unwrap().contains(&sh.me);
        #[cfg(not(test))]
        let blocked = false;
        let mut dial = std::pin::pin!(async {
            if blocked {
                tokio::time::sleep(CONNECT_WAIT).await;
                net::DialOutcome { result: net::DialResult::TimedOut, poisoned_addrs: false }
            } else {
                let ep = sh.ep();
                net::connect_with_fallback(&ep, id, &addrs, &relays, &lan_fallback, meet::ALPN, CONNECT_WAIT, || None).await
            }
        });
        let outcome = loop {
            tokio::select! {
                res = &mut dial => break Some(res),
                _ = wake.notified() => {
                    // Going away: the half-open dial goes now, so the
                    // endpoint's close need not wait for it.
                    if sh.is_stopped() || sh.st.lock().unwrap().peers.get(&id).is_some_and(|p| p.redial != redial) {
                        break None;
                    }
                }
            }
        };
        let Some(mut outcome) = outcome else {
            round = 0;
            continue;
        };
        // A changed listening port cannot be learned by retrying the old socket.
        // Healthy peers pay no query or extra wait; even repeated wakes can't
        // bypass the per-peer cooldown. Stop/forget/new-code wakes take priority.
        if saved_refresh_due(sh.opts.lan && !blocked, !relays.is_empty() || !lan_fallback.is_empty(),
            &outcome, last_refresh, Instant::now()) {
            let ips = sh.saved_port_targets(&id, redial);
            if !ips.is_empty() {
                last_refresh = Some(Instant::now());
                tokio::select! {
                    biased;
                    _ = wake.notified() => { round = 0; continue; }
                    refreshed = dial_saved_port(&sh, id, redial, &ips, &addrs) => {
                        if let Some(c) = refreshed {
                            log!("{}: authenticated meet dial after saved port refresh", id.fmt_short());
                            outcome.result = net::DialResult::Connected(c);
                        }
                    }
                }
            }
        }
        if outcome.poisoned_addrs {
            let mut st = sh.st.lock().unwrap();
            if sh.purge_cached_addrs(&mut st, &id) {
                log!(
                    "{}: purged stale cached direct addresses after handshake abort (falling back without cached IPs)",
                    id.fmt_short()
                );
            }
        }
        let conn = match outcome.result {
            net::DialResult::Connected(c) => c,
            other => {
                let why = match other {
                    net::DialResult::Failed(e) => format!("{e:#}"),
                    _ => format!("no answer within {} s", CONNECT_WAIT.as_secs()),
                };
                if sh.is_stopped() {
                    continue;
                }
                let wait = redial_wait(round);
                let forgotten = sh.st.lock().unwrap().store.is_forgotten(&id);
                if round <= 2 || round.is_multiple_of(20) {
                    let next = if forgotten && round >= FORGOTTEN_TRIES {
                        "deleted here: not tried again this run unless it shows up".to_string()
                    } else {
                        format!("next try in {} s", wait.as_secs())
                    };
                    log!("{} not reached ({} addresses, {} relays): {why}; {next}", id.fmt_short(), addrs.len(), relays.len());
                }
                {
                    let mut st = sh.st.lock().unwrap();
                    // A deleted device that stays away is told next run (or
                    // when it shows up), not tried forever.
                    let give_up = round >= FORGOTTEN_TRIES && st.store.is_forgotten(&id) && st.pending_enrolls.code(&id).is_none();
                    if let Some(p) = st.peers.get_mut(&id) {
                        // Its own connection to this computer still shows the card.
                        if p.conn.as_ref().is_none_or(|c| c.close_reason().is_some()) {
                            p.status = Status::Offline;
                            p.conn = None;
                            p.since = None;
                        }
                        if give_up {
                            p.running = false;
                        }
                    }
                    if give_up {
                        return;
                    }
                }
                sh.changed();
                let retry = {
                    let st = sh.st.lock().unwrap();
                    if st.peers.get(&id).is_some_and(|p| p.redial != redial) {
                        Duration::ZERO
                    } else if round == 1 && st.peers.get(&id).is_some_and(|p| p.met == Some(Met::Code) && p.token.is_some()) {
                        Duration::from_secs(2)
                    } else {
                        wait
                    }
                };
                // Woken (another network, seen on the LAN, it called in, a
                // retry, the lobby window opened): try now, from the start.
                if retry.is_zero() || tokio::time::timeout(retry, wake.notified()).await.is_ok() {
                    round = 0;
                }
                continue;
            }
        };
        round = 0;
        sh.track(&conn);
        let refused = talk(&sh, id, &conn, &wake).await;
        let gone = departed(&conn);
        let forgotten = !sh.wanted(&sh.st.lock().unwrap(), &id);
        conn.close(0u32.into(), if forgotten { b"forgotten" } else { b"bye" });
        {
            let mut st = sh.st.lock().unwrap();
            let listed = st.store.get(&id).is_some();
            if let Some(p) = st.peers.get_mut(&id) {
                if p.conn.as_ref().is_some_and(|c| c.stable_id() == conn.stable_id()) {
                    p.conn = None;
                    p.since = None;
                    if !refused {
                        p.status = Status::Offline;
                    }
                }
                if gone && !listed {
                    p.lan = None;
                    p.met = None;
                }
            }
        }
        sh.changed();
        if !refused && sh.st.lock().unwrap().peers.get(&id).is_some_and(|p| p.redial != redial || p.token.is_some()) {
            round = 0;
            continue;
        }
        let pause = if refused { REFIND_EVERY } else { Duration::from_secs(1) };
        let _ = tokio::time::timeout(pause, wake.notified()).await;
    }
}

fn is_lan_temp(st: &St, id: &EndpointId) -> bool {
    !st.store.devices.iter().any(|d| d.id == *id)
        && st.pending_enrolls.code(id).is_none()
        && st.peers.get(id).is_some_and(|p| p.met == Some(Met::Lan))
}

/// Accepts incoming `AdminReq` streams on an outgoing meet connection so remote
/// management works regardless of which peer initiated the meet connection.
async fn serve_admin_on_outgoing(sh: Arc<Shared>, conn: Connection) {
    let from = conn.remote_id();
    loop {
        match meet::next_hi(&conn).await {
            Ok(Some((Msg::AdminReq { kind, payload }, send))) => {
                let reply = sh.handle_admin(from, kind, payload).await;
                if let Err(e) = meet::answer(send, &reply).await {
                    log!("outgoing admin answer to {}: {e:#}", from.fmt_short());
                    break;
                }
            }
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
}

/// Says hello on `conn` (again whenever woken, and every `HELLO_AGAIN`
/// status rounds, or `LAN_HELLO_AGAIN` for LAN-only temporary peers), keeping
/// the status fresh, until the connection ends. Returns whether the other side refused.
async fn talk(sh: &Arc<Shared>, id: EndpointId, conn: &Connection, wake: &Notify) -> bool {
    let admin_task = tokio::spawn(serve_admin_on_outgoing(sh.clone(), conn.clone()));
    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _admin_guard = AbortOnDrop(admin_task);
    // When `conn` last answered a hello.
    let mut answered: Option<Instant> = None;
    let mut warmup = 8u32;
    let mut last_settle = Instant::now();
    loop {
        if conn.close_reason().is_some() {
            return false;
        }
        let (hi, sent, lan_temp, probe) = {
            let st = sh.st.lock().unwrap();
            if !sh.wanted(&st, &id) {
                return false;
            }
            let (hi, sent) = sh.hello(&st, &id);
            // It called again since `conn` last answered: it may have given
            // `conn` up (another network), so this hello waits less, and its
            // newer connection shows the card if `conn` does not answer.
            let called = st.peers.get(&id).and_then(|p| p.called);
            let probe = matches!((answered, called), (Some(a), Some(c)) if c > a);
            (hi, sent, is_lan_temp(&st, &id), probe)
        };
        let batch_token = match &hi { Msg::BatchEnroll { token, .. } => Some(*token), _ => None };
        let regular_hi = matches!(&hi, Msg::MeetHi { token: None, event: meet::EVENT_NONE, .. });
        let reply = if lan_temp {
            meet::ask_within(conn, &hi, LAN_ASK_WAIT).await
        } else if probe {
            meet::ask_within(conn, &hi, RIVAL_ASK_WAIT).await
        } else {
            meet::ask(conn, &hi).await
        };
        if reply.is_ok() {
            answered = Some(Instant::now());
        }
        match reply {
            Ok(Msg::MeetWelcome { name, home, event, platform, form, version, direct_wan_candidates }) => {
                let (first, done) = {
                    let mut st = sh.st.lock().unwrap();
                    if lan_temp && (conn.close_reason().is_some() || !sh.lan_open(&st)) { return false; }
                    if st.pending_enrolls.get(&id) != batch_token { return false; } // a replaced or cancelled request
                    if batch_token.is_some() {
                        if event != meet::EVENT_NONE || conn.remote_id() != id { return false; }
                        if let Err(e) = sh.confirm_pending(&mut st, id) { log!("save batch confirmation: {e:#}"); return false; }
                    }
                    let first = sent != meet::EVENT_FORGET && st.peers.get(&id).is_none_or(|p| p.conn.is_none());
                    let regular = regular_hi && event == meet::EVENT_NONE && conn.remote_id() == id
                        && st.store.get(&id).is_some_and(|d| !d.tell);
                    sh.welcomed(&mut st, &id, conn, name.clone(), home, sent, event, platform, form, version);
                    if regular { sh.receive_meet_wan(&mut st, conn, direct_wan_candidates); }
                    (first, sent == meet::EVENT_FORGET || !sh.wanted(&st, &id))
                };
                if first {
                    let (k, addr, rtt) = net::selected_path(conn);
                    log!("met {} ({name}) via {} {addr}, {rtt:.0} ms", id.fmt_short(), k.label());
                    if rtt > 240.0 {
                        spawn_rtt_settle(conn.clone());
                    }
                }
                sh.changed();
                if done {
                    return false;
                }
            }
            Ok(Msg::MeetRefuse { reason }) => {
                let mut st = sh.st.lock().unwrap();
                if lan_temp && (conn.close_reason().is_some() || !sh.lan_open(&st)) { return false; }
                if st.pending_enrolls.get(&id) != batch_token { return false; }
                if batch_token.is_some() {
                    if !matches!(reason, meet::REFUSE_BATCH_EXPIRED | meet::REFUSE_BATCH_FULL | meet::REFUSE_BATCH_INVALID) { return false; }
                    if let Err(e) = sh.clear_pending(&mut st, &id) { log!("save batch refusal: {e:#}"); return false; }
                }
                sh.refused(&mut st, &id, reason, sent);
                drop(st);
                sh.changed();
                return true;
            }
            Ok(_) => return false,
            Err(e) => {
                if conn.close_reason().is_some() || sh.is_stopped() {
                    // It ended meanwhile: not a hello without an answer.
                    return false;
                }
                let mut st = sh.st.lock().unwrap();
                let rival = sh.rival(&id, conn);
                match (rival, st.peers.get_mut(&id)) {
                    (Some(r), Some(p)) => {
                        log!("hello to {}: {e:#}; its newer connection shows it", id.fmt_short());
                        if p.conn.as_ref().is_none_or(|c| c.stable_id() == conn.stable_id()) {
                            p.conn = Some(r);
                            p.rtt_filter.reset();
                            p.since = Some(Instant::now());
                        }
                    }
                    _ => log!("hello to {}: {e:#}", id.fmt_short()),
                }
                return false;
            }
        }
        // Hello again now and then: when only this side can call, the other
        // side's news (a request to remember) comes back in the welcome.
        // Poll every 500 ms for the first 4 s of the connection so initial RTT
        // spikes settle visibly fast.
        let warmup_rounds = std::mem::take(&mut warmup);
        let mut rounds = 0u32;
        loop {
            let interval = if rounds < warmup_rounds {
                Duration::from_millis(500)
            } else {
                STATUS_EVERY
            };
            tokio::select! {
                _ = tokio::time::sleep(interval) => {
                    let (kind, rtt) = net::selected_path_kind_rtt(conn);
                    if rtt > 280.0 && last_settle.elapsed() >= Duration::from_secs(15) {
                        last_settle = Instant::now();
                        spawn_rtt_settle(conn.clone());
                    }
                    let mut st = sh.st.lock().unwrap();
                    if !sh.wanted(&st, &id) {
                        return false;
                    }
                    sh.path_status(&mut st, &id);
                    let peer_has_self_hosted = st
                        .peers
                        .get(&id)
                        .is_some_and(|p| their_relay(p, st.store.get(&id)).is_some());
                    let upgrade_relay = st.peers.get_mut(&id).is_some_and(|p| {
                        let elapsed = p.since.map(|t| t.elapsed()).unwrap_or(Duration::ZERO);
                        let cooldown_ok = p.last_relay_upgrade.is_none_or(|t| t.elapsed() >= RELAY_UPGRADE_COOLDOWN);
                        if should_upgrade_public_relay(kind, net::has_direct_path(conn), elapsed, peer_has_self_hosted, cooldown_ok) {
                            p.last_relay_upgrade = Some(Instant::now());
                            p.redial = p.redial.wrapping_add(1);
                            true
                        } else {
                            false
                        }
                    });
                    if upgrade_relay {
                        drop(st);
                        log!("{} stuck on public relay while self-hosted relay exists: redialing", id.fmt_short());
                        return false;
                    }
                    let every = if is_lan_temp(&st, &id) { LAN_HELLO_AGAIN } else { HELLO_AGAIN };
                    drop(st);
                    sh.changed();
                    rounds += 1;
                    // The 4 s of warmup rounds stand in for two `STATUS_EVERY` rounds.
                    let target = if warmup_rounds > 0 { warmup_rounds + every.saturating_sub(2) } else { every };
                    if rounds >= target {
                        break;
                    }
                }
                _ = wake.notified() => break,
                _ = conn.closed() => return false,
            }
        }
    }
}

/// Takes the connections of the endpoint `ep` while it is the current one.
async fn accept_loop(sh: Arc<Shared>, ep: Endpoint) {
    while let Some(incoming) = ep.accept().await {
        let sh = sh.clone();
        let ep = ep.clone();
        tokio::spawn(async move {
            let from = sh.incoming_from(&incoming.remote_addr());
            let floor = crate::cc::Floor::new();
            let server_cfg = ep
                .create_server_config_builder(vec![
                    proto::ALPN.to_vec(),
                    meet::ALPN.to_vec(),
                    term::ALPN.to_vec(),
                ])
                .set_transport_config(net::meet_transport_config_with_floor(floor.clone()))
                .build();
            let accepting = match incoming.accept_with(Arc::new(server_cfg)) {
                Ok(a) => a,
                Err(e) => return log!("incoming connection from {from} failed: {e:#}"),
            };
            let conn = match accepting.await {
                Ok(c) => c,
                Err(e) => return log!("incoming connection from {from} failed: {e:#}"),
            };
            if conn.alpn() == meet::ALPN {
                serve_meet(sh, conn).await;
            } else if conn.alpn() == proto::ALPN {
                serve_desktop(sh, conn, floor).await;
            } else if conn.alpn() == term::ALPN {
                serve_term(sh, conn).await;
            } else {
                conn.close(0u32.into(), b"unknown protocol");
            }
        });
    }
}

/// Whether the other side closed `conn` because it went away or forgot
/// this computer, not for a moment (a new endpoint, a failed hello): a
/// LAN card then goes now instead of `LAN_FORGET` after the last answer.
fn departed(conn: &Connection) -> bool {
    matches!(conn.close_reason(), Some(iroh::endpoint::ConnectionError::ApplicationClosed(c))
        if c.error_code.into_inner() == u64::from(net::CLOSE_STOPPED) || &c.reason[..] == b"forgotten")
}

/// Sends a short burst of 1-byte QUIC datagrams on a meet connection when RTT is
/// elevated, so `noq`'s RFC 6298 smoothed RTT decays within ~1.5 s instead of ~25 s.
fn spawn_rtt_settle(conn: Connection) {
    tokio::spawn(async move {
        let (_, start_rtt) = net::selected_path_kind_rtt(&conn);
        for step in 0..16u8 {
            if conn.close_reason().is_some() {
                break;
            }
            if conn.send_datagram(bytes::Bytes::from_static(&[0])).is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
            let _ = conn.send_datagram(bytes::Bytes::from_static(&[0]));
            tokio::time::sleep(Duration::from_millis(120)).await;
            let (_, rtt) = net::selected_path_kind_rtt(&conn);
            if step >= 4 && rtt > 0.0 && rtt <= 240.0 {
                break;
            }
            if step >= 8 && start_rtt > 0.0 && rtt >= start_rtt * 0.85 {
                break;
            }
        }
    });
}

async fn serve_meet(sh: Arc<Shared>, conn: Connection) {
    let from = conn.remote_id();
    if sh.leaving.load(std::sync::atomic::Ordering::SeqCst) {
        return conn.close(net::CLOSE_STOPPED.into(), b"leaving");
    }
    sh.track(&conn);
    // Ends with the connection, by itself: it takes the card offline then.
    let mut watching = false;
    loop {
        match meet::next_hi(&conn).await {
            Ok(Some((Msg::MeetHi { name, home, token, event, platform, form, version, direct_wan_candidates }, send))) => {
                let forget = event == meet::EVENT_FORGET && token.is_none();
                // A device met only on the LAN is let in for its LAN path;
                // when its handshake finished over a relay, that path opens
                // a moment later.
                let wait_lan = token.is_none() && net::lan_addr(&conn).is_none() && {
                    let st = sh.st.lock().unwrap();
                    !sh.knows(&st, &from) && !st.store.is_forgotten(&from) && st.settings.lan_visible
                };
                if wait_lan && net::wait_lan_addr(&conn, Duration::from_millis(1500)).await.is_none() {
                    log!("{} ({name}) is not on this LAN yet: {}", from.fmt_short(), net::describe_paths(&conn));
                }
                let reply = sh.on_hi(from, &conn, name, home, token, event, platform, form, version, direct_wan_candidates);
                let welcomed = matches!(reply, Msg::MeetWelcome { .. });
                let refused_forgotten = matches!(reply, Msg::MeetRefuse { reason } if reason == meet::REFUSE_FORGOTTEN);
                if let Err(e) = meet::answer(send, &reply).await {
                    log!("answer to {}: {e:#}", from.fmt_short());
                    break;
                }
                if refused_forgotten {
                    let mut st = sh.st.lock().unwrap();
                    if st.store.is_forgotten(&from) {
                        log!("{} told via refusal that it was deleted here", from.fmt_short());
                        st.store.remove(&from);
                        sh.save(&mut st);
                    }
                    if let Some(p) = st.peers.get_mut(&from) {
                        p.lan = None;
                        p.met = None;
                        p.conn = None;
                        p.since = None;
                        p.status = Status::Offline;
                        p.wake.notify_one();
                    }
                    drop(st);
                    sh.changed();
                    break;
                }
                if forget {
                    break;
                }
                if welcomed && !watching {
                    watching = true;
                    tokio::spawn(watch_incoming(sh.clone(), conn.clone()));
                }
            }
            Ok(Some((Msg::BatchEnroll { name, home, token, platform, form, version }, send))) => {
                let reply = match sh.on_batch_enroll(from, name, home, token, platform, form, version) {
                    Ok(reply) => reply,
                    Err(e) => { log!("save batch enrollment: {e:#}"); break; } // retry; never signal success on a disk error
                };
                let welcomed = matches!(reply, Msg::MeetWelcome { .. });
                if let Err(e) = meet::answer(send, &reply).await {
                    log!("batch-enroll answer to {}: {e:#}", from.fmt_short());
                    break;
                }
                if welcomed && !watching {
                    watching = true;
                    tokio::spawn(watch_incoming(sh.clone(), conn.clone()));
                }
            }
            Ok(Some((Msg::AdminReq { kind, payload }, send))) => {
                let reply = sh.handle_admin(from, kind, payload).await;
                if let Err(e) = meet::answer(send, &reply).await {
                    log!("admin answer to {}: {e:#}", from.fmt_short());
                    break;
                }
            }
            Ok(_) => break,
            Err(e) => {
                log!("meet connection from {}: {e:#}", from.fmt_short());
                break;
            }
        }
    }
}

/// A meet connection the other device opened. While this computer has no
/// connection of its own to it (its calls may not get through when only the
/// other side can reach out), the card shows this one, so both sides show
/// each other as long as either connection holds.
///
/// A device forgotten here (deleted, or a temporary one when the lobby
/// closed) loses this connection too: it dials again, is refused and drops
/// its card, instead of showing this computer online.
async fn watch_incoming(sh: Arc<Shared>, conn: Connection) {
    let from = conn.remote_id();
    let mine = |p: &Peer| p.conn.as_ref().is_some_and(|c| c.stable_id() == conn.stable_id());
    if let Some(p) = sh.st.lock().unwrap().peers.get_mut(&from) {
        p.called = Some(Instant::now());
        // Shown over this computer's connection: its task checks that one now.
        if p.conn.as_ref().is_some_and(|c| c.stable_id() != conn.stable_id() && c.close_reason().is_none()) {
            p.wake.notify_one();
        }
    }
    let mut last_settle = Instant::now();
    let mut initial_checked = false;
    let mut warmup_rounds = 0u32;
    let mut path_logged = false;
    let attached = Instant::now();
    loop {
        {
            let mut st = sh.st.lock().unwrap();
            // A LAN device holding a LAN connection here is on the LAN, even
            // when its discovery answers pause (a phone in the background) and
            // this computer's own connection to it went over a relay.
            let lan_ok = is_lan_conn(&conn)
                && st.peers.get_mut(&from).is_some_and(|p| {
                    if p.met == Some(Met::Lan)
                        && let Some(a) = net::lan_addr(&conn)
                    {
                        p.lan = Some((a, Instant::now()));
                    }
                    p.met == Some(Met::Lan)
                });
            if sh.is_stopped() || !(sh.knows(&st, &from) || sh.lan_open(&st) && lan_ok) {
                drop(st);
                if !sh.is_stopped() {
                    log!("{} no longer known or on this LAN: closing its connection ({})", from.fmt_short(), net::describe_paths(&conn));
                }
                conn.close(0u32.into(), b"forgotten");
                break;
            }
            if let Some(p) = st.peers.get_mut(&from) {
                if conn.close_reason().is_none() && p.conn.as_ref().is_none_or(|c| c.close_reason().is_some()) {
                    p.conn = Some(conn.clone());
                    p.rtt_filter.reset();
                    p.since = Some(Instant::now());
                    path_logged = false;
                }
                if mine(p) && !path_logged {
                    // Logged once a path is selected (a moment after the handshake).
                    let (k, addr, rtt) = net::selected_path(&conn);
                    if k != PathKind::None || attached.elapsed() >= PATH_LOG_WAIT {
                        path_logged = true;
                        log!("{} reached this computer: shown over its connection, {} {addr}, {rtt:.0} ms", from.fmt_short(), k.label());
                        if rtt > 240.0 && !initial_checked {
                            initial_checked = true;
                            last_settle = Instant::now();
                            spawn_rtt_settle(conn.clone());
                        }
                    }
                }
                if mine(p) {
                    let (kind, rtt) = net::selected_path_kind_rtt(&conn);
                    if rtt > 280.0 && last_settle.elapsed() >= Duration::from_secs(15) {
                        last_settle = Instant::now();
                        spawn_rtt_settle(conn.clone());
                    }
                    sh.path_status(&mut st, &from);
                    let peer_has_self_hosted = st
                        .peers
                        .get(&from)
                        .is_some_and(|p| their_relay(p, st.store.get(&from)).is_some());
                    if let Some(p) = st.peers.get_mut(&from) {
                        let elapsed = p.since.map(|t| t.elapsed()).unwrap_or(Duration::ZERO);
                        let cooldown_ok = p.last_relay_upgrade.is_none_or(|t| t.elapsed() >= RELAY_UPGRADE_COOLDOWN);
                        if should_upgrade_public_relay(kind, net::has_direct_path(&conn), elapsed, peer_has_self_hosted, cooldown_ok) {
                            p.last_relay_upgrade = Some(Instant::now());
                            p.redial = p.redial.wrapping_add(1);
                            p.wake.notify_one();
                            log!("{} incoming on public relay while self-hosted relay exists: dialing over its relay", from.fmt_short());
                        }
                    }
                    drop(st);
                    sh.changed();
                }
            }
        }
        let interval = if warmup_rounds < 8 {
            warmup_rounds += 1;
            Duration::from_millis(500)
        } else {
            STATUS_EVERY
        };
        tokio::select! {
            _ = conn.closed() => break,
            _ = tokio::time::sleep(interval) => {}
        }
    }
    let mut st = sh.st.lock().unwrap();
    if departed(&conn)
        && st.store.get(&from).is_none()
        && let Some(p) = st.peers.get_mut(&from)
    {
        // It forgot this computer: only a new code or the LAN brings it back.
        p.lan = None;
        p.met = None;
    }
    if st.peers.get(&from).is_some_and(mine) {
        if let Some(p) = st.peers.get_mut(&from) {
            p.conn = None;
            p.rtt_filter.reset();
            p.since = None;
            p.status = Status::Offline;
        }
        sh.ensure(&mut st, from);
        drop(st);
        sh.changed();
    }
}

/// A desktop session request: who it is (its proof), whether it may, then the session.
async fn serve_desktop(sh: Arc<Shared>, conn: Connection, floor: crate::cc::Floor) {
    let remote = conn.remote_id();
    let streams = tokio::time::timeout(Duration::from_secs(5), conn.accept_bi()).await;
    let Ok(Ok((mut send, mut recv))) = streams else {
        return log!("desktop connection from {}: no control stream", remote.fmt_short());
    };
    let hello = match tokio::time::timeout(Duration::from_secs(5), read_msg(&mut recv)).await {
        Ok(Ok(Msg::Hello { caps, proof, quality, vdisplay })) =>
            (host::Hello { caps, quality, vdisplay, restore_vdisplays: Vec::new(), private_grant: None }, proof),
        Ok(Ok(Msg::HelloWithVdisplayMemory { caps, proof, quality, vdisplay, restore_vdisplays })) =>
            (host::Hello { caps, quality, vdisplay, restore_vdisplays, private_grant: None }, proof),
        Ok(Ok(Msg::PrivateHello { caps, proof, quality, vdisplay, grant })) if caps & proto::CAN_DETACHED_DISPLAY != 0 =>
            (host::Hello { caps, quality, vdisplay, restore_vdisplays: Vec::new(), private_grant: Some(grant) }, proof),
        _ => {
            conn.close(net::CLOSE_NOT_MET.into(), b"expected hello");
            return;
        }
    };
    let device = match ident::identify(remote, &hello.1) {
        Ok(d) => d,
        Err(e) => {
            log!("desktop connection from {}: {e:#}", remote.fmt_short());
            conn.close(net::CLOSE_NOT_MET.into(), b"bad proof");
            return;
        }
    };
    let Admitted { name, auto_accept } = match admit(&sh, device, &conn, &mut send, &Msg::Waiting.encode()).await {
        Ok(a) => a,
        Err(code) => {
            log!("refused a session from {} (close code {code})", device.fmt_short());
            conn.close(code.into(), b"refused");
            return;
        }
    };
    log!("{name} ({}) controls this computer now", device.fmt_short());
    sh.changed();
    let r = host::session(
        conn.clone(),
        send,
        recv,
        hello.0,
        sh.opts.pipe,
        sh.opts.service,
        device.to_string(),
        name.clone(),
        sh.vdisplay.clone(),
        sh.privacy.clone(),
        auto_accept,
        floor,
    )
    .await;
    match r {
        Ok(()) => log!("{name} left"),
        Err(e) => log!("session with {name} ended: {e:#}"),
    }
    // Lost on the way (no close from either side): the viewer comes back
    // with the same session for a while, and is let in again without asking.
    let lost = transport_lost(conn.close_reason().as_ref());
    if lost {
        log!("the connection to {name} was lost: let in again without asking for {} s", LINGER.as_secs());
    }
    end_use(&mut sh.st.lock().unwrap(), lost);
    sh.changed();
}

/// Whether a session's connection ended without a close from either side
/// (no packets for the idle timeout, or a stateless reset after the other
/// side's endpoint went away): not the viewer leaving, nor this computer
/// ending it (【断开】, stopping, a refusal).
fn transport_lost(reason: Option<&iroh::endpoint::ConnectionError>) -> bool {
    use iroh::endpoint::ConnectionError;
    matches!(reason, Some(ConnectionError::TimedOut | ConnectionError::Reset))
}

/// Local loopback proxy loop for pooled CLI `exec`/`cp` streams.
async fn term_proxy_loop(sh: Arc<Shared>, listener: tokio::net::TcpListener, token: [u8; 32]) {
    loop {
        if sh.is_stopped() {
            return;
        }
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let sh = sh.clone();
        tokio::spawn(async move {
            let _ = handle_term_proxy_conn(sh, stream, token).await;
        });
    }
}

/// Dials a fresh `term::ALPN` QUIC connection using this node's already-warm endpoint.
async fn dial_term_fresh(sh: &Arc<Shared>, target: EndpointId) -> Result<Connection> {
    let (addrs, relays) = {
        let st = sh.st.lock().unwrap();
        let (mut addrs, mut relays) = sh.dial_plan(&st, &target, 0);
        let live = st
            .peers
            .get(&target)
            .and_then(|p| p.conn.as_ref())
            .filter(|c| c.close_reason().is_none())
            .and_then(net::direct_addr);
        let lan = st.peers.get(&target).and_then(|p| p.lan.filter(|_| p.on_lan()).map(|(a, _)| a));
        if live.is_some() || lan.is_some() {
            addrs = net::merge_live_addrs(live, lan, &addrs);
        }
        let home = st.peers.get(&target).map(|p| p.home.clone()).filter(|h| !h.is_empty());
        let home = home.or_else(|| st.store.get(&target).map(|d| d.relays.clone())).unwrap_or_default();
        if home.iter().any(|r| net::public_index(r).is_none()) {
            relays.retain(|r| net::public_index(r).is_none());
        } else if st.settings.public_relays {
            for u in net::public_relays() {
                if !relays.iter().any(|r| rc_proto::select::same_relay(r, &u)) {
                    relays.push(u);
                }
            }
        }
        if relays.is_empty() {
            relays = own_map(&st.settings, &st.relay_active).unwrap_or_default();
            if st.settings.public_relays && relays.is_empty() {
                relays.extend(net::public_relays());
            }
        }
        (addrs, relays)
    };
    rc_relay::tls::learn_all(&relays);
    let ep = sh.ep();
    let outcome = net::connect_with_fallback(&ep, target, &addrs, &relays, &[], term::ALPN, Duration::from_secs(15), || None).await;
    if outcome.poisoned_addrs {
        let mut st = sh.st.lock().unwrap();
        if let Some(d) = st.store.get_mut(&target) {
            d.addrs.clear();
            let _ = st.store.save();
        }
    }
    match outcome.result {
        net::DialResult::Connected(c) => Ok(c),
        net::DialResult::Failed(e) if format!("{e:#}").contains("no application protocol") || format!("{e:#}").contains("ALPN") => {
            bail!(
                "{}",
                crate::i18n::tr(
                    "对方的 remote-control 版本太旧，没有终端功能，请对方更新",
                    "The remote peer's remote-control version is too old and lacks terminal support; ask them to update",
                )
            )
        }
        net::DialResult::Failed(e) if !format!("{e:#}").contains("timed out") => {
            bail!("{}{e:#}", crate::i18n::tr("连不上对方：", "Could not connect to peer: "))
        }
        _ => bail!(
            "{}",
            crate::i18n::tr(
                "连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）",
                "Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)",
            )
        ),
    }
}

/// Acquires a pooled `term::ALPN` connection to `target` and opens a bi-stream; if the
/// cached connection was closed (e.g. older v1 host that closes after 1 stream), redials once.
async fn open_pooled_term_stream(
    sh: &Arc<Shared>,
    target: EndpointId,
) -> Result<(Connection, iroh::endpoint::SendStream, iroh::endpoint::RecvStream)> {
    let cached = {
        let mut pool = sh.term_pool.lock().await;
        pool.get_mut(&target).and_then(|(c, last)| {
            if c.close_reason().is_none() {
                *last = Instant::now();
                Some(c.clone())
            } else {
                None
            }
        })
    };
    if let Some(conn) = cached {
        if let Ok((send, recv)) = conn.open_bi().await {
            return Ok((conn, send, recv));
        }
        let mut pool = sh.term_pool.lock().await;
        pool.remove(&target);
    }
    let conn = dial_term_fresh(sh, target).await?;
    let (send, recv) = conn.open_bi().await.context("open pooled term stream")?;
    {
        let mut pool = sh.term_pool.lock().await;
        pool.insert(target, (conn.clone(), Instant::now()));
    }
    Ok((conn, send, recv))
}

async fn handle_term_proxy_conn(sh: Arc<Shared>, stream: tokio::net::TcpStream, expected_token: [u8; 32]) -> Result<()> {
    use tokio::io::AsyncReadExt;
    let _ = stream.set_nodelay(true);
    let (mut tcp_r, mut tcp_w) = stream.into_split();
    let mut tok = [0u8; 32];
    tcp_r.read_exact(&mut tok).await?;
    if tok != expected_token {
        return Ok(());
    }
    let mut id_bytes = [0u8; 32];
    tcp_r.read_exact(&mut id_bytes).await?;
    let target = EndpointId::from_bytes(&id_bytes)?;
    let Some((term::OPEN, open_payload)) = term::read_frame_io(&mut tcp_r).await? else {
        return Ok(());
    };
    let mut open = match term::Open::decode(&open_payload) {
        Ok(o) => o,
        Err(e) => {
            let _ = term::write_frame_io(&mut tcp_w, term::ERROR, format!("{e:#}").as_bytes()).await;
            return Ok(());
        }
    };
    // Connected from this node's own device key: empty proof authenticates directly as `sh.me`.
    open.proof.clear();

    let (conn, mut q_send, mut q_recv) = match open_pooled_term_stream(&sh, target).await {
        Ok(x) => x,
        Err(e) => {
            let _ = term::write_frame_io(&mut tcp_w, term::ERROR, format!("{e:#}").as_bytes()).await;
            return Ok(());
        }
    };
    if let Err(e) = term::write_frame(&mut q_send, term::OPEN, &open.encode()).await {
        // Stale pooled connection: evict and retry once on a fresh connection.
        sh.term_pool.lock().await.remove(&target);
        match open_pooled_term_stream(&sh, target).await {
            Ok((c2, mut s2, r2)) => {
                if let Err(e2) = term::write_frame(&mut s2, term::OPEN, &open.encode()).await {
                    let _ = term::write_frame_io(&mut tcp_w, term::ERROR, format!("{e2:#}").as_bytes()).await;
                    return Ok(());
                }
                q_send = s2;
                q_recv = r2;
                let _ = c2;
            }
            Err(_) => {
                let _ = term::write_frame_io(&mut tcp_w, term::ERROR, format!("{e:#}").as_bytes()).await;
                return Ok(());
            }
        }
    }

    // Pump frames bidirectionally between local CLI TCP and remote QUIC bi-stream.
    let up = tokio::spawn(async move {
        while let Ok(Some((k, p))) = term::read_frame_io(&mut tcp_r).await {
            if term::write_frame(&mut q_send, k, &p).await.is_err() {
                break;
            }
        }
        let _ = q_send.finish();
    });
    let down = tokio::spawn(async move {
        while let Ok(Some((k, p))) = term::read_frame(&mut q_recv).await {
            if term::write_frame_io(&mut tcp_w, k, &p).await.is_err() {
                break;
            }
        }
    });
    let _ = down.await;
    up.abort();
    // Refresh last-used timestamp if still alive.
    if conn.close_reason().is_none() {
        let mut pool = sh.term_pool.lock().await;
        if let Some((_, last)) = pool.get_mut(&target) {
            *last = Instant::now();
        }
    } else {
        sh.term_pool.lock().await.remove(&target);
    }
    Ok(())
}

/// Appends one compact JSONL audit record to `agent-audit.jsonl` next to `device.key`.
fn append_agent_audit(
    key_path: &Path,
    device: EndpointId,
    name: &str,
    open: &term::Open,
    outcome: &Result<term::ServeOutcome>,
    duration_ms: u64,
) {
    use std::io::Write;
    let path = key_path.with_file_name("agent-audit.jsonl");
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let summary: String = open.text.chars().take(160).collect();
    let (exit_code, timed_out, err_str) = match outcome {
        Ok(o) => (o.exit_code, o.timed_out, None),
        Err(e) => (None, false, Some(format!("{e:#}"))),
    };
    let rec = serde_json::json!({
        "ts": ts,
        "peer_id": device.fmt_short().to_string(),
        "peer_name": name,
        "what": format!("{:?}", open.what),
        "shell": open.shell.as_str(),
        "elevated": open.is_elevated(),
        "detach": open.is_detach(),
        "cwd": open.cwd,
        "summary": summary,
        "exit_code": exit_code,
        "timed_out": timed_out,
        "error": err_str,
        "duration_ms": duration_ms,
    });
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{rec}");
    }
}

/// A shell, command or copy (`term`): supports both single-stream v1 clients and
/// pooled multi-stream v2 clients reusing one QUIC connection.
async fn serve_term(sh: Arc<Shared>, conn: Connection) {
    let remote = conn.remote_id();
    let Ok(Ok((mut send, mut recv))) = tokio::time::timeout(Duration::from_secs(5), conn.accept_bi()).await else {
        return log!("terminal connection from {}: no stream", remote.fmt_short());
    };
    let open = match tokio::time::timeout(Duration::from_secs(5), term::read_frame(&mut recv)).await {
        Ok(Ok(Some((term::OPEN, b)))) => term::Open::decode(&b).ok(),
        _ => None,
    };
    let Some(open) = open else {
        return conn.close(net::CLOSE_NOT_MET.into(), b"expected open");
    };
    let device = match ident::identify(remote, &open.proof) {
        Ok(d) => d,
        Err(e) => {
            log!("terminal connection from {}: {e:#}", remote.fmt_short());
            return conn.close(net::CLOSE_NOT_MET.into(), b"bad proof");
        }
    };
    let allow_locked = open.what != term::What::Shell;
    let Admitted { name, auto_accept } =
        match admit_inner(&sh, device, &conn, &mut send, &term::frame(term::WAITING, &[]), allow_locked).await {
            Ok(a) => a,
            Err(code) => {
                log!("refused a terminal request from {} (close code {code})", device.fmt_short());
                return conn.close(code.into(), b"refused");
            }
        };

    // Release the hosting slot back to LINGER once each stream finishes so an
    // idle pooled CLI connection (up to 180 s) does not lock out other
    // auto-accept devices with CLOSE_BUSY.
    struct HostingUseGuard {
        sh: Arc<Shared>,
        linger: bool,
    }
    impl Drop for HostingUseGuard {
        fn drop(&mut self) {
            end_use(&mut self.sh.st.lock().unwrap(), self.linger);
            self.sh.changed();
        }
    }

    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let spawn_stream = |sh: Arc<Shared>,
                        conn: Connection,
                        open: term::Open,
                        send: iroh::endpoint::SendStream,
                        recv: iroh::endpoint::RecvStream,
                        name: String,
                        active: Arc<std::sync::atomic::AtomicUsize>| {
        active.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let guard = HostingUseGuard { sh: sh.clone(), linger: open.what != term::What::Shell };
        tokio::spawn(async move {
            let _hosting_guard = guard;
            let started = Instant::now();
            let what = open.what;
            let ai_admin = sh.st.lock().unwrap().settings.ai_admin;
            log!(
                "{name} ({}): {what:?}{}",
                device.fmt_short(),
                if what == term::What::Exec { format!(" {:?}", open.text) } else { String::new() }
            );
            sh.changed();
            host::track(&conn);
            let r = term::serve(open.clone(), conn.clone(), send, recv, sh.opts.service, ai_admin, sh.vdisplay.clone()).await;
            host::untrack(&conn, &sh.privacy).await;
            if let Err(e) = &r {
                log!("{what:?} for {name}: {e:#}");
            }
            append_agent_audit(&sh.opts.key, device, &name, &open, &r, started.elapsed().as_millis() as u64);
            active.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        });
    };

    // `admit_inner` already acquired the first hosting use for `open`.
    spawn_stream(sh.clone(), conn.clone(), open, send, recv, name.clone(), active.clone());

    // Keep accepting additional bi-streams on this admitted connection (pooled CLI reuse).
    // Old v1 clients close `conn` immediately after 1 stream, which terminates this loop at once.
    loop {
        let wait = if active.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            Duration::from_secs(180)
        } else {
            Duration::from_secs(3600)
        };
        tokio::select! {
            _ = conn.closed() => break,
            res = tokio::time::timeout(wait, conn.accept_bi()) => {
                match res {
                    Ok(Ok((s2, mut r2))) => {
                        let open2 = match tokio::time::timeout(Duration::from_secs(5), term::read_frame(&mut r2)).await {
                            Ok(Ok(Some((term::OPEN, b)))) => term::Open::decode(&b).ok(),
                            _ => None,
                        };
                        if let Some(open2) = open2 {
                            let re_admitted = {
                                let mut st = sh.st.lock().unwrap();
                                hosting_over(&mut st);
                                match &st.hosting {
                                    Some(h) if h.id == device => {
                                        start_hosting(&sh, &mut st, device, &name);
                                        true
                                    }
                                    Some(h) if can_yield_idle_hosting(h.id, h.uses, device, auto_accept) => {
                                        st.hosting = None;
                                        start_hosting(&sh, &mut st, device, &name);
                                        true
                                    }
                                    None if auto_accept => {
                                        start_hosting(&sh, &mut st, device, &name);
                                        true
                                    }
                                    _ => false,
                                }
                            };
                            if !re_admitted {
                                conn.close(net::CLOSE_BUSY.into(), b"hosting ended");
                                break;
                            }
                            spawn_stream(sh.clone(), conn.clone(), open2, s2, r2, name.clone(), active.clone());
                        }
                    }
                    Ok(Err(_)) => break,
                    Err(_) => {
                        if active.load(std::sync::atomic::Ordering::SeqCst) == 0 {
                            conn.close(0u32.into(), b"idle");
                            break;
                        }
                    }
                }
            }
        }
    }
    sh.changed();
}

struct Admitted {
    name: String,
    /// True only when the peer is saved as an auto-accept ("my computer") device.
    auto_accept: bool,
}

/// Whether `device` may control this computer now (`target-plan` 2, 6):
/// "my computer" goes in; otherwise the user is asked (one popup at a time,
/// not on the lock screen). On success the
/// session is marked as hosted and its bar shows. Errors are close codes.
async fn admit(sh: &Arc<Shared>, device: EndpointId, conn: &Connection, send: &mut iroh::endpoint::SendStream, waiting: &[u8]) -> Result<Admitted, u32> {
    admit_inner(sh, device, conn, send, waiting, false).await
}

/// When `allow_locked_auto` is true (non-desktop `exec`/`cp` from an `auto_accept`
/// "my computer" peer), admission succeeds even when the host is locked or headless.
async fn admit_inner(
    sh: &Arc<Shared>,
    device: EndpointId,
    conn: &Connection,
    send: &mut iroh::endpoint::SendStream,
    waiting: &[u8],
    allow_locked_auto: bool,
) -> Result<Admitted, u32> {
    let (kind, name, mut visibility) = {
        let mut st = sh.st.lock().unwrap();
        if device == sh.me {
            return Err(net::CLOSE_NOT_MET);
        }
        let name = sh.shown_name(&st, &device);
        let listed = st.store.get(&device).cloned();
        let auto_accept = listed.as_ref().is_some_and(|d| d.auto_accept);
        hosting_over(&mut st);
        match &st.hosting {
            Some(h) if h.id != device => {
                if !can_yield_idle_hosting(h.id, h.uses, device, auto_accept) {
                    return Err(net::CLOSE_BUSY);
                }
                if !(allow_locked_auto && auto_accept) && !st.settings.lock_control && !desktop::user_desktop_shown() {
                    return Err(net::CLOSE_LOCKED);
                }
                log!(
                    "yielding idle LINGER for {} to auto-accept device {name} ({})",
                    h.name,
                    device.fmt_short()
                );
                st.hosting = None;
                start_hosting(sh, &mut st, device, &name);
                return Ok(Admitted { name, auto_accept });
            }
            // Already let in: one more window, shell or command.
            Some(_) => {
                start_hosting(sh, &mut st, device, &name);
                return Ok(Admitted { name, auto_accept });
            }
            None => {}
        }
        if !(allow_locked_auto && auto_accept) && !st.settings.lock_control && !desktop::user_desktop_shown() {
            return Err(net::CLOSE_LOCKED);
        }
        if st.handoff_host.as_ref().is_some_and(|(hid, _, deadline)| *hid == device && Instant::now() < *deadline) {
            let (_, hname, _) = st.handoff_host.take().unwrap();
            let shown = if hname.is_empty() { name } else { hname };
            start_hosting(sh, &mut st, device, &shown);
            log!("resumed hosting {shown} ({}) after service handoff", device.fmt_short());
            return Ok(Admitted { name: shown, auto_accept });
        }
        if auto_accept {
            start_hosting(sh, &mut st, device, &name);
            return Ok(Admitted { name, auto_accept: true });
        }
        if !desktop::user_desktop_shown() {
            return Err(net::CLOSE_LOCKED);
        }
        let met = st.peers.get(&device).and_then(|p| p.met).filter(|m| match m {
            Met::Lan => sh.lan_open(&st),
            Met::Code => sh.lobby_open(&st),
        });
        // A device asking from the LAN is met on the LAN, as its hello would
        // be (`on_hi`), even if its lobby connection just went away.
        let met = met.or_else(|| {
            let on_lan = st.peers.get(&device).is_some_and(|p| p.on_lan()) || net::lan_addr(conn).is_some();
            (on_lan && st.settings.lan_visible && !st.store.is_forgotten(&device)).then(|| {
                st.peers.entry(device).or_insert_with(Peer::new).met = Some(Met::Lan);
                Met::Lan
            })
        });
        let kind = match (&listed, met) {
            (Some(_), _) => Kind::Trusted,
            (None, Some(m)) => Kind::New { via_code: m == Met::Code },
            (None, None) => return Err(net::CLOSE_NOT_MET),
        };
        if st.asking.is_some() {
            return Err(net::CLOSE_BUSY);
        }
        st.asking = Some(name.clone());
        let visibility = (kind == Kind::New { via_code: false }).then(|| sh.lan_visibility.subscribe());
        (kind, name, visibility)
    };
    sh.changed();
    let _ = send.write_all(waiting).await;
    log!("asking whether {name} ({}) may control this computer", device.fmt_short());
    let mut asking = consent::ask(&name, kind, ASK_WAIT);
    let answer = tokio::select! {
        a = &mut asking.rx => a.unwrap_or(Answer::Cancelled),
        _ = lan_visibility_changed(&mut visibility) => {
            asking.cancel();
            Answer::Cancelled
        }
        _ = conn.closed() => {
            asking.cancel();
            Answer::Cancelled
        }
        _ = tokio::time::sleep(ASK_WAIT + Duration::from_secs(2)) => {
            asking.cancel();
            Answer::NoAnswer
        }
    };
    log!("answer for {name}: {answer:?}");
    let mut st = sh.st.lock().unwrap();
    st.asking = None;
    match answer {
        Answer::Deny => return Err(net::CLOSE_DENIED),
        Answer::NoAnswer | Answer::Cancelled => return Err(net::CLOSE_NO_ANSWER),
        Answer::Allow => {}
        Answer::AllowAlways => {
            // As if the user had made it "my device" in the lobby.
            if let Some(d) = st.store.get_mut(&device).filter(|d| !d.auto_accept) {
                d.auto_accept = true;
                sh.save(&mut st);
                log!("{name} ({}) is now allowed without asking", device.fmt_short());
                sh.ensure(&mut st, device);
            }
        }
    }
    if conn.close_reason().is_some() || lan_consent_expired(st.settings.lan_visible, visibility.as_ref()) {
        return Err(net::CLOSE_NO_ANSWER);
    }
    if st.hosting.as_ref().is_some_and(|h| h.id != device) {
        return Err(net::CLOSE_BUSY);
    }
    let auto_accept = st.store.get(&device).is_some_and(|d| d.auto_accept);
    start_hosting(sh, &mut st, device, &name);
    Ok(Admitted { name, auto_accept })
}

async fn lan_visibility_changed(visibility: &mut Option<watch::Receiver<bool>>) {
    if let Some(visibility) = visibility {
        let _ = visibility.changed().await;
    } else {
        std::future::pending::<()>().await;
    }
}

fn lan_consent_expired(visible: bool, visibility: Option<&watch::Receiver<bool>>) -> bool {
    visibility.is_some_and(|v| !visible || v.has_changed().unwrap_or(true))
}

/// Whether an incoming `remember` request (`meet::EVENT_ASK`) should pop up a
/// native desktop consent dialog instead of waiting silently for a closed lobby.
fn should_prompt_remember_popup(lobby_ui_visible: bool, asking_busy: bool, user_desktop: bool) -> bool {
    !lobby_ui_visible && !asking_busy && user_desktop
}

/// An idle hosting slot (`uses == 0`, only keeping `LINGER` alive after an
/// `exec`/copy or dropped session) yields immediately when another saved
/// "my computer" (`auto_accept`) connects instead of returning `CLOSE_BUSY`.
fn can_yield_idle_hosting(host_id: EndpointId, uses: u32, incoming: EndpointId, auto_accept: bool) -> bool {
    host_id != incoming && uses == 0 && auto_accept
}

fn start_hosting(sh: &Arc<Shared>, st: &mut St, id: EndpointId, name: &str) {
    if let Some(h) = st.hosting.as_mut().filter(|h| h.id == id) {
        h.uses += 1;
        h.idle_since = None;
        return;
    }
    crate::power::wake_screen();
    let cut = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let bar = {
        let cut = cut.clone();
        let privacy = sh.privacy.clone();
        ctlbar::show(name, move || {
            cut.store(true, std::sync::atomic::Ordering::SeqCst);
            host::close_sessions(net::CLOSE_DISCONNECTED);
            if privacy.is_active() {
                let p = privacy.clone();
                let _ = std::thread::Builder::new()
                    .name("privacy-ctlbar-disconnect".into())
                    .spawn(move || p.on_host_disconnect());
            }
        })
    };
    st.hosting = Some(Hosting { id, name: name.to_string(), _bar: bar, uses: 1, idle_since: None, cut });
}

/// One use of the hosting ended. `linger`: it was a command or a copy, or a
/// desktop session whose connection was lost (`transport_lost`), so the
/// permission stays `LINGER` for the next one (the viewer reconnects with
/// the same session for up to 45 s). 【断开】 ends it anyway.
fn end_use(st: &mut St, linger: bool) {
    let Some(h) = st.hosting.as_mut() else { return };
    h.uses = h.uses.saturating_sub(1);
    if h.uses > 0 {
        return;
    }
    if linger && !h.cut.load(std::sync::atomic::Ordering::SeqCst) {
        h.idle_since = Some(Instant::now());
    } else {
        st.hosting = None;
    }
}

/// Clears a hosting nothing uses any more (`LINGER` over, or 【断开】).
fn hosting_over(st: &mut St) -> bool {
    let over = st.hosting.as_ref().is_some_and(|h| {
        h.uses == 0 && (h.cut.load(std::sync::atomic::Ordering::SeqCst) || h.idle_since.is_none_or(|t| t.elapsed() > LINGER))
    });
    if over {
        st.hosting = None;
    }
    over
}

/// Looks for devices on the LAN while the lobby is open.
async fn discovery_loop(sh: Arc<Shared>) {
    let mut logged = BTreeSet::new();
    loop {
        if sh.is_stopped() {
            return;
        }
        let mut visibility = sh.lan_visibility.subscribe();
        let visible = *visibility.borrow_and_update();
        if !visible || !sh.lobby_open(&sh.st.lock().unwrap()) {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        let scan = tokio::select! {
            biased;
            _ = visibility.changed() => continue,
            result = discovery::scan(Duration::from_millis(1500), &sh.me) => result,
        };
        let found = match scan {
            Ok(f) => f,
            Err(e) => {
                log!("LAN search: {e:#}");
                Vec::new()
            }
        };
        let mut try_direct = Vec::new();
        {
            let mut st = sh.st.lock().unwrap();
            // A result from before a toggle (even off then on) is no longer current.
            if !sh.lan_open(&st) || visibility.has_changed().unwrap_or(true) {
                continue;
            }
            for f in found {
                if logged.insert(f.id) {
                    log!("found {} ({}) on the LAN at {}", f.name, f.id.fmt_short(), f.addr);
                }
                let forgotten = st.store.is_forgotten(&f.id);
                let p = st.peers.entry(f.id).or_insert_with(Peer::new);
                let addr_changed = p.lan.is_none_or(|(a, _)| a != f.addr);
                let was_seen = p.on_lan();
                p.lan = Some((f.addr, Instant::now()));
                if f.form != proto::FORM_UNKNOWN {
                    p.form = f.form;
                }
                if p.name.is_empty() {
                    p.name = clean(&f.name);
                }
                if p.met.is_none() && !forgotten {
                    p.met = Some(Met::Lan);
                }
                let no_direct = p
                    .conn
                    .as_ref()
                    .filter(|c| c.close_reason().is_none())
                    .is_some_and(|c| !net::has_direct_path(c));
                if let Some(conn) = p.conn.as_ref().filter(|c| c.close_reason().is_none())
                    && (!was_seen || addr_changed || !net::has_direct_path(conn))
                {
                    try_direct.push((f.id, f.addr));
                }
                // Just appeared or moved to a new port: abort any stale dial and try now.
                // Also wake `peer_loop` (rate-limited) when the card is Online only over
                // a relay (e.g. an incoming server-side connection where `try_direct_addr`
                // is a no-op) so our own client-side dial can upgrade directly over LAN.
                let online = matches!(p.status, Status::Online { .. });
                let lan_upgrade = no_direct
                    && (!was_seen
                        || addr_changed
                        || p.last_lan_upgrade.is_none_or(|t| t.elapsed() >= LAN_UPGRADE_COOLDOWN));
                if lan_upgrade {
                    p.last_lan_upgrade = Some(Instant::now());
                }
                let kick = ((!was_seen || addr_changed) && !online) || lan_upgrade || !p.running;
                if addr_changed && !online {
                    p.redial = p.redial.wrapping_add(1);
                }
                if kick {
                    sh.ensure(&mut st, f.id);
                }
            }
        }
        if !try_direct.is_empty() {
            let ep = sh.ep();
            for (id, addr) in try_direct {
                ep.try_direct_addr(id, addr);
            }
        }
        sh.changed();
        tokio::time::sleep(DISCOVERY_EVERY.saturating_sub(Duration::from_millis(1500))).await;
    }
}

/// Once a second: codes that expired, and in service mode what follows from
/// the lobby window closing (`target-plan` 6.5): codes void, temporary
/// devices forgotten.
async fn housekeeping(sh: Arc<Shared>) {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if sh.is_stopped() {
            return;
        }
        let mut st = sh.st.lock().unwrap();
        st.codes.retain(|c| c.by.is_some() || c.made.elapsed() < CODE_KEEP);
        if st.handoff_host.as_ref().is_some_and(|(_, _, deadline)| Instant::now() >= *deadline) {
            st.handoff_host = None;
        }
        let over = hosting_over(&mut st);
        let lapsed = lapse_asks(&sh, &mut st);
        if sh.lobby_check(&mut st) || over || lapsed {
            drop(st);
            sh.changed();
        }
    }
}

/// Whether the process with this id (as text, from the lobby) still runs.
/// Two lobby windows that both still run are not one reopened.
#[cfg(windows)]
fn process_alive(pid: &str) -> bool {
    use windows::Win32::{
        Foundation::{CloseHandle, STILL_ACTIVE},
        System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    let Ok(pid) = pid.split('-').next().unwrap_or(pid).parse::<u32>() else { return false };
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let alive = GetExitCodeProcess(h, &mut code).is_ok() && code == STILL_ACTIVE.0 as u32;
        let _ = CloseHandle(h);
        alive
    }
}

#[cfg(not(windows))]
fn process_alive(pid: &str) -> bool {
    let Ok(pid) = pid.split('-').next().unwrap_or(pid).parse::<i32>() else { return false };
    pid > 0 && (unsafe { libc::kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

/// Clears temporary discovery state without revoking an existing authorization.
fn clear_lan_discovery_peers(
    peers: &mut BTreeMap<EndpointId, Peer>,
    store: &Store,
    pending: &crate::batch::PendingEnrolls,
) -> BTreeSet<EndpointId> {
    let mut closed = BTreeSet::new();
    for (id, p) in peers {
        if p.met != Some(Met::Lan) || store.get(id).is_some() {
            continue;
        }
        p.met = None;
        p.lan = None;
        p.ask = Ask::None;
        p.say_no = false;
        if !store.is_forgotten(id) && pending.code(id).is_none() {
            p.redial = p.redial.wrapping_add(1);
            p.conn = None;
            p.since = None;
            p.status = Status::Offline;
            closed.insert(*id);
        }
        p.wake.notify_one();
    }
    closed
}

/// What follows from the lobby window closing in service mode.
fn lobby_closed(st: &mut St) {
    st.codes.clear();
    // Devices met on the LAN stay while "visible on the LAN" is on (see `lan_open`).
    let keep_lan = st.settings.lan_visible;
    for p in st.peers.values_mut() {
        if keep_lan && p.met == Some(Met::Lan) {
            continue;
        }
        p.met = None;
        p.token = None;
        p.invite = None;
        p.ask = Ask::None;
        p.say_no = false;
        p.wake.notify_one();
    }
}

/// Requests to remember each other that are over: the two remember each
/// other now, or the other side went away without answering (its window
/// closed), which this computer's user is told.
fn lapse_asks(sh: &Shared, st: &mut St) -> bool {
    let open = sh.lobby_open(st);
    let mut unanswered = Vec::new();
    let mut any = false;
    for (id, p) in st.peers.iter_mut() {
        if p.ask == Ask::None && !p.say_no {
            continue;
        }
        let listed = st.store.get(id).is_some();
        if listed || p.met.is_none() || !open {
            if p.ask == Ask::Out && !listed && open {
                unanswered.push(*id);
            }
            p.ask = Ask::None;
            p.say_no = false;
            any = true;
        }
    }
    for id in unanswered {
        let name = sh.shown_name(st, &id);
        log!("{} ({name}) went away without answering the request to remember each other", id.fmt_short());
        let msg = if crate::i18n::is_en() {
            format!("\"{name}\" did not respond")
        } else {
            format!("「{name}」没有回应")
        };
        sh.notice(st, msg);
    }
    any
}

/// One list `guests_loop` keeps on one relay.
struct Track<T> {
    sent: Option<T>,
    synced_at: Option<Instant>,
    retry_at: Option<Instant>,
    last_error: String,
}

impl<T: Clone + PartialEq> Track<T> {
    fn new(sent: Option<T>) -> Self {
        Track { sent, synced_at: None, retry_at: None, last_error: String::new() }
    }

    /// Whether `list` should go out now (`refresh` also re-syncs periodically
    /// when unchanged so relay-side kicks reach this computer).
    fn due(&self, list: &T, refresh: Option<Duration>) -> bool {
        if let Some(at) = self.retry_at {
            return Instant::now() >= at;
        }
        self.sent.as_ref() != Some(list)
            || refresh.is_some_and(|every| self.synced_at.is_none_or(|at| at.elapsed() >= every))
    }

    /// Takes the outcome of sending `list`; true if it went through.
    fn note(&mut self, r: Result<()>, relay: &[RelayUrl], what: &str, list: &T) -> bool {
        const RETRY: Duration = Duration::from_secs(30);
        match r {
            Ok(()) => {
                self.sent = Some(list.clone());
                self.synced_at = Some(Instant::now());
                self.retry_at = None;
                self.last_error.clear();
                true
            }
            Err(e) => {
                let e = format!("{e:#}");
                if e != self.last_error {
                    log!("{what} on {}: {e}; trying again every {} s", relay[0], RETRY.as_secs());
                    self.last_error = e;
                }
                self.retry_at = Some(Instant::now() + RETRY);
                false
            }
        }
    }
}

/// What `guests_loop` told one own relay.
struct RelayTrack {
    guests: Track<Vec<Guest>>,
    invites: Track<Vec<Invite>>,
}

/// Keeps this computer's guest list and connection codes on every own
/// relay: each whole list goes out at start (the codes only once there are
/// any), as soon as it changes, and when the relay's watch (`watch_relay`)
/// asks, which it does at once when a guest is kicked there: the answer
/// names the kicked guests, they are dropped here and the shorter list goes
/// to every relay. A relay too old for a watch gets the list every
/// `GUEST_SYNC_EVERY` instead. Again 30 s after a failure.
async fn guests_loop(sh: Arc<Shared>) {
    /// Looked at again this long after the last change at the latest.
    const EVERY: Duration = Duration::from_secs(2);
    let mut tracked: BTreeMap<Vec<RelayUrl>, RelayTrack> = BTreeMap::new();
    let mut watches: BTreeMap<Vec<RelayUrl>, tokio::task::JoinHandle<()>> = BTreeMap::new();
    loop {
        if sh.is_stopped() || sh.leaving.load(std::sync::atomic::Ordering::SeqCst) {
            for (_, w) in watches {
                w.abort();
            }
            return;
        }
        let (relays, mut guests, invites) = {
            let st = sh.st.lock().unwrap();
            if st.settings.relays.is_empty() {
                // No lists to publish. Still reconcile previously tracked relays below.
                (Vec::new(), Vec::new(), Vec::new())
            } else {
                (st.settings.relays.clone(), sh.guests(&st), sh.invites(&st))
            }
        };
        let removed: Vec<Vec<RelayUrl>> = tracked.keys().filter(|r| !relays.contains(r)).cloned().collect();
        for old in removed {
            // The same relay at other addresses (`choose_relay`) gets the
            // lists below: empty ones first would cut its guests off meanwhile.
            let moved = relays.iter().any(|g| old.iter().any(|u| same_relay(u, g)));
            if !moved {
                let _ = tokio::time::timeout(Duration::from_secs(2), sh.send_guests(&old, &[])).await;
                if tracked[&old].invites.sent.as_ref().is_none_or(|i| !i.is_empty()) {
                    let _ = tokio::time::timeout(Duration::from_secs(2), sh.send_invites(&old, &[])).await;
                }
            }
            tracked.remove(&old);
            sh.st.lock().unwrap().relay_ok.remove(&old[0].to_string());
        }
        watches.retain(|r, w| {
            let keep = relays.contains(r);
            if !keep {
                w.abort();
                sh.watching.lock().unwrap().remove(r);
            }
            keep
        });
        for relay in &relays {
            watches.entry(relay.clone()).or_insert_with(|| tokio::spawn(watch_relay(sh.clone(), relay.clone())));
        }
        for relay in &relays {
            let RelayTrack { guests: g, invites: i } = tracked.entry(relay.clone()).or_insert_with(|| RelayTrack { guests: Track::new(None), invites: Track::new(Some(Vec::new())) });
            let asked = sh.resync.lock().unwrap().remove(relay);
            let refresh = (!sh.watching.lock().unwrap().contains(relay)).then_some(GUEST_SYNC_EVERY);
            if asked || g.due(&guests, refresh) {
                let r = sh.send_guests(relay, &guests).await;
                let dropped = r.as_ref().ok().cloned().unwrap_or_default();
                let ok = g.note(r.map(|_| ()).map_err(relay_error), relay, "guest list", &guests);
                sh.st.lock().unwrap().relay_ok.insert(relay[0].to_string(), ok);
                if !dropped.is_empty() {
                    let mut changed = false;
                    for id in dropped {
                        match sh.drop_guest(id, "kicked on relay") {
                            Ok(v) => changed |= v,
                            Err(e) => log!("persist relay removal: {e:#}"),
                        }
                    }
                    // The relays before this one in the list get the shorter list too.
                    sh.guests_wake.notify_one();
                    if changed {
                        guests = {
                            let st = sh.st.lock().unwrap();
                            sh.guests(&st)
                        };
                        let r2 = sh.send_guests(relay, &guests).await;
                        let ok2 = g.note(r2.map(|_| ()).map_err(relay_error), relay, "guest list", &guests);
                        sh.st.lock().unwrap().relay_ok.insert(relay[0].to_string(), ok2);
                    }
                }
                sh.changed();
            }
            if i.due(&invites, None) {
                i.note(sh.send_invites(relay, &invites).await, relay, "connection codes", &invites);
            }
        }
        let _ = tokio::time::timeout(EVERY, sh.guests_wake.notified()).await;
    }
}

/// Without a watch, how often the guest list goes to a relay to hear of kicks.
const GUEST_SYNC_EVERY: Duration = Duration::from_secs(15);

/// Keeps this computer's watch open on one own relay (see `rc_relay::api`):
/// each `sync` from it has `guests_loop` send the guest list now. Opened
/// again a second after it ends (the first `sync` of the new one covers what
/// came in between), more slowly while opening keeps failing; on a relay too
/// old for it, tried again every 10 minutes.
async fn watch_relay(sh: Arc<Shared>, relay: Vec<RelayUrl>) {
    const NO_WATCH_RETRY: Duration = Duration::from_secs(600);
    let mut wait = Duration::from_secs(1);
    let mut last_err = String::new();
    loop {
        if sh.is_stopped() {
            return;
        }
        let open = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sync = {
            let (sh, relay, open) = (sh.clone(), relay.clone(), open.clone());
            move || {
                open.store(true, std::sync::atomic::Ordering::SeqCst);
                sh.watching.lock().unwrap().insert(relay.clone());
                sh.resync.lock().unwrap().insert(relay.clone());
                sh.guests_wake.notify_one();
            }
        };
        let r = rc_relay::client::watch(&relay, &sh.secret, &rc_relay::tls::ca(), sync).await;
        sh.watching.lock().unwrap().remove(&relay);
        if open.load(std::sync::atomic::Ordering::SeqCst) {
            wait = Duration::from_secs(1);
        }
        match r {
            Err(e) if e.downcast_ref::<rc_relay::client::NoWatch>().is_some() => {
                if last_err != "no watch" {
                    log!("{}: {e}; sending the guest list every {} s", relay[0], GUEST_SYNC_EVERY.as_secs());
                    last_err = "no watch".into();
                }
                tokio::time::sleep(NO_WATCH_RETRY).await;
                continue;
            }
            Err(e) => {
                let e = format!("{:#}", relay_error(e));
                if e != last_err {
                    log!("watch on {}: {e}; opening it again", relay[0]);
                    last_err = e;
                }
            }
            Ok(()) => {}
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(Duration::from_secs(30));
    }
}

/// The endpoint stays at every own relay. Every `RELAY_PROBE_EVERY` each one
/// is asked for its round trip (shown in the lobby; the primary one not
/// answering is shown as such, with the relay carrying the data meanwhile).
/// When none answers for `FALLBACK_AFTER`, the public relays help (if
/// allowed), so devices still meet and find a direct way; video stays off
/// them as always. They leave again once an own relay answers.
async fn fallback_loop(sh: Arc<Shared>) {
    use std::sync::atomic::Ordering::SeqCst;
    const FAIL_RESYNC_COOLDOWN: Duration = Duration::from_secs(15);
    let mut down_since: Option<Instant> = None;
    let mut pending_switch: BTreeMap<String, RelayUrl> = BTreeMap::new();
    let mut last_fail_resync: BTreeMap<String, Instant> = BTreeMap::new();
    loop {
        if sh.is_stopped() {
            return;
        }
        let (groups, public_ok, cur_active, prev_up) = {
            let st = sh.st.lock().unwrap();
            (
                st.settings.relays.clone(),
                st.settings.public_relays,
                st.relay_active.clone(),
                st.relay_up.clone(),
            )
        };
        if groups.is_empty() {
            // No own relay: the public relays are the endpoint's own anyway (`apply_relays`).
            sh.fallback.store(false, SeqCst);
            down_since = None;
            pending_switch.clear();
            tokio::select! {
                _ = tokio::time::sleep(RELAY_PROBE_EVERY) => {}
                _ = sh.fallback_wake.notified() => {}
            }
            continue;
        }
        let mut probes = tokio::task::JoinSet::new();
        for g in groups.iter().cloned() {
            let key = g[0].to_string();
            let cur = active_url(&g, &cur_active).unwrap_or_else(|| g[0].clone());
            let was_up = prev_up.get(&key).copied().flatten().is_some();
            probes.spawn(async move {
                let res = rc_relay::client::ping_rtt_url(&g, &rc_relay::tls::ca(), RELAY_PROBE_WAIT).await.ok();
                let switch = if g.len() > 1
                    && let Some((winner, _)) = &res
                    && *winner != cur
                {
                    let cur_dead = !was_up
                        || rc_relay::client::ping_rtt(&[cur.clone()], &rc_relay::tls::ca(), Duration::from_secs(2))
                            .await
                            .is_err();
                    Some((cur, winner.clone(), cur_dead))
                } else {
                    None
                };
                let ms = res.map(|(_, d)| d.as_millis().clamp(1, u32::MAX as u128) as u32);
                (key, ms, switch)
            });
        }
        let mut seen = BTreeMap::new();
        let mut switches = Vec::new();
        while let Some(r) = probes.join_next().await {
            if let Ok((k, v, sw)) = r {
                seen.insert(k.clone(), v);
                if let Some((cur, winner, cur_dead)) = sw {
                    if cur_dead || pending_switch.get(&k) == Some(&winner) {
                        pending_switch.remove(&k);
                        switches.push((k, cur, winner));
                    } else {
                        pending_switch.insert(k, winner);
                    }
                } else {
                    pending_switch.remove(&k);
                }
            }
        }
        pending_switch.retain(|k, _| seen.contains_key(k));
        let any_up = seen.values().any(Option::is_some);
        let mut resync_relays: Vec<Vec<RelayUrl>> = Vec::new();
        let relay_swap = {
            let mut st = sh.st.lock().unwrap();
            let was: Vec<bool> = st.relay_up.values().map(Option::is_some).collect();
            let primary = primary_of(&st.settings).map(|g| g[0].to_string());
            if let Some(p) = &primary
                && st.relay_up.get(p).is_some_and(Option::is_some) != seen.get(p).is_some_and(Option::is_some)
            {
                let up = seen.get(p).is_some_and(Option::is_some);
                log!("the primary relay {p} {}", if up { "answers again" } else { "does not answer: connections take the best other relay" });
            }
            let now = Instant::now();
            for g in &st.settings.relays {
                let key = g[0].to_string();
                let now_up = seen.get(&key).is_some_and(Option::is_some);
                let was_up = st.relay_up.get(&key).is_some_and(Option::is_some);
                let guest_failed = st.relay_ok.get(&key) == Some(&false);
                if !guest_failed {
                    last_fail_resync.remove(&key);
                }
                if now_up && !was_up {
                    last_fail_resync.remove(&key);
                    resync_relays.push(g.clone());
                } else if now_up
                    && guest_failed
                    && last_fail_resync.get(&key).is_none_or(|t| now.saturating_duration_since(*t) >= FAIL_RESYNC_COOLDOWN)
                {
                    last_fail_resync.insert(key, now);
                    resync_relays.push(g.clone());
                }
            }
            last_fail_resync.retain(|k, _| seen.contains_key(k));
            st.relay_up = seen;
            let swap = if !switches.is_empty() {
                let before = relays_of(&st.settings, &st.relay_active);
                let mut changed = false;
                for (key, cur, winner) in switches {
                    let still_in_group = st
                        .settings
                        .relays
                        .iter()
                        .any(|g| g.first().is_some_and(|f| f.to_string() == key) && g.contains(&winner));
                    if still_in_group {
                        log!("relay {key}: switching endpoint address {cur} -> {winner}");
                        st.relay_active.insert(key, winner);
                        changed = true;
                    }
                }
                let after = relays_of(&st.settings, &st.relay_active);
                (changed && before != after).then_some((before, after))
            } else {
                None
            };
            if was != st.relay_up.values().map(Option::is_some).collect::<Vec<_>>() || swap.is_some() {
                sh.changed();
            }
            swap
        };
        if !resync_relays.is_empty() {
            let mut resync = sh.resync.lock().unwrap();
            for g in resync_relays {
                resync.insert(g);
            }
            drop(resync);
            sh.guests_wake.notify_one();
        }
        if let Some((before, after)) = relay_swap {
            apply_relays(&sh.ep(), &before, &after).await;
            wake_all(&sh);
        }
        let on = sh.fallback.load(SeqCst);
        if any_up || (on && !public_ok) {
            down_since = None;
            if on {
                public_out(&sh, if public_ok { "an own relay answers again" } else { "public relays turned off" }).await;
            }
        } else if !on && public_ok {
            let since = *down_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= FALLBACK_AFTER {
                log!("no own relay answers for {} s: the public relays help meanwhile", since.elapsed().as_secs());
                for u in net::public_relays() {
                    sh.ep().insert_relay(u.clone(), Arc::new(RelayConfig::from(u))).await;
                }
                sh.fallback.store(true, SeqCst);
                wake_all(&sh);
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(RELAY_PROBE_EVERY) => {}
            _ = sh.fallback_wake.notified() => {}
        }
    }
}

async fn public_out(sh: &Arc<Shared>, why: &str) {
    log!("{why}: the public relays leave the map");
    for u in net::public_relays() {
        sh.ep().remove_relay(&u).await;
    }
    sh.fallback.store(false, std::sync::atomic::Ordering::SeqCst);
    wake_all(sh);
}

/// Every device task says hello again (the home relay changed) or, if it is
/// waiting to retry, tries now.
fn wake_all(sh: &Shared) {
    for p in sh.st.lock().unwrap().peers.values() {
        p.wake.notify_one();
    }
}

/// `p`'s self-hosted relay (its home as last heard), if it is at one.
fn their_relay(p: &Peer, d: Option<&store::Device>) -> Option<Vec<RelayUrl>> {
    let home = if p.home.is_empty() { d.map(|d| d.relays.clone()).unwrap_or_default() } else { p.home.clone() };
    let own: Vec<RelayUrl> = home.into_iter().filter(|u| net::public_index(u).is_none()).collect();
    (!own.is_empty()).then_some(own)
}

/// Without an own relay in use (none, or none answers), this computer is
/// reachable only at public relays, which carry no video. So while a device
/// at a self-hosted relay is online, this computer stays at that relay too
/// (`target-plan` 5.2), without making it its home or telling others of it:
/// the relay only forwards between the two.
///
/// iroh keeps a relay that is not its home only while it sends through it,
/// so a meet connection with a path through the relay holds it there (each
/// path is pinged every few seconds). The device's own connection usually
/// has one; when it has none (the relay restarted, or the device moved to
/// another relay), a keeper opens one: a second meet connection that says no
/// hello. Tried again later and later while it does not get through.
async fn keep_loop(sh: Arc<Shared>) {
    loop {
        tokio::time::sleep(KEEP_EVERY).await;
        if sh.is_stopped() {
            return;
        }
        let ep = sh.ep();
        let mut dial = Vec::new();
        {
            let mut guard = sh.st.lock().unwrap();
            let St { settings, store, peers, .. } = &mut *guard;
            let at_own = net::home_relay(&ep).is_some_and(|h| group_of(settings, &h).is_some());
            for (id, p) in peers.iter_mut() {
                let main = p.conn.as_ref().filter(|c| c.close_reason().is_none());
                let want = main.filter(|_| !at_own).and_then(|c| {
                    let saved = store.get(id);
                    if saved.is_none() && p.met != Some(Met::Code) {
                        return None;
                    }
                    their_relay(p, saved).filter(|r| {
                        !net::through_relay(c, r) && p.since.is_some_and(|t| t.elapsed() >= KEEP_OPEN)
                    })
                });
                if let (Some(r), Some(k)) = (&want, &mut p.keeper)
                    && k.relay == *r
                    && k.conn.close_reason().is_none()
                {
                    if net::through_relay(&k.conn, r) {
                        if !k.held {
                            k.held = true;
                            p.keep_wait = KEEP_WAIT;
                            log!("staying at the relay of {} ({}) over a second connection", id.fmt_short(), r[0]);
                        }
                        continue;
                    }
                    if k.since.elapsed() < KEEP_OPEN {
                        continue;
                    }
                }
                if let Some(k) = p.keeper.take() {
                    k.conn.close(0u32.into(), b"bye");
                    match &want {
                        Some(_) if k.held => log!("the second connection to {} lost its path through {}", id.fmt_short(), k.relay[0]),
                        Some(_) => log!("the second connection to {} got no path through {} within {} s", id.fmt_short(), k.relay[0], KEEP_OPEN.as_secs()),
                        None => {}
                    }
                }
                if let Some(r) = want
                    && p.keep_after.is_none_or(|t| Instant::now() >= t)
                {
                    p.keep_after = Some(Instant::now() + p.keep_wait);
                    p.keep_wait = (p.keep_wait * 2).min(KEEP_WAIT_MAX);
                    dial.push((*id, r));
                }
            }
        }
        for (id, relay) in dial {
            tokio::spawn(keep_dial(sh.clone(), ep.clone(), id, relay));
        }
    }
}

/// Opens a keeper to `id` over `relay` (see `keep_loop`).
async fn keep_dial(sh: Arc<Shared>, ep: Endpoint, id: EndpointId, relay: Vec<RelayUrl>) {
    let target = net::dial_addr(id, &[], &relay);
    let r = tokio::time::timeout(CONNECT_WAIT, ep.connect(target, meet::ALPN)).await;
    let mut st = sh.st.lock().unwrap();
    match r {
        Ok(Ok(conn)) => match st.peers.get_mut(&id) {
            Some(p) if p.keeper.is_none() => p.keeper = Some(Keeper { conn, relay, since: Instant::now(), held: false }),
            _ => conn.close(0u32.into(), b"bye"),
        },
        Ok(Err(e)) => log!("second connection to {} over {}: {e:#}", id.fmt_short(), relay[0]),
        Err(_) => log!("second connection to {} over {}: no answer within {} s", id.fmt_short(), relay[0], CONNECT_WAIT.as_secs()),
    }
}

fn on_addr_change(sh: &Shared, ips_changed: bool) {
    {
        let mut st = sh.st.lock().unwrap();
        for p in st.peers.values_mut() {
            if ips_changed {
                p.lan = None;
            }
            // Another network: a relay that did not answer may answer now.
            p.keep_after = None;
            p.keep_wait = KEEP_WAIT;
        }
    }
    wake_all(sh);
    sh.changed();
}

/// When this computer's addresses or home relay change (another network,
/// a new IP, the relay reconnected), every device is tried again at once
/// instead of at its next round, and hears where this computer is now.
async fn network_loop(sh: Arc<Shared>, ep: Endpoint) {
    let mut w = ep.watch_addr();
    let mut last = w.get();
    loop {
        tokio::select! {
            r = w.updated() => if r.is_err() { return },
            _ = ep.closed() => return,
        }
        if sh.is_stopped() {
            return;
        }
        // A change rarely comes alone: let the rest arrive.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let now = w.get();
        if now == last {
            continue;
        }
        let ips = |a: &iroh::EndpointAddr| a.ip_addrs().copied().collect::<BTreeSet<SocketAddr>>();
        let relays = |a: &iroh::EndpointAddr| a.relay_urls().cloned().collect::<BTreeSet<RelayUrl>>();
        let ips_changed = ips(&now) != ips(&last);
        if ips_changed {
            log!("addresses now: {}", ips(&now).iter().map(|a| a.to_string()).collect::<Vec<_>>().join(", "));
        }
        if relays(&now) != relays(&last) {
            log!("home relay now: {}", relays(&now).iter().map(|u| u.to_string()).collect::<Vec<_>>().join(", "));
        }
        last = now;
        on_addr_change(&sh, ips_changed);
    }
}

/// What runs on each endpoint until it closes: taking connections,
/// following its addresses, answering LAN discovery with its port.
fn serve_endpoint(sh: &Arc<Shared>, ep: &Endpoint) {
    tokio::spawn(accept_loop(sh.clone(), ep.clone()));
    tokio::spawn(network_loop(sh.clone(), ep.clone()));
    if sh.opts.lan {
        let s2 = sh.clone();
        discovery::respond(
            ep.clone(),
            Arc::new(move |asker| {
                let st = s2.st.lock().unwrap();
                let listed = asker.is_some_and(|a| st.store.get(&a).is_some() || st.store.is_forgotten(&a));
                let allowed = listed || st.settings.lan_visible;
                allowed.then(|| st.settings.shown_name())
            }),
        );
    }
}

/// An endpoint takes part in IPv6 or not from the start (`net::ipv6_detour`),
/// and a laptop started at home behind a proxy router keeps no IPv6 on
/// mobile data, where it is often the only way through (both sides behind
/// a carrier's NAT). So when the answer changes, a new endpoint, once no
/// session is hosted here: the cards go offline for a moment and come back.
async fn v6_loop(sh: Arc<Shared>) {
    use std::sync::atomic::Ordering::SeqCst;
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if sh.is_stopped() || sh.leaving.load(SeqCst) {
            return;
        }
        let now = net::ipv6_detour().is_some();
        if now == sh.detoured.load(SeqCst) {
            continue;
        }
        let busy = {
            let st = sh.st.lock().unwrap();
            st.hosting.is_some() || st.asking.is_some() || host::session_count() > 0
        };
        if busy {
            continue;
        }
        log!("IPv6 {}: a new endpoint", if now { "now goes through a gateway in between: no longer used" } else { "of this computer's own now: used from now on" });
        if let Err(e) = renew(&sh, now).await {
            log!("new endpoint: {e:#}; trying again");
        }
    }
}

/// Refreshes the long-lived `Endpoint` and peer tasks when Windows wakes from
/// sleep, hibernate, or modern standby (`WM_POWERBROADCAST`). Without this, a
/// wake that keeps the same local DHCP IP leaves stale NAT mappings, QAD probes,
/// and backed-off relay actors until the process is manually restarted.
async fn resume_loop(sh: Arc<Shared>) {
    let mut rx = crate::goaway::subscribe_resume();
    loop {
        if sh.is_stopped() || sh.leaving.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
        if sh.is_stopped() || sh.leaving.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let ep = sh.ep();
        ep.network_change().await;
        ep.check_relays().await;
        {
            let mut st = sh.st.lock().unwrap();
            for p in st.peers.values_mut() {
                p.lan = None;
                p.wan_hints = None;
                p.keep_after = None;
                p.keep_wait = KEEP_WAIT;
                // Abort any stale in-flight dial on offline peers so they retry
                // immediately with fresh network state; connected peers get woken
                // to run an immediate `MeetHi` health probe.
                if p.conn.as_ref().is_none_or(|c| c.close_reason().is_some()) {
                    p.redial = p.redial.wrapping_add(1);
                }
            }
        }
        wake_all(&sh);
        sh.fallback_wake.notify_one();
        sh.guests_wake.notify_one();
        sh.changed();
        if let Some(vd) = sh.vdisplay.clone() {
            let sh_vd = sh.clone();
            tokio::spawn(async move {
                // Give the display driver / CCD a brief window to settle after resume.
                tokio::time::sleep(Duration::from_millis(1500)).await;
                if sh_vd.is_stopped()
                    || sh_vd.leaving.load(std::sync::atomic::Ordering::SeqCst)
                    || sh_vd.privacy.is_active()
                {
                    return;
                }
                match tokio::task::spawn_blocking(move || vd.reconcile_displays()).await {
                    Ok(Ok(rep)) if rep.changed() => {
                        log!("vdisplay: reconciled after resume: {rep:?}");
                        sh_vd.changed();
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => log!("vdisplay: reconcile after resume failed: {e:#}"),
                    Err(e) => log!("vdisplay: reconcile after resume task panicked: {e}"),
                }
            });
        }
    }
}

async fn renew(sh: &Arc<Shared>, detoured: bool) -> Result<()> {
    use std::sync::atomic::Ordering::SeqCst;
    let relays = {
        let st = sh.st.lock().unwrap();
        relays_of(&st.settings, &st.relay_active)
    };
    // First, so the relay never sees two endpoints with this id. Meet
    // connections end with it; both sides dial again (this one at the
    // addresses it last reached the others at, `Peer::reached_at`).
    let old = sh.ep();
    let _ = tokio::time::timeout(Duration::from_millis(1500), old.close()).await;
    let ep = net::node_endpoint(sh.secret.clone(), &relays).await?;
    if sh.fallback.load(SeqCst) {
        for u in net::public_relays() {
            ep.insert_relay(u.clone(), Arc::new(RelayConfig::from(u))).await;
        }
    }
    for a in ep.bound_sockets() {
        log!("node: listening on {a}");
    }
    *sh.ep.write().unwrap() = ep.clone();
    sh.detoured.store(detoured, SeqCst);
    serve_endpoint(sh, &ep);
    {
        let mut st = sh.st.lock().unwrap();
        for p in st.peers.values_mut() {
            // A viewer's old NAT mapping is not evidence on the replacement network.
            p.view_hints.clear();
            // Bump `redial` so any dial still in flight on the closed old
            // endpoint aborts immediately instead of waiting out its timeout.
            p.redial = p.redial.wrapping_add(1);
            p.keep_after = None;
            p.keep_wait = KEEP_WAIT;
        }
    }
    wake_all(sh);
    sh.changed();
    Ok(())
}

/// The pipe the lobby uses to reach the node in the service's helper.
pub const PIPE: &str = r"\\.\pipe\remote-control-node";

/// The pipe of a node without the service (in the lobby or `host`) in
/// Windows session `session`, for `remote-control ctl`.
fn user_pipe(session: u32) -> String {
    format!(r"\\.\pipe\remote-control-node-s{session}")
}

/// `RC_NODE_PIPE` (tests): a second node with its own device key next to
/// the usual one serves, and `ctl` calls, only this pipe.
fn test_pipe() -> Option<String> {
    std::env::var("RC_NODE_PIPE").ok().filter(|p| !p.is_empty())
}

#[cfg(windows)]
fn my_session() -> u32 {
    let mut s = 0u32;
    unsafe {
        let _ = windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(
            windows::Win32::System::Threading::GetCurrentProcessId(),
            &mut s,
        );
    }
    s
}

/// macOS: one node per user; the user id names its socket.
#[cfg(not(windows))]
fn my_session() -> u32 {
    unsafe { libc::getuid() }
}

/// Serves `node.request` on its pipe: the service's to the user signed in
/// on the helper's session, else this session's to this user only.
pub fn serve_pipe(node: &Node) {
    let n = node.clone();
    let (name, access) = if let Some(p) = test_pipe() {
        (p, crate::pipe::Access::Owner)
    } else if node.sh.opts.service {
        (PIPE.to_string(), crate::pipe::Access::SessionUser)
    } else {
        (user_pipe(my_session()), crate::pipe::Access::Owner)
    };
    let r = std::thread::Builder::new().name("node-pipe".into()).spawn(move || {
        let r = crate::pipe::serve(&name, access, move |req| n.request(req));
        log!("node pipe {name}: {r:?}");
    });
    if let Err(e) = r {
        log!("node pipe thread: {e}");
    }
}

/// One request to the running node: the service's, else the one in this
/// session (or, from a session without a desktop such as ssh, the console's).
pub fn call(req: &str) -> Result<String> {
    let wait = Duration::from_secs(2);
    if let Some(p) = test_pipe() {
        return crate::pipe::call(&p, req, wait);
    }
    if let Ok(a) = crate::pipe::call(PIPE, req, wait) {
        return Ok(a);
    }
    #[allow(unused_mut)]
    let mut sessions = vec![my_session()];
    #[cfg(windows)]
    {
        let console = unsafe { windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId() };
        if !sessions.contains(&console) {
            sessions.push(console);
        }
    }
    let mut last = anyhow!("no remote-control is running");
    for s in sessions {
        match crate::pipe::call(&user_pipe(s), req, wait) {
            Ok(a) => return Ok(a),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// One request to the node whose settings are this user's: the service's,
/// else the one in this Windows session, never another session's.
pub fn call_here(req: &str) -> Result<String> {
    call_here_with_wait(req, Duration::from_secs(2))
}

/// Like [`call_here`], with a custom pipe connect/reply timeout.
pub fn call_here_with_wait(req: &str, wait: Duration) -> Result<String> {
    if let Some(p) = test_pipe() {
        return crate::pipe::call(&p, req, wait);
    }
    crate::pipe::call(PIPE, req, wait).or_else(|_| crate::pipe::call(&user_pipe(my_session()), req, wait))
}

/// The node of `remote-control host` and of the service's helper: no window.
pub async fn run_headless(opts: Options) -> Result<()> {
    let node = Node::start(opts).await.context("start the node")?;
    serve_pipe(&node);
    let code = crate::goaway::wait().await;
    if code == net::CLOSE_HANDOFF {
        node.stop_for_handoff().await;
    } else {
        node.goodbye(code).await;
    }
    crate::goaway::done();
    Ok(())
}

#[cfg(test)]
mod meet_rtt_tests {
    use super::{MeetRtt, PathKind};
    use iroh::endpoint::PathId;

    #[test]
    fn smooths_only_samples_from_the_same_selected_route() {
        let mut f = MeetRtt::default();
        let a = PathId::from(1u32);
        let b = PathId::from(2u32);
        assert_eq!(f.sample(Some((a, PathKind::Relay, 300.0))).1, 300.0);
        assert_eq!(f.sample(Some((b, PathKind::Direct, 3.0))).1, 3.0);
        // Ignore a single spike on the same direct path.
        assert_eq!(f.sample(Some((b, PathKind::Direct, 180.0))).1, 3.0);
        // Different direct path: do not smooth it against the previous one.
        assert_eq!(f.sample(Some((a, PathKind::Direct, 15.0))).1, 15.0);
        f.reset(); // A new meet connection can reuse the same path ID.
        assert_eq!(f.sample(Some((a, PathKind::Direct, 20.0))).1, 20.0);
    }

    #[test]
    fn missing_or_invalid_sample_never_reuses_old_rtt() {
        let mut f = MeetRtt::default();
        let a = PathId::from(0u32);
        f.sample(Some((a, PathKind::Relay, 400.0)));
        assert_eq!(f.sample(None), (PathKind::None, 0.0));
        for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(f.sample(Some((a, PathKind::Direct, 12.0))).1, 12.0);
            assert_eq!(f.sample(Some((a, PathKind::Direct, invalid))), (PathKind::Direct, 0.0));
            assert_eq!(f.sample(Some((a, PathKind::Direct, 0.5))).1, 0.5);
            f.reset();
        }
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Devices whose own calls never get through (`peer_loop`).
    pub static NO_DIAL: std::sync::Mutex<BTreeSet<EndpointId>> = std::sync::Mutex::new(BTreeSet::new());

    /// Only B can reach A (A's calls never get through, as from behind a
    /// proxy): A still shows B online, over B's connection, until B goes.
    #[test]
    fn one_way_reach_shows_on_both_sides() {
        let dir = std::env::temp_dir().join(format!("rc-oneway-{}", std::process::id()));
        let (a, b) = (dir.join("a"), dir.join("b"));
        for d in [&a, &b] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        }
        let opts = |d: &std::path::Path| {
            let mut o = host::HostArgs::defaults().node_options(false);
            o.key = d.join("device.key");
            o.lan = false;
            o
        };
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let na = rt.block_on(Node::start(opts(&a))).unwrap();
        let nb = rt.block_on(Node::start(opts(&b))).unwrap();
        NO_DIAL.lock().unwrap().insert(na.sh.me);
        let ask = |n: &Node, req: &str| {
            let r = n.request(req);
            r.strip_prefix("ok\t").unwrap_or_else(|| panic!("{req}: {r}")).to_string()
        };
        let online = |n: &Node, id: EndpointId| {
            ask(n, "snapshot").lines().any(|l| l.starts_with(&format!("dev\t{id}\t")) && l.contains("\tonline\t"))
        };
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(200));
            }
        };
        wait("a code with addresses", &|| ConnCode::find(&ask(&na, "code")).is_some_and(|(c, _)| !c.addrs.is_empty()));
        let code = ask(&na, "code");
        ask(&nb, &format!("paste\t{code}"));
        let (ida, idb) = (na.sh.me, nb.sh.me);
        wait("B sees A online", &|| online(&nb, ida));
        wait("A sees B online over B's connection", &|| online(&na, idb));
        // Past A's failed calls (CONNECT_WAIT): they leave the card alone.
        std::thread::sleep(CONNECT_WAIT + Duration::from_secs(1));
        assert!(online(&na, idb), "A's failed call took B's card offline");
        rt.block_on(nb.goodbye(0));
        wait("A sees B gone", &|| !online(&na, idb));
        NO_DIAL.lock().unwrap().remove(&ida);
        rt.block_on(na.goodbye(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Over the internet: a stranger with a connection code meets the code's
    /// owner through the owner's relay (the code without addresses, so only
    /// that relay can carry the first packets), and does not make that relay
    /// its home. `own`: the stranger's own relay, if it has one (an address
    /// nothing answers at does). RC_TEST_RELAY is a relay (its address) that
    /// the key in RC_TEST_OWNER_KEY owns. Run with `--ignored`.
    fn stranger_meets_through_the_owners_relay(name: &str, own: Option<&str>) {
        let relay = std::env::var("RC_TEST_RELAY").expect("RC_TEST_RELAY");
        let owner = std::env::var("RC_TEST_OWNER_KEY").expect("RC_TEST_OWNER_KEY");
        let dir = std::env::temp_dir().join(format!("rc-{name}-{}", std::process::id()));
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::copy(&owner, a.join("device.key")).unwrap();
        std::fs::write(a.join("settings.txt"), format!("relay={relay}\npublic_relays=1\n")).unwrap();
        let b_own = own.map(|u| format!("relay={u}\n")).unwrap_or_default();
        std::fs::write(b.join("settings.txt"), format!("{b_own}public_relays=1\n")).unwrap();
        let opts = |d: &std::path::Path| {
            let mut o = host::HostArgs::defaults().node_options(false);
            o.key = d.join("device.key");
            o.lan = false;
            o
        };
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let na = rt.block_on(Node::start(opts(&a))).unwrap();
        let nb = rt.block_on(Node::start(opts(&b))).unwrap();
        let ask = |n: &Node, req: &str| {
            let r = n.request(req);
            r.strip_prefix("ok\t").unwrap_or_else(|| panic!("{req}: {r}")).to_string()
        };
        let t = Instant::now();
        while !ask(&na, "snapshot").contains("\thome\n") {
            assert!(t.elapsed() < Duration::from_secs(20), "own relay not reached");
            std::thread::sleep(Duration::from_millis(200));
        }
        let (c, _) = ConnCode::find(&ask(&na, "code")).unwrap();
        assert_eq!(c.device, na.sh.me, "the code names its owner");
        let Find::Relay(at) = &c.find else { panic!("{:?}", c.find) };
        let theirs = at.clone();
        let code = ConnCode { addrs: Vec::new(), ..c }.encode();
        ask(&nb, &format!("paste\t{code}"));
        let online = |n: &Node, id: EndpointId, what: &str| {
            let t = Instant::now();
            loop {
                let s = ask(n, "snapshot");
                let row = s.lines().find(|l| l.starts_with(&format!("dev\t{id}\t")));
                if let Some(r) = row.filter(|r| r.contains("\tonline\t")) {
                    println!("{what}: {r}");
                    break;
                }
                assert!(t.elapsed() < Duration::from_secs(30), "{what}: not reached:\n{s}");
                std::thread::sleep(Duration::from_millis(300));
            }
        };
        online(&nb, na.sh.me, "the stranger sees the owner");
        online(&na, nb.sh.me, "the owner sees the stranger");
        let home = net::home_relay(&nb.sh.ep());
        println!("the stranger's home relay: {home:?}");
        assert!(home.is_none_or(|h| !theirs.contains(&h)), "the owner's relay became the stranger's home");
        let told = na.sh.st.lock().unwrap().peers[&nb.sh.me].home.clone();
        assert!(!told.iter().any(|h| theirs.contains(h)), "the stranger says it is at the owner's relay: {told:?}");
        rt.block_on(async {
            na.goodbye(0).await;
            nb.goodbye(0).await;
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore]
    fn a_stranger_meets_through_the_owners_relay() {
        stranger_meets_through_the_owners_relay("invite", None);
    }

    #[test]
    #[ignore]
    fn a_stranger_with_an_own_relay_meets_through_the_owners_relay() {
        stranger_meets_through_the_owners_relay("invite-own", Some("https://127.0.0.1:9/"));
    }

    /// Over the internet: the owner's relay forwards for a stranger met with
    /// a code, and stops once the owner forgets it (its lobby closed). The
    /// owner: RC_TEST_OWNER_KEY at the relay RC_TEST_RELAY, or a new key that
    /// claims RC_TEST_RELAY_CODE (`ctl relay-add <relay>` on an owner). Run
    /// with `--ignored`.
    #[test]
    #[ignore]
    fn the_relay_stops_forwarding_for_a_forgotten_stranger() {
        let dir = std::env::temp_dir().join(format!("rc-guests-{}", std::process::id()));
        let (a, b, probe) = (dir.join("a"), dir.join("b"), dir.join("probe"));
        for d in [&a, &b, &probe] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        }
        let owner = std::env::var("RC_TEST_OWNER_KEY").ok();
        if let Some(k) = &owner {
            std::fs::copy(k, a.join("device.key")).unwrap();
            let relay = std::env::var("RC_TEST_RELAY").expect("RC_TEST_RELAY");
            std::fs::write(a.join("settings.txt"), format!("relay={relay}\npublic_relays=0\nlan_visible=0\n")).unwrap();
        }
        let opts = |d: &std::path::Path| {
            let mut o = host::HostArgs::defaults().node_options(false);
            o.key = d.join("device.key");
            o.lan = false;
            o
        };
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let ask = |n: &Node, req: &str| {
            let r = n.request(req);
            r.strip_prefix("ok\t").unwrap_or_else(|| panic!("{req}: {r}")).to_string()
        };
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed() < Duration::from_secs(30), "not in 30 s: {what}");
                std::thread::sleep(Duration::from_millis(200));
            }
        };
        let na = rt.block_on(Node::start(opts(&a))).unwrap();
        if owner.is_none() {
            let code = std::env::var("RC_TEST_RELAY_CODE").expect("RC_TEST_RELAY_CODE or RC_TEST_OWNER_KEY");
            ask(&na, &format!("relay-claim\t{code}"));
        }
        wait("the owner at its relay", &|| {
            let s = ask(&na, "snapshot");
            println!("{}", s.lines().filter(|l| l.starts_with("relay")).collect::<Vec<_>>().join(" | "));
            s.contains("\thome\n")
        });
        let (c, _) = ConnCode::find(&ask(&na, "code")).unwrap();
        let Find::Relay(relay) = c.find.clone() else { panic!("{:?}", c.find) };
        let ida = na.sh.me;
        let nb = rt.block_on(Node::start(opts(&b))).unwrap();
        ask(&nb, &format!("paste\t{}", ConnCode { addrs: Vec::new(), ..c }.encode()));
        let online = |n: &Node, id: EndpointId| {
            ask(n, "snapshot").lines().any(|l| l.starts_with(&format!("dev\t{id}\t")) && l.contains("\tonline\t"))
        };
        wait("the stranger meets the owner", &|| online(&nb, ida));
        rt.block_on(nb.goodbye(0));
        // A fresh endpoint with the stranger's key (and like it, no relay of
        // its own) knows no address of the owner: only the relay can carry
        // the handshake. A folder of its own each time: the key stays marked
        // online until its node is dropped.
        let forwards = |name: &str| {
            let d = probe.join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::copy(b.join("device.key"), d.join("device.key")).unwrap();
            std::fs::copy(probe.join("settings.txt"), d.join("settings.txt")).unwrap();
            let n = rt.block_on(Node::start(opts(&d))).unwrap();
            let target = net::dial_addr(ida, &[], &relay);
            let ep = n.sh.ep();
            let r = rt.block_on(async move { tokio::time::timeout(CONNECT_WAIT, ep.connect(target, meet::ALPN)).await });
            let ok = matches!(r, Ok(Ok(_)));
            println!("relay-only dial: {}", match r {
                Ok(Ok(c)) => format!("connected via {:?}", net::selected_path_kind_rtt(&c).0),
                Ok(Err(e)) => format!("{e:#}"),
                Err(_) => "timed out".into(),
            });
            rt.block_on(n.goodbye(0));
            ok
        };
        assert!(forwards("before"), "the relay should forward for a guest");
        lobby_closed(&mut na.sh.st.lock().unwrap());
        na.sh.changed();
        std::thread::sleep(Duration::from_secs(5));
        assert!(!forwards("after"), "the relay still forwards for a forgotten stranger");
        println!("owner key (remove from the relay's owners.txt): {ida}");
        rt.block_on(na.goodbye(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On this computer, no relay: B meets A with A's code, then A forgets
    /// B in `forget`. Both drop the other's card for good: B must not keep
    /// showing A online over the meet connection it opened itself.
    /// `one_way`: A's own calls never get through. Returns how long B took
    /// to drop A.
    fn meet_then_forget(name: &str, one_way: bool, forget: impl Fn(&Node, EndpointId)) -> Duration {
        let dir = std::env::temp_dir().join(format!("rc-{name}-{}", std::process::id()));
        let (a, b) = (dir.join("a"), dir.join("b"));
        for d in [&a, &b] {
            std::fs::create_dir_all(d).unwrap();
            // Not visible on the LAN: on one computer the LAN rule would let B back in.
            std::fs::write(d.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        }
        let opts = |d: &std::path::Path| {
            let mut o = host::HostArgs::defaults().node_options(false);
            o.key = d.join("device.key");
            o.lan = false;
            o
        };
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let na = rt.block_on(Node::start(opts(&a))).unwrap();
        let nb = rt.block_on(Node::start(opts(&b))).unwrap();
        if one_way {
            NO_DIAL.lock().unwrap().insert(na.sh.me);
        }
        let ask = |n: &Node, req: &str| {
            let r = n.request(req);
            r.strip_prefix("ok\t").unwrap_or_else(|| panic!("{req}: {r}")).to_string()
        };
        let row = |n: &Node, id: EndpointId| {
            ask(n, "snapshot").lines().find(|l| l.starts_with(&format!("dev\t{id}\t"))).map(str::to_string)
        };
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(200));
            }
        };
        wait("a code with addresses", &|| ConnCode::find(&ask(&na, "code")).is_some_and(|(c, _)| !c.addrs.is_empty()));
        let code = ask(&na, "code");
        ask(&nb, &format!("paste\t{code}"));
        let (ida, idb) = (na.sh.me, nb.sh.me);
        wait("B sees A online", &|| row(&nb, ida).is_some_and(|r| r.contains("\tonline\t")));
        wait("A sees B online", &|| row(&na, idb).is_some_and(|r| r.contains("\tonline\t")));
        forget(&na, idb);
        let t = Instant::now();
        let gone = na.sh.is_stopped();
        wait("A drops B", &|| gone || row(&na, idb).is_none());
        wait("B drops A", &|| row(&nb, ida).is_none());
        let took = t.elapsed();
        std::thread::sleep(Duration::from_secs(3));
        assert!((gone || row(&na, idb).is_none()) && row(&nb, ida).is_none(), "a card came back");
        NO_DIAL.lock().unwrap().remove(&ida);
        rt.block_on(async {
            na.goodbye(0).await;
            nb.goodbye(0).await;
        });
        let _ = std::fs::remove_dir_all(&dir);
        took
    }

    /// As when A's lobby closes in service mode.
    #[test]
    fn a_forgotten_stranger_drops_the_card() {
        meet_then_forget("forget", false, |n, _| lobby_closed(&mut n.sh.st.lock().unwrap()));
    }

    /// A closes its lobby (no service): B drops the card at once, not when
    /// its calls stop getting through.
    #[test]
    fn a_stranger_that_goes_away_drops_the_card() {
        let took = meet_then_forget("leave", false, |n, _| n.sh.rt.block_on(n.stop()));
        assert!(took < Duration::from_secs(2), "the other side took {took:?}");
    }

    /// IPv6 came or went on A (`v6_loop`): with a new endpoint, both sides
    /// show each other again, and B did not take it for A going away.
    #[test]
    fn a_new_endpoint_keeps_the_cards() {
        let dir = std::env::temp_dir().join(format!("rc-renew-{}", std::process::id()));
        let (a, b) = (dir.join("a"), dir.join("b"));
        for d in [&a, &b] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        }
        let opts = |d: &std::path::Path| {
            let mut o = host::HostArgs::defaults().node_options(false);
            o.key = d.join("device.key");
            o.lan = false;
            o
        };
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let na = rt.block_on(Node::start(opts(&a))).unwrap();
        let nb = rt.block_on(Node::start(opts(&b))).unwrap();
        let ask = |n: &Node, req: &str| {
            let r = n.request(req);
            r.strip_prefix("ok\t").unwrap_or_else(|| panic!("{req}: {r}")).to_string()
        };
        let online = |n: &Node, id: EndpointId| {
            ask(n, "snapshot").lines().any(|l| l.starts_with(&format!("dev\t{id}\t")) && l.contains("\tonline\t"))
        };
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(200));
            }
            t.elapsed()
        };
        wait("a code with addresses", &|| ConnCode::find(&ask(&na, "code")).is_some_and(|(c, _)| !c.addrs.is_empty()));
        ask(&nb, &format!("paste\t{}", ask(&na, "code")));
        let (ida, idb) = (na.sh.me, nb.sh.me);
        wait("B sees A", &|| online(&nb, ida));
        wait("A sees B", &|| online(&na, idb));
        let before = na.sh.ep();
        let detoured = na.sh.detoured.load(std::sync::atomic::Ordering::SeqCst);
        rt.block_on(renew(&na.sh, detoured)).unwrap();
        // A fresh endpoint may bind exactly the same UDP port.
        assert!(before.is_closed() && !na.sh.ep().is_closed(), "endpoint was not replaced");
        let took = wait("A sees B again", &|| online(&na, idb));
        wait("B sees A again", &|| online(&nb, ida));
        println!("back after {took:?}");
        rt.block_on(async {
            na.goodbye(0).await;
            nb.goodbye(0).await;
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn delete(n: &Node, id: EndpointId) {
        let r = n.request(&format!("remove\t{id}"));
        assert!(r.starts_with("ok"), "{r}");
    }

    /// The delete button: it takes effect at once, so the other side
    /// drops the card within a moment.
    #[test]
    fn deleting_a_stranger_deletes_on_both_sides() {
        let took = meet_then_forget("delete", false, delete);
        assert!(took < Duration::from_secs(2), "the other side took {took:?}");
    }

    /// The same when only the other side's connection holds (A's calls
    /// don't get through): A closes it, B calls again and is refused.
    #[test]
    fn deleting_over_the_other_sides_connection() {
        let took = meet_then_forget("delete1", true, delete);
        assert!(took < Duration::from_secs(4), "the other side took {took:?}");
    }

    /// On this computer, no relay: B meets A with A's code and asks to
    /// remember each other. A refuses, B asks again, A agrees: both list the
    /// other. Then B asks a new stranger C, which goes away without an
    /// answer. `one_way`: A's own calls never get through, so A's answers
    /// reach B only in welcomes.
    fn remembering_takes_both_sides(name: &str, one_way: bool) {
        let dir = std::env::temp_dir().join(format!("rc-{name}-{}", std::process::id()));
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        for d in [&a, &b, &c] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        }
        let opts = |d: &std::path::Path| {
            let mut o = host::HostArgs::defaults().node_options(false);
            o.key = d.join("device.key");
            o.lan = false;
            o
        };
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let na = rt.block_on(Node::start(opts(&a))).unwrap();
        let nb = rt.block_on(Node::start(opts(&b))).unwrap();
        let nc = rt.block_on(Node::start(opts(&c))).unwrap();
        let (ida, idb, idc) = (na.sh.me, nb.sh.me, nc.sh.me);
        if one_way {
            NO_DIAL.lock().unwrap().insert(ida);
        }
        let ask = |n: &Node, req: &str| {
            let r = n.request(req);
            r.strip_prefix("ok\t").unwrap_or_else(|| panic!("{req}: {r}")).to_string()
        };
        // (listed, ask) of `id`'s row on `n`.
        let row = |n: &Node, id: EndpointId| {
            let s = ask(n, "snapshot");
            let l = s.lines().find(|l| l.starts_with(&format!("dev\t{id}\t")))?.to_string();
            let f: Vec<&str> = l.split('\t').collect();
            Some((f[2] == "1", f[10].to_string()))
        };
        let notice = |n: &Node| ask(n, "snapshot").lines().find_map(|l| l.strip_prefix("notice\t").map(str::to_string)).unwrap_or_default();
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed() < Duration::from_secs(30), "{what}");
                std::thread::sleep(Duration::from_millis(200));
            }
        };
        let is = |n: &Node, id: EndpointId, listed: bool, a: &str| row(n, id) == Some((listed, a.to_string()));
        wait("a code with addresses", &|| ConnCode::find(&ask(&na, "code")).is_some_and(|(c, _)| !c.addrs.is_empty()));
        ask(&nb, &format!("paste\t{}", ask(&na, "code")));
        wait("B meets A", &|| is(&nb, ida, false, "-"));
        wait("A meets B", &|| is(&na, idb, false, "-"));

        assert_eq!(ask(&nb, &format!("remember\t{ida}")), "");
        assert!(is(&nb, ida, false, "out"));
        wait("A is asked", &|| is(&na, idb, false, "in"));
        ask(&na, &format!("refuse\t{idb}"));
        wait("B hears no", &|| is(&nb, ida, false, "-") && (notice(&nb).contains("没有同意") || notice(&nb).contains("declined")));
        assert!(is(&na, idb, false, "-"));

        ask(&nb, &format!("remember\t{ida}"));
        wait("A is asked again", &|| is(&na, idb, false, "in"));
        ask(&na, &format!("agree\t{idb}"));
        assert!(is(&na, idb, true, "-"), "A lists B at once");
        wait("B lists A", &|| is(&nb, ida, true, "-") && (notice(&nb).contains("同意了") || notice(&nb).contains("agreed")));
        std::thread::sleep(Duration::from_secs(3));
        assert!(is(&na, idb, true, "-") && is(&nb, ida, true, "-"), "a side changed its mind");
        assert!(!na.sh.st.lock().unwrap().store.get(&idb).unwrap().auto_accept, "trusted, not 我的电脑");

        wait("a code from C", &|| ConnCode::find(&ask(&nc, "code")).is_some_and(|(c, _)| !c.addrs.is_empty()));
        ask(&nb, &format!("paste\t{}", ask(&nc, "code")));
        wait("B meets C", &|| is(&nb, idc, false, "-"));
        ask(&nb, &format!("remember\t{idc}"));
        wait("C is asked", &|| is(&nc, idb, false, "in"));
        rt.block_on(nc.stop());
        wait("B hears nothing back", &|| notice(&nb).contains("没有回应") || notice(&nb).contains("did not respond"));
        assert!(row(&nb, idc).is_none_or(|(l, a)| !l && a == "-"));

        NO_DIAL.lock().unwrap().remove(&ida);
        rt.block_on(async {
            na.goodbye(0).await;
            nb.goodbye(0).await;
            nc.goodbye(0).await;
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remembering_asks_the_other_side() {
        remembering_takes_both_sides("remember", false);
    }

    #[test]
    fn remembering_over_the_other_sides_connection() {
        remembering_takes_both_sides("remember1", true);
    }

    /// Both click 记住 at the same moment: they remember each other.
    #[test]
    fn both_asking_remember_each_other() {
        let dir = std::env::temp_dir().join(format!("rc-both-{}", std::process::id()));
        let (a, b) = (dir.join("a"), dir.join("b"));
        for d in [&a, &b] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        }
        let opts = |d: &std::path::Path| {
            let mut o = host::HostArgs::defaults().node_options(false);
            o.key = d.join("device.key");
            o.lan = false;
            o
        };
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let na = rt.block_on(Node::start(opts(&a))).unwrap();
        let nb = rt.block_on(Node::start(opts(&b))).unwrap();
        let (ida, idb) = (na.sh.me, nb.sh.me);
        let ask = |n: &Node, req: &str| {
            let r = n.request(req);
            r.strip_prefix("ok\t").unwrap_or_else(|| panic!("{req}: {r}")).to_string()
        };
        let listed = |n: &Node, id: EndpointId| n.sh.st.lock().unwrap().store.get(&id).is_some();
        let online = |n: &Node, id: EndpointId| {
            ask(n, "snapshot").lines().any(|l| l.starts_with(&format!("dev\t{id}\t")) && l.contains("\tonline\t"))
        };
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(200));
            }
        };
        wait("a code with addresses", &|| ConnCode::find(&ask(&na, "code")).is_some_and(|(c, _)| !c.addrs.is_empty()));
        ask(&nb, &format!("paste\t{}", ask(&na, "code")));
        wait("B sees A", &|| online(&nb, ida));
        wait("A sees B", &|| online(&na, idb));
        ask(&na, &format!("remember\t{idb}"));
        ask(&nb, &format!("remember\t{ida}"));
        wait("both remember", &|| listed(&na, idb) && listed(&nb, ida));
        std::thread::sleep(Duration::from_secs(3));
        assert!(listed(&na, idb) && listed(&nb, ida));
        rt.block_on(async {
            na.goodbye(0).await;
            nb.goodbye(0).await;
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod handoff_tests {
    use super::*;

    fn id(n: u8) -> EndpointId {
        SecretKey::from_bytes(&[n; 32]).public()
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rc-handoff-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn disabling_lan_discovery_preserves_explicit_device_relationships() {
        let [lan, saved, code, forgotten, enrollment] = [31, 32, 33, 34, 35].map(id);
        let dir = temp_dir("lan-discovery-off");
        let mut store = Store::load(&dir.join("devices.txt")).unwrap();
        store.add(saved).auto_accept = true;
        store.add(forgotten).forgotten = true;
        let mut pending = crate::batch::PendingEnrolls::default();
        pending.entries.insert(enrollment, BatchCode {
            controller: enrollment, token: [0; 16], find: rc_ident::conn_code::Find::Nowhere, addrs: Vec::new(),
        });
        let mut peers = BTreeMap::new();
        for peer in [lan, saved, code, forgotten, enrollment] {
            let mut p = Peer::new();
            p.met = Some(if peer == code { Met::Code } else { Met::Lan });
            p.ask = Ask::In;
            p.say_no = true;
            peers.insert(peer, p);
        }

        assert_eq!(clear_lan_discovery_peers(&mut peers, &store, &pending), BTreeSet::from([lan]));
        assert_eq!((peers[&lan].met, peers[&lan].ask, peers[&lan].say_no, peers[&lan].redial), (None, Ask::None, false, 1));
        assert_eq!(peers[&code].met, Some(Met::Code));
        assert_eq!(peers[&code].ask, Ask::In);
        assert_eq!(peers[&saved].met, Some(Met::Lan));
        assert!(store.get(&saved).unwrap().auto_accept);
        assert!(store.is_forgotten(&forgotten));
        assert!(pending.code(&enrollment).is_some());
        assert!(clear_lan_discovery_peers(&mut peers, &store, &pending).is_empty());
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn old_lan_consent_does_not_survive_disabling_and_reenabling_discovery() {
        let (setting, old) = watch::channel(true);
        assert!(!lan_consent_expired(true, Some(&old)));
        setting.send_replace(false);
        assert!(lan_consent_expired(false, Some(&old)));
        assert!(!lan_consent_expired(false, None)); // Explicit code or saved-device consent.
        setting.send_replace(true);
        assert!(lan_consent_expired(true, Some(&old)));
        assert!(!lan_consent_expired(true, Some(&setting.subscribe())));
    }

    #[test]
    fn cli_code_requires_open_lobby_but_standalone_host_can_issue() {
        let dir = temp_dir("cli-code-lobby");
        std::fs::write(dir.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        // Do not start a service in this test: service startup updates SCM settings.
        let mut opts = host::HostArgs::defaults().node_options(false);
        opts.key = dir.join("device.key");
        opts.lan = false;
        opts.manage_vdisplays = false;
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let node = rt.block_on(Node::start(opts)).unwrap();
        let issue = || {
            let reply = node.request("code-cli");
            let code = ConnCode::decode(reply.strip_prefix("ok\t").expect("connection code")).unwrap();
            assert_eq!(code.device, node.sh.me);
        };

        issue(); // Standalone host has no lobby to open.
        let window = format!("{}-1", std::process::id());
        node.request(&format!("snapshot\t{window}"));
        issue(); // A visible lobby remains compatible with the CLI.
        node.request(&format!("lobby-closed\t{window}"));
        for verb in ["code-cli", "code"] {
            let rejected = node.request(verb);
            assert!(rejected.starts_with("err\t"));
            assert!(!rejected.contains("rc1"));
        }
        assert!(node.sh.st.lock().unwrap().codes.is_empty());

        rt.block_on(node.stop());
        drop(node);
        drop(rt);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A remembered host starts a fresh node on a new UDP port. Its controller
    /// stays up; no relay, discovery broadcast, second paste or manual retry.
    /// This is a two-endpoint meet test, not a WAN/video or OS-reboot test.
    #[test]
    fn remembered_host_cold_restart_new_port_reconnects_without_new_code() {
        let dir = temp_dir("cold-restart-new-port");
        let opts = |name: &str| {
            let mut o = host::HostArgs::defaults().node_options(false);
            o.key = dir.join(name).join("device.key");
            o.lan = false;
            o.manage_vdisplays = false;
            o
        };
        for name in ["controller", "host"] {
            let path = dir.join(name);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        }
        let runtime = || tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let controller_rt = runtime();
        let host_rt = runtime();
        let c = controller_rt.block_on(Node::start(opts("controller"))).unwrap();
        let h = host_rt.block_on(Node::start(opts("host"))).unwrap();
        let (cid, hid) = (c.sh.me, h.sh.me);
        let ask = |n: &Node, req: &str| {
            let r = n.request(req);
            r.strip_prefix("ok\t").unwrap_or_else(|| panic!("{req}: {r}")).to_owned()
        };
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !ok() {
                assert!(start.elapsed() < Duration::from_secs(30), "{what}");
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        let direct = |n: &Node, id: EndpointId| -> Option<SocketAddr> {
            let st = n.sh.st.lock().unwrap();
            let p = st.peers.get(&id)?;
            let conn = p.conn.as_ref()?;
            if !matches!(p.status, Status::Online { .. }) || conn.remote_id() != id || conn.close_reason().is_some() {
                return None;
            }
            net::direct_addr(conn)
        };
        wait("host offers initial code", &|| ConnCode::find(&ask(&h, "code")).is_some_and(|(c, _)| !c.addrs.is_empty()));
        ask(&c, &format!("paste\t{}", ask(&h, "code")));
        wait("initial direct authenticated meet", &|| direct(&c, hid).is_some() && direct(&h, cid).is_some());
        ask(&c, &format!("remember\t{hid}"));
        wait("host receives remember request", &|| {
            h.sh.st.lock().unwrap().peers.get(&cid).is_some_and(|p| matches!(p.ask, Ask::In))
        });
        ask(&h, &format!("agree\t{cid}"));
        let saved = |n: &Node, id: EndpointId, addr: SocketAddr| {
            Store::load(&store::devices_path(&n.sh.opts.key)).ok().is_some_and(|s|
                s.get(&id).is_some_and(|d| !d.forgotten && d.addrs.contains(&addr)))
        };
        wait("both stores contain their authenticated direct route", &|| {
            direct(&h, cid).is_some_and(|a| saved(&h, cid, a)) && direct(&c, hid).is_some_and(|a| saved(&c, hid, a))
        });
        let old = direct(&c, hid).unwrap();
        host_rt.block_on(h.stop());
        drop(h);
        drop(host_rt);
        wait("controller loses the old live connection", &|| direct(&c, hid).is_none());
        // Occupy the old UDP address so the OS cannot hand it straight back.
        let old_socket = std::net::UdpSocket::bind(old).unwrap();
        let new_rt = runtime();
        let restarted = new_rt.block_on(Node::start(opts("host"))).unwrap();
        assert_eq!(restarted.sh.me, hid, "same on-disk device identity");
        wait("both saved peers reconnect without any controller action", &|| {
            direct(&restarted, cid).is_some() && direct(&c, hid).is_some_and(|a|
                a.port() != old.port() && saved(&c, hid, a))
        });
        let new = direct(&c, hid).unwrap();
        println!("remembered host reconnected; previous UDP port {}, current {}", old.port(), new.port());
        new_rt.block_on(restarted.stop());
        controller_rt.block_on(c.stop());
        drop(old_socket);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn manual_retry_bumps_redial_and_wakes_in_flight_dial() {
        let dir = temp_dir("manual_retry");
        std::fs::write(dir.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        let mut opts = host::HostArgs::defaults().node_options(false);
        opts.key = dir.join("device.key");
        opts.lan = false;
        opts.manage_vdisplays = false;
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let node = rt.block_on(Node::start(opts)).unwrap();
        let peer = id(71);
        let wake = {
            let mut st = node.sh.st.lock().unwrap();
            st.peers.insert(peer, Peer::new());
            st.store.add(peer);
            let p = st.peers.get_mut(&peer).unwrap();
            // Emulate an in-flight dial; no task/network requests are needed.
            p.running = true;
            p.status = Status::Offline;
            p.wake.clone()
        };
        assert!(node.request(&format!("retry\t{peer}")).starts_with("ok\t"));
        {
            let st = node.sh.st.lock().unwrap();
            let p = &st.peers[&peer];
            assert_eq!(p.redial, 1);
            assert_eq!(p.status, Status::Checking);
        }
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(1), wake.notified()).await.unwrap();
            node.stop().await;
        });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saved_refresh_due_respects_other_routes_discovery_policy_and_cooldown() {
        let now = Instant::now();
        let timeout = net::DialOutcome { result: net::DialResult::TimedOut, poisoned_addrs: false };
        assert!(saved_refresh_due(true, false, &timeout, None, now));
        assert!(!saved_refresh_due(false, false, &timeout, None, now));
        assert!(!saved_refresh_due(true, true, &timeout, None, now));
        assert!(!saved_refresh_due(true, false, &timeout, Some(now), now + Duration::from_secs(29)));
        assert!(saved_refresh_due(true, false, &timeout, Some(now), now + SAVED_PORT_REFRESH_EVERY));
        let purged = net::DialOutcome { poisoned_addrs: true, ..timeout };
        assert!(!saved_refresh_due(true, false, &purged, None, now));
        use iroh::endpoint::ConnectionError;
        let transport = |err: ConnectionError| net::DialOutcome {
            result: net::DialResult::Failed(err.into()), poisoned_addrs: false,
        };
        assert!(saved_refresh_due(true, false, &transport(ConnectionError::TimedOut), None, now));
        assert!(!saved_refresh_due(true, false, &transport(ConnectionError::LocallyClosed), None, now));
    }

    #[test]
    fn saved_refresh_needs_a_current_listed_idle_peer() {
        let id = id(49);
        let mut store = Store::empty(Path::new("unused-devices.txt"));
        let addr: SocketAddr = "100.80.1.4:61505".parse().unwrap();
        let mut p = Peer::new();
        assert_eq!(saved_refresh_addrs(&store, Some(&p), &id, 0), None);
        store.add(id).addrs.push(addr);
        p.code_addrs.push(addr); // A code used earlier this run is not still pending.
        assert_eq!(saved_refresh_addrs(&store, Some(&p), &id, 0), Some([addr].as_slice()));
        assert_eq!(saved_refresh_addrs(&store, None, &id, 0), None);
        assert_eq!(saved_refresh_addrs(&store, Some(&p), &id, 1), None);
        p.token = Some([3; 8]); // An incoming-only meet needn't consume our pasted token.
        assert_eq!(saved_refresh_addrs(&store, Some(&p), &id, 0), Some([addr].as_slice()));
        assert_eq!(saved_refresh_addrs(&store, Some(&p), &id, 1), None);
        p.lan = Some((addr, Instant::now()));
        assert_eq!(saved_refresh_addrs(&store, Some(&p), &id, 0), None);
        p.lan = None;
        store.forget(&id);
        assert_eq!(saved_refresh_addrs(&store, Some(&p), &id, 0), None);
    }

    #[test]
    fn redial_wait_doubles_up_to_the_cap() {
        let secs: Vec<u64> = (0..=9).map(|n| redial_wait(n).as_secs()).collect();
        assert_eq!(secs, [4, 4, 8, 16, 32, 64, 120, 120, 120, 120]);
        assert_eq!(redial_wait(u32::MAX), REDIAL_CAP);
    }

    #[test]
    fn issue28_wan_filter_bounds_and_order() {
        let sa = |s: &str| s.parse::<SocketAddr>().unwrap();
        for s in ["0.0.0.0:9", "8.8.8.8:0", "10.0.0.1:9", "100.127.0.1:9", "127.0.0.1:9",
            "169.254.1.2:9", "192.0.2.1:9", "198.18.0.2:9", "224.0.0.1:9", "255.255.255.255:9",
            "[::1]:9", "[::ffff:127.0.0.1]:9", "[fd12::1]:9", "[fe80::1]:9", "[2001:db8::1]:9",
            "[2002:7f00:1::1]:9"] {
            assert!(!public_wan_socket(sa(s)), "{s}");
        }
        let live = sa("8.8.8.8:7202");
        let old = sa("8.8.8.8:7200");
        let next = sa("8.8.8.8:7201");
        let backup = sa("[2400:100::1]:1234");
        assert_eq!(bounded_wan_candidates([next, next, old, next, backup, live, sa("9.9.9.9:90")]),
            [next, old, backup, live]);
    }

    #[test]
    fn view_direct_seen_hint_does_not_override_verified_route() {
        let dir = temp_dir("view_direct_seen");
        std::fs::write(dir.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        let mut opts = host::HostArgs::defaults().node_options(false);
        opts.key = dir.join("device.key");
        opts.lan = false;
        opts.manage_vdisplays = false;
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let node = rt.block_on(Node::start(opts)).unwrap();
        let (peer, unknown) = (id(81), id(82));
        let wan: SocketAddr = "192.0.2.19:52299".parse().unwrap();
        let other: SocketAddr = "192.0.2.19:42911".parse().unwrap();
        let verified: SocketAddr = "198.51.100.19:6001".parse().unwrap();
        let routes = || {
            let raw = node.request(&format!("dial\t{peer}"));
            raw.strip_prefix("ok\t").unwrap().split('\t').next().unwrap().split(',')
                .filter(|s| !s.is_empty()).map(|s| s.parse::<SocketAddr>().unwrap()).collect::<Vec<_>>()
        };
        node.sh.st.lock().unwrap().store.add(peer);
        assert!(routes().is_empty());
        for bad in ["127.0.0.1:52", "0.0.0.0:52", "192.0.2.19:0", "169.254.1.10:52"] {
            assert!(node.request(&format!("direct-seen\t{peer}\t{bad}")).starts_with("err\t"));
        }
        assert_eq!(node.request(&format!("direct-seen\t{unknown}\t{wan}")), "ok\t");
        assert!(node.sh.st.lock().unwrap().store.get(&unknown).is_none());

        assert_eq!(node.request(&format!("direct-seen\t{peer}\t{wan}")), "ok\t");
        assert_eq!(routes(), [wan]);
        assert!(node.sh.st.lock().unwrap().store.get(&peer).unwrap().addrs.is_empty());
        assert_eq!(node.request(&format!("direct-seen\t{peer}\t{other}")), "ok\t");
        assert_eq!(routes(), [other, wan]);
        {
            let mut st = node.sh.st.lock().unwrap();
            st.store.get_mut(&peer).unwrap().addrs = vec![verified];
            st.store.save().unwrap();
        }
        // A later message from an older viewer must not evict or reorder a verified WAN route.
        assert_eq!(node.request(&format!("direct-seen\t{peer}\t{wan}")), "ok\t");
        assert_eq!(routes(), [verified]);
        assert_eq!(store::Store::load(&dir.join("devices.txt")).unwrap().get(&peer).unwrap().addrs, [verified]);

        let _ = node.request(&format!("clear-addrs\t{peer}"));
        assert!(routes().is_empty());
        rt.block_on(node.stop());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn issue28_existing_meet_hands_only_same_saved_wan_ip_to_local_viewer() {
        let dir = temp_dir("issue28-meet");
        std::fs::write(dir.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        let mut opts = host::HostArgs::defaults().node_options(false);
        opts.key = dir.join("device.key");
        opts.lan = false;
        opts.manage_vdisplays = false;
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let node = Node::start(opts).await.unwrap();
            let ep = node.sh.ep();
            let peer = Endpoint::builder(iroh::endpoint::presets::Minimal)
                .alpns(vec![meet::ALPN.to_vec()]).relay_mode(iroh::RelayMode::Disabled)
                .bind_addr("127.0.0.1:0").unwrap().bind().await.unwrap();
            let id = peer.id();
            let addr = peer.bound_sockets().into_iter().find(|sa| sa.is_ipv4() && sa.ip().is_loopback()).unwrap();
            let (client, _server) = tokio::time::timeout(Duration::from_secs(8), async {
                tokio::join!(ep.connect(net::dial_addr(id, &[addr], &[]), meet::ALPN),
                    async { peer.accept().await.unwrap().await.unwrap() })
            }).await.expect("local Meet");
            let conn = client.unwrap();
            let old = "8.8.8.8:40001".parse::<SocketAddr>().unwrap();
            let new = "8.8.8.8:40003".parse::<SocketAddr>().unwrap();
            let unrelated = "9.9.9.9:40003".parse::<SocketAddr>().unwrap();
            // The connection is direct on loopback: these are data for the IPC check only.
            // No socket is opened to the synthetic WAN candidates.
            {
                let mut st = node.sh.st.lock().unwrap();
                st.peers.entry(id).or_insert_with(Peer::new).conn = Some(conn.clone());
                node.sh.receive_meet_wan(&mut st, &conn, vec![new]);
                assert!(fresh_wan_hints(&st, &id).is_none(), "unlisted peer");
                st.store.add(id).addrs = vec![old];
            }
            let ordinary_before = node.request(&format!("dial\t{id}"));
            {
                let mut st = node.sh.st.lock().unwrap();
                node.sh.receive_meet_wan(&mut st, &conn, vec![new, unrelated, new]);
                assert_eq!(fresh_wan_hints(&st, &id), Some([new].as_slice()));
                assert_eq!(st.store.get(&id).unwrap().addrs, [old], "never persist a hint");
            }
            assert_eq!(node.request(&format!("dial-live-wan\t{id}")), format!("ok\t{new}"));
            let ordinary = node.request(&format!("dial\t{id}"));
            assert!(!ordinary.contains(&new.to_string()), "unverified ports never enter dial/clear-addrs");
            assert_eq!(ordinary, ordinary_before, "existing dial policy unchanged byte-for-byte");
            {
                let mut st = node.sh.st.lock().unwrap();
                st.peers.get_mut(&id).unwrap().wan_hints.as_mut().unwrap().received -= MEET_WAN_HINT_TTL;
                assert!(fresh_wan_hints(&st, &id).is_none(), "expired");
                node.sh.receive_meet_wan(&mut st, &conn, vec![new]);
                st.store.forget(&id);
                assert!(fresh_wan_hints(&st, &id).is_none(), "tombstoned");
                st.store.remove(&id);
            }
            conn.close(0u32.into(), b"test done");
            peer.close().await;
            node.stop().await;
        });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dial_preserves_other_buckets_and_falls_back_to_all_public_relays() {
        let dir = temp_dir("dial_plan_fallback");
        std::fs::write(dir.join("settings.txt"), "public_relays=1\nlan_visible=0\n").unwrap();
        let mut opts = host::HostArgs::defaults().node_options(false);
        opts.key = dir.join("device.key");
        opts.lan = false;
        opts.manage_vdisplays = false;
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let node = rt.block_on(Node::start(opts)).unwrap();
        let peer = id(73);
        let pub0 = net::public_relays()[0].clone();
        let own_r: RelayUrl = "https://203.0.113.99:7843/?rc-cert=deadbeef".parse().unwrap();
        let overlay: SocketAddr = "100.64.0.12:50001".parse().unwrap();
        let v6: SocketAddr = "[240e:3b4::9]:50001".parse().unwrap();
        let lan: SocketAddr = "192.168.1.9:50001".parse().unwrap();

        {
            let mut st = node.sh.st.lock().unwrap();
            let d = st.store.add(peer);
            d.addrs = vec![overlay, v6];
            d.relays = vec![pub0.clone()];
            let p = st.peers.entry(peer).or_insert_with(Peer::new);
            p.home = vec![pub0.clone()];
            p.lan = Some((lan, Instant::now()));
        }

        // Public-only peer: fresh LAN is first, Overlay & IPv6 are kept, and all
        // public relays are included with peer's home first.
        let reply = node.request(&format!("dial\t{peer}"));
        let body = reply.strip_prefix("ok\t").expect("dial ok");
        let fields: Vec<&str> = body.split('\t').collect();
        let addrs: Vec<&str> = fields[0].split(',').filter(|s| !s.is_empty()).collect();
        let relays: Vec<&str> = fields[1].split(',').filter(|s| !s.is_empty()).collect();
        assert_eq!(addrs[0], lan.to_string());
        assert!(addrs.contains(&overlay.to_string().as_str()));
        assert!(addrs.contains(&v6.to_string().as_str()));
        assert_eq!(relays[0], pub0.to_string());
        assert_eq!(relays.len(), net::public_relays().len());

        // Self-hosted peer: public relays must still be stripped.
        {
            let mut st = node.sh.st.lock().unwrap();
            st.peers.get_mut(&peer).unwrap().home = vec![own_r.clone()];
        }
        let reply2 = node.request(&format!("dial\t{peer}"));
        let body2 = reply2.strip_prefix("ok\t").expect("dial ok");
        let fields2: Vec<&str> = body2.split('\t').collect();
        let relays2: Vec<&str> = fields2[1].split(',').filter(|s| !s.is_empty()).collect();
        assert_eq!(relays2, vec![own_r.to_string()]);

        rt.block_on(node.stop());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A desktop session lost on the way keeps the permission for the
    /// viewer's reconnect (45 s); one that either side closed does not.
    #[test]
    fn only_a_lost_session_keeps_the_permission() {
        use iroh::endpoint::{ApplicationClose, ConnectionError, VarInt};
        assert!(LINGER >= Duration::from_secs(45), "covers the viewer's reconnect window");
        assert!(transport_lost(Some(&ConnectionError::TimedOut)));
        assert!(transport_lost(Some(&ConnectionError::Reset)));
        assert!(!transport_lost(None));
        assert!(!transport_lost(Some(&ConnectionError::LocallyClosed)), "【断开】, stopping, replaced");
        let viewer_left = ConnectionError::ApplicationClosed(ApplicationClose {
            error_code: VarInt::from_u32(net::CLOSE_DISCONNECTED),
            reason: bytes::Bytes::from_static(b"bye"),
        });
        assert!(!transport_lost(Some(&viewer_left)));
    }

    #[test]
    fn round_trip_hosting_peers_and_codes() {
        let dir = temp_dir("rt");
        let path = handoff_path(&dir.join("device.key"));
        let mut store = Store::empty(&store::devices_path(&dir.join("device.key")));
        store.add(id(10)).name = "listed".into();

        let mut peers = BTreeMap::new();
        // Listed device met with code should NOT be serialized as a temp peer
        let mut p_listed = Peer::new();
        p_listed.name = "listed".into();
        p_listed.met = Some(Met::Code);
        peers.insert(id(10), p_listed);

        // LAN-only peer should NOT be serialized
        let mut p_lan = Peer::new();
        p_lan.name = "lan".into();
        p_lan.met = Some(Met::Lan);
        peers.insert(id(11), p_lan);

        // Temporary Met::Code peer SHOULD be serialized
        let mut p_code = Peer::new();
        p_code.name = "书房\t电脑\n".into();
        p_code.met = Some(Met::Code);
        p_code.home = vec!["https://203.0.113.7:7843/?rc-cert=abc".parse().unwrap()];
        p_code.reached_at = Some("192.168.1.10:5000".parse().unwrap());
        p_code.code_addrs = vec!["192.168.1.10:5000".parse().unwrap(), "10.0.0.2:6000".parse().unwrap()];
        p_code.token = Some([0xab; 8]);
        p_code.invite = Some(vec!["https://203.0.113.8:7843/?rc-cert=def".parse().unwrap()]);
        peers.insert(id(12), p_code);

        let mut codes = vec![
            Issued {
                token: [1; 8],
                text: "rc1unused".into(),
                made: Instant::now().checked_sub(Duration::from_secs(120)).unwrap_or_else(Instant::now),
                expires: 2_000_000_000,
                by: None,
            },
            Issued {
                token: [2; 8],
                text: "rc1used".into(),
                made: Instant::now().checked_sub(Duration::from_secs(300)).unwrap_or_else(Instant::now),
                expires: 2_000_000_000,
                by: Some(id(12)),
            },
        ];
        // Expired unused code should NOT be serialized. An `Instant` that far
        // back needs enough uptime; a freshly booted machine skips this one.
        if let Some(made) = Instant::now().checked_sub(CODE_LIFETIME + Duration::from_secs(60)) {
            codes.push(Issued { token: [3; 8], text: "rc1expired".into(), made, expires: 1_000, by: None });
        }

        let now = 1_700_000_000u64;
        write_handoff(&path, Some((id(12), "书房\t控制端")), &peers, &store, &codes, now).unwrap();
        assert!(path.exists());

        let loaded = load_handoff_at(&path, now + 10).expect("valid handoff");
        // Immediately deleted on read
        assert!(!path.exists());

        let (hid, hname, rem) = loaded.hosting.expect("hosting");
        assert_eq!(hid, id(12));
        assert_eq!(hname, "书房 控制端");
        assert_eq!(rem, HANDOFF_TTL_SECS - 10);

        assert_eq!(loaded.peers.len(), 1);
        let (pid, rp) = &loaded.peers[0];
        assert_eq!(*pid, id(12));
        assert_eq!(rp.name, "书房 电脑");
        assert_eq!(rp.met, Some(Met::Code));
        assert_eq!(rp.home, vec!["https://203.0.113.7:7843/?rc-cert=abc".parse::<RelayUrl>().unwrap()]);
        assert_eq!(
            rp.code_addrs,
            vec!["192.168.1.10:5000".parse::<SocketAddr>().unwrap(), "10.0.0.2:6000".parse::<SocketAddr>().unwrap()]
        );
        assert_eq!(rp.token, Some([0xab; 8]));
        assert_eq!(rp.invite, Some(vec!["https://203.0.113.8:7843/?rc-cert=def".parse::<RelayUrl>().unwrap()]));

        assert_eq!(loaded.codes.len(), 2);
        assert_eq!(loaded.codes[0].token, [1; 8]);
        assert_eq!(loaded.codes[0].text, "rc1unused");
        assert_eq!(loaded.codes[0].by, None);
        assert_eq!(loaded.codes[1].token, [2; 8]);
        assert_eq!(loaded.codes[1].by, Some(id(12)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expired_missing_and_malformed_handoff_are_ignored() {
        let dir = temp_dir("exp");
        let path = handoff_path(&dir.join("device.key"));
        assert!(load_handoff_at(&path, 1_700_000_000).is_none());

        let store = Store::empty(&store::devices_path(&dir.join("device.key")));
        let peers = BTreeMap::new();
        let now = 1_700_000_000u64;
        write_handoff(&path, Some((id(1), "host")), &peers, &store, &[], now).unwrap();
        // Past expires_unix -> ignored and deleted
        assert!(load_handoff_at(&path, now + HANDOFF_TTL_SECS).is_none());
        assert!(!path.exists());

        // Malformed file -> ignored and deleted
        std::fs::write(&path, "expires\tnot-a-number\n").unwrap();
        assert!(load_handoff_at(&path, now).is_none());
        assert!(!path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lan_temp_peer_stays_strictly_on_lan_and_never_uses_relays() {
        let dir = temp_dir("lan_only");
        std::fs::write(dir.join("settings.txt"), "public_relays=1\nlan_visible=1\n").unwrap();
        let mut o = host::HostArgs::defaults().node_options(false);
        o.key = dir.join("device.key");
        o.lan = false;
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let node = rt.block_on(Node::start(o)).unwrap();

        let peer = id(42);
        {
            let mut st = node.sh.st.lock().unwrap();
            let mut p = Peer::new();
            p.met = Some(Met::Lan);
            p.lan = Some(("192.168.1.50:5555".parse().unwrap(), Instant::now()));
            p.reached_at = Some("203.0.113.9:4444".parse().unwrap());
            p.home = vec!["https://203.0.113.7:7843/?rc-cert=abc".parse().unwrap()];
            p.status = Status::Unreachable;
            st.peers.insert(peer, p);

            // While seen on the LAN: wanted, knows, and dials ONLY LAN addresses with no relays.
            assert!(node.sh.wanted(&st, &peer));
            assert!(node.sh.knows(&st, &peer));
            let (addrs, relays) = node.sh.dial_plan(&st, &peer, 1);
            assert_eq!(addrs, vec!["192.168.1.50:5555".parse::<SocketAddr>().unwrap()]);
            assert!(relays.is_empty());

            // Once no longer seen on the LAN (and no live LAN connection): disappears even if
            // status was Unreachable or Online via public relay.
            st.peers.get_mut(&peer).unwrap().lan = None;
            assert!(!node.sh.wanted(&st, &peer));
            assert!(!node.sh.knows(&st, &peer));
            st.peers.get_mut(&peer).unwrap().status = Status::Online { rtt_ms: 500.0, path: PathKind::Public };
            assert!(!node.sh.wanted(&st, &peer));
            assert!(!node.sh.knows(&st, &peer));
        }

        // Only unlisted Met::Lan peers use the faster LAN probe cadence.
        {
            let mut st = node.sh.st.lock().unwrap();
            assert!(is_lan_temp(&st, &peer));

            let code_peer = id(43);
            let mut pc = Peer::new();
            pc.met = Some(Met::Code);
            st.peers.insert(code_peer, pc);
            assert!(!is_lan_temp(&st, &code_peer));

            let listed_lan = id(44);
            st.store.add(listed_lan).name = "listed".into();
            let mut pl = Peer::new();
            pl.met = Some(Met::Lan);
            pl.lan = Some(("192.168.1.51:5555".parse().unwrap(), Instant::now()));
            st.peers.insert(listed_lan, pl);
            assert!(!is_lan_temp(&st, &listed_lan));

            st.peers.get_mut(&peer).unwrap().lan = Some(("192.168.1.50:5555".parse().unwrap(), Instant::now()));
        }

        // Relay-only address change keeps `lan`; IP change clears `lan` for all peers.
        on_addr_change(&node.sh, false);
        assert!(node.sh.st.lock().unwrap().peers[&peer].lan.is_some());
        on_addr_change(&node.sh, true);
        {
            let st = node.sh.st.lock().unwrap();
            assert!(st.peers[&peer].lan.is_none());
            assert!(st.peers[&id(44)].lan.is_none());
            assert!(!node.sh.wanted(&st, &peer));
        }

        rt.block_on(node.goodbye(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_phone_says_so_and_the_relay_guest_list_carries_it() {
        let dir = temp_dir("phone_guest");
        let mut o = host::HostArgs::defaults().node_options(false);
        o.key = dir.join("device.key");
        o.lan = false;
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let node = rt.block_on(Node::start(o)).unwrap();
        let (phone, pc, new_phone) = (id(50), id(51), id(52));
        {
            let mut st = node.sh.st.lock().unwrap();
            for d in [phone, pc] {
                st.peers.insert(d, Peer::new());
                st.store.add(d).auto_accept = true;
            }
            // Listed devices learn it from every hello or welcome; an older
            // app (no platform) is a computer.
            node.sh.said_platform(&mut st, &phone, proto::PLATFORM_ANDROID, proto::FORM_TABLET);
            node.sh.said_platform(&mut st, &pc, proto::PLATFORM_PC, proto::FORM_LAPTOP);
            assert!(st.peers[&phone].phone && st.store.get(&phone).unwrap().phone);
            assert_eq!(st.store.get(&phone).unwrap().form, proto::FORM_TABLET);
            assert!(!st.store.get(&pc).unwrap().phone && st.store.get(&pc).unwrap().form == proto::FORM_LAPTOP);
            let g = node.sh.guests(&st);
            let of = |id| g.iter().find(|g| g.id == id).unwrap();
            assert!(of(phone).phone && of(phone).form == proto::FORM_TABLET && of(phone).kind == GuestKind::Mine);
            assert!(!of(pc).phone && of(pc).form == proto::FORM_LAPTOP && of(pc).kind == GuestKind::Mine);
            // Saved: back after a restart.
            let saved = Store::load(&store::devices_path(&dir.join("device.key"))).unwrap();
            assert!(saved.get(&phone).unwrap().phone && saved.get(&phone).unwrap().form == proto::FORM_TABLET);
            assert!(!saved.get(&pc).unwrap().phone && saved.get(&pc).unwrap().form == proto::FORM_LAPTOP);
            // A phone heard before it is listed keeps the mark when listed
            // (`running`: no dialing task for this made-up device).
            let mut p = Peer::new();
            p.running = true;
            st.peers.insert(new_phone, p);
            node.sh.said_platform(&mut st, &new_phone, proto::PLATFORM_ANDROID, proto::FORM_PHONE);
            assert!(st.store.get(&new_phone).is_none());
        }
        {
            let mut st = node.sh.st.lock().unwrap();
            node.sh.befriend(&mut st, new_phone, false);
            assert!(st.store.get(&new_phone).unwrap().phone);
            assert_eq!(st.store.get(&new_phone).unwrap().form, proto::FORM_PHONE);
        }
        rt.block_on(node.goodbye(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Going away with a dial in flight to a device that never answers:
    /// done well within the service's 3 s, the dial gone and the endpoint closed.
    #[test]
    fn goodbye_does_not_wait_for_a_dial_in_flight() {
        let dir = temp_dir("goodbye_dial");
        std::fs::write(dir.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        let mut o = host::HostArgs::defaults().node_options(false);
        o.key = dir.join("device.key");
        o.lan = false;
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let node = rt.block_on(Node::start(o)).unwrap();
        let away = id(60);
        {
            let _rt = rt.enter();
            let mut st = node.sh.st.lock().unwrap();
            // TEST-NET-1: nothing answers there.
            st.store.add(away).addrs = vec!["192.0.2.1:9".parse().unwrap()];
            node.sh.ensure(&mut st, away);
        }
        rt.block_on(async { tokio::time::sleep(Duration::from_millis(1500)).await });
        let t = Instant::now();
        rt.block_on(node.goodbye(0));
        let took = t.elapsed();
        assert!(took < GOODBYE_BUDGET + Duration::from_millis(300), "goodbye took {took:?}");
        assert!(node.sh.ep().is_closed(), "endpoint closed within the budget");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression test: pasting a fresh connection code while an earlier delete
    /// (`forgotten`) is still pending must clear `forgotten`, drop any stale
    /// connection, and redeem the new code on the first paste so both sides
    /// show each other online without dropping.
    #[test]
    fn paste_after_pending_forgotten_succeeds_first_try() {
        let dir = temp_dir("paste_after_forget");
        let (a, b) = (dir.join("a"), dir.join("b"));
        for d in [&a, &b] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        }
        let opts = |d: &std::path::Path| {
            let mut o = host::HostArgs::defaults().node_options(false);
            o.key = d.join("device.key");
            o.lan = false;
            o
        };
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let na = rt.block_on(Node::start(opts(&a))).unwrap();
        let nb = rt.block_on(Node::start(opts(&b))).unwrap();
        let (ida, idb) = (na.sh.me, nb.sh.me);
        let ask = |n: &Node, req: &str| {
            let r = n.request(req);
            r.strip_prefix("ok\t").unwrap_or_else(|| panic!("{req}: {r}")).to_string()
        };
        let row = |n: &Node, id: EndpointId| {
            ask(n, "snapshot").lines().find(|l| l.starts_with(&format!("dev\t{id}\t"))).map(str::to_string)
        };
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(100));
            }
        };

        // Simulate an undelivered prior delete of A left in B's store (and A
        // does not know B), plus an in-flight dial on B.
        {
            let mut st = nb.sh.st.lock().unwrap();
            st.store.add(ida).name = "A".into();
            st.store.forget(&ida);
            assert!(st.store.is_forgotten(&ida));
        }
        live::NO_DIAL.lock().unwrap().insert(idb);
        {
            let _g = rt.enter();
            let mut st = nb.sh.st.lock().unwrap();
            nb.sh.ensure(&mut st, ida);
        }
        std::thread::sleep(Duration::from_millis(150));

        // Now unblock B and paste A's fresh connection code once.
        live::NO_DIAL.lock().unwrap().remove(&idb);
        wait("A code with addresses", &|| ConnCode::find(&ask(&na, "code")).is_some_and(|(c, _)| !c.addrs.is_empty()));
        let code = ask(&na, "code");
        ask(&nb, &format!("paste\t{code}"));

        // `forgotten` is cleared immediately, wish is not EVENT_FORGET, and
        // both sides come online on the very first paste and stay online.
        {
            let st = nb.sh.st.lock().unwrap();
            assert!(!st.store.is_forgotten(&ida));
            assert_eq!(nb.sh.wish(&st, &ida), meet::EVENT_NONE);
            assert_eq!(st.peers[&ida].redial, 1);
        }
        wait("B sees A online", &|| row(&nb, ida).is_some_and(|r| r.contains("\tonline\t")));
        wait("A sees B online", &|| row(&na, idb).is_some_and(|r| r.contains("\tonline\t")));
        std::thread::sleep(Duration::from_secs(2));
        assert!(row(&nb, ida).is_some_and(|r| r.contains("\tonline\t")), "B dropped A");
        assert!(row(&na, idb).is_some_and(|r| r.contains("\tonline\t")), "A dropped B");

        rt.block_on(async {
            na.goodbye(0).await;
            nb.goodbye(0).await;
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn active_url_honors_failover_override_and_ignores_stale_entries() {
        let v6: RelayUrl = "https://[2001:db8::1]:7843/".parse().unwrap();
        let v4: RelayUrl = "https://203.0.113.1:7843/".parse().unwrap();
        let other: RelayUrl = "https://198.51.100.9:7843/".parse().unwrap();
        let group = vec![v6.clone(), v4.clone()];
        let mut active = BTreeMap::new();
        assert_eq!(active_url(&group, &active), Some(v6.clone()));
        active.insert(v6.to_string(), v4.clone());
        assert_eq!(active_url(&group, &active), Some(v4.clone()));
        // Override not in group falls back safely to g[0].
        active.insert(v6.to_string(), other);
        assert_eq!(active_url(&group, &active), Some(v6));
    }

    #[test]
    fn idle_linger_yields_to_auto_accept_device_only() {
        let a = id(1);
        let b = id(2);
        // Active session (uses > 0) never yields, even to auto-accept.
        assert!(!can_yield_idle_hosting(a, 1, b, true));
        // Idle LINGER (uses == 0) does NOT yield to non-auto-accept devices.
        assert!(!can_yield_idle_hosting(a, 0, b, false));
        // Idle LINGER (uses == 0) yields immediately to another saved auto-accept device.
        assert!(can_yield_idle_hosting(a, 0, b, true));
        // Same device uses the normal re-entry arm rather than yielding.
        assert!(!can_yield_idle_hosting(a, 0, a, true));
    }

    /// Regression test: once A tells B it was deleted via `REFUSE_FORGOTTEN`
    /// (e.g. A deleted B offline and B later dials A), A clears its `forgotten`
    /// tombstone so B is no longer permanently blacklisted on the LAN.
    #[test]
    fn refuse_forgotten_clears_tombstone_for_lan_rediscovery() {
        let dir = temp_dir("refuse_forgotten_clears");
        let (a, b) = (dir.join("a"), dir.join("b"));
        for d in [&a, &b] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("settings.txt"), "public_relays=0\nlan_visible=1\n").unwrap();
        }
        let opts = |d: &std::path::Path| {
            let mut o = host::HostArgs::defaults().node_options(false);
            o.key = d.join("device.key");
            o.lan = false;
            o
        };
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let na = rt.block_on(Node::start(opts(&a))).unwrap();
        let nb = rt.block_on(Node::start(opts(&b))).unwrap();
        let (ida, idb) = (na.sh.me, nb.sh.me);
        let ask = |n: &Node, req: &str| {
            let r = n.request(req);
            r.strip_prefix("ok\t").unwrap_or_else(|| panic!("{req}: {r}")).to_string()
        };
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(100));
            }
        };

        // A remembers B, then deletes B while A cannot dial out (NO_DIAL).
        live::NO_DIAL.lock().unwrap().insert(ida);
        {
            let mut st = na.sh.st.lock().unwrap();
            st.store.add(idb).name = "B".into();
            st.store.forget(&idb);
            assert!(st.store.is_forgotten(&idb));
        }

        // B still thinks A is remembered and dials A directly on A's bound IPv4 socket.
        let a_sock = na.sh.ep().bound_sockets().into_iter().find(|s| s.is_ipv4()).unwrap();
        let a_local = SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), a_sock.port());
        {
            let _g = rt.enter();
            let mut st = nb.sh.st.lock().unwrap();
            st.store.add(ida).addrs = vec![a_local];
            nb.sh.ensure(&mut st, ida);
        }

        // B receives REFUSE_FORGOTTEN -> drops A; A clears its `forgotten` tombstone right after answering.
        wait("B drops A after REFUSE_FORGOTTEN", &|| nb.sh.st.lock().unwrap().store.get(&ida).is_none());
        wait("A clears forgotten tombstone", &|| !na.sh.st.lock().unwrap().store.is_forgotten(&idb));

        // Now B is seen on A's LAN again (no connection code needed): A accepts B as a fresh untrusted LAN peer.
        {
            let _g = rt.enter();
            let b_sock = nb.sh.ep().bound_sockets().into_iter().find(|s| s.is_ipv4()).unwrap();
            let b_local = SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), b_sock.port());
            {
                let mut st = na.sh.st.lock().unwrap();
                let p = st.peers.entry(idb).or_insert_with(Peer::new);
                p.lan = Some((b_local, Instant::now()));
                p.met = Some(Met::Lan);
            }
            {
                let mut st = nb.sh.st.lock().unwrap();
                let p = st.peers.entry(ida).or_insert_with(Peer::new);
                p.lan = Some((a_local, Instant::now()));
                p.met = Some(Met::Lan);
                nb.sh.ensure(&mut st, ida);
            }
        }
        wait("B reconnects on LAN without code", &|| {
            ask(&nb, "snapshot").lines().any(|l| l.starts_with(&format!("dev\t{ida}\t")) && l.contains("\tonline\t"))
        });

        live::NO_DIAL.lock().unwrap().remove(&ida);
        rt.block_on(async {
            na.goodbye(0).await;
            nb.goodbye(0).await;
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn public_relay_upgrade_triggers_after_3s_only_when_peer_has_self_hosted() {
        let s2 = Duration::from_secs(2);
        let s3 = Duration::from_secs(3);

        assert!(!should_upgrade_public_relay(PathKind::Public, false, s2, true, true));
        assert!(should_upgrade_public_relay(PathKind::Public, false, s3, true, true));

        assert!(!should_upgrade_public_relay(PathKind::Public, true, s3, true, true));
        assert!(!should_upgrade_public_relay(PathKind::Relay, false, s3, true, true));
        assert!(!should_upgrade_public_relay(PathKind::Public, false, s3, false, true));
        assert!(!should_upgrade_public_relay(PathKind::Public, false, s3, true, false));
    }

    #[test]
    fn stale_quic_decoy_error_120_recovers_via_clear_ip_addrs_and_fallback() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let bind_local = |alpns: Vec<Vec<u8>>| async move {
                iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
                    .alpns(alpns)
                    .relay_mode(iroh::RelayMode::Disabled)
                    .bind_addr("127.0.0.1:0")
                    .unwrap()
                    .bind()
                    .await
                    .unwrap()
            };
            // Simulates a Hysteria2 / HTTP/3 server listening on an expired IP:port.
            let decoy = bind_local(vec![b"h3".to_vec()]).await;
            let decoy_addr = decoy.bound_sockets()[0];
            let decoy_task = tokio::spawn({
                let decoy = decoy.clone();
                async move {
                    while let Some(inc) = decoy.accept().await {
                        tokio::spawn(async move {
                            let _ = inc.await;
                        });
                    }
                }
            });

            // Real target peer speaking `meet::ALPN`.
            let peer = bind_local(vec![meet::ALPN.to_vec()]).await;
            let peer_addr = peer.bound_sockets()[0];
            let peer_task = tokio::spawn({
                let peer = peer.clone();
                async move {
                    if let Some(inc) = peer.accept().await {
                        let _ = inc.await;
                    }
                }
            });

            let client = bind_local(vec![meet::ALPN.to_vec()]).await;

            // 1. Reproduce Issue #7 directly: hitting the decoy aborts with CRYPTO_ERROR(120).
            let raw = client
                .connect(net::dial_addr(peer.id(), &[decoy_addr], &[]), meet::ALPN)
                .await
                .unwrap_err();
            assert!(
                net::is_handshake_abort(&raw),
                "expected active handshake abort for error 120, got: {raw:#}"
            );
            assert!(
                format!("{raw:#}").contains("120"),
                "expected TLS alert 120 from h3 decoy, got: {raw:#}"
            );

            // 2. On the SAME client endpoint (which now caches `decoy_addr` inside
            // RemoteStateActor), connect_with_fallback clears inactive IP paths and
            // immediately recovers via the fallback path while flagging `poisoned_addrs`.
            let outcome = net::connect_with_fallback(
                &client,
                peer.id(),
                &[decoy_addr],
                &[],
                &[peer_addr],
                meet::ALPN,
                Duration::from_secs(5),
                || None,
            )
            .await;
            assert!(outcome.poisoned_addrs, "expected poisoned_addrs=true after decoy abort");
            match outcome.result {
                net::DialResult::Connected(conn) => {
                    assert_eq!(conn.remote_id(), peer.id());
                    conn.close(0u32.into(), b"done");
                }
                net::DialResult::Failed(e) => panic!("fallback dial should succeed, got error: {e:#}"),
                net::DialResult::TimedOut => panic!("fallback dial should succeed, timed out"),
            }

            // 3. When the fallback target itself also rejects ALPN, poisoned_addrs stays false.
            let decoy2 = bind_local(vec![b"h3".to_vec()]).await;
            let decoy2_addr = decoy2.bound_sockets()[0];
            let decoy2_task = tokio::spawn({
                let decoy2 = decoy2.clone();
                async move {
                    if let Some(inc) = decoy2.accept().await {
                        let _ = inc.await;
                    }
                }
            });
            let both_reject = net::connect_with_fallback(
                &client,
                decoy2.id(),
                &[decoy_addr],
                &[],
                &[decoy2_addr],
                meet::ALPN,
                Duration::from_secs(5),
                || None,
            )
            .await;
            assert!(!both_reject.poisoned_addrs, "must not blame cached addrs when fallback also rejects handshake");
            assert!(matches!(both_reject.result, net::DialResult::Failed(ref e) if net::is_handshake_abort(e)));

            client.close().await;
            peer.close().await;
            decoy.close().await;
            decoy2.close().await;
            peer_task.abort();
            decoy_task.abort();
            decoy2_task.abort();
        });
    }

    #[test]
    fn headless_remember_popup_policy() {
        assert!(should_prompt_remember_popup(false, false, true));
        assert!(!should_prompt_remember_popup(true, false, true));
        assert!(!should_prompt_remember_popup(false, true, true));
        assert!(!should_prompt_remember_popup(false, false, false));
    }

    #[test]
    fn allow_and_revoke_device_requests_mutate_store() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "rc-allow-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let key = dir.join("device.key");
        let mut opts = crate::host::HostArgs::defaults().node_options(false);
        opts.key = key.clone();
        opts.lan = false;
        opts.manage_vdisplays = false;
        let node = rt.block_on(Node::start(opts)).unwrap();
        let peer = SecretKey::from_bytes(&[42u8; 32]).public();

        // Allowing self must fail.
        let self_id = node.sh.me;
        assert!(node.request(&format!("allow-device\t{self_id}\t\t")).starts_with("err\t"));

        // Allowing a controller sets auto_accept + tell and stores optional relay/addr hints.
        let ans = node.request(&format!(
            "allow-device\t{peer}\thttps://203.0.113.7:7843/\t192.168.1.99:5555"
        ));
        assert!(ans.starts_with("ok\t"), "unexpected answer: {ans}");
        let saved = Store::load(&store::devices_path(&key)).unwrap();
        let d = saved.get(&peer).expect("peer must be in devices.txt");
        assert!(d.auto_accept);
        assert!(d.tell);
        assert_eq!(d.relays.len(), 1);
        assert_eq!(d.addrs.len(), 1);

        // Revoking removes it (marks forgotten until peer learns).
        let rev = node.request(&format!("revoke-device\t{peer}"));
        assert!(rev.starts_with("ok\t"), "unexpected revoke answer: {rev}");
        let saved2 = Store::load(&store::devices_path(&key)).unwrap();
        assert!(saved2.get(&peer).is_none());
        assert!(saved2.is_forgotten(&peer));

        rt.block_on(node.stop());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn track_retries_after_failure_even_when_list_unchanged_and_watch_active() {
        let relay = vec!["https://203.0.113.7:7843/".parse::<RelayUrl>().unwrap()];
        let list = vec![1u32, 2u32];
        let mut tr = Track::new(None);
        assert!(tr.due(&list, None));
        assert!(tr.note(Ok(()), &relay, "guest list", &list));
        assert!(!tr.due(&list, None));

        // A transient failure while watch is active (refresh = None) must wait
        // during the retry backoff, then force a retry once retry_at elapses
        // even though `list` did not change since the earlier success.
        assert!(!tr.note(Err(anyhow!("temporary network drop")), &relay, "guest list", &list));
        assert!(!tr.due(&list, None));
        tr.retry_at = Some(Instant::now() - Duration::from_millis(1));
        assert!(tr.due(&list, None));

        // Once the retry succeeds, retry_at clears and unchanged list is no longer due.
        assert!(tr.note(Ok(()), &relay, "guest list", &list));
        assert!(!tr.due(&list, None));
    }

    #[test]
    fn event_no_preserves_auto_accept_allow_but_removes_normal_listed_peer() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "rc-event-no-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let key = dir.join("device.key");
        let mut opts = crate::host::HostArgs::defaults().node_options(false);
        opts.key = key.clone();
        opts.lan = false;
        opts.manage_vdisplays = false;
        let node = rt.block_on(Node::start(opts)).unwrap();
        let allowed_peer = SecretKey::from_bytes(&[43u8; 32]).public();
        let normal_peer = SecretKey::from_bytes(&[44u8; 32]).public();

        // Pre-authorized controller (`auto_accept = true`, `tell = true`).
        assert!(node.request(&format!("allow-device\t{allowed_peer}\t\t")).starts_with("ok\t"));
        // Normal remembered peer (`auto_accept = false`, `tell = true`).
        {
            let mut st = node.sh.st.lock().unwrap();
            let d = st.store.add(normal_peer);
            d.auto_accept = false;
            d.tell = true;
            node.sh.save(&mut st);
        }

        // Receiving EVENT_NO from both peers:
        // - `allowed_peer` must stay in devices.txt with `auto_accept = true` and `tell = false`.
        // - `normal_peer` must be removed as before.
        {
            let mut st = node.sh.st.lock().unwrap();
            node.sh.heard(&mut st, allowed_peer, meet::EVENT_NO);
            node.sh.heard(&mut st, normal_peer, meet::EVENT_NO);
        }

        let saved = Store::load(&store::devices_path(&key)).unwrap();
        let kept = saved.get(&allowed_peer).expect("auto_accept allow entry must be preserved on EVENT_NO");
        assert!(kept.auto_accept);
        assert!(!kept.tell, "tell should be cleared so host stops pushing EVENT_REMEMBER");
        assert!(saved.get(&normal_peer).is_none(), "normal non-auto_accept peer should still be removed on EVENT_NO");

        rt.block_on(node.stop());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn agent_cli_v2_pooled_multistream_e2e() {
        use tokio::io::AsyncWriteExt;

        // A running app has its own process-wide session registry. Other Node tests
        // call goodbye(), which deliberately closes every tracked session in their process.
        const CHILD: &str = "RC_TEST_ISOLATED_POOLED_CLI";
        const COMPLETED: &str = "isolated pooled CLI assertions complete";
        if std::env::var_os(CHILD).as_deref() != Some(std::ffi::OsStr::new("1")) {
            let thread = std::thread::current();
            let test = thread.name().filter(|n| n.contains("::")).expect("fully qualified test name");
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", test, "--nocapture"])
                .env(CHILD, "1")
                .output()
                .expect("start isolated CLI test");
            let stdout = String::from_utf8_lossy(&child.stdout);
            assert!(child.status.success() && stdout.contains(COMPLETED), "{stdout}\n{}", String::from_utf8_lossy(&child.stderr));
            return;
        }

        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("rc-v2-e2e-{}-{nanos}", std::process::id()));
        let host_dir = root.join("host");
        let ctrl_dir = root.join("ctrl");
        for dir in [&host_dir, &ctrl_dir] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        }

        let make_opts = |dir: &Path| {
            let mut o = crate::host::HostArgs::defaults().node_options(false);
            o.key = dir.join("device.key");
            o.lan = false;
            o.manage_vdisplays = false;
            o
        };

        let host_node = rt.block_on(Node::start(make_opts(&host_dir))).unwrap();
        let ctrl_node = rt.block_on(Node::start(make_opts(&ctrl_dir))).unwrap();
        let host_id = host_node.sh.me;
        let ctrl_id = ctrl_node.sh.me;
        let bound = host_node.sh.ep().bound_sockets().into_iter().find(|a| a.is_ipv4()).expect("IPv4 test socket");
        let host_addr = std::net::SocketAddr::from(([127, 0, 0, 1], bound.port()));

        // Host pre-authorizes ctrl as "My PC"; ctrl records host's loopback socket addr.
        assert!(host_node.request(&format!("allow-device\t{ctrl_id}\t\t")).starts_with("ok"));
        assert!(ctrl_node.request(&format!("allow-device\t{host_id}\t\t{host_addr}")).starts_with("ok"));

        // Start local term-proxy on ctrl_node.
        let proxy_reply = ctrl_node.request("term-proxy");
        let rest = proxy_reply.strip_prefix("ok\t").expect("term-proxy ok").trim().to_string();
        let (proxy_addr, tok_hex) = rest.split_once('\t').unwrap();
        let token = term::decode_hex_32(tok_hex).unwrap();

        let run_via_proxy = |open: term::Open, script: Option<Vec<u8>>| {
            let proxy_addr = proxy_addr.to_string();
            rt.block_on(async move {
                let stream = tokio::net::TcpStream::connect(&proxy_addr).await.unwrap();
                let (mut r, mut w) = stream.into_split();
                w.write_all(&token).await.unwrap();
                w.write_all(host_id.as_bytes()).await.unwrap();
                term::write_frame_io(&mut w, term::OPEN, &open.encode()).await.unwrap();
                let (k, ready_payload) = term::read_frame_io(&mut r).await.unwrap().unwrap();
                assert_eq!(k, term::READY);
                assert_eq!(ready_payload, term::READY_V2);
                if let Some(bytes) = script {
                    for chunk in bytes.chunks(64 * 1024) {
                        term::write_frame_io(&mut w, term::SCRIPT, chunk).await.unwrap();
                    }
                    term::write_frame_io(&mut w, term::SCRIPT_END, &[]).await.unwrap();
                }
                term::write_frame_io(&mut w, term::INPUT_END, &[]).await.unwrap();
                let mut out = Vec::new();
                let mut err = Vec::new();
                let mut timed_out = false;
                let exit_code = loop {
                    let (k, p) = term::read_frame_io(&mut r).await.expect("read CLI response frame").unwrap_or_else(|| {
                        panic!("CLI stream closed before EXIT: stdout={:?}, stderr={:?}", String::from_utf8_lossy(&out), String::from_utf8_lossy(&err))
                    });
                    match k {
                        term::OUTPUT => out.extend_from_slice(&p),
                        term::STDERR => err.extend_from_slice(&p),
                        term::TIMEOUT => timed_out = true,
                        term::EXIT => break term::Fields::new(&p).u32().unwrap() as i32,
                        term::ERROR => panic!("CLI protocol ERROR: {}", String::from_utf8_lossy(&p)),
                        _ => {}
                    }
                };
                (exit_code, timed_out, String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned())
            })
        };

        // 1. Fast cmd shell + establishes pooled QUIC connection.
        let mut o1 = term::Open::basic(term::What::Exec, "echo pooled-1-你好".into(), String::new());
        o1.shell = crate::term_proc::ShellKind::Cmd;
        let (ec1, to1, out1, _) = run_via_proxy(o1, None);
        assert_eq!(ec1, 0);
        assert!(!to1);
        assert!(out1.contains("pooled-1-你好"), "out1={out1:?}");

        let pooled_id_1 = rt.block_on(async {
            ctrl_node.sh.term_pool.lock().await.get(&host_id).map(|(c, _)| {
                assert!(c.paths().iter().any(|p| p.is_selected() && matches!(p.remote_addr(), iroh::TransportAddr::Ip(a) if a.ip().is_loopback())),
                    "expected loopback CLI path: {}", net::describe_paths(c));
                c.stable_id()
            })
        }).expect("connection must be pooled");

        // 2. --stdin >15KB PowerShell script with quotes, $vars, Chinese, and stderr.
        let mut o2 = term::Open::basic(term::What::Exec, String::new(), String::new());
        o2.flags = term::FLAG_SCRIPT_STDIN;
        let big_script = format!(
            "# {}\n$s = '单引号\"双引号\"$不展开-中文ok'\nWrite-Output $s\nWrite-Error 'err-ch'\nexit 0\n",
            "a".repeat(15_000)
        );
        let (ec2, to2, out2, err2) = run_via_proxy(o2, Some(big_script.into_bytes()));
        assert_eq!(ec2, 0);
        assert!(!to2);
        assert!(out2.contains("单引号\"双引号\"$不展开-中文ok"), "out2={out2:?}");
        assert!(err2.contains("err-ch"), "err2={err2:?}");

        // 3. Server-side timeout kills remote process tree and preserves partial stdout.
        let mut o3 = term::Open::basic(
            term::What::Exec,
            "Write-Output 'before-timeout'; [Console]::Out.Flush(); Start-Sleep -Seconds 15".into(),
            String::new(),
        );
        o3.timeout_ms = 1_500;
        let t3 = Instant::now();
        let (ec3, to3, out3, _) = run_via_proxy(o3, None);
        assert_eq!(ec3, term::EXIT_TIMEOUT);
        assert!(to3);
        assert!(out3.contains("before-timeout"), "out3={out3:?}");
        assert!(t3.elapsed() < Duration::from_secs(6));

        // 4. --detach returns pid + log immediately and survives stream close.
        let mut o4 = term::Open::basic(term::What::Exec, "echo bg-存活-ok".into(), String::new());
        o4.shell = crate::term_proc::ShellKind::Cmd;
        o4.flags = term::FLAG_DETACH;
        let (ec4, _, out4, _) = run_via_proxy(o4, None);
        assert_eq!(ec4, 0);
        let log_path = out4
            .lines()
            .find_map(|l| l.strip_prefix("log="))
            .expect("detached output has log=")
            .trim()
            .to_string();
        let mut bg_body = String::new();
        for _ in 0..30 {
            if let Ok(b) = std::fs::read(&log_path) {
                bg_body = String::from_utf8_lossy(&b).into_owned();
                if bg_body.contains("bg-存活-ok") {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = std::fs::remove_file(&log_path);
        assert!(bg_body.contains("bg-存活-ok"), "bg_body={bg_body:?}");

        // 5. GUI primitives over the EXACT SAME pooled QUIC connection (windows + shot PNG).
        let o5 = term::Open::basic(
            term::What::Gui,
            serde_json::to_string(&crate::agent_gui::GuiReq::Windows { filter: String::new(), wait_ms: 0 }).unwrap(),
            String::new(),
        );
        let (ec5, _, out5, _) = run_via_proxy(o5, None);
        assert_eq!(ec5, 0);
        let win_json: serde_json::Value = serde_json::from_str(&out5).expect("valid windows json");
        assert!(win_json.get("env").is_some());
        assert!(win_json.get("windows").is_some());

        // 6. Verify ALL 5 commands (Exec + Gui) reused the EXACT same pooled QUIC connection!
        let pooled_id_2 = rt.block_on(async {
            ctrl_node.sh.term_pool.lock().await.get(&host_id).map(|(c, _)| c.stable_id())
        }).expect("connection must still be pooled");
        assert_eq!(pooled_id_1, pooled_id_2, "all streams must reuse the same QUIC connection");

        // 7. Verify structured agent-audit.jsonl was written on host.
        let audit_path = host_dir.join("agent-audit.jsonl");
        let audit_text = std::fs::read_to_string(&audit_path).expect("agent-audit.jsonl exists");
        let audit_lines: Vec<&str> = audit_text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert!(audit_lines.len() >= 5, "expected >=5 audit lines, got {}", audit_lines.len());
        let last: serde_json::Value = serde_json::from_str(audit_lines.last().unwrap()).unwrap();
        assert_eq!(last["what"], "Gui");

        rt.block_on(ctrl_node.stop());
        rt.block_on(host_node.stop());
        let _ = std::fs::remove_dir_all(&root);
        println!("{COMPLETED}");
    }

    #[test]
    fn batch_enroll_one_way_cap_and_revoke_e2e() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let root = std::env::temp_dir().join(format!("rc-batch-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ctrl_dir = root.join("ctrl");
        let host1_dir = root.join("host1");
        let host2_dir = root.join("host2");
        std::fs::create_dir_all(&ctrl_dir).unwrap();
        std::fs::create_dir_all(&host1_dir).unwrap();
        std::fs::create_dir_all(&host2_dir).unwrap();
        for dir in [&ctrl_dir, &host1_dir, &host2_dir] {
            std::fs::write(dir.join("settings.txt"), "public_relays=0\nlan_visible=0\n").unwrap();
        }

        let make_opts = |dir: &Path| {
            let mut o = crate::host::HostArgs::defaults().node_options(false);
            o.key = dir.join("device.key");
            o.lan = false;
            o.manage_vdisplays = false;
            o
        };

        let ctrl_node = rt.block_on(Node::start(make_opts(&ctrl_dir))).unwrap();
        let host1_node = rt.block_on(Node::start(make_opts(&host1_dir))).unwrap();
        let host2_node = rt.block_on(Node::start(make_opts(&host2_dir))).unwrap();
        let ctrl_id = ctrl_node.sh.me;
        let host1_id = host1_node.sh.me;
        let host2_id = host2_node.sh.me;
        let bound = ctrl_node.sh.ep().bound_sockets().into_iter().find(|a| a.is_ipv4()).expect("IPv4 test socket");
        let ctrl_addr = std::net::SocketAddr::from(([127, 0, 0, 1], bound.port()));

        // Controller issues a max_devices=1 batch code while lobby_open == false.
        let reply = ctrl_node.request("batch-code\t24\t1");
        let bcode = reply.strip_prefix("ok\t").expect("batch-code ok").trim().to_string();
        let mut parsed = BatchCode::decode(&bcode).expect("valid rcb1 code");
        assert_eq!(parsed.controller, ctrl_id);

        // Pasting rcb1 into the regular paste box returns a guidance error without echoing rcb1.
        let paste_err = host1_node.request(&format!("paste\t{bcode}"));
        assert!(paste_err.starts_with("err\t"));
        assert!(!paste_err.contains("rcb1"));

        // Snapshot shows batch status without leaking the rcb1 code.
        let snap = ctrl_node.request("snapshot\t0");
        assert!(snap.contains("batch\t0\t1\t"), "snap={snap}");
        assert!(!snap.contains("rcb1"));

        // No path to the controller during deployment: never grant access as a side effect of queuing.
        parsed.addrs = vec![ctrl_addr];
        parsed.find = Find::Nowhere;
        let allow = format!("allow-batch\t{}", parsed.encode());
        live::NO_DIAL.lock().unwrap().insert(host1_id);
        assert!(host1_node.request("batch-capable").starts_with("ok"));
        let legacy_error = host1_node.request(&format!("allow-device\t{ctrl_id}\t\t{ctrl_addr}\tunused"));
        assert!(legacy_error.starts_with("err"));
        assert!(host1_node.request(&allow).starts_with("ok"));
        {
            let st = host1_node.sh.st.lock().unwrap();
            assert!(st.store.get(&ctrl_id).is_none());
            assert_eq!(st.pending_enrolls.code(&ctrl_id).unwrap().addrs, vec![ctrl_addr]);
        }
        rt.block_on(host1_node.stop());
        drop(host1_node);
        assert!(crate::batch::pending_path(&host1_dir.join("device.key")).exists());
        live::NO_DIAL.lock().unwrap().remove(&host1_id);
        let host1_node = rt.block_on(Node::start(make_opts(&host1_dir))).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let enrolled = {
                let st = ctrl_node.sh.st.lock().unwrap();
                st.store.get(&host1_id).cloned()
            };
            let pending_cleared = {
                let st = host1_node.sh.st.lock().unwrap();
                st.pending_enrolls.entries.is_empty()
            };
            if let Some(d) = enrolled
                && pending_cleared
            {
                assert!(!d.auto_accept, "batch enrollment must be strictly one-way (auto_accept=false)");
                break;
            }
            assert!(Instant::now() < deadline, "host1 did not complete batch enrollment in time");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!crate::batch::pending_path(&host1_dir.join("device.key")).exists());
        assert!(host1_node.sh.st.lock().unwrap().store.get(&ctrl_id).is_some_and(|d| d.auto_accept));
        assert!(ctrl_node.sh.st.lock().unwrap().batch.as_ref().is_some_and(|b| b.enrolled == vec![host1_id]));
        let online = |n: &Node, id| n.sh.st.lock().unwrap().peers.get(&id)
            .and_then(|p| p.conn.as_ref()).is_some_and(|c| c.close_reason().is_none());
        let deadline = Instant::now() + Duration::from_secs(8);
        while !online(&ctrl_node, host1_id) || !online(&host1_node, ctrl_id) {
            assert!(Instant::now() < deadline, "enrolled peers did not come online");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(ctrl_node.request(&format!("admin-get-config\t{host1_id}")).starts_with("ok\nversion="));
        let reverse = host1_node.request(&format!("admin-get-config\t{ctrl_id}"));
        assert!(reverse.starts_with("err\t") && (reverse.contains("无权限") || reverse.contains("Unauthorized")));

        // Host 2 tries the same batch code after cap (1) is full -> REFUSE_BATCH_FULL & pending cleared.
        assert!(host2_node.request(&allow).starts_with("ok"));
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let refused_full = {
                let st = host2_node.sh.st.lock().unwrap();
                st.notice.as_ref().is_some_and(|(_, s)| s.contains(meet::refusal_text(meet::REFUSE_BATCH_FULL)))
                    && st.pending_enrolls.entries.is_empty() && st.store.get(&ctrl_id).is_none()
            };
            if refused_full {
                break;
            }
            assert!(Instant::now() < deadline, "host2 was not refused with REFUSE_BATCH_FULL in time");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(ctrl_node.sh.st.lock().unwrap().store.get(&host2_id).is_none());

        // A later explicit downgrade cancels a queued re-enrollment of an existing controller.
        live::NO_DIAL.lock().unwrap().insert(host1_id);
        assert!(host1_node.request(&allow).starts_with("ok"));
        assert!(host1_node.sh.st.lock().unwrap().pending_enrolls.code(&ctrl_id).is_some());
        assert!(host1_node.request(&format!("auto\t{ctrl_id}\t0")).starts_with("ok"));
        assert!(host1_node.sh.st.lock().unwrap().pending_enrolls.code(&ctrl_id).is_none());
        assert!(Store::load(&store::devices_path(&host1_dir.join("device.key"))).unwrap()
            .get(&ctrl_id).is_some_and(|d| !d.auto_accept));
        live::NO_DIAL.lock().unwrap().remove(&host1_id);

        // Revoking the active batch code keeps Host 1 in the controller's device list.
        assert!(ctrl_node.request("batch-revoke").starts_with("ok"));
        assert!(ctrl_node.sh.st.lock().unwrap().batch.is_none());
        assert!(!crate::batch::batch_path(&ctrl_dir.join("device.key")).exists());
        assert!(ctrl_node.sh.st.lock().unwrap().store.get(&host1_id).is_some_and(|d| !d.auto_accept));

        rt.block_on(host2_node.stop());
        rt.block_on(host1_node.stop());
        rt.block_on(ctrl_node.stop());
        let _ = std::fs::remove_dir_all(&root);
    }
}
