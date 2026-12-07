//! LAN discovery. A computer answers queries on UDP port `PORT` with its
//! device id, name and iroh port; nothing secret. The lobby broadcasts a
//! query on every IPv4 network every few seconds and collects the answers.
//! The query comes from the asker (not the host announcing itself) because
//! Windows Firewall lets unicast answers to one's own broadcast back in, so
//! only the answering side needs an inbound rule, which it needs for direct
//! connections anyway. A query carries the asker's device id, so a computer
//! whose window is closed (service mode) can answer only devices it lists.

use std::{
    net::Ipv4Addr,
    sync::{Arc, OnceLock},
    time::Duration,
};

use anyhow::Result;
use iroh::{Endpoint, EndpointId};
use rc_proto::{discovery as proto_disc, proto};

use crate::log;

pub use rc_proto::discovery::{Found, PORT};

/// Detects whether this Windows PC is a laptop or desktop using native Win32
/// power platform role (`PowerDeterminePlatformRoleEx`) with a battery fallback.
/// Cached for the lifetime of the process (zero WMI, zero admin rights).
pub fn local_device_form() -> u8 {
    static FORM: OnceLock<u8> = OnceLock::new();
    *FORM.get_or_init(detect_windows_form)
}

fn detect_windows_form() -> u8 {
    use windows::Win32::System::Power::{
        GetSystemPowerStatus, POWER_PLATFORM_ROLE_V2, PlatformRoleAppliancePC, PlatformRoleDesktop,
        PlatformRoleEnterpriseServer, PlatformRoleMobile, PlatformRoleSOHOServer, PlatformRoleSlate,
        PlatformRoleWorkstation, PowerDeterminePlatformRoleEx, SYSTEM_POWER_STATUS,
    };
    let role = unsafe { PowerDeterminePlatformRoleEx(POWER_PLATFORM_ROLE_V2) };
    if role == PlatformRoleMobile || role == PlatformRoleSlate {
        return proto::FORM_LAPTOP;
    }
    if role == PlatformRoleDesktop
        || role == PlatformRoleWorkstation
        || role == PlatformRoleEnterpriseServer
        || role == PlatformRoleSOHOServer
        || role == PlatformRoleAppliancePC
    {
        return proto::FORM_DESKTOP;
    }
    let mut ps = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut ps) }.is_ok()
        && ps.BatteryFlag != 128
        && ps.BatteryFlag != 255
    {
        return proto::FORM_LAPTOP;
    }
    proto::FORM_DESKTOP
}

/// Decides per asker whether to answer, and with which name.
pub type Answerer = Arc<dyn Fn(Option<EndpointId>) -> Option<String> + Send + Sync>;

/// Answers queries until the endpoint closes. Logs and gives up if the port
/// is taken (another remote-control on this computer answers already).
pub fn respond(ep: Endpoint, answer: Answerer) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let form = local_device_form();
        log!("answering LAN discovery on UDP port {PORT}");
        if let Err(e) = proto_disc::respond_until_closed(ep, move |asker| {
            answer(asker).map(|name| (name, form))
        })
        .await
        {
            log!("LAN discovery off: UDP port {PORT}: {e}");
        }
    })
}

/// Whether an adapter label looks like a local host-only / VM virtual switch
/// (WSL, Hyper-V, VMware, VirtualBox, Docker) that should never shadow a
/// physical LAN reply from the same peer.
fn is_virtual_adapter_label(label: &str) -> bool {
    let lower = label.to_lowercase();
    ["vethernet", "wsl", "hyper-v", "vmware", "virtualbox", "docker"]
        .iter()
        .any(|k| lower.contains(k))
}

/// This computer's IPv4 networks: `(own address, broadcast address, priority rank)`.
/// Lower rank wins when the same peer answers on multiple interfaces:
/// `0` = physical with default gateway, `1` = other non-virtual, `2` = virtual/VM.
fn networks() -> Vec<(Ipv4Addr, Ipv4Addr, u8)> {
    let mut v = Vec::new();
    for i in netdev::get_interfaces() {
        if !i.is_up() || i.is_loopback() {
            continue;
        }
        let label = format!(
            "{} {} {}",
            i.name,
            i.friendly_name.as_deref().unwrap_or(""),
            i.description.as_deref().unwrap_or("")
        );
        let rank = if is_virtual_adapter_label(&label) {
            2
        } else if i.gateway.is_some() {
            0
        } else {
            1
        };
        for n in &i.ipv4 {
            if n.prefix_len() < 32 && !n.addr().is_link_local() {
                v.push((n.addr(), n.broadcast(), rank));
            }
        }
    }
    v.sort_by_key(|&(_, _, rank)| rank);
    v
}

/// Broadcasts one query on every network and collects answers for `wait`.
/// Answers from this computer are left out.
pub async fn scan(wait: Duration, me: &EndpointId) -> Result<Vec<Found>> {
    let nets = networks();
    proto_disc::scan_ranked_ifaces(wait, me, &nets, &[]).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    #[test]
    fn packets_round_trip() {
        let id = iroh::SecretKey::from_bytes(&[3; 32]).public();
        let from: SocketAddr = "192.168.0.5:47821".parse().unwrap();
        let p = proto_disc::answer_packet(&id, 50123, "笔记本", proto::FORM_LAPTOP);
        let f = proto_disc::parse_answer(&p, from).unwrap();
        assert_eq!(f, Found { id, name: "笔记本".into(), addr: "192.168.0.5:50123".parse().unwrap(), form: proto::FORM_LAPTOP });
        let legacy = proto_disc::answer_packet(&id, 50123, "笔记本", proto::FORM_UNKNOWN);
        assert_eq!(proto_disc::parse_answer(&legacy, from).unwrap().form, proto::FORM_UNKNOWN);
        assert!(proto_disc::parse_answer(&p[..20], from).is_none());
        let q = proto_disc::query_packet(&id);
        assert!(proto_disc::parse_answer(&q, from).is_none());
        assert_eq!(proto_disc::parse_query(&q), Some(Some(id)));
        // A query from phase 1, without the asker.
        assert_eq!(proto_disc::parse_query(&q[..5]), Some(None));
        assert_eq!(proto_disc::parse_query(&p), None);
    }
}
