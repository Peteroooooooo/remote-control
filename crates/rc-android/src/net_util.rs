//! iroh endpoint configuration and path selection matching the Windows host.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use anyhow::{Result, anyhow};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayConfig, RelayMap, RelayMode, RelayUrl, SecretKey,
    TransportAddr,
    endpoint::{
        Connection, presets,
    },
};
use rc_proto::proto::{ALPN, MEET_ALPN};

// The public relays, the transport settings and the path checks the Windows app uses too.
pub use rc_proto::net::*;
pub use rc_proto::select::same_relay;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    None,
    Direct,
    Relay,
    Public,
}

impl PathKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PathKind::None => "none",
            PathKind::Direct => "direct",
            PathKind::Relay => "relay",
            PathKind::Public => "public",
        }
    }
}

/// The path selector shared with the Windows host (`rc_proto::select`).
fn selector() -> Arc<rc_proto::select::Prefer> {
    Arc::new(rc_proto::select::Prefer::new(|u| public_index(u).is_some()))
}

pub fn has_self_hosted_relay(own: &[RelayUrl], extra: &[RelayUrl]) -> bool {
    !own.is_empty() || extra.iter().any(|u| public_index(u).is_none())
}

/// The self-hosted relays to use with "只走中转": only the primary relay when
/// one is set and listed (testing that relay, no rollover), else all of them.
pub fn self_hosted_relays(own: &[RelayUrl], extra: &[RelayUrl]) -> Vec<RelayUrl> {
    let mut out = Vec::new();
    for u in own.iter().chain(extra.iter()) {
        if public_index(u).is_none() && !out.contains(u) {
            out.push(u.clone());
        }
    }
    let primary = rc_proto::select::primary();
    let only: Vec<RelayUrl> = out.iter().filter(|u| primary.iter().any(|p| same_relay(p, u))).cloned().collect();
    if only.is_empty() { out } else { only }
}

pub fn build_relay_map(own: &[RelayUrl], extra: &[RelayUrl], keep_own: bool) -> RelayMap {
    rc_relay::tls::learn_all(own.iter().chain(extra));
    let mut configs: Vec<RelayConfig> = Vec::new();
    if !own.is_empty() {
        configs.extend(own.iter().cloned().map(|u| {
            let c = RelayConfig::from(u);
            if keep_own { c.keep_connected() } else { c }
        }));
    } else {
        configs.extend(public_relays().into_iter().map(RelayConfig::from));
    }
    for u in extra {
        if public_index(u).is_none() && !own.iter().any(|o| same_relay(o, u)) {
            configs.push(RelayConfig::from(u.clone()));
        }
    }
    if configs.is_empty() {
        RelayMap::empty()
    } else {
        RelayMap::from_iter(configs)
    }
}

pub fn build_session_relay_map(
    own: &[RelayUrl],
    extra: &[RelayUrl],
    relay_only: bool,
    token: &str,
) -> RelayMap {
    rc_relay::tls::learn_all(own.iter().chain(extra));
    let cfg = |u: &RelayUrl| RelayConfig::from(u.clone()).with_auth_token(token.to_string());
    let mut configs: Vec<RelayConfig> = Vec::new();
    if relay_only {
        for u in self_hosted_relays(own, extra) {
            configs.push(cfg(&u));
        }
    }
    if configs.is_empty() {
        if !own.is_empty() {
            configs.extend(own.iter().map(cfg));
        } else {
            configs.extend(public_relays().into_iter().map(RelayConfig::from));
        }
        for u in extra {
            if public_index(u).is_none() && !own.contains(u) {
                configs.push(cfg(u));
            }
        }
    }
    if configs.is_empty() {
        RelayMap::empty()
    } else {
        RelayMap::from_iter(configs)
    }
}

/// The address this phone's traffic toward `probe` leaves from (no packet is sent).
fn source_toward(probe: &str, bind: &str) -> Option<IpAddr> {
    let s = std::net::UdpSocket::bind(bind).ok()?;
    s.connect(probe).ok()?;
    Some(s.local_addr().ok()?.ip())
}

fn is_private_v4(ip: &Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_private() || ip.is_link_local() || (o[0] == 100 && (o[1] & 0xc0) == 64)
}

/// The current network's IPv4 subnets (address, prefix length 16..=30) as
/// Android reports them, set on every network change.
static LOCAL_V4_SUBNETS: std::sync::Mutex<Vec<(Ipv4Addr, u8)>> = std::sync::Mutex::new(Vec::new());

pub fn set_local_v4_subnets(subnets: Vec<(Ipv4Addr, u8)>) {
    *LOCAL_V4_SUBNETS.lock().unwrap() = subnets;
}

/// Whether a private address can be on this phone's current network: inside
/// one of its IPv4 `subnets` (a /22 office or /16 campus network too), else in
/// the same IPv4 /24 or IPv6 ULA /48 as the phone's own source address. On
/// mobile data (carrier-grade NAT 10.x, public IPv6) a computer's home LAN
/// address never answers, and dialing it only burns radio time and battery.
fn same_net(
    a: &IpAddr,
    here_v4: Option<IpAddr>,
    here_v6: Option<IpAddr>,
    subnets: &[(Ipv4Addr, u8)],
) -> bool {
    match (a, here_v4, here_v6) {
        (IpAddr::V4(a), _, _) if !subnets.is_empty() => subnets.iter().any(|&(sub, prefix)| {
            let mask = u32::MAX << (32 - prefix);
            (u32::from(*a) & mask) == (u32::from(sub) & mask)
        }),
        (IpAddr::V4(a), Some(IpAddr::V4(h)), _) => {
            is_private_v4(&h) && a.octets()[..3] == h.octets()[..3]
        }
        (IpAddr::V6(a), _, Some(IpAddr::V6(h))) => {
            (h.segments()[0] & 0xfe00) == 0xfc00 && a.segments()[..3] == h.segments()[..3]
        }
        _ => false,
    }
}

/// Drops private and link-local candidates that can't be on the network this
/// phone is on right now. Public addresses are kept.
pub fn usable_here(addrs: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let private = |a: &SocketAddr| match a.ip() {
        IpAddr::V4(ip) => is_private_v4(&ip),
        IpAddr::V6(ip) => !is_public_v6(&ip),
    };
    if !addrs.iter().any(private) {
        return addrs;
    }
    let v4 = source_toward("1.1.1.1:53", "0.0.0.0:0");
    let v6 = source_toward("[2001:4860:4860::8888]:53", "[::]:0");
    let subnets = LOCAL_V4_SUBNETS.lock().unwrap().clone();
    addrs
        .into_iter()
        .filter(|a| !private(a) || same_net(&a.ip(), v4, v6, &subnets))
        .collect()
}

/// IPv4 only for direct paths when IPv6 takes a detour.
fn without_v6(b: iroh::endpoint::Builder) -> iroh::endpoint::Builder {
    b.clear_ip_transports()
        .bind_addr("0.0.0.0:0")
        .expect("valid bind address")
}

const REDIAL_FIRST: Duration = Duration::from_secs(4);
const REDIAL_CAP: Duration = Duration::from_secs(120);

/// Wait before redialing a peer after `fails` failed attempts in a row:
/// 4, 8, 16, 32, 64, then 120 s.
pub fn redial_backoff(fails: u32) -> Duration {
    let n = fails.saturating_sub(1).min(16);
    REDIAL_FIRST.saturating_mul(1 << n).min(REDIAL_CAP)
}

/// Lobby endpoint. `detoured` from [`ipv6_detour`]: no IPv6 for direct paths.
/// Own relays stay connected (`keep_connected`), and peers' relays are never
/// placed in the lobby `RelayMap` (matching Windows `node::relays_of`).
pub async fn create_endpoint(
    secret: SecretKey,
    own_relays: &[RelayUrl],
    detoured: bool,
) -> Result<Endpoint> {
    let map = build_relay_map(own_relays, &[], true);
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(secret)
        .alpns(vec![ALPN.to_vec(), MEET_ALPN.to_vec()])
        .transport_config(meet_transport_config())
        .ca_tls_config(rc_relay::tls::ca())
        .path_selector(selector())
        .relay_mode(RelayMode::Custom(map));
    if detoured {
        builder = without_v6(builder);
    }
    builder
        .bind()
        .await
        .map_err(|e| anyhow!("endpoint bind: {e:#}"))
}

pub async fn create_session_endpoint(
    secret: SecretKey,
    own_relays: &[RelayUrl],
    extra_relays: &[RelayUrl],
    relay_only: bool,
    token: &str,
) -> Result<Endpoint> {
    let map = build_session_relay_map(own_relays, extra_relays, relay_only, token);
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(secret)
        .alpns(vec![ALPN.to_vec()])
        .transport_config(transport_config())
        .ca_tls_config(rc_relay::tls::ca())
        .path_selector(selector())
        .relay_mode(RelayMode::Custom(map));
    if relay_only {
        builder = builder.clear_ip_transports();
    } else if ipv6_detour().is_some() {
        builder = without_v6(builder);
    }
    builder
        .bind()
        .await
        .map_err(|e| anyhow!("session endpoint bind: {e:#}"))
}

pub fn endpoint_addr(
    id: EndpointId,
    addrs: &[SocketAddr],
    relays: &[RelayUrl],
) -> EndpointAddr {
    rc_relay::tls::learn_all(relays);
    let mut ea = EndpointAddr::new(id);
    for &a in addrs {
        ea = ea.with_ip_addr(a);
    }
    for r in relays {
        ea = ea.with_relay_url(r.clone());
    }
    ea
}

pub fn selected_path(conn: &Connection) -> (PathKind, f64) {
    for p in conn.paths().iter() {
        if p.is_selected() {
            let rtt = p.rtt().as_secs_f64() * 1000.0;
            let kind = match p.remote_addr() {
                TransportAddr::Relay(u) if public_index(u).is_some() => PathKind::Public,
                TransportAddr::Relay(_) => PathKind::Relay,
                TransportAddr::Ip(_) => PathKind::Direct,
                _ => PathKind::Direct,
            };
            return (kind, rtt);
        }
    }
    (PathKind::None, 0.0)
}

pub fn url_list(urls: &[RelayUrl]) -> String {
    urls.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

pub fn parse_relay_urls(s: &str) -> Vec<RelayUrl> {
    s.split([',', ' '])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .filter_map(|x| x.parse::<RelayUrl>().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{redial_backoff, same_net};
    use std::time::Duration;

    #[test]
    fn lan_addresses_only_on_the_same_network() {
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        // Home Wi-Fi: the computer's address on the same /24 is kept.
        let wifi = Some(ip("192.168.1.74"));
        assert!(same_net(&ip("192.168.1.87"), wifi, None, &[]));
        assert!(!same_net(&ip("192.168.100.4"), wifi, None, &[]));
        // Mobile data behind carrier NAT: home LAN addresses go.
        let cell = Some(ip("10.79.151.205"));
        assert!(!same_net(&ip("192.168.1.87"), cell, None, &[]));
        assert!(!same_net(&ip("192.168.1.87"), None, None, &[]));
        // ULA only next to a ULA source on the same /48; link-local never.
        let ula = Some(ip("fd3c:1:2:3::5"));
        assert!(same_net(&ip("fd3c:1:2:9::7"), None, ula, &[]));
        assert!(!same_net(&ip("fd3c:1:2:9::7"), None, Some(ip("2409:895a::1")), &[]));
        assert!(!same_net(&ip("fe80::1"), None, ula, &[]));
        // The network's own prefix when Android reports it: a /22 office.
        let office: [(std::net::Ipv4Addr, u8); 1] = [("10.10.1.9".parse().unwrap(), 22)];
        assert!(same_net(&ip("10.10.2.5"), wifi, None, &office));
        assert!(!same_net(&ip("10.10.5.9"), wifi, None, &office));
    }

    #[test]
    fn redial_backoff_doubles_up_to_cap() {
        let secs: Vec<u64> = (0..=9).map(|n| redial_backoff(n).as_secs()).collect();
        assert_eq!(secs, [4, 4, 8, 16, 32, 64, 120, 120, 120, 120]);
        assert_eq!(redial_backoff(u32::MAX), Duration::from_secs(120));
    }
}
