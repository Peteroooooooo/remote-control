//! Network helpers shared by the Windows app and Android: the public relays,
//! the QUIC transport settings, and what a connection's paths are.

use std::{
    net::{Ipv6Addr, SocketAddr},
    time::Duration,
};

use iroh::{
    Endpoint, RelayUrl, TransportAddr,
    endpoint::{Connection, IdleTimeout, QuicTransportConfig},
};

use crate::proto::ALPN;
use crate::select::same_relay;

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

/// The number of a public relay, if `url` is one.
pub fn public_index(url: &RelayUrl) -> Option<u8> {
    let host = url.host_str()?.trim_end_matches('.');
    PUBLIC_RELAYS.iter().position(|p| p.contains(&format!("//{host}."))).map(|i| i as u8)
}

pub fn public_relay(n: u8) -> Option<RelayUrl> {
    PUBLIC_RELAYS.get(n as usize).map(|u| u.parse().expect("valid relay URL"))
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
pub const SEND_BUFFER: usize = 4 * 1024 * 1024;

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

/// BBR (phase 0: far less queueing than Cubic on WiFi) kept from collapsing
/// on a still screen (see `cc`), and a datagram queue that never drops a key frame.
/// Desktop sessions (and only they: an idle lobby link would ping all day) also
/// get fast direct-path failover, so a dead direct path hands over to the
/// relay in about 2 s (see `vendor/iroh/PATCHES.md`).
pub fn transport_config() -> QuicTransportConfig {
    transport(IDLE_TIMEOUT, KEEP_ALIVE)
}

/// For the lobby endpoint, see [`MEET_IDLE_TIMEOUT`].
pub fn meet_transport_config() -> QuicTransportConfig {
    transport(MEET_IDLE_TIMEOUT, MEET_KEEP_ALIVE)
}

fn transport(idle: Duration, keep_alive: Duration) -> QuicTransportConfig {
    iroh::endpoint::set_fast_failover_alpns([ALPN.to_vec()]);
    QuicTransportConfig::builder()
        .initial_rtt(Duration::from_millis(150))
        .congestion_controller_factory(crate::cc::factory())
        .datagram_send_buffer_size(SEND_BUFFER)
        .max_idle_timeout(Some(IdleTimeout::try_from(idle).expect("a few seconds fit")))
        .keep_alive_interval(keep_alive)
        .build()
}

/// Wait briefly for a relay connection when dialing without any direct IP addresses,
/// so QUIC's initial RTT timer does not absorb the relay TLS/auth setup latency.
pub async fn wait_relay_if_needed(ep: &Endpoint, has_direct: bool, has_relay: bool) {
    if !has_direct && has_relay {
        let _ = tokio::time::timeout(Duration::from_millis(1200), ep.online()).await;
    }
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

/// Whether the connection has a direct path open, selected or not.
pub fn has_direct_path(conn: &Connection) -> bool {
    conn.paths().iter().any(|p| matches!(p.remote_addr(), TransportAddr::Ip(_)))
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

/// Whether `ip` is a global unicast IPv6 address (2000::/3). ULA (`fc00::/7`),
/// link-local and the like are not.
pub fn is_public_v6(ip: &Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xe000) == 0x2000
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
    fn public_index_ignores_the_trailing_dot() {
        let u = |s: &str| s.parse::<RelayUrl>().unwrap();
        assert_eq!(public_index(&u("https://euc1-1.relay.n0.iroh.link./")), Some(2));
        assert_eq!(public_index(&u("https://euc1-1.relay.n0.iroh.link/")), Some(2));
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
}
