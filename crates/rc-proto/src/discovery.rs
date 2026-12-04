//! LAN UDP discovery packets (`RCD1`, port 47821).

use std::{
    collections::BTreeMap,
    future::poll_fn,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    pin::pin,
    task::Poll,
    time::{Duration, Instant},
};

use anyhow::Result;
use iroh::Endpoint;
use iroh_base::PublicKey;
use tokio::{io::ReadBuf, net::UdpSocket};

pub const PORT: u16 = 47821;
const MAGIC: &[u8; 4] = b"RCD1";
const QUERY: u8 = 1;
const ANSWER: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: PublicKey,
    pub name: String,
    pub addr: SocketAddr,
    /// Optional trailing `proto::FORM_*` byte (`0` = unknown / legacy peer).
    pub form: u8,
}

pub fn query_packet(asker: &PublicKey) -> Vec<u8> {
    let mut v = MAGIC.to_vec();
    v.push(QUERY);
    v.extend_from_slice(asker.as_bytes());
    v
}

pub fn answer_packet(id: &PublicKey, port: u16, name: &str, form: u8) -> Vec<u8> {
    let mut v = MAGIC.to_vec();
    v.push(ANSWER);
    v.extend_from_slice(id.as_bytes());
    v.extend_from_slice(&port.to_be_bytes());
    let mut n = name.len().min(64);
    while !name.is_char_boundary(n) {
        n -= 1;
    }
    v.push(n as u8);
    v.extend_from_slice(&name.as_bytes()[..n]);
    if form != crate::proto::FORM_UNKNOWN {
        v.push(form);
    }
    v
}

pub fn parse_answer(b: &[u8], from: SocketAddr) -> Option<Found> {
    let rest = b.strip_prefix(MAGIC)?.strip_prefix(&[ANSWER])?;
    let id: [u8; 32] = rest.get(..32)?.try_into().ok()?;
    let id = PublicKey::from_bytes(&id).ok()?;
    let port = u16::from_be_bytes(rest.get(32..34)?.try_into().ok()?);
    let n = *rest.get(34)? as usize;
    let name = String::from_utf8_lossy(rest.get(35..35 + n)?).into_owned();
    let form = rest.get(35 + n).copied().unwrap_or(crate::proto::FORM_UNKNOWN);
    Some(Found {
        id,
        name,
        addr: SocketAddr::new(from.ip(), port),
        form,
    })
}

/// A query, and who asked (`None` from versions that did not say).
pub fn parse_query(b: &[u8]) -> Option<Option<PublicKey>> {
    let rest = b.strip_prefix(MAGIC)?.strip_prefix(&[QUERY])?;
    let asker = rest
        .get(..32)
        .and_then(|k| PublicKey::from_bytes(k.try_into().ok()?).ok());
    Some(asker)
}

/// The IPv4 port an iroh endpoint is currently listening on (`0` if none).
pub fn iroh_v4_port(ep: &Endpoint) -> u16 {
    ep.bound_sockets()
        .iter()
        .find(|a| a.is_ipv4())
        .map_or(0, |a| a.port())
}

/// Answers `RCD1` LAN discovery queries on UDP port [`PORT`] until `ep` closes.
/// Calls `answer(asker)` per query; returning `Some((name, form))` sends a reply
/// carrying the endpoint's live IPv4 port.
pub async fn respond_until_closed<F>(ep: Endpoint, answer: F) -> std::io::Result<()>
where
    F: Fn(Option<PublicKey>) -> Option<(String, u8)> + Send + Sync,
{
    let mut tries = 0u8;
    let sock = loop {
        match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT)).await {
            Ok(s) => break s,
            Err(_) if tries < 10 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            Err(e) => return Err(e),
        }
    };
    respond_on_socket(sock, ep, answer).await;
    Ok(())
}

async fn respond_on_socket<F>(sock: UdpSocket, ep: Endpoint, answer: F)
where
    F: Fn(Option<PublicKey>) -> Option<(String, u8)> + Send + Sync,
{
    let id = ep.id();
    let mut closed = pin!(ep.closed());
    let mut buf = [0u8; 512];
    loop {
        let ev = poll_fn(|cx| {
            if closed.as_mut().poll(cx).is_ready() {
                return Poll::Ready(None);
            }
            let mut rb = ReadBuf::new(&mut buf);
            match sock.poll_recv_from(cx, &mut rb) {
                Poll::Ready(Ok(from)) => Poll::Ready(Some(Ok((rb.filled().len(), from)))),
                Poll::Ready(Err(e)) => Poll::Ready(Some(Err(e))),
                Poll::Pending => Poll::Pending,
            }
        })
        .await;
        match ev {
            None => return,
            Some(Ok((n, from))) => {
                let port = iroh_v4_port(&ep);
                if port != 0
                    && let Some(asker) = parse_query(&buf[..n])
                    && asker != Some(id)
                    && let Some((name, form)) = answer(asker)
                {
                    let _ = sock.send_to(&answer_packet(&id, port, &name, form), from).await;
                }
            }
            // Windows / Linux can report an earlier send's ICMP "port unreachable" here.
            Some(Err(_)) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
}

/// Broadcast a LAN discovery query on every `(local_ip, broadcast_ip)` interface
/// (bound to `local_ip:0` so Android/multi-homed policy routing sends each packet
/// out that interface, e.g. hotspot `ap0` instead of cellular) plus fallback
/// `extra_broadcasts` and `255.255.255.255`, then collect replies for `wait`.
pub async fn scan_ifaces(
    wait: Duration,
    me: &PublicKey,
    ifaces: &[(Ipv4Addr, Ipv4Addr)],
    extra_broadcasts: &[Ipv4Addr],
) -> Result<Vec<Found>> {
    scan_ifaces_port(wait, me, ifaces, extra_broadcasts, PORT).await
}

async fn scan_ifaces_port(
    wait: Duration,
    me: &PublicKey,
    ifaces: &[(Ipv4Addr, Ipv4Addr)],
    extra_broadcasts: &[Ipv4Addr],
    port: u16,
) -> Result<Vec<Found>> {
    let q = query_packet(me);
    let mut sockets: Vec<UdpSocket> = Vec::with_capacity(ifaces.len() + 1);
    let mut mine: Vec<IpAddr> = Vec::with_capacity(ifaces.len());
    let mut covered_bcasts: Vec<Ipv4Addr> = Vec::with_capacity(ifaces.len());
    let mut seen_ifaces: Vec<(Ipv4Addr, Ipv4Addr)> = Vec::with_capacity(ifaces.len());
    let mut fallback_targets: Vec<Ipv4Addr> = Vec::new();

    for &(local, bcast) in ifaces {
        if !seen_ifaces.contains(&(local, bcast)) {
            seen_ifaces.push((local, bcast));
        } else {
            continue;
        }
        let local_ip = IpAddr::V4(local);
        if !mine.contains(&local_ip) {
            mine.push(local_ip);
        }
        match UdpSocket::bind((local, 0)).await {
            Ok(s) if s.set_broadcast(true).is_ok() => {
                let _ = s.send_to(&q, (bcast, port)).await;
                if bcast != Ipv4Addr::BROADCAST {
                    let _ = s.send_to(&q, (Ipv4Addr::BROADCAST, port)).await;
                }
                if !covered_bcasts.contains(&bcast) {
                    covered_bcasts.push(bcast);
                }
                sockets.push(s);
            }
            _ => {
                if !fallback_targets.contains(&bcast) {
                    fallback_targets.push(bcast);
                }
            }
        }
    }

    for &b in extra_broadcasts {
        if !covered_bcasts.contains(&b) && !fallback_targets.contains(&b) {
            fallback_targets.push(b);
        }
    }
    if !fallback_targets.contains(&Ipv4Addr::BROADCAST) {
        fallback_targets.push(Ipv4Addr::BROADCAST);
    }

    match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await {
        Ok(wild) => {
            let _ = wild.set_broadcast(true);
            for t in fallback_targets {
                let _ = wild.send_to(&q, (t, port)).await;
            }
            sockets.push(wild);
        }
        Err(e) if sockets.is_empty() => return Err(e.into()),
        Err(_) => {}
    }

    let mut found = BTreeMap::new();
    let end = Instant::now() + wait;
    let mut buf = [0u8; 512];
    let mut start = 0usize;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        let n_socks = sockets.len();
        let recv = poll_fn(|cx| {
            let mut rb = ReadBuf::new(&mut buf);
            for i in 0..n_socks {
                let idx = (start + i) % n_socks;
                rb.clear();
                match sockets[idx].poll_recv_from(cx, &mut rb) {
                    Poll::Ready(Ok(from)) => {
                        start = (idx + 1) % n_socks;
                        return Poll::Ready(Ok((rb.filled().len(), from)));
                    }
                    Poll::Ready(Err(e)) => {
                        start = (idx + 1) % n_socks;
                        return Poll::Ready(Err(e));
                    }
                    Poll::Pending => continue,
                }
            }
            Poll::Pending
        });
        match tokio::time::timeout(left, recv).await {
            Ok(Ok((n, from))) => {
                if let Some(f) = parse_answer(&buf[..n], from)
                    && !mine.contains(&from.ip())
                    && f.id != *me
                {
                    found.entry(f.id).or_insert(f);
                }
            }
            Ok(Err(_)) => tokio::time::sleep(Duration::from_millis(20)).await,
            Err(_) => break,
        }
    }
    Ok(found.into_values().collect())
}

/// Broadcast a LAN discovery query to `targets` (plus `255.255.255.255`) and collect replies for `wait`.
pub async fn scan_targets(
    wait: Duration,
    me: &PublicKey,
    extra_broadcasts: &[Ipv4Addr],
) -> Result<Vec<Found>> {
    scan_ifaces(wait, me, &[], extra_broadcasts).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{FORM_DESKTOP, FORM_LAPTOP, FORM_PHONE, FORM_UNKNOWN};

    #[test]
    fn answer_packet_round_trips_and_decodes_legacy() {
        let id = iroh_base::SecretKey::from_bytes(&[7u8; 32]).public();
        let from: SocketAddr = "192.168.1.20:55555".parse().unwrap();

        let legacy = answer_packet(&id, 12345, "书房", FORM_UNKNOWN);
        let with_form = answer_packet(&id, 12345, "书房", FORM_LAPTOP);
        assert_eq!(with_form.len(), legacy.len() + 1);
        assert_eq!(&with_form[..legacy.len()], &legacy[..]);

        let f_old = parse_answer(&legacy, from).unwrap();
        assert_eq!(f_old.id, id);
        assert_eq!(f_old.name, "书房");
        assert_eq!(f_old.addr, "192.168.1.20:12345".parse().unwrap());
        assert_eq!(f_old.form, FORM_UNKNOWN);

        let f_new = parse_answer(&with_form, from).unwrap();
        assert_eq!(f_new.form, FORM_LAPTOP);

        let f_desk = parse_answer(&answer_packet(&id, 12345, "PC", FORM_DESKTOP), from).unwrap();
        assert_eq!(f_desk.form, FORM_DESKTOP);

        let q = query_packet(&id);
        assert_eq!(parse_query(&q), Some(Some(id)));
        assert_eq!(parse_query(&q[..5]), Some(None));
        assert_eq!(parse_query(&with_form), None);
        assert_eq!(parse_answer(&q, from), None);
        assert_eq!(parse_answer(&answer_packet(&id, 12345, "Phone", FORM_PHONE), from).unwrap().form, FORM_PHONE);
    }
}
