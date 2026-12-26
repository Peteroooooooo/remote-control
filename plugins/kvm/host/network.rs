//! Passive, route-specific LAN admission. A private remote address alone is
//! insufficient: a VPN or overlay can carry any RFC1918 prefix.
use super::Config;
use crate::discovery;
use netdev_snapshot::{Interface, interface::types::InterfaceType, ipnet::IpNet};
use std::{
    net::{IpAddr, SocketAddr, UdpSocket},
    time::Duration,
};

#[derive(Default, Debug)]
pub(super) struct Network {
    prefixes: Vec<IpNet>,
    source: Option<IpAddr>,
    pub(super) ssids: Vec<String>,
    pub(super) gateways: Vec<String>,
    pub(super) peer: Option<IpAddr>,
}

fn route_source(peer: SocketAddr) -> Option<IpAddr> {
    // UDP connect only selects a route. No packet is sent to the peer.
    let socket = UdpSocket::bind(if peer.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).ok()?;
    socket.connect(peer).ok()?;
    Some(socket.local_addr().ok()?.ip().to_canonical())
}

fn physical(iface: &Interface) -> bool {
    let label = discovery::format_interface_label(
        &iface.name,
        iface.friendly_name.as_deref(),
        iface.description.as_deref(),
    );
    iface.is_up()
        && !iface.is_loopback()
        && !iface.is_point_to_point()
        && matches!(iface.if_type, InterfaceType::Ethernet | InterfaceType::Wireless80211)
        && !discovery::is_virtual_adapter_label(&label)
        && !discovery::is_overlay_or_tun_with_tunnel(&label, false)
}

impl Network {
    pub(super) async fn refresh(cfg: &Config, peer: Option<SocketAddr>) -> Option<Self> {
        // A timed-out OS call cannot be cancelled. Keep the permit on the
        // blocking thread until it exits, even when the session disappears.
        static PROBES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let permit = PROBES.try_acquire().ok()?;
        let cfg = cfg.clone();
        let probe = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            Self::snapshot(&cfg, peer, false)
        });
        match tokio::time::timeout(Duration::from_millis(900), probe).await {
            Ok(Ok(network)) => Some(network),
            _ => None,
        }
    }

    pub(super) fn snapshot(cfg: &Config, peer: Option<SocketAddr>, detect: bool) -> Self {
        let source = peer.and_then(route_source);
        if peer.is_some() && source.is_none() {
            return Self::default();
        }
        let names = if detect || !cfg.trusted_ssids.is_empty() {
            crate::wlan::ssids()
        } else {
            Vec::new()
        };
        #[cfg(windows)]
        let interfaces = if detect || !cfg.trusted_gateway_macs.is_empty() {
            netdev_snapshot::neighbor_snapshot(source)
        } else {
            netdev_snapshot::address_snapshot()
        };
        #[cfg(target_os = "macos")]
        let interfaces = netdev_snapshot::get_interfaces();
        let mut network = Self::from_interfaces(cfg, source, interfaces, &names);
        network.peer = peer.map(|a| a.ip().to_canonical());
        network
    }

    fn from_interfaces(
        cfg: &Config,
        source: Option<IpAddr>,
        interfaces: Vec<Interface>,
        names: &[(String, String)],
    ) -> Self {
        let mut result = Self { source, ..Default::default() };
        for iface in interfaces.into_iter().filter(physical) {
            if source.is_some_and(|ip| !iface.ip_addrs().contains(&ip)) {
                continue;
            }
            // SSID and MAC must match the same adapter as the direct route.
            let ssid = names.iter().find_map(|(device, ssid)| {
                device
                    .trim_matches(['{', '}'])
                    .eq_ignore_ascii_case(iface.name.trim_matches(['{', '}']))
                    .then_some(ssid)
            });
            let gateway = iface
                .gateway
                .filter(|g| g.mac_addr.octets() != [0; 6])
                .map(|g| g.mac_addr.to_string().to_ascii_lowercase());
            // A hidden/permission-denied Wi-Fi SSID is not a wired link.
            // Ethernet can substitute a *configured and matched* gateway only.
            let wired = iface.if_type == InterfaceType::Ethernet && ssid.is_none()
                && !cfg.trusted_gateway_macs.is_empty();
            if !wired && !cfg.trusted_ssids.is_empty() && !ssid.is_some_and(|name| cfg.trusted_ssids.contains(name)) {
                continue;
            }
            if !cfg.trusted_gateway_macs.is_empty()
                && !gateway.as_ref().is_some_and(|mac| {
                    cfg.trusted_gateway_macs
                        .iter()
                        .any(|entry| entry.replace('-', ":").eq_ignore_ascii_case(mac))
                })
            {
                continue;
            }
            if let Some(s) = ssid
                && !result.ssids.contains(s)
            {
                result.ssids.push(s.clone());
            }
            if let Some(mac) = gateway
                && !result.gateways.contains(&mac)
            {
                result.gateways.push(mac);
            }
            result
                .prefixes
                .extend(iface.ipv4.into_iter().filter(|p| p.prefix_len() > 0).map(IpNet::V4));
            result
                .prefixes
                .extend(iface.ipv6.into_iter().filter(|p| p.prefix_len() >= 64).map(IpNet::V6));
        }
        result
    }

    pub(super) fn same_source(&self, addr: SocketAddr) -> bool {
        self.source.is_some() && self.source == route_source(addr)
    }

    pub(super) fn refresh_due(&self, cfg: &Config, tick: u32) -> bool {
        // Four heartbeats/second. Bound stale SSID or neighbor data even
        // when roaming to a second network with the same private addresses.
        let seconds = if !self.allowed() {
            1
        } else if !cfg.trusted_ssids.is_empty() || !cfg.trusted_gateway_macs.is_empty() {
            2
        } else {
            10
        };
        tick % (seconds * 4) == 0
    }

    pub(super) fn allowed(&self) -> bool {
        !self.prefixes.is_empty()
    }

    pub(super) fn local(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        if self.peer.is_some_and(|peer| peer != ip) || ip.is_loopback() || ip.is_multicast() || ip.is_unspecified() {
            return false;
        }
        if let IpAddr::V4(v4) = ip
            && !(v4.is_private() || v4.is_link_local() || matches!(v4.octets(), [100, 64..=127, ..]))
        {
            return false;
        }
        self.prefixes.iter().any(|net| net.addr() != ip && net.contains(&ip))
    }
}

pub(crate) fn detect() -> (Vec<String>, Vec<String>) {
    let network = Network::snapshot(&Config::default(), None, true);
    (network.ssids, network.gateways)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_never_treats_loopback_as_an_on_link_physical_peer() {
        let peer: SocketAddr = "127.0.0.1:2222".parse().unwrap();
        let network = Network::snapshot(&Config::default(), Some(peer), false);
        assert!(!network.local(peer.ip()));
        assert!(!network.allowed());
    }

    fn adapter(name: &str, ip: &str) -> Interface {
        let mut iface = Interface::dummy();
        iface.flags = netdev_snapshot::interface::flags::IFF_UP as u32;
        iface.if_type = InterfaceType::Wireless80211;
        iface.name = name.into();
        iface.ipv4.push(ip.parse().unwrap());
        iface
    }

    #[test]
    fn snapshot_uses_route_and_neighbor_on_the_same_physical_adapter() {
        let mut wifi = adapter("en0", "100.65.1.4/24");
        let mut gateway = netdev_snapshot::NetworkDevice::new();
        gateway.mac_addr = netdev_snapshot::MacAddr::from_octets([0x10, 0x22, 0x33, 0xaa, 0xbb, 0xcc]);
        wifi.gateway = Some(gateway);
        let mut vpn = adapter("EasyTier", "10.0.0.1/8");
        vpn.default = true;
        let adapters = vec![wifi, vpn, adapter("en1", "192.168.0.2/24")];
        let cfg = Config {
            trusted_gateway_macs: vec!["10-22-33-AA-BB-CC".into()],
            trusted_ssids: vec!["Office".into()],
            ..Config::default()
        };
        let names = [("en0".into(), "Office".into())];
        let snapshot =
            |source: &str| Network::from_interfaces(&cfg, Some(source.parse().unwrap()), adapters.clone(), &names);
        let lan = snapshot("100.65.1.4");
        assert!(lan.local("100.65.1.5".parse().unwrap()));
        assert!(!lan.local("100.65.2.5".parse().unwrap()));
        assert!(!snapshot("192.168.0.2").allowed());
        assert!(!snapshot("10.0.0.1").allowed());
        assert!(!Network::from_interfaces(&cfg, None, adapters, &[]).allowed());
    }

    #[test]
    fn wired_requires_a_matched_gateway_when_wifi_names_are_configured() {
        let mut lan = adapter("eth0", "192.168.0.2/24");
        lan.if_type = InterfaceType::Ethernet;
        let mut gateway = netdev_snapshot::NetworkDevice::new();
        gateway.mac_addr = netdev_snapshot::MacAddr::from_octets([1, 2, 3, 4, 5, 6]);
        lan.gateway = Some(gateway);
        let mut cfg = Config { trusted_ssids: vec!["Office".into()], ..Default::default() };
        let allowed = |cfg: &Config, iface: &Interface, names: &[(String, String)]| {
            Network::from_interfaces(cfg, None, vec![iface.clone()], names).allowed()
        };
        assert!(!allowed(&cfg, &lan, &[]));
        cfg.trusted_gateway_macs.push("01:02:03:04:05:07".into());
        assert!(!allowed(&cfg, &lan, &[]));
        cfg.trusted_gateway_macs.push("01:02:03:04:05:06".into());
        assert!(allowed(&cfg, &lan, &[]));
        lan.if_type = InterfaceType::Wireless80211;
        assert!(!allowed(&cfg, &lan, &[]));
        assert!(!allowed(&cfg, &lan, &[("eth0".into(), "guest".into())]));
        assert!(allowed(&cfg, &lan, &[("eth0".into(), "Office".into())]));
    }

    #[test]
    fn stable_routes_reduce_full_probes_and_unknown_routes_retry_promptly() {
        let mut cfg = Config::default();
        let network = Network::from_interfaces(&cfg, None, vec![adapter("en0", "192.168.1.2/24")], &[]);
        assert!(Network::default().refresh_due(&cfg, 4));
        assert!(!network.refresh_due(&cfg, 4));
        assert!(network.refresh_due(&cfg, 40));
        cfg.trusted_ssids.push("Office".into());
        assert!(!network.refresh_due(&cfg, 4));
        assert!(network.refresh_due(&cfg, 8));
    }

    #[test]
    fn snapshot_requires_real_prefixes_for_both_address_families() {
        let mut lan = adapter("en0", "192.168.1.2/24");
        lan.ipv6 = vec!["2001:db8:1:2::1/64".parse().unwrap(), "fe80::2/64".parse().unwrap()];
        let network = Network::from_interfaces(
            &Config::default(),
            None,
            vec![
                lan,
                adapter("Mihomo", "10.0.0.1/8"),
                adapter("EasyTier", "172.16.0.1/16"),
                adapter("vEthernet", "192.168.5.1/24"),
                adapter("en1", "0.0.0.0/0"),
            ],
            &[],
        );
        for ip in ["192.168.1.3", "fe80::1", "2001:db8:1:2::2"] {
            assert!(network.local(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "10.0.0.2",
            "172.16.0.2",
            "192.168.5.2",
            "192.168.2.3",
            "8.8.8.8",
            "2001:db8:1:3::1",
        ] {
            assert!(!network.local(ip.parse().unwrap()), "{ip}");
        }
    }
}
