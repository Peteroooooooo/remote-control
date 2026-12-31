//! Network helpers shared by the Windows app and Android: the public relays,
//! the QUIC transport settings, and what a connection's paths are.

use std::{
    net::{IpAddr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};

use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayConfig, RelayMap, RelayUrl, TransportAddr,
    endpoint::{ConnectError, ConnectOptions, ConnectingError, Connection, ConnectionError, IdleTimeout, QuicTransportConfig},
};

pub use iroh::endpoint::PathId;
use noq_proto::congestion::Bbr3Config;
use rc_proto::proto::ALPN;
use crate::select::{EasyTierTransport, EgressClassifier, EgressKind, same_relay, unknown_egress};

/// A file connection sends its device proof before any operation. A direct
/// connection with the device's own key sends an empty proof.
pub async fn send_file_identity(conn: &Connection, proof: &str) -> anyhow::Result<()> {
    anyhow::ensure!(proof.len() <= 1024, "file identity proof too long");
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut stream = conn.open_uni().await?;
        stream.write_all(proof.as_bytes()).await?;
        stream.finish()?;
        Ok::<_, anyhow::Error>(())
    }).await?
}

pub async fn read_file_identity(conn: &Connection) -> anyhow::Result<String> {
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut stream = conn.accept_uni().await?;
        Ok::<_, anyhow::Error>(String::from_utf8(stream.read_to_end(1024).await?)?)
    }).await?
}

/// The free public relays run by n0 (iroh's defaults), by the number a
/// connection code carries. They only help two devices meet and find a
/// direct way; video and input never go through them (see the Windows `host`).
pub const PUBLIC_RELAYS: [&str; 4] = [
    "https://use1-1.relay.n0.iroh.link./",
    "https://usw1-1.relay.n0.iroh.link./",
    "https://euc1-1.relay.n0.iroh.link./",
    "https://aps1-1.relay.n0.iroh.link./",
];

pub fn public_relays() -> Vec<RelayUrl> {
    PUBLIC_RELAYS.iter().map(|u| u.parse().expect("valid relay URL")).collect()
}

/// DNS names checked by the network doctors. Literal IPs and localhost need no lookup;
/// probe each other name once, on its first configured port, up to the six-name budget.
pub fn doctor_dns_targets(urls: &[RelayUrl]) -> impl Iterator<Item = (&str, u16)> {
    let mut seen = std::collections::HashSet::new();
    urls.iter().filter_map(move |url| {
        let host = url.domain()?.trim_end_matches('.');
        if host.eq_ignore_ascii_case("localhost")
            // Non-special URL schemes can report an IPv4 literal as a domain.
            || host.parse::<IpAddr>().is_ok()
            || !seen.insert(host.to_ascii_lowercase())
        {
            return None;
        }
        Some((host, url.port().unwrap_or(443)))
    }).take(6)
}

/// The number of a public relay, if `url` is one.
pub fn public_index(url: &RelayUrl) -> Option<u8> {
    let host = url.host_str()?.trim_end_matches('.');
    PUBLIC_RELAYS
        .iter()
        .position(|p| {
            p.strip_prefix("https://")
                .and_then(|s| s.strip_suffix('/'))
                .map(|h| h.trim_end_matches('.'))
                .is_some_and(|h| h.eq_ignore_ascii_case(host))
        })
        .map(|i| i as u8)
}

pub fn public_relay(n: u8) -> Option<RelayUrl> {
    PUBLIC_RELAYS.get(n as usize).map(|u| u.parse().expect("valid relay URL"))
}

pub fn has_self_hosted_relay(own: &[RelayUrl], extra: &[RelayUrl]) -> bool {
    !own.is_empty() || extra.iter().any(|u| public_index(u).is_none())
}

/// For relay-only connections, prefer the configured primary when it is listed.
pub fn self_hosted_relays(own: &[RelayUrl], extra: &[RelayUrl]) -> Vec<RelayUrl> {
    let mut out = Vec::new();
    for u in own.iter().chain(extra) {
        if public_index(u).is_none() && !out.contains(u) {
            out.push(u.clone());
        }
    }
    let primary = crate::select::primary();
    let only: Vec<_> = out.iter().filter(|u| primary.iter().any(|p| same_relay(p, u))).cloned().collect();
    if only.is_empty() { out } else { only }
}

/// Builds a [`RelayConfig`] with optional persistent connection and auth token.
pub fn relay_config(url: RelayUrl, keep: bool, token: Option<&str>) -> RelayConfig {
    relay_config_with_tcp(url, keep, token, false)
}

/// Builds a relay config and optionally forces its WebSocket TCP path.
pub fn relay_config_with_tcp(
    url: RelayUrl,
    keep: bool,
    token: Option<&str>,
    prefer_tcp: bool,
) -> RelayConfig {
    let c = RelayConfig::from(url);
    let c = if keep { c.keep_connected() } else { c };
    let c = if prefer_tcp { c.prefer_tcp() } else { c };
    match token {
        Some(t) => c.with_auth_token(t.to_string()),
        None => c,
    }
}

/// Exclude every spelling of a locally disabled relay, including peer-advertised URLs.
pub fn filter_disabled_relays(urls: &[RelayUrl], disabled: &[RelayUrl]) -> Vec<RelayUrl> {
    urls.iter().filter(|u| !disabled.iter().any(|d| same_relay(u, d))).cloned().collect()
}

/// Builds a lobby/general [`RelayMap`] from own relays, optional extra peer relays, and `keep_own`.
/// Callers with TLS certificate pinning should call `rc_relay::tls::learn_all` beforehand.
pub fn build_relay_map_no_learn(
    own: &[RelayUrl], extra: &[RelayUrl], keep_own: bool, public_relays_enabled: bool,
) -> RelayMap {
    let mut configs: Vec<RelayConfig> = Vec::new();
    if !own.is_empty() {
        configs.extend(own.iter().cloned().map(|u| relay_config(u, keep_own, None)));
    } else if public_relays_enabled {
        configs.extend(public_relays().into_iter().map(RelayConfig::from));
    }
    for u in extra {
        if public_index(u).is_none() && !own.iter().any(|o| same_relay(o, u)) {
            configs.push(RelayConfig::from(u.clone()));
        }
    }
    RelayMap::from_iter(configs)
}

/// Builds a session [`RelayMap`] attaching `token` to self-hosted relays, deduplicating by host+port.
/// Callers with TLS certificate pinning should call `rc_relay::tls::learn_all` beforehand.
pub fn build_session_relay_map_no_learn(
    own: &[RelayUrl],
    extra: &[RelayUrl],
    relay_only: bool,
    public_relays_enabled: bool,
    token: &str,
) -> RelayMap {
    build_session_relay_map_with_tcp(
        own,
        extra,
        relay_only,
        false,
        public_relays_enabled,
        token,
    )
}

/// Builds a session relay map with optional TCP-only relay transport.
pub fn build_session_relay_map_with_tcp(
    own: &[RelayUrl],
    extra: &[RelayUrl],
    relay_only: bool,
    relay_tcp: bool,
    public_relays_enabled: bool,
    token: &str,
) -> RelayMap {
    let add = |configs: &mut Vec<RelayConfig>, u: &RelayUrl| {
        if !configs.iter().any(|c| same_relay(&c.url, u)) {
            configs.push(relay_config_with_tcp(
                u.clone(),
                false,
                Some(token),
                relay_tcp,
            ));
        }
    };
    let mut configs = Vec::new();
    if relay_only {
        for u in self_hosted_relays(own, extra) {
            add(&mut configs, &u);
        }
    } else {
        if own.is_empty() && public_relays_enabled {
            configs.extend(public_relays().into_iter().map(|u| {
                relay_config_with_tcp(u, false, None, relay_tcp)
            }));
        }
        for u in own.iter().chain(extra.iter().filter(|u| public_index(u).is_none())) {
            add(&mut configs, u);
        }
    }
    RelayMap::from_iter(configs)
}

/// Constructs an [`EndpointAddr`] from direct socket addresses and relay URLs.
pub fn endpoint_addr_parts(id: EndpointId, addrs: &[SocketAddr], relays: &[RelayUrl]) -> EndpointAddr {
    let transport = addrs
        .iter()
        .copied()
        .map(TransportAddr::Ip)
        .chain(relays.iter().cloned().map(TransportAddr::Relay));
    EndpointAddr::from_parts(id, transport)
}

pub fn url_list(urls: &[RelayUrl]) -> String {
    urls.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}

pub fn parse_relay_urls(s: &str) -> Vec<RelayUrl> {
    s.split([',', ' '])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .filter_map(|x| x.parse::<RelayUrl>().ok())
        .collect()
}

/// A peer whose home is a self-hosted relay is looked for at the public
/// relays too only every this many failed tries.
pub const PUBLIC_EVERY_SELF_HOSTED: u32 = 4;

/// Whether try number `round` (0: the first) of a peer at `home` goes to
/// the public relays too: always when its home is unknown, every other try
/// when its home is a public relay, every `PUBLIC_EVERY_SELF_HOSTED` when it
/// is at a self-hosted relay (it falls back to the public ones only when
/// that relay is gone).
pub fn public_round(home: &[RelayUrl], round: u32) -> bool {
    if home.is_empty() {
        true
    } else if home.iter().any(|h| public_index(h).is_none()) {
        round % PUBLIC_EVERY_SELF_HOSTED == PUBLIC_EVERY_SELF_HOSTED - 1
    } else {
        round % 2 == 1
    }
}

/// Outgoing datagram queue. Large enough for a key frame many times the size
/// of a normal frame; the frame budget keeps it short the rest of the time.
pub const SEND_BUFFER: usize = 512 * 1024;

/// A peer that sends nothing for this long is gone: a host killed or cut
/// off sends no close, and quinn's default of 30 s left the viewer showing a
/// frozen picture that long. It also bounds the handshake, and a relay can
/// stall for 2 s or more, so 10 s; the viewer notices a silent host sooner
/// (`view::HOST_SILENT`). Both ends use the shorter of their two values.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
const KEEP_ALIVE: Duration = Duration::from_secs(1);

/// The lobby endpoint (lobby links, keepers, and on Windows the host side of
/// sessions) pings far less: a lobby link pinging every second kept phones
/// awake all day. iroh still pings every path each 5 s on its own
/// (`HEARTBEAT_INTERVAL`), which keeps NAT bindings and relay paths alive, so
/// this mostly stops the extra connection-level pings. A device that vanishes
/// drops off the list after `MEET_IDLE_TIMEOUT`. Sessions and terminals are
/// dialed from their own endpoints with `transport_config()`, and QUIC uses the
/// shorter idle timeout of the two ends, so they keep 10 s and the dialer's 1 s pings.
pub const MEET_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const MEET_KEEP_ALIVE: Duration = Duration::from_secs(12);

/// Session transport with native BBRv3 and the desktop ALPN's fast direct-path failover.
pub fn transport_config() -> QuicTransportConfig {
    transport(IDLE_TIMEOUT, KEEP_ALIVE)
}

/// For the lobby endpoint, see [`MEET_IDLE_TIMEOUT`].
pub fn meet_transport_config() -> QuicTransportConfig {
    transport(MEET_IDLE_TIMEOUT, MEET_KEEP_ALIVE)
}

fn transport(idle: Duration, keep_alive: Duration) -> QuicTransportConfig {
    iroh::endpoint::set_fast_failover_alpns([ALPN.to_vec(), rc_proto::proto::REVERSE_DESKTOP_ALPN.to_vec()]);
    iroh::endpoint::set_udp_relay_alpns([rc_proto::files::FILES_ALPN.to_vec()]);
    let mut bbr = Bbr3Config::default();
    bbr.loss_thresh(0.15)
        .probe_wait(Duration::from_millis(1500), Duration::from_millis(500));
    QuicTransportConfig::builder()
        .initial_rtt(Duration::from_millis(150))
        .packet_threshold(8)
        .congestion_controller_factory(Arc::new(bbr))
        .mtu_discovery_config(None)
        // Keep per-stream rwnd <= 1.5 MiB so Wi-Fi packet loss stays below
        // noq-proto's Assembler MAX_CHUNKS (1024) gap limit.
        .stream_receive_window((1536u32 * 1024).into())
        .receive_window((4u32 * 1024 * 1024).into())
        .datagram_send_buffer_size(SEND_BUFFER)
        .max_idle_timeout(Some(IdleTimeout::try_from(idle).expect("a few seconds fit")))
        .keep_alive_interval(keep_alive)
        .build()
}

/// Whether a QUIC connection error came from an active peer/transport rejection
/// during handshake (e.g. a third-party Hysteria2 / HTTP/3 server at a stale IP
/// replying `CRYPTO_ERROR(120)` / `no_application_protocol`, wrong certificate,
/// version mismatch, or stateless reset) rather than a timeout or local close.
pub fn is_connection_handshake_abort(err: &ConnectionError) -> bool {
    matches!(
        err,
        ConnectionError::ConnectionClosed(_)
            | ConnectionError::TransportError(_)
            | ConnectionError::VersionMismatch
            | ConnectionError::Reset
    )
}

/// Whether an iroh [`ConnectingError`] indicates an active handshake abort.
pub fn is_connecting_handshake_abort(err: &ConnectingError) -> bool {
    match err {
        ConnectingError::ConnectionError { source, .. } => is_connection_handshake_abort(source),
        ConnectingError::HandshakeFailure { .. } => true,
        _ => false,
    }
}

/// Whether an iroh [`ConnectError`] indicates an active handshake abort that
/// could have been caused by a stale direct IP hitting another QUIC server.
pub fn is_handshake_abort(err: &ConnectError) -> bool {
    match err {
        ConnectError::Connecting { source, .. } => is_connecting_handshake_abort(source),
        ConnectError::Connection { source, .. } => is_connection_handshake_abort(source),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AddrBucket {
    LanV4,
    OverlayV4,
    WanV4,
    V6,
    OverlayV6,
}

fn addr_bucket(addr: SocketAddr, classify: EgressClassifier) -> AddrBucket {
    match addr.ip() {
        IpAddr::V4(v4) => {
            if v4.is_loopback() || matches!(v4.octets(), [100, 64..=127, _, _]) {
                AddrBucket::OverlayV4
            } else if v4.is_private() || v4.is_link_local() {
                if classify(addr) == EgressKind::VirtualOverlay {
                    AddrBucket::OverlayV4
                } else {
                    AddrBucket::LanV4
                }
            } else {
                AddrBucket::WanV4
            }
        }
        IpAddr::V6(_) => {
            if classify(addr) == EgressKind::VirtualOverlay {
                AddrBucket::OverlayV6
            } else {
                AddrBucket::V6
            }
        }
    }
}

pub fn remember_direct_addr_with(
    addrs: &mut Vec<SocketAddr>,
    addr: SocketAddr,
    classify: EgressClassifier,
) -> bool {
    if addr.ip().to_canonical().is_loopback() { return false; }
    let merged = merge_live_addrs_with(Some(addr), None, addrs, classify);
    if *addrs == merged { return false; }
    *addrs = merged;
    true
}

/// Records `addr` as the latest direct address for a peer, keeping two distinct
/// LAN IPv4s and one address each for overlay IPv4, WAN IPv4, IPv6 and overlay
/// IPv6 (six total, newest first). A new port replaces the old one for a LAN IP.
/// Returns `true` if `addrs` changed.
pub fn remember_direct_addr(addrs: &mut Vec<SocketAddr>, addr: SocketAddr) -> bool {
    remember_direct_addr_with(addrs, addr, unknown_egress)
}

// Target routes can be dialed while the local relay connection comes up.
fn needs_relay_warmup(addrs: &[SocketAddr], relays: &[RelayUrl]) -> bool {
    relays.is_empty() && !addrs.iter().any(|a| {
        a.port() != 0 && !a.ip().is_unspecified() && !a.ip().is_multicast()
            && !matches!(a.ip(), IpAddr::V4(v4) if v4.is_broadcast())
    })
}

/// Whether `err` represents a QUIC handshake timeout rather than an active peer refusal.
pub fn is_connect_timeout(err: &ConnectError) -> bool {
    matches!(
        err,
        ConnectError::Connection {
            source: ConnectionError::TimedOut,
            ..
        } | ConnectError::Connecting {
            source: ConnectingError::ConnectionError {
                source: ConnectionError::TimedOut,
                ..
            },
            ..
        }
    )
}

/// Merges a verified live direct address and/or fresh LAN discovery address ahead
/// of `existing` candidates, with the same per-bucket limits as [`remember_direct_addr`].
/// Earlier candidates win when addresses compete for the same slot.
pub fn merge_live_addrs(
    live: Option<SocketAddr>,
    lan: Option<SocketAddr>,
    existing: &[SocketAddr],
) -> Vec<SocketAddr> {
    merge_live_addrs_with(live, lan, existing, unknown_egress)
}

pub fn merge_live_addrs_with(
    live: Option<SocketAddr>, lan: Option<SocketAddr>, existing: &[SocketAddr], classify: EgressClassifier,
) -> Vec<SocketAddr> {
    let mut out: Vec<SocketAddr> = Vec::with_capacity(6);
    let mut counts = [0; 5];
    for mut addr in live.into_iter().chain(lan).chain(existing.iter().copied()) {
        addr.set_ip(addr.ip().to_canonical());
        let bucket = addr_bucket(addr, classify);
        let count = &mut counts[bucket as usize];
        let limit = if bucket == AddrBucket::LanV4 { 2 } else { 1 };
        if *count >= limit || (bucket == AddrBucket::LanV4 && out.iter().any(|a| a.ip() == addr.ip())) {
            continue;
        }
        *count += 1;
        out.push(addr);
    }
    out
}

/// Result of [`connect_with_fallback`].
pub enum DialResult {
    Connected(Connection),
    Failed(ConnectError),
    TimedOut,
}

/// Why a fallback was actually started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialFallbackReason {
    Timeout,
    HandshakeAbort,
}

/// Candidate counts and timings, without peer identifiers or addresses.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct DialFunnel {
    pub lan_v4: usize,
    pub overlay_v4: usize,
    pub wan_v4: usize,
    pub ipv6: usize,
    pub relay_count: usize,
    /// Combined warmup time across both attempts.
    pub warmup_wait_ms: u128,
    /// Includes the first attempt's relay warmup.
    pub primary_elapsed_ms: u128,
    pub fallback_reason: Option<DialFallbackReason>,
    pub clear_ip_addrs_timed_out: bool,
    pub total_elapsed_ms: u128,
}

/// Outcome of [`connect_with_fallback`].
pub struct DialOutcome {
    pub result: DialResult,
    /// Active handshake abort, then success on a distinct, confirmed alternate path.
    pub poisoned_addrs: bool,
    pub funnel: DialFunnel,
}

const RELAY_WARMUP_MAX: Duration = Duration::from_millis(200);
const CLEAR_IP_MAX: Duration = Duration::from_millis(100);

fn primary_dial_budget(limit: Duration, has_addrs: bool, alternate: bool) -> Duration {
    if alternate {
        (limit / 2).min(Duration::from_secs(4))
    } else if has_addrs && limit > Duration::from_millis(500) {
        limit - CLEAR_IP_MAX
    } else {
        limit
    }
}

impl DialFallbackReason {
    fn for_cleanup(result: &DialResult) -> Option<Self> {
        match result {
            DialResult::TimedOut => Some(Self::Timeout),
            DialResult::Failed(err) if is_connect_timeout(err) => Some(Self::Timeout),
            DialResult::Failed(err) if is_handshake_abort(err) => Some(Self::HandshakeAbort),
            _ => None,
        }
    }

    fn confirms_stale_addrs(self, outcome: &DialResult, addrs: &[SocketAddr], fallback: &[SocketAddr]) -> bool {
        let (Self::HandshakeAbort, DialResult::Connected(conn)) = (self, outcome) else { return false };
        // clear_ip_addrs preserves live paths on shared endpoints. A successful
        // second dial can still be using the very addresses we'd purge.
        let paths = conn.paths();
        if paths.iter().any(|p| matches!(p.remote_addr(), TransportAddr::Ip(ip) if addrs.contains(ip))) {
            return false;
        }
        paths.iter().any(|p| p.is_selected() && match p.remote_addr() {
            TransportAddr::Relay(_) => true,
            TransportAddr::Ip(ip) => fallback.contains(ip),
            _ => false,
        })
    }
}

#[allow(clippy::too_many_arguments)]
async fn dial_once(
    ep: &Endpoint,
    id: EndpointId,
    addrs: &[SocketAddr],
    relays: &[RelayUrl],
    alpn: &[u8],
    opts: Option<ConnectOptions>,
    deadline: tokio::time::Instant,
    funnel: &mut DialFunnel,
) -> DialResult {
    // Endpoint::online checks the current relay state before waiting for updates.
    if needs_relay_warmup(addrs, relays) {
        let now = tokio::time::Instant::now();
        let warmup = (deadline.saturating_duration_since(now) / 4).min(RELAY_WARMUP_MAX);
        if !warmup.is_zero() {
            let _ = tokio::time::timeout_at(now + warmup, ep.online()).await;
        }
        funnel.warmup_wait_ms += now.elapsed().as_millis();
    }
    if tokio::time::Instant::now() >= deadline {
        return DialResult::TimedOut;
    }
    let transport = addrs.iter().copied().map(TransportAddr::Ip)
        .chain(relays.iter().cloned().map(TransportAddr::Relay));
    let target = EndpointAddr::from_parts(id, transport);
    match tokio::time::timeout_at(deadline, async {
        match opts {
            None => ep.connect(target, alpn).await,
            Some(opts) => Ok(ep.connect_with_opts(target, alpn, opts).await?.await?),
        }
    }).await {
        Ok(Ok(conn)) => DialResult::Connected(conn),
        Ok(Err(err)) => DialResult::Failed(err),
        Err(_) => DialResult::TimedOut,
    }
}

/// Dials once with cached candidates, then at most once on the alternate
/// route after a timeout or active handshake abort, under one shared deadline.
#[allow(clippy::too_many_arguments)]
pub async fn connect_with_fallback(
    ep: &Endpoint,
    id: EndpointId,
    addrs: &[SocketAddr],
    relays: &[RelayUrl],
    fallback_addrs: &[SocketAddr],
    alpn: &[u8],
    limit: Duration,
    make_opts: impl FnMut() -> Option<ConnectOptions>,
) -> DialOutcome {
    connect_with_fallback_classified(ep, id, addrs, relays, fallback_addrs, alpn, limit, make_opts, unknown_egress).await
}

#[allow(clippy::too_many_arguments)]
pub async fn connect_with_fallback_classified(
    ep: &Endpoint, id: EndpointId, addrs: &[SocketAddr], relays: &[RelayUrl], fallback_addrs: &[SocketAddr],
    alpn: &[u8], limit: Duration, mut make_opts: impl FnMut() -> Option<ConnectOptions>, classify: EgressClassifier,
) -> DialOutcome {
    let start = tokio::time::Instant::now();
    let deadline = start + limit;
    let alternate = !addrs.is_empty() && (!relays.is_empty()
        || (!fallback_addrs.is_empty() && fallback_addrs != addrs));
    let primary_deadline = start + primary_dial_budget(limit, !addrs.is_empty(), alternate);
    let mut funnel = DialFunnel { relay_count: relays.len(), ..Default::default() };
    for &addr in addrs {
        match addr_bucket(addr, classify) {
            AddrBucket::LanV4 => funnel.lan_v4 += 1,
            AddrBucket::OverlayV4 => funnel.overlay_v4 += 1,
            AddrBucket::WanV4 => funnel.wan_v4 += 1,
            AddrBucket::V6 | AddrBucket::OverlayV6 => funnel.ipv6 += 1,
        }
    }
    let mut result = dial_once(ep, id, addrs, relays, alpn, make_opts(), primary_deadline, &mut funnel).await;
    funnel.primary_elapsed_ms = start.elapsed().as_millis();
    let reason = DialFallbackReason::for_cleanup(&result);
    let mut poisoned_addrs = false;
    if let Some(reason) = reason && !addrs.is_empty() {
        let now = tokio::time::Instant::now();
        let remaining = deadline.saturating_duration_since(now);
        // With a second dial, protect its budget; otherwise the rest is ours
        // to use for the cleanup without delaying the overall result.
        let clear = if alternate { remaining / 4 } else { remaining }.min(CLEAR_IP_MAX);
        if !clear.is_zero() {
            funnel.clear_ip_addrs_timed_out =
                tokio::time::timeout_at(now + clear, ep.clear_ip_addrs(id)).await.is_err();
        }
        if alternate && tokio::time::Instant::now() < deadline {
            funnel.fallback_reason = Some(reason);
            result = dial_once(ep, id, fallback_addrs, relays, alpn, make_opts(), deadline, &mut funnel).await;
            poisoned_addrs = reason.confirms_stale_addrs(&result, addrs, fallback_addrs);
        }
    }
    funnel.total_elapsed_ms = start.elapsed().as_millis();
    let outcome = match &result {
        DialResult::Connected(_) => "connected",
        DialResult::TimedOut => "timed_out",
        DialResult::Failed(_) => "failed",
    };
    if funnel.fallback_reason.is_some() || !matches!(result, DialResult::Connected(_)) {
        tracing::info!(
            outcome,
            lan_v4 = funnel.lan_v4,
            overlay_v4 = funnel.overlay_v4,
            wan_v4 = funnel.wan_v4,
            ipv6 = funnel.ipv6,
            relays = funnel.relay_count,
            warmup_ms = funnel.warmup_wait_ms,
            primary_ms = funnel.primary_elapsed_ms,
            total_ms = funnel.total_elapsed_ms,
            fallback = ?funnel.fallback_reason,
            clear_timeout = funnel.clear_ip_addrs_timed_out,
            poisoned_addrs,
            "dial funnel"
        );
    } else {
        tracing::debug!(
            outcome,
            lan_v4 = funnel.lan_v4,
            overlay_v4 = funnel.overlay_v4,
            wan_v4 = funnel.wan_v4,
            ipv6 = funnel.ipv6,
            relays = funnel.relay_count,
            warmup_ms = funnel.warmup_wait_ms,
            primary_ms = funnel.primary_elapsed_ms,
            total_ms = funnel.total_elapsed_ms,
            "dial funnel"
        );
    }
    DialOutcome { result, poisoned_addrs, funnel }
}

/// Fast-drop, single-spike-resistant RTT filter (ms) for the lobby and session stats.
#[derive(Clone, Debug, Default)]
pub struct FastRtt {
    value: Option<f64>,
    prev_high: Option<f64>,
}

impl FastRtt {
    pub fn push(&mut self, sample_ms: f64) -> f64 {
        if !sample_ms.is_finite() || sample_ms <= 0.0 {
            return self.value.unwrap_or(0.0);
        }
        let next = match self.value {
            None => {
                self.prev_high = None;
                sample_ms
            }
            Some(cur) if sample_ms <= cur => {
                self.prev_high = None;
                // Snap/drop quickly toward lower real latency: 2 samples cover >90% of a spike.
                let w = if sample_ms < cur * 0.5 { 0.8 } else { 0.65 };
                w * sample_ms + (1.0 - w) * cur
            }
            // Ignore isolated single-packet spikes; only climb if elevated across consecutive samples.
            Some(cur) => match self.prev_high {
                None => {
                    self.prev_high = Some(sample_ms);
                    cur
                }
                Some(prev) => {
                    let sustained = sample_ms.min(prev);
                    self.prev_high = Some(sample_ms);
                    0.25 * sustained + 0.75 * cur
                }
            },
        };
        self.value = Some(next);
        next
    }

    pub fn get_i32(&self) -> Option<i32> {
        self.value.map(|v| v.round() as i32)
    }

    pub fn reset(&mut self) {
        self.value = None;
        self.prev_high = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    None,
    Direct,
    /// Through a self-hosted relay.
    Relay,
    /// Through a public relay: signaling only.
    Public,
}

impl PathKind {
    pub fn code(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Direct => 1,
            Self::Relay => 2,
            Self::Public => 3,
        }
    }

    pub fn from_code(c: u8) -> Self {
        match c {
            1 => Self::Direct,
            2 => Self::Relay,
            3 => Self::Public,
            _ => Self::None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Direct => "direct",
            Self::Relay => "relay",
            Self::Public => "public",
        }
    }
}

pub fn path_kind(addr: &TransportAddr) -> PathKind {
    path_kind_with(addr, |_| None)
}

/// A plugin forward looks like an IP path to iroh. Only its observed underlay
/// can distinguish a self-hosted relay from a one-hop forward.
pub fn path_kind_with(
    addr: &TransportAddr,
    classify: impl FnOnce(SocketAddr) -> Option<EasyTierTransport>,
) -> PathKind {
    match addr {
        TransportAddr::Ip(sa) if classify(*sa) == Some(EasyTierTransport::SelfHostedRelay) => PathKind::Relay,
        TransportAddr::Relay(u) if public_index(u).is_some() => PathKind::Public,
        TransportAddr::Relay(_) => PathKind::Relay,
        _ => PathKind::Direct,
    }
}

/// Sends a short burst of 1-byte datagrams on a meet connection so the
/// smoothed RTT converges before the next path decision.
pub async fn settle_rtt(conn: Connection) {
    const PING: &[u8] = &[0];
    let (_, start_rtt) = selected_path(&conn);
    for step in 0..16u8 {
        if conn.close_reason().is_some() {
            break;
        }
        if conn.send_datagram(PING.into()).is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
        let _ = conn.send_datagram(PING.into());
        tokio::time::sleep(Duration::from_millis(120)).await;
        let (_, rtt) = selected_path(&conn);
        if step >= 4 && rtt > 0.0 && rtt <= 240.0 {
            break;
        }
        if step >= 8 && start_rtt > 0.0 && rtt >= start_rtt * 0.85 {
            break;
        }
    }
}

pub fn selected_path(conn: &Connection) -> (PathKind, f64) {
    selected_path_sample(conn).map_or((PathKind::None, 0.0), |(_, kind, rtt)| (kind, rtt))
}

/// ID, kind and RTT from the same selected path. IDs are scoped to the connection.
pub fn selected_path_sample(conn: &Connection) -> Option<(PathId, PathKind, f64)> {
    selected_path_sample_with(conn, |_, _| None)
}

/// Classify the selected socket using this endpoint's live EasyTier observations.
pub fn selected_path_sample_with(
    conn: &Connection,
    classify: impl FnOnce(EndpointId, SocketAddr) -> Option<EasyTierTransport>,
) -> Option<(PathId, PathKind, f64)> {
    conn.paths().iter().find(|p| p.is_selected()).map(|p| {
        let kind = path_kind_with(p.remote_addr(), |sa| classify(conn.remote_id(), sa));
        (p.id(), kind, p.rtt().as_secs_f64() * 1000.0)
    })
}

/// Whether the connection has a direct path open, selected or not.
pub fn has_direct_path(conn: &Connection) -> bool {
    conn.paths().iter().any(|p| matches!(p.remote_addr(), TransportAddr::Ip(_)))
}

pub const FILE_PATH_UPGRADE_GRACE: Duration = Duration::from_secs(7);
pub const FILE_PATH_ERR: &str = "仅支持直连或自建中转，公网中转不传输文件";

fn file_addr_allowed(addr: &TransportAddr) -> bool {
    match addr {
        TransportAddr::Ip(_) => true,
        TransportAddr::Relay(url) => public_index(url).is_none(),
        _ => false,
    }
}

/// Only the selected path can authorize file data; an open backup path cannot.
fn is_file_path_allowed(conn: &Connection) -> bool {
    conn.paths().iter().any(|p| p.is_selected() && file_addr_allowed(p.remote_addr()))
}

/// Wait for an allowed selected path without opening a stream or sending payload.
pub async fn wait_file_path_allowed(conn: &Connection, grace: Duration) -> anyhow::Result<()> {
    use futures_util::StreamExt;

    let mut paths = conn.paths_stream(); // The first poll includes the current paths.
    tokio::time::timeout(grace, async {
        loop {
            tokio::select! {
                biased;
                reason = conn.closed() => return Err(reason.into()),
                Some(_) = paths.next() => {
                    if is_file_path_allowed(conn) { return Ok(()); }
                }
            }
        }
    }).await.map_err(|_| anyhow::anyhow!(FILE_PATH_ERR))?
}

/// Whether the connection has a path open through one of `relay`'s addresses.
pub fn through_relay(conn: &Connection, relay: &[RelayUrl]) -> bool {
    conn.paths().iter().any(|p| matches!(p.remote_addr(), TransportAddr::Relay(u) if relay.iter().any(|r| same_relay(r, u))))
}

/// The direct address the peer is talking from, if it talks directly.
pub fn direct_addr(conn: &Connection) -> Option<SocketAddr> {
    conn.paths().iter().find_map(|p| match p.remote_addr() {
        TransportAddr::Ip(sa) if p.is_selected() => Some(*sa),
        _ => None,
    })
}

/// Whether `ip` is a local LAN address (RFC1918, IPv4 link-local, or IPv6 ULA / link-local).
pub fn is_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_unicast_link_local() || v6.is_unique_local(),
    }
}

/// Alias of [`is_lan_ip`] for desktop callers.
pub fn is_lan(ip: IpAddr) -> bool {
    is_lan_ip(ip)
}

/// A live direct LAN address on `conn` matching `is_lan_fn`, preferring the selected path
/// and falling back to any open direct path with `cwnd > 0`.
pub fn lan_addr_with(conn: &Connection, mut is_lan_fn: impl FnMut(IpAddr) -> bool) -> Option<SocketAddr> {
    let paths = conn.paths();
    let mut fallback = None;
    for p in paths.iter() {
        if let TransportAddr::Ip(sa) = p.remote_addr() && is_lan_fn(sa.ip()) {
            if p.is_selected() {
                return Some(*sa);
            }
            if fallback.is_none() && p.stats().cwnd > 0 {
                fallback = Some(*sa);
            }
        }
    }
    fallback
}

/// A live direct LAN address on `conn` (RFC1918, IPv4 link-local, or IPv6 ULA / link-local).
pub fn lan_addr(conn: &Connection) -> Option<SocketAddr> {
    lan_addr_with(conn, is_lan_ip)
}

/// Waits up to `limit` for `conn` to expose a LAN path matching `is_lan_fn`,
/// returning `None` immediately when `conn` closes.
pub async fn wait_lan_addr_with(
    conn: &Connection,
    limit: Duration,
    mut is_lan_fn: impl FnMut(IpAddr) -> bool,
) -> Option<SocketAddr> {
    if let Some(a) = lan_addr_with(conn, &mut is_lan_fn) {
        return Some(a);
    }
    if limit.is_zero() || conn.close_reason().is_some() {
        return None;
    }
    let deadline = tokio::time::Instant::now() + limit;
    let closed = std::pin::pin!(conn.closed());
    let mut closed = closed;
    let deadline_sleep = std::pin::pin!(tokio::time::sleep_until(deadline));
    let mut deadline_sleep = deadline_sleep;
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick.tick().await;
    loop {
        tokio::select! {
            biased;
            _ = &mut closed => return None,
            _ = &mut deadline_sleep => return lan_addr_with(conn, &mut is_lan_fn),
            _ = tick.tick() => {
                if let Some(a) = lan_addr_with(conn, &mut is_lan_fn) {
                    return Some(a);
                }
            }
        }
    }
}

/// Waits up to `limit` for `conn` to open a direct LAN path.
pub async fn wait_lan_addr(conn: &Connection, limit: Duration) -> Option<SocketAddr> {
    wait_lan_addr_with(conn, limit, is_lan_ip).await
}

/// Whether `ip` is a global unicast IPv6 address (2000::/3). ULA (`fc00::/7`),
/// link-local and the like are not.
pub fn is_public_v6(ip: &Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xe000) == 0x2000
}

const IPV6_DETOUR_TTL: Duration = Duration::from_secs(30);

struct DetourCache {
    sample: Mutex<Option<(Instant, Option<Ipv6Addr>)>>,
    // A network callback must not wait behind a route probe. Invalidation
    // during a probe remains set for the next reader.
    invalidated: AtomicBool,
}

impl DetourCache {
    const fn new() -> Self {
        Self { sample: Mutex::new(None), invalidated: AtomicBool::new(false) }
    }

    fn get_or_probe(&self, probe: impl FnOnce() -> Option<Ipv6Addr>) -> Option<Ipv6Addr> {
        let mut sample = self.sample.lock().unwrap();
        if !self.invalidated.swap(false, Ordering::AcqRel)
            && let Some((at, value)) = *sample
            && at.elapsed() < IPV6_DETOUR_TTL
        {
            return value;
        }
        let value = probe();
        *sample = Some((Instant::now(), value));
        value
    }

    fn invalidate(&self) {
        self.invalidated.store(true, Ordering::Release);
    }
}

static IPV6_DETOUR: DetourCache = DetourCache::new();

pub fn invalidate_ipv6_detour_cache() {
    IPV6_DETOUR.invalidate();
}

/// Never run a cold route lookup (or wait for one) on the async worker.
pub async fn ipv6_detour_async() -> Option<Ipv6Addr> {
    tokio::task::spawn_blocking(ipv6_detour).await.expect("IPv6 route probe task failed")
}

/// The address IPv6 traffic to the internet would leave from, when that is
/// not a public one: the default IPv6 route goes through a gateway that is
/// not the one handing out the public prefix (a side router, often a
/// transparent proxy, or a VPN/TUN app handing out ULA). Packets from outside
/// still arrive at the public address, but the answers take the detour and
/// never come back as such. A device dialing such an address sends its
/// handshake on every path it knows, this device answers on the one that
/// arrived first (that one), and the handshake never completes, not even
/// through a relay; the dialing endpoint keeps the address and fails the same
/// way until it restarts. So such a device takes no part in IPv6. Checked
/// again when the network changes: a laptop started at home behind such a
/// router has IPv6 of its own on mobile data.
pub fn ipv6_detour() -> Option<Ipv6Addr> {
    IPV6_DETOUR.get_or_probe(probe_ipv6_detour)
}

fn probe_ipv6_detour() -> Option<Ipv6Addr> {
    // Check two distinct global IPv6 destinations (international + domestic) so a
    // split-tunnel proxy that only routes Google's prefix through a TUN interface
    // does not falsely disable native public IPv6 direct connections.
    const PROBES: [&str; 2] = ["[2001:4860:4860::8888]:53", "[2400:3200::1]:53"];
    let mut detour = None;
    for target in PROBES {
        let Ok(s) = std::net::UdpSocket::bind("[::]:0") else { return None };
        if s.connect(target).is_err() {
            continue;
        }
        match s.local_addr().ok() {
            Some(SocketAddr::V6(a)) if is_public_v6(a.ip()) => return None,
            Some(SocketAddr::V6(a)) => {
                detour.get_or_insert(*a.ip());
            }
            _ => continue,
        }
    }
    detour
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_relays_rarely_for_a_self_hosted_home() {
        let own: Vec<RelayUrl> = vec!["https://relay.example.com:7843/".parse().unwrap()];
        let public = vec![public_relays()[0].clone()];
        let rounds = |home: &[RelayUrl]| (0..8).filter(|&r| public_round(home, r)).collect::<Vec<u32>>();
        assert_eq!(rounds(&[]), (0..8).collect::<Vec<u32>>(), "home unknown: always");
        assert_eq!(rounds(&public), [1, 3, 5, 7], "public home: every other try");
        assert_eq!(rounds(&own), [3, 7], "self-hosted home: every 4th try");
    }

    #[test]
    fn doctor_dns_targets_budget_counts_names_not_ip_literals() {
        let urls: Vec<RelayUrl> = [
            "https://[2001:db8::1]/", "https://[2001:db8::2]/", "https://[2001:db8::3]/",
            "https://[2001:db8::4]/", "https://[2001:db8::5]/", "https://[2001:db8::6]/",
            "https://192.0.2.10/", "foo://192.0.2.10/", "https://LOCALHOST./",
            "https://One.example.:8443/",
            "https://one.example:9999/", "https://two.example/", "https://three.example/",
            "https://four.example/", "https://five.example/", "https://six.example/",
            "https://seven.example/",
        ].into_iter().map(|url| url.parse().unwrap()).collect();
        assert_eq!(doctor_dns_targets(&urls).collect::<Vec<_>>(), [
            ("one.example", 8443), ("two.example", 443), ("three.example", 443),
            ("four.example", 443), ("five.example", 443), ("six.example", 443),
        ]);
    }

    #[test]
    fn disabled_filter_matches_host_and_port_but_keeps_peer_only_relays() {
        let urls = parse_relay_urls("https://a.example./?pin=new,https://b.example/,https://a.example:8443/");
        let disabled = parse_relay_urls("https://a.example:443/?pin=old");
        assert_eq!(filter_disabled_relays(&urls, &disabled), urls[1..]);
        assert_eq!(filter_disabled_relays(&urls, &[]), urls);
    }

    #[test]
    fn relay_maps_respect_public_and_relay_only_policy() {
        let public = public_relays();
        let peer: RelayUrl = "https://peer.example/".parse().unwrap();
        let extra = [public[1].clone(), peer.clone()];
        for enabled in [false, true] {
            let lobby = build_relay_map_no_learn(&[], &extra, true, enabled);
            let auto = build_session_relay_map_no_learn(&[], &extra, false, enabled, "test");
            for map in [&lobby, &auto] {
                for u in &public {
                    assert_eq!(map.get(u).is_some(), enabled);
                    assert!(map.get(u).is_none_or(|c| c.auth_token.is_none()));
                }
                assert!(map.get(&peer).is_some());
            }
            assert_eq!(auto.get(&peer).unwrap().auth_token.as_deref(), Some("test"));
            let only = build_session_relay_map_no_learn(&[], &public, true, enabled, "test");
            assert_eq!(only.len(), 0);
            let only = build_session_relay_map_no_learn(&[], &extra, true, enabled, "test");
            assert_eq!(only.urls::<Vec<_>>(), [peer.clone()]);
            assert_eq!(only.get(&peer).unwrap().auth_token.as_deref(), Some("test"));
        }
        assert_eq!(build_relay_map_no_learn(&[], &public, true, false).len(), 0);
        assert_eq!(build_session_relay_map_no_learn(&[], &public, false, false, "test").len(), 0);
        let own = std::slice::from_ref(&peer);
        let lobby = build_relay_map_no_learn(own, &public, true, true);
        assert_eq!(lobby.len(), 1);
        assert!(lobby.get(&peer).unwrap().keep);
        assert_eq!(build_session_relay_map_no_learn(own, &public, false, true, "test").len(), 1);
    }

    #[test]
    fn public_index_ignores_the_trailing_dot() {
        let u = |s: &str| s.parse::<RelayUrl>().unwrap();
        assert_eq!(public_index(&u("https://euc1-1.relay.n0.iroh.link./")), Some(2));
        assert_eq!(public_index(&u("https://euc1-1.relay.n0.iroh.link/")), Some(2));
        assert_eq!(public_index(&u("https://EUC1-1.relay.n0.iroh.link/")), Some(2));
        assert_eq!(public_index(&u("https://use1-1:7843/")), None);
        assert_eq!(public_index(&u("https://use1-1.relay:7843/")), None);
        assert_eq!(public_index(&u("https://relay.example.com/")), None);
        assert_eq!(public_relay(3).as_ref().and_then(public_index), Some(3));
    }

    #[test]
    fn same_relay_ignores_spelling() {
        let u = |s: &str| s.parse::<RelayUrl>().unwrap();
        assert!(same_relay(&u("https://relay.example.com/"), &u("https://relay.example.com./")));
        assert!(same_relay(&u("https://Relay.Example.com/"), &u("https://relay.example.com/")));
        assert!(same_relay(&u("https://relay.example.com:443/"), &u("https://relay.example.com/")));
        assert!(!same_relay(&u("https://relay.example.com:8443/"), &u("https://relay.example.com/")));
        assert!(!same_relay(&u("https://a.example.com/"), &u("https://b.example.com/")));
    }

    #[test]
    fn public_v6_is_global_unicast_only() {
        let v6 = |s: &str| s.parse::<Ipv6Addr>().unwrap();
        assert!(is_public_v6(&v6("2001:4860:4860::8888")));
        assert!(is_public_v6(&v6("240e:3b4:1234::1")));
        assert!(is_public_v6(&v6("3fff::1")));
        assert!(!is_public_v6(&v6("fd00::1")), "ULA from a VPN/TUN or side router");
        assert!(!is_public_v6(&v6("fc00::1")));
        assert!(!is_public_v6(&v6("fe80::1")));
        assert!(!is_public_v6(&v6("::1")));
        assert!(!is_public_v6(&v6("::")));
        assert!(!is_public_v6(&v6("64:ff9b::1")));
    }

    #[test]
    fn fast_rtt_drops_quickly_and_rejects_single_spike() {
        let mut r = FastRtt::default();
        // Handshake spike at 2000 ms, then real 160 ms samples:
        assert!((r.push(2000.0) - 2000.0).abs() < 1e-6);
        let after_one = r.push(160.0);
        assert!(after_one < 550.0, "expected fast drop after 1st sample, got {after_one}");
        let after_two = r.push(160.0);
        assert!(after_two < 250.0, "expected <250ms after 2nd sample, got {after_two}");

        // Settle near 160 ms
        let steady = r.push(160.0);
        assert!(steady < 190.0);

        // Single cellular glitch to 1800 ms must NOT jump the displayed RTT.
        let on_glitch = r.push(1800.0);
        assert!((on_glitch - steady).abs() < 1e-6, "single spike altered rtt: {on_glitch}");

        // Next sample back at 160 ms keeps it smooth.
        let recovered = r.push(160.0);
        assert!(recovered <= steady);
        assert_eq!(r.get_i32(), Some(recovered.round() as i32));
    }

    #[test]
    fn file_path_policy_rejects_public_relays() {
        for url in public_relays() {
            assert!(!file_addr_allowed(&TransportAddr::Relay(url)));
        }
        assert!(file_addr_allowed(&TransportAddr::Relay("https://relay.example/".parse().unwrap())));
    }

    #[test]
    fn file_path_waits_for_selection_and_preserves_peer_close() {
        use iroh::endpoint::{RelayMode, presets, transports::{PathSelection, PathSelectionContext, PathSelector}};

        #[derive(Debug)]
        struct SelectDirect;
        impl PathSelector for SelectDirect {
            fn select(&self, ctx: &PathSelectionContext<'_>) -> PathSelection {
                let mut choice = PathSelection::none();
                if let Some(path) = ctx.paths().next() {
                    choice.set(&path);
                }
                choice
            }
        }

        #[derive(Debug)]
        struct NeverSelect;
        impl PathSelector for NeverSelect {
            fn select(&self, _: &PathSelectionContext<'_>) -> PathSelection {
                PathSelection::none()
            }
        }

        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let client = Endpoint::builder(presets::Minimal)
                .relay_mode(RelayMode::Disabled).clear_ip_transports().bind_addr("127.0.0.1:0").unwrap()
                .path_selector(Arc::new(SelectDirect))
                .bind().await.unwrap();
            let alpn = rc_proto::files::FILES_ALPN;
            let host = Endpoint::builder(presets::Minimal)
                .relay_mode(RelayMode::Disabled).clear_ip_transports().bind_addr("127.0.0.1:0").unwrap()
                .path_selector(Arc::new(NeverSelect))
                .alpns(vec![alpn.to_vec()]).bind().await.unwrap();
            let target = EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
            let (out, incoming) = tokio::join!(client.connect(target, alpn), async {
                host.accept().await.unwrap().await.unwrap()
            });
            let out = out.unwrap();
            assert!(has_direct_path(&out));
            wait_file_path_allowed(&out, FILE_PATH_UPGRADE_GRACE).await.unwrap();
            wait_file_path_allowed(&out, Duration::ZERO).await.unwrap();

            assert!(has_direct_path(&incoming));
            let denied = wait_file_path_allowed(&incoming, Duration::from_millis(20)).await.unwrap_err();
            assert_eq!(denied.to_string(), FILE_PATH_ERR);

            // The same selected loopback socket can be direct or a plugin relay.
            // Query the observed peer AND socket, never the local-looking address alone.
            for (transport, expected) in [
                (None, PathKind::Direct),
                (Some(EasyTierTransport::Udp), PathKind::Direct),
                (Some(EasyTierTransport::Tcp), PathKind::Direct),
                (Some(EasyTierTransport::SelfHostedRelay), PathKind::Relay),
            ] {
                let sample = selected_path_sample_with(&out, |peer, addr| {
                    assert_eq!(peer, host.id());
                    assert_eq!(addr, host.bound_sockets()[0]);
                    transport
                }).unwrap();
                assert_eq!(sample.1, expected);
            }

            let (closed, ()) = tokio::join!(wait_file_path_allowed(&incoming, FILE_PATH_UPGRADE_GRACE), async {
                tokio::task::yield_now().await;
                out.close(73u32.into(), b"fixture closed");
            });
            let err = closed.unwrap_err();
            assert!(matches!(err.downcast_ref::<ConnectionError>(), Some(ConnectionError::ApplicationClosed(c))
                if c.error_code == 73u32.into() && c.reason.as_ref() == b"fixture closed"));
        });
    }

    #[test]
    fn session_and_lobby_transports_use_bbr3() {
        use iroh::endpoint::{RelayMode, presets};

        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let builder = || Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled)
                .clear_ip_transports().bind_addr("127.0.0.1:0").unwrap();
            let session = builder().transport_config(transport_config()).bind().await.unwrap();
            let lobby = builder().transport_config(meet_transport_config())
                .alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
            let addr = EndpointAddr::new(lobby.id()).with_ip_addr(lobby.bound_sockets()[0]);
            let (outgoing, incoming) = tokio::join!(session.connect(addr, ALPN), async {
                lobby.accept().await.unwrap().await.unwrap()
            });
            for conn in [outgoing.unwrap(), incoming] {
                let controller = conn.congestion_state(PathId::ZERO).unwrap();
                assert!(controller.into_any().is::<noq_proto::congestion::Bbr3>());
            }
        });
    }

    #[test]
    fn remember_direct_addr_preserves_other_buckets_and_replaces_stale_ports() {
        let lan1: SocketAddr = "192.168.1.10:50001".parse().unwrap();
        let lan2: SocketAddr = "192.168.1.10:50002".parse().unwrap();
        let proxy1: SocketAddr = "203.0.113.5:36968".parse().unwrap();
        let proxy2: SocketAddr = "203.0.113.5:52004".parse().unwrap();
        let home_v4: SocketAddr = "198.51.100.7:41000".parse().unwrap();
        let v6_1: SocketAddr = "[2001:db8::1]:63529".parse().unwrap();
        let v6_2: SocketAddr = "[2001:db8::2]:63530".parse().unwrap();

        // Legacy list containing two stale WAN proxy ports alongside IPv6.
        let mut addrs = vec![v6_1, proxy1, proxy2];
        // A new real WAN IPv4 immediately evicts BOTH stale proxy ports.
        assert!(remember_direct_addr(&mut addrs, home_v4));
        assert_eq!(addrs, vec![home_v4, v6_1]);
        // Repeating the same newest entry is a no-op (no unnecessary disk writes).
        assert!(!remember_direct_addr(&mut addrs, home_v4));

        // LAN IPv4 gets its own slot without evicting WAN IPv4 or IPv6.
        assert!(remember_direct_addr(&mut addrs, lan1));
        assert_eq!(addrs, vec![lan1, home_v4, v6_1]);

        // New LAN port replaces old LAN port; new IPv6 replaces old IPv6;
        // CGNAT/overlay IPv4 (100.64.0.0/10) gets its own bucket without evicting WAN.
        assert!(remember_direct_addr(&mut addrs, lan2));
        assert_eq!(addrs, vec![lan2, home_v4, v6_1]);
        assert!(remember_direct_addr(&mut addrs, v6_2));
        assert_eq!(addrs, vec![v6_2, lan2, home_v4]);
        let ts: SocketAddr = "100.64.0.7:51000".parse().unwrap();
        assert!(remember_direct_addr(&mut addrs, ts));
        assert_eq!(addrs, vec![ts, v6_2, lan2, home_v4]);
        // Subsequent WAN IPv4 update must not evict the Tailscale/overlay entry.
        assert!(remember_direct_addr(&mut addrs, proxy1));
        assert_eq!(addrs, vec![proxy1, ts, v6_2, lan2]);
    }

    #[test]
    fn easytier_loopbacks_are_transient_and_never_evict_an_overlay() {
        let vpn = "100.64.0.11:5000".parse().unwrap();
        let mut addrs = vec![vpn];
        for text in ["127.0.0.1:45000", "127.24.3.2:45001", "[::ffff:127.0.0.1]:45000", "[::1]:45000"] {
            let sa: SocketAddr = text.parse().unwrap();
            if sa.is_ipv4() { assert!(addr_bucket(sa, unknown_egress) == AddrBucket::OverlayV4); }
            assert!(!remember_direct_addr(&mut addrs, sa));
            assert_eq!(addrs, [vpn]);
        }
    }

    #[test]
    fn remember_direct_addr_virtual_overlay_rfc1918_does_not_evict_physical_lan() {
        use crate::select::EgressKind;

        fn fake_classifier(addr: SocketAddr) -> EgressKind {
            match addr.ip() {
                IpAddr::V4(v4) if v4.octets()[0] == 10 || v4.octets()[0] == 172 => EgressKind::VirtualOverlay,
                IpAddr::V4(v4) if v4.octets()[0] == 192 => EgressKind::PhysicalOnLink,
                // Simulate full-tunnel Clash TUN hijacking public WAN routes.
                IpAddr::V4(v4) if !v4.is_private() => EgressKind::VirtualOverlay,
                // Simulate ZeroTier/Tailscale overlay IPv6 vs physical IPv6.
                IpAddr::V6(v6) if v6.segments()[0] == 0xfd7a => EgressKind::VirtualOverlay,
                _ => EgressKind::Other,
            }
        }
        let phys_lan: SocketAddr = "192.168.1.50:47820".parse().unwrap();
        let zt1: SocketAddr = "10.147.20.5:47820".parse().unwrap();
        let zt2: SocketAddr = "172.22.0.9:47820".parse().unwrap();
        let wan: SocketAddr = "203.0.113.5:47820".parse().unwrap();
        let phys_v6: SocketAddr = "[240e:3b4:1::50]:47820".parse().unwrap();
        let overlay_v6: SocketAddr = "[fd7a:115c:a1e0::5]:47820".parse().unwrap();

        assert_eq!(merge_live_addrs_with(Some(zt2), None, &[zt1, phys_lan], fake_classifier), [zt2, phys_lan]);
        // Without an egress classifier, these private IPv4s share the two LAN slots.
        assert_eq!(merge_live_addrs(Some(zt2), None, &[zt1, phys_lan]), [zt2, zt1]);
        let mut addrs = Vec::new();
        assert!(remember_direct_addr_with(&mut addrs, phys_lan, fake_classifier));
        assert!(remember_direct_addr_with(&mut addrs, zt1, fake_classifier));
        assert_eq!(addrs, vec![zt1, phys_lan], "ZeroTier RFC1918 must go to OverlayV4 and keep physical LAN");
        assert!(remember_direct_addr_with(&mut addrs, zt2, fake_classifier));
        assert_eq!(addrs, vec![zt2, phys_lan], "second ZeroTier RFC1918 replaces first overlay without evicting physical LAN");
        assert!(remember_direct_addr_with(&mut addrs, wan, fake_classifier));
        assert_eq!(addrs, vec![wan, zt2, phys_lan], "public WAN IPv4 stays in WanV4 even under full-tunnel TUN");
        assert!(remember_direct_addr_with(&mut addrs, phys_v6, fake_classifier));
        assert!(remember_direct_addr_with(&mut addrs, overlay_v6, fake_classifier));
        assert_eq!(
            addrs,
            vec![overlay_v6, phys_v6, wan, zt2, phys_lan],
            "overlay IPv6 gets its own slot without evicting physical IPv6 or physical LAN"
        );
        let second_lan = "192.168.2.50:47820".parse().unwrap();
        assert!(remember_direct_addr_with(&mut addrs, second_lan, fake_classifier));
        assert_eq!(addrs, [second_lan, overlay_v6, phys_v6, wan, zt2, phys_lan]);
    }

    #[test]
    fn lan_slots_follow_distinct_ips_in_recency_order() {
        let a = "192.168.1.20:47820".parse().unwrap();
        let b = "10.0.2.20:47820".parse().unwrap();
        let c = "192.168.1.21:47820".parse().unwrap();
        let mapped_a = "[::ffff:192.168.1.20]:49000".parse().unwrap();
        let fresh_a = "192.168.1.20:49000".parse().unwrap();
        let mut addrs = vec![a];
        assert!(remember_direct_addr(&mut addrs, b));
        assert_eq!(addrs, [b, a]);
        assert!(remember_direct_addr(&mut addrs, mapped_a));
        assert_eq!(addrs, [fresh_a, b]);
        assert!(!remember_direct_addr(&mut addrs, mapped_a));
        assert!(remember_direct_addr(&mut addrs, c));
        assert_eq!(addrs, [c, fresh_a]);

        // A live IP wins over a LAN announcement of its old port, not over another IP.
        assert_eq!(merge_live_addrs(Some(mapped_a), Some(a), &[b, c]), [fresh_a, b]);
        assert_eq!(merge_live_addrs(Some(b), Some(c), &[fresh_a]), [b, c]);
    }

    #[test]
    fn handshake_abort_classifies_peer_rejections_not_timeouts() {
        assert!(is_connection_handshake_abort(&ConnectionError::VersionMismatch));
        assert!(is_connection_handshake_abort(&ConnectionError::Reset));
        assert!(is_connection_handshake_abort(&ConnectionError::TransportError(
            noq_proto::TransportError::new(noq_proto::TransportErrorCode::crypto(120), "no_application_protocol".into())
        )));
        assert!(!is_connection_handshake_abort(&ConnectionError::TimedOut));
        assert!(!is_connection_handshake_abort(&ConnectionError::LocallyClosed));
    }

    #[test]
    fn merge_live_addrs_preserves_distinct_buckets_and_prioritizes_live() {
        let wan_old: SocketAddr = "203.0.113.5:36968".parse().unwrap();
        let wan_live: SocketAddr = "203.0.113.5:51234".parse().unwrap();
        let lan_old: SocketAddr = "192.168.1.10:40000".parse().unwrap();
        let lan_fresh: SocketAddr = "192.168.1.10:51234".parse().unwrap();
        let overlay: SocketAddr = "100.64.0.7:51234".parse().unwrap();
        let v6: SocketAddr = "[240e:3b4::1]:51234".parse().unwrap();

        let existing = vec![wan_old, lan_old, overlay, v6];

        // Live WAN replaces only the WAN bucket, keeping LAN, Overlay, and IPv6 intact.
        let merged = merge_live_addrs(Some(wan_live), None, &existing);
        assert_eq!(merged, vec![wan_live, lan_old, overlay, v6]);

        // Live WAN + fresh LAN replace both WAN and LAN buckets while keeping Overlay and IPv6.
        let merged_with_lan = merge_live_addrs(Some(wan_live), Some(lan_fresh), &existing);
        assert_eq!(merged_with_lan, vec![wan_live, lan_fresh, overlay, v6]);

    }

    #[test]
    fn only_targets_without_a_usable_route_warm_up_the_relay() {
        for addr in [
            "10.0.0.1:7", "172.16.0.1:7", "192.168.1.10:7", "100.64.0.7:7",
            "100.127.255.254:7", "127.0.0.1:7", "[::1]:7", "[fc00::1]:7", "[fd00::1]:7",
            "203.0.113.5:7", "100.63.255.254:7", "100.128.0.1:7", "[2001:db8::1]:7",
        ] {
            assert!(!needs_relay_warmup(&[addr.parse().unwrap()], &[]), "{addr}");
        }
        assert!(needs_relay_warmup(&[], &[]));
        for addr in ["0.0.0.0:7", "[::]:7", "224.0.0.1:7", "255.255.255.255:7", "[::1]:0"] {
            assert!(needs_relay_warmup(&[addr.parse().unwrap()], &[]), "{addr}");
        }
        assert!(!needs_relay_warmup(&[], &public_relays()));
    }

    #[test]
    fn primary_budget_is_capped_and_direct_only_reserves_cleanup() {
        let ms = Duration::from_millis;
        for (total, primary) in [(0, 0), (200, 100), (2_000, 1_000), (8_000, 4_000), (15_000, 4_000)] {
            assert_eq!(primary_dial_budget(ms(total), true, true), ms(primary));
        }
        assert_eq!(primary_dial_budget(ms(15_000), false, false), ms(15_000));
        assert_eq!(primary_dial_budget(ms(500), true, false), ms(500));
        assert_eq!(primary_dial_budget(ms(501), true, false), ms(401));
        assert_eq!(primary_dial_budget(ms(15_000), true, false), ms(14_900));
    }

    #[test]
    fn detour_cache_probes_on_cold_start_expiry_and_network_change() {
        let cache = DetourCache::new();
        let ula = Some("fd00::1".parse().unwrap());
        assert_eq!(cache.get_or_probe(|| ula), ula);
        assert_eq!(cache.get_or_probe(|| panic!("unexpected warm probe")), ula);
        cache.invalidate();
        assert_eq!(cache.get_or_probe(|| None), None);
        assert_eq!(cache.get_or_probe(|| panic!("negative result was not cached")), None);
        cache.sample.lock().unwrap().as_mut().unwrap().0 -= IPV6_DETOUR_TTL;
        assert_eq!(cache.get_or_probe(|| ula), ula);
    }

    #[test]
    fn network_change_during_route_probe_is_not_lost() {
        let cache = DetourCache::new();
        let ula = Some("fd00::1".parse().unwrap());
        assert_eq!(cache.get_or_probe(|| { cache.invalidate(); ula }), ula);
        assert_eq!(cache.get_or_probe(|| None), None);
    }

    #[test]
    fn handshake_abort_with_failed_fallback_does_not_poison_saved_addrs() {
        let reason = DialFallbackReason::HandshakeAbort;
        assert_eq!(DialFallbackReason::for_cleanup(&DialResult::Failed(ConnectionError::Reset.into())), Some(reason));
        assert!(!reason.confirms_stale_addrs(&DialResult::TimedOut, &[], &[]));
        assert!(!reason.confirms_stale_addrs(&DialResult::Failed(ConnectionError::LocallyClosed.into()), &[], &[]));
        assert!(!reason.confirms_stale_addrs(&DialResult::Failed(ConnectionError::TimedOut.into()), &[], &[]));
    }

    #[test]
    fn cold_dial_timeout_preserves_budget_for_real_loopback_fallback() {
        check_loopback_fallback(Duration::from_secs(4), Duration::from_secs(5));
    }

    #[test]
    fn fifteen_second_dial_reaches_live_fallback_before_old_twelve_second_timeout() {
        check_loopback_fallback(Duration::from_secs(15), Duration::from_secs(7));
    }

    fn check_loopback_fallback(limit: Duration, max_elapsed: Duration) {
        use iroh::endpoint::{RelayMode, presets};
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let builder = || Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled)
                .clear_ip_transports().bind_addr("127.0.0.1:0").unwrap();
            let ep = builder().bind().await.unwrap();
            let peer = builder().alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
            let id = peer.id();
            let target = peer.bound_sockets()[0];
            let blackhole = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
            let stale = blackhole.local_addr().unwrap();
            let accepted = tokio::spawn(async move {
                let conn = peer.accept().await.unwrap().await.unwrap();
                (peer, conn)
            });
            let out = tokio::time::timeout(max_elapsed,
                connect_with_fallback(&ep, id, &[stale], &[], &[target], ALPN, limit, || None))
                .await.unwrap();
            assert!(matches!(out.result, DialResult::Connected(_)));
            assert!(!out.poisoned_addrs);
            let abort = DialFallbackReason::HandshakeAbort;
            assert!(!abort.confirms_stale_addrs(&out.result, &[target], &[]));
            assert!(!abort.confirms_stale_addrs(&out.result, &[stale], &[]));
            assert!(abort.confirms_stale_addrs(&out.result, &[stale], &[target]));
            assert_eq!(out.funnel.lan_v4, 0);
            assert_eq!(out.funnel.overlay_v4, 1);
            assert_eq!(out.funnel.wan_v4, 0);
            assert_eq!(out.funnel.relay_count, 0);
            assert_eq!(out.funnel.warmup_wait_ms, 0);
            assert_eq!(out.funnel.fallback_reason, Some(DialFallbackReason::Timeout));
            assert!(out.funnel.total_elapsed_ms >= out.funnel.primary_elapsed_ms);
            let _peer = tokio::time::timeout(Duration::from_secs(1), accepted).await.unwrap().unwrap();
            let zero = connect_with_fallback(&ep, id, &[stale], &[], &[target], ALPN, Duration::ZERO, || None).await;
            assert!(matches!(zero.result, DialResult::TimedOut));
            assert_eq!(zero.funnel.fallback_reason, None);
            assert!(!zero.poisoned_addrs);

            // A zero budget counts candidates without dialing the private address.
            let rfc1918 = "10.8.0.2:47820".parse().unwrap();
            let classified = connect_with_fallback_classified(&ep, id, &[rfc1918], &[], &[], ALPN,
                Duration::ZERO, || None, |_| EgressKind::VirtualOverlay).await;
            assert_eq!((classified.funnel.lan_v4, classified.funnel.overlay_v4), (0, 1));
        });
    }

}
