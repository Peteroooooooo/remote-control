//! Read-only relay probes shared by desktop and mobile. Callers supply the
//! trusted relay CA and decide which targets, transports and follow-ups to use.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::{Duration, Instant},
};

use iroh::{
    Endpoint, RelayConfig, RelayMap, RelayMode, RelayUrl, Watcher,
    endpoint::presets,
    unstable_net_report::{NetReport, Probe},
};
use iroh_relay::tls::CaTlsConfig;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DnsAnomaly {
    FakeIp { host: String, ip: Ipv4Addr },
    Sinkhole { host: String, ip: IpAddr },
}

pub fn probe_urls(own: &[Vec<RelayUrl>], public: &[RelayUrl]) -> Vec<RelayUrl> {
    let mut urls = Vec::new();
    for url in own.iter().flatten().chain(public) {
        if !urls.contains(url) {
            urls.push(url.clone());
        }
    }
    urls
}

pub async fn net_report(urls: &[RelayUrl], ca: CaTlsConfig, disable_v6: bool) -> Option<NetReport> {
    if urls.is_empty() {
        return None;
    }
    let map = RelayMap::from_iter(urls.iter().cloned().map(RelayConfig::from));
    let mut builder = Endpoint::builder(presets::Minimal)
        .ca_tls_config(ca)
        .relay_mode(RelayMode::Custom(map));
    if disable_v6 {
        builder = builder
            .clear_ip_transports()
            .bind_addr("0.0.0.0:0".parse::<SocketAddr>().expect("valid"))
            .expect("valid bind address");
    }
    let ep = tokio::time::timeout(Duration::from_secs(3), builder.bind())
        .await
        .ok()?
        .ok()?;
    let report = tokio::time::timeout(Duration::from_secs(7), ep.net_report().initialized())
        .await
        .ok();
    let _ = tokio::time::timeout(Duration::from_secs(1), ep.close()).await;
    report
}

#[derive(Default)]
pub struct RelayTimings {
    pub https_ms: Option<u64>,
    pub qad_v4_ms: Option<u64>,
    pub qad_v6_ms: Option<u64>,
}

impl RelayTimings {
    pub fn observe(&mut self, report: &NetReport, urls: &[RelayUrl]) {
        for (probe, url, duration) in report.relay_latency.iter() {
            if !urls.contains(url) {
                continue;
            }
            let slot = match probe {
                Probe::Https => &mut self.https_ms,
                Probe::QadIpv4 => &mut self.qad_v4_ms,
                Probe::QadIpv6 => &mut self.qad_v6_ms,
                _ => continue,
            };
            let ms = duration.as_millis().max(1) as u64;
            *slot = Some(slot.map_or(ms, |old| old.min(ms)));
        }
    }
}

async fn lookup(host: &str, port: u16) -> Option<impl Iterator<Item = SocketAddr>> {
    tokio::time::timeout(
        Duration::from_secs(2),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .ok()?
    .ok()
}

/// Inspects resolved addresses of a relay group: returns `(is_lan_relay, has_ipv4, has_ipv6)`.
pub async fn inspect_relay_group_addrs(urls: &[RelayUrl]) -> (bool, bool, bool) {
    let mut saw_any = false;
    let mut all_lan = true;
    let mut has_v4 = false;
    let mut has_v6 = false;
    let mut check_ip = |ip: IpAddr| {
        saw_any = true;
        match ip {
            IpAddr::V4(v4) => {
                has_v4 = true;
                if !(v4.is_private() || v4.is_loopback() || v4.is_link_local()) {
                    all_lan = false;
                }
            }
            IpAddr::V6(v6) => {
                has_v6 = true;
                if !(v6.is_unique_local() || v6.is_unicast_link_local() || v6.is_loopback()) {
                    all_lan = false;
                }
            }
        }
    };
    for u in urls {
        let Some(host) = u.host_str() else { continue };
        let host = host.trim_end_matches('.');
        if let Ok(v4) = host.parse::<Ipv4Addr>() {
            check_ip(IpAddr::V4(v4));
            continue;
        }
        if let Ok(v6) = host.trim_matches(['[', ']']).parse::<Ipv6Addr>() {
            check_ip(IpAddr::V6(v6));
            continue;
        }
        let port = u.port().unwrap_or(443);
        if let Some(addrs) = lookup(host, port).await {
            for a in addrs {
                check_ip(a.ip());
            }
        }
    }
    (saw_any && all_lan, has_v4, has_v6)
}

pub async fn check_dns_anomaly(urls: &[RelayUrl]) -> Option<DnsAnomaly> {
    let mut first_sinkhole: Option<DnsAnomaly> = None;
    for (host, port) in rc_net::net::doctor_dns_targets(urls) {
        if let Some(addrs) = lookup(host, port).await {
            for addr in addrs {
                if let IpAddr::V4(ip) = addr.ip()
                    && is_fake_ip(ip)
                {
                    return Some(DnsAnomaly::FakeIp {
                        host: host.to_string(),
                        ip,
                    });
                }
                if first_sinkhole.is_none() && is_sinkhole_ip(addr.ip()) {
                    first_sinkhole = Some(DnsAnomaly::Sinkhole {
                        host: host.to_string(),
                        ip: addr.ip(),
                    });
                }
            }
        }
    }
    first_sinkhole
}

pub fn is_fake_ip(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 198 && (o[1] & 0xfe) == 18 // 198.18.0.0/15
}

pub fn is_cgnat_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (o[1] & 0xc0) == 64 // 100.64.0.0/10 (RFC 6598)
}

fn is_sinkhole_ip(ip: IpAddr) -> bool {
    ip.is_unspecified() || ip.is_loopback()
}

#[derive(Debug)]
pub enum ProbeError {
    Timeout,
    Dns,
    Tls,
    Refused,
    Unreachable,
    Http(u16),
    Upgrade(u16),
    Other(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Ping,
    Upgrade,
}

impl Request {
    fn target(self, url: &RelayUrl) -> String {
        let url = url.as_str();
        let (base, query) = url.split_at(url.find('?').unwrap_or(url.len()));
        let base = base.trim_end_matches('/');
        match self {
            Self::Ping => format!("{base}/ping{query}"),
            Self::Upgrade => format!("{base}/relay"),
        }
    }

    fn client(
        self,
        ca: &CaTlsConfig,
        pinned: Option<(&str, SocketAddr)>,
    ) -> Result<reqwest::Client, ProbeError> {
        let tls = ca
            .client_config(iroh_relay::tls::default_provider())
            .map_err(|e| ProbeError::Other(e.to_string()))?;
        let mut builder = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(4));
        if self == Self::Upgrade {
            builder = builder.http1_only();
        }
        if let Some((host, addr)) = pinned {
            builder = builder.resolve(host, addr);
        }
        builder
            .build()
            .map_err(|e| ProbeError::Other(format!("{e:#}")))
    }

    async fn send(
        self,
        client: reqwest::Client,
        target: String,
    ) -> Result<u64, (ProbeError, bool)> {
        let started = Instant::now();
        let mut request = client.get(target);
        if self == Self::Upgrade {
            request = request
                .header("Connection", "Upgrade")
                .header("Upgrade", "websocket")
                .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
                .header("Sec-WebSocket-Version", "13")
                .header("Sec-WebSocket-Protocol", "iroh-relay-v2, iroh-relay-v1");
        }
        let status = request
            .send()
            .await
            .map_err(classify_reqwest_error)?
            .status();
        match self {
            Self::Ping if !status.is_success() => Err((ProbeError::Http(status.as_u16()), false)),
            Self::Upgrade if status.as_u16() != 101 => {
                Err((ProbeError::Upgrade(status.as_u16()), false))
            }
            _ => Ok(started.elapsed().as_millis().max(1) as u64),
        }
    }

    async fn probe(self, urls: &[RelayUrl], ca: CaTlsConfig) -> Result<u64, ProbeError> {
        let default_client = self.client(&ca, None)?;
        let mut last_err = ProbeError::Other(String::new());
        for url in urls {
            let target = self.target(url);
            if let Some((host, addresses)) = dual_stack(url).await {
                let mut set = tokio::task::JoinSet::new();
                for addr in addresses {
                    if let Ok(client) = self.client(&ca, Some((host, addr))) {
                        set.spawn(self.send(client, target.clone()));
                    }
                }
                let mut best = None;
                while let Some(res) = set.join_next().await {
                    let Ok(result) = res else { continue };
                    let (error, unreachable) = match result {
                        Ok(ms) => return Ok(ms),
                        Err(err) => err,
                    };
                    // Prefer an actual HTTP response on upgrade; ping keeps the first routable error.
                    let prefer = match self {
                        Self::Ping => matches!(best, Some((_, true))) && !unreachable,
                        Self::Upgrade => matches!(error, ProbeError::Upgrade(_)),
                    };
                    if best.is_none() || prefer {
                        best = Some((error, unreachable));
                    }
                }
                if let Some((error, _)) = best {
                    last_err = error;
                    continue;
                }
            }
            match self.send(default_client.clone(), target).await {
                Ok(ms) => return Ok(ms),
                Err((err, _)) => last_err = err,
            }
        }
        Err(last_err)
    }
}

async fn dual_stack(url: &RelayUrl) -> Option<(&str, [SocketAddr; 2])> {
    let host = url.host_str()?.trim_end_matches('.');
    if host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok() {
        return None;
    }
    let mut v4 = None;
    let mut v6 = None;
    for addr in lookup(host, url.port().unwrap_or(443)).await? {
        if addr.is_ipv4() {
            v4.get_or_insert(addr);
        } else {
            v6.get_or_insert(addr);
        }
    }
    Some((host, [v6?, v4?]))
}

pub async fn probe_https(urls: &[RelayUrl], ca: CaTlsConfig) -> Result<u64, ProbeError> {
    Request::Ping.probe(urls, ca).await
}

pub async fn probe_ws_upgrade(urls: &[RelayUrl], ca: CaTlsConfig) -> Result<(), ProbeError> {
    Request::Upgrade.probe(urls, ca).await.map(|_| ())
}

fn is_net_unreachable(s: &str) -> bool {
    s.contains("network is unreachable")
        || s.contains("no route to host")
        || s.contains("10051")
        || s.contains("10065")
        || s.contains("enetunreach")
        || s.contains("ehostunreach")
}

fn classify_reqwest_error(e: reqwest::Error) -> (ProbeError, bool) {
    let mut last = e.to_string();
    let mut s = last.clone();
    let mut source = std::error::Error::source(&e);
    while let Some(err) = source {
        last = err.to_string();
        s.push_str(": ");
        s.push_str(&last);
        source = err.source();
    }
    s.make_ascii_lowercase();
    let unreachable = is_net_unreachable(&s);
    let error = if e.is_timeout() || s.contains("timed out") {
        ProbeError::Timeout
    } else if s.contains("dns")
        || s.contains("failed to lookup")
        || s.contains("no such host")
        || s.contains("no address associated")
        || s.contains("name or service not known")
        || s.contains("nodename nor servname")
        || s.contains("temporary failure in name resolution")
        || s.contains("11001")
    {
        ProbeError::Dns
    } else if s.contains("certificate")
        || s.contains("tls")
        || s.contains("handshake")
        || s.contains("unknownissuer")
        || s.contains("badcert")
        || s.contains("invalidpeer")
    {
        ProbeError::Tls
    } else if s.contains("refused") || s.contains("10061") || s.contains("econnrefused") {
        ProbeError::Refused
    } else if unreachable {
        ProbeError::Unreachable
    } else {
        ProbeError::Other(last)
    };
    (error, unreachable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_sinkhole_addresses() {
        assert!(is_sinkhole_ip(IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0))));
        assert!(is_sinkhole_ip(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(is_sinkhole_ip(IpAddr::V6(Ipv6Addr::UNSPECIFIED)));
        assert!(!is_sinkhole_ip(IpAddr::V4(Ipv4Addr::new(183, 16, 14, 180))));
    }

    #[test]
    fn only_ping_keeps_the_pin_query() {
        let url: RelayUrl = "https://127.0.0.1:7843/base/?rc-cert=test&x=1"
            .parse()
            .unwrap();
        assert_eq!(
            Request::Ping.target(&url),
            "https://127.0.0.1:7843/base/ping?rc-cert=test&x=1"
        );
        assert_eq!(
            Request::Upgrade.target(&url),
            "https://127.0.0.1:7843/base/relay"
        );
    }
}
