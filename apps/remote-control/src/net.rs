//! iroh endpoint setup shared by the lobby's core, the host and the viewer.

use std::{
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayConfig, RelayMap, RelayMode, RelayUrl, SecretKey, TransportAddr,
    endpoint::{
        Connection, QuicTransportConfig, presets,
    },
};

use crate::log;
use crate::proto::ALPN;

// The public relays, the transport settings and the path checks Android uses too.
pub use rc_proto::net::*;

pub use rc_proto::proto::{
    CLOSE_BUSY, CLOSE_DENIED, CLOSE_DISCONNECTED, CLOSE_HANDOFF, CLOSE_LOCKED, CLOSE_NO_ANSWER, CLOSE_NO_DIRECT,
    CLOSE_NOT_MET, CLOSE_SHUTDOWN, CLOSE_STOPPED,
};

/// Which relays an endpoint keeps a connection to (its home is the fastest).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Relays {
    /// This computer's own relays; when non-empty, home instead of the public ones.
    pub own: Vec<RelayUrl>,
    /// Without an own relay: the public relays (else none at all).
    pub public: bool,
    /// The other side's self-hosted relays (a session window's peer). They
    /// let through only devices on their roster, so the session key must
    /// show its device proof there too.
    pub theirs: Vec<RelayUrl>,
    /// Sent to every self-hosted relay: a device proof, for a session key (see `ident`).
    pub token: Option<String>,
    /// Stay connected to every own relay (the node), not only to the home
    /// one: other devices reach this computer through any of them.
    pub keep: bool,
}

impl Relays {
    pub fn map(&self) -> Option<RelayMap> {
        rc_relay::tls::learn_all(self.own.iter().chain(&self.theirs));
        let config = |u: &RelayUrl| {
            let c = RelayConfig::from(u.clone());
            match &self.token {
                Some(t) => c.with_auth_token(t.clone()),
                None => c,
            }
        };
        let mut v: Vec<RelayConfig> = Vec::new();
        if !self.own.is_empty() {
            v.extend(self.own.iter().map(|u| if self.keep { config(u).keep_connected() } else { config(u) }));
        } else if self.public {
            v.extend(public_relays().into_iter().map(RelayConfig::from));
        }
        for u in &self.theirs {
            if public_index(u).is_none() && !self.own.contains(u) {
                v.push(config(u));
            }
        }
        (!v.is_empty()).then(|| RelayMap::from_iter(v))
    }
}

/// Whether `url` is one of the public relays (for the path selector).
fn is_public(url: &RelayUrl) -> bool {
    public_index(url).is_some()
}

/// The primary relay (its addresses) for the path choice; empty for none
/// (`rc_proto::select`). Set from the settings by the node and the viewer.
pub fn set_primary(relay: Vec<RelayUrl>) {
    rc_proto::select::set_primary(relay);
}

/// An endpoint for dialing one session or terminal (the viewer, `exec`).
pub async fn endpoint(secret: SecretKey, relays: &Relays, ip: bool) -> Result<Endpoint> {
    bind(secret, relays, ip, transport_config()).await
}

/// The node's long-lived endpoint: lobby links, and the host side of sessions.
pub async fn node_endpoint(secret: SecretKey, relays: &Relays) -> Result<Endpoint> {
    bind(secret, relays, true, meet_transport_config()).await
}

async fn bind(secret: SecretKey, relays: &Relays, ip: bool, transport: QuicTransportConfig) -> Result<Endpoint> {
    let mut b = builder(secret, &[ALPN, crate::meet::ALPN, crate::term::ALPN], transport);
    // No relay of its own: an empty map, not RelayMode::Disabled, which
    // would also refuse the other side's relay named in a connection code.
    let map = relays.map().unwrap_or_else(iroh::RelayMap::empty);
    b = b.relay_mode(RelayMode::Custom(map));
    if !ip {
        b = b.clear_ip_transports();
    }
    b.bind().await.map_err(|e| anyhow!("bind: {e:#}"))
}

fn builder(secret: SecretKey, alpns: &[&[u8]], transport: QuicTransportConfig) -> iroh::endpoint::Builder {
    let b = Endpoint::builder(presets::Minimal)
        .secret_key(secret)
        .alpns(alpns.iter().map(|a| a.to_vec()).collect())
        .transport_config(transport)
        .ca_tls_config(rc_relay::tls::ca())
        .path_selector(Arc::new(rc_proto::select::Prefer::new(is_public)));
    match ipv6_detour() {
        Some(src) => {
            log!("IPv6 to the internet leaves from {src}, not a public address of this computer (a gateway in between, such as a proxy router): no IPv6 for direct connections");
            b.clear_ip_transports().bind_addr("0.0.0.0:0").expect("valid bind address")
        }
        None => b,
    }
}

/// The relay this endpoint is reachable through now, if any.
pub fn home_relay(ep: &Endpoint) -> Option<RelayUrl> {
    ep.addr().relay_urls().next().cloned()
}

/// `%APPDATA%\remote-control\device.key` unless overridden.
pub fn default_key_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("remote-control").join("device.key")
}

/// Held by the one process whose endpoint is online with a device key. The
/// relay keeps one connection per device id: when a second endpoint with the
/// id connects, it tells the first "Another endpoint connected with the same
/// endpoint id" and sends it nothing more. Session windows use keys of their
/// own (see `ident`), so only a second lobby or host would clash. An
/// exclusively opened file next to the key; Windows lets go of it when the
/// process ends, however it ends.
pub struct IdLock(#[allow(dead_code)] std::fs::File);

impl IdLock {
    /// Waits up to `wait` for another process to let go.
    pub fn acquire(key: &Path, wait: Duration) -> Result<IdLock> {
        use std::os::windows::fs::OpenOptionsExt;
        const ERROR_SHARING_VIOLATION: i32 = 32;
        let mut name = key.file_name().unwrap_or_default().to_os_string();
        name.push(".online");
        let path = key.with_file_name(name);
        let until = std::time::Instant::now() + wait;
        loop {
            match std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(&path) {
                Ok(f) => return Ok(IdLock(f)),
                Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => {
                    if std::time::Instant::now() >= until {
                        return Err(anyhow!(
                            "another remote-control process is online with this device key ({})",
                            key.display()
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(anyhow!("{}: {e}", path.display())),
            }
        }
    }
}

/// The device identity. Created on first use and kept, so the id stays the same.
pub fn load_key(p: &Path) -> Result<SecretKey> {
    if let Ok(b) = std::fs::read(p) {
        let arr: [u8; 32] = b.as_slice().try_into().context("key file must be 32 bytes")?;
        return Ok(SecretKey::from_bytes(&arr));
    }
    let k = SecretKey::generate();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    std::fs::write(p, k.to_bytes()).with_context(|| format!("write {}", p.display()))?;
    Ok(k)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    None,
    Direct,
    /// Through a self-hosted relay.
    Relay,
    /// Through a public relay: fine for meeting, not for video.
    Public,
}

impl PathKind {
    pub fn code(self) -> u8 {
        match self {
            PathKind::None => 0,
            PathKind::Direct => 1,
            PathKind::Relay => 2,
            PathKind::Public => 3,
        }
    }

    pub fn from_code(c: u8) -> PathKind {
        match c {
            1 => PathKind::Direct,
            2 => PathKind::Relay,
            3 => PathKind::Public,
            _ => PathKind::None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PathKind::None => crate::i18n::tr("无通路", "No path"),
            PathKind::Direct => crate::i18n::tr("直连", "Direct"),
            PathKind::Relay => crate::i18n::tr("中转", "Private Relay"),
            PathKind::Public => crate::i18n::tr("公共节点", "Public Relay"),
        }
    }
}

/// Kind, address and round trip in ms of the path used for sending.
pub fn selected_path(conn: &Connection) -> (PathKind, String, f64) {
    for p in conn.paths().iter() {
        if p.is_selected() {
            let rtt = p.rtt().as_secs_f64() * 1000.0;
            return match p.remote_addr() {
                TransportAddr::Relay(u) if public_index(u).is_some() => (PathKind::Public, u.to_string(), rtt),
                TransportAddr::Relay(u) => (PathKind::Relay, u.to_string(), rtt),
                TransportAddr::Ip(sa) => (PathKind::Direct, describe_ip(sa), rtt),
                other => (PathKind::Direct, format!("{other:?}"), rtt),
            };
        }
    }
    (PathKind::None, String::new(), 0.0)
}

/// A LAN address the connection reaches the other side on: the selected path
/// if it is one, else any other live direct path to a LAN address. A device
/// on the LAN stays "on the LAN" while the selector briefly prefers another
/// path (a relay at the start, or a public relay path opened alongside).
pub fn lan_addr(conn: &Connection) -> Option<SocketAddr> {
    let paths = conn.paths();
    let lan = |a: &TransportAddr| match a {
        TransportAddr::Ip(sa) if is_lan(sa.ip()) || on_own_link(sa.ip()) => Some(*sa),
        _ => None,
    };
    paths
        .iter()
        .filter(|p| p.is_selected())
        .find_map(|p| lan(p.remote_addr()))
        .or_else(|| paths.iter().filter(|p| p.stats().cwnd > 0).find_map(|p| lan(p.remote_addr())))
}

/// The connection's paths for a log line: address, `*` for the selected one,
/// and the congestion window (0 once closed).
pub fn describe_paths(conn: &Connection) -> String {
    let paths = conn.paths();
    let v: Vec<String> = paths
        .iter()
        .map(|p| {
            let a = match p.remote_addr() {
                TransportAddr::Ip(sa) => sa.to_string(),
                TransportAddr::Relay(u) => format!("relay {u}"),
                other => format!("{other:?}"),
            };
            format!("{}{a} cwnd {}", if p.is_selected() { "*" } else { "" }, p.stats().cwnd)
        })
        .collect();
    if v.is_empty() { "no paths".into() } else { v.join(", ") }
}

/// Waits up to `limit` for the connection to have a LAN path (`lan_addr`):
/// a device dialing over its relay and the LAN at once may finish the
/// handshake on the relay, and the LAN path opens a moment later.
pub async fn wait_lan_addr(conn: &Connection, limit: Duration) -> Option<SocketAddr> {
    let until = tokio::time::Instant::now() + limit;
    loop {
        if let Some(a) = lan_addr(conn) {
            return Some(a);
        }
        if tokio::time::Instant::now() >= until || conn.close_reason().is_some() {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Congestion state of the path carrying the data: (window bytes, bandwidth
/// estimate bits/s, packets lost so far, congestion events so far). The
/// selected path, unless noq already dropped it (all zero): then the live path
/// that sent the most.
pub fn path_congestion(conn: &Connection) -> Option<(u64, Option<u64>, u64, u64)> {
    let paths = conn.paths();
    let live: Vec<_> = paths.iter().map(|p| (p.is_selected(), p.stats())).filter(|(_, s)| s.cwnd > 0).collect();
    let (_, s) = live.iter().find(|(sel, _)| *sel).or_else(|| live.iter().max_by_key(|(_, s)| s.sent_bytes))?;
    Some((s.cwnd, s.bandwidth_estimate, s.lost_packets, s.congestion_events))
}

/// Whether a global IPv6 address is on one of this computer's own on-link
/// prefixes: a device on the same home network reached over IPv6 (often the
/// path QUIC picks there) is on the LAN, though its address is public. The
/// interface list is read at most every 5 s.
pub fn on_own_link(ip: IpAddr) -> bool {
    let IpAddr::V6(v6) = ip else { return false };
    if (v6.segments()[0] & 0xe000) != 0x2000 {
        return false;
    }
    static NETS: std::sync::Mutex<Option<(std::time::Instant, Vec<(std::net::Ipv6Addr, u8)>)>> = std::sync::Mutex::new(None);
    let mut nets = NETS.lock().unwrap();
    if nets.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(5)) {
        let list = netdev::get_interfaces()
            .into_iter()
            .filter(|i| i.is_up() && !i.is_loopback())
            .flat_map(|i| i.ipv6.into_iter().map(|n| (n.addr(), n.prefix_len())))
            .filter(|(a, len)| (a.segments()[0] & 0xe000) == 0x2000 && (48..=64).contains(len))
            .collect();
        *nets = Some((std::time::Instant::now(), list));
    }
    nets.as_ref().is_some_and(|(_, list)| list.iter().any(|(a, len)| same_prefix(*a, v6, *len)))
}

fn same_prefix(a: std::net::Ipv6Addr, b: std::net::Ipv6Addr, len: u8) -> bool {
    let mask = u128::MAX.checked_shl(128 - u32::from(len)).unwrap_or(0);
    u128::from(a) & mask == u128::from(b) & mask
}

pub fn is_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_unicast_link_local() || v6.is_unique_local(),
    }
}

fn describe_ip(sa: &SocketAddr) -> String {
    format!("{}{sa}", if is_lan(sa.ip()) { crate::i18n::tr("局域网 ", "LAN ") } else { "" })
}

pub fn dial_addr(id: EndpointId, ips: &[SocketAddr], relays: &[RelayUrl]) -> EndpointAddr {
    rc_relay::tls::learn_all(relays);
    let mut t: Vec<TransportAddr> = ips.iter().copied().map(TransportAddr::Ip).collect();
    t.extend(relays.iter().cloned().map(TransportAddr::Relay));
    EndpointAddr::from_parts(id, t)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_prefix_matches_the_home_64() {
        let a: std::net::Ipv6Addr = "240e:3bd:32a0:1340:1::5".parse().unwrap();
        let b: std::net::Ipv6Addr = "240e:3bd:32a0:1340:6ea9:960c:2d52:d17b".parse().unwrap();
        let c: std::net::Ipv6Addr = "240e:3bd:32a0:1341::1".parse().unwrap();
        assert!(same_prefix(a, b, 64));
        assert!(!same_prefix(a, c, 64));
        assert!(same_prefix(a, c, 56));
        assert!(!on_own_link("192.168.1.5".parse().unwrap()));
    }
}
