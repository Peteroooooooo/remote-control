//! Dedicated, explicitly admitted terminal connection. No desktop pipeline.
use super::{
    client,
    protocol::{self, Open, What},
};
use crate::{
    clipsync::ClipSync,
    proto::Msg,
    rcy::{Config, Edge},
};
use anyhow::{Result, bail, ensure};
use iroh::{
    EndpointId, TransportAddr,
    endpoint::{Connection, RecvStream, SendStream},
};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, watch};
#[cfg(windows)]
#[path = "windows.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod native;

static VIDEO: LazyLock<watch::Sender<HashMap<EndpointId, usize>>> = LazyLock::new(|| watch::channel(HashMap::new()).0);
pub struct Video(EndpointId);
impl Video {
    pub fn enter(id: EndpointId) -> Self {
        VIDEO.send_modify(|active| *active.entry(id).or_default() += 1);
        Self(id)
    }
}
impl Drop for Video {
    fn drop(&mut self) {
        VIDEO.send_modify(|active| {
            if let Some(n) = active.get_mut(&self.0) {
                *n -= 1;
                if *n == 0 {
                    active.remove(&self.0);
                }
            }
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Standby,
    DormKvm,
    RemoteDesktop,
}
#[derive(Default)]
struct Network {
    allowed: bool,
    prefixes: Vec<(u128, u32)>,
}
impl Network {
    fn snapshot(cfg: &Config) -> Self {
        if !cfg.dorm_ssids.is_empty() && !crate::wlan::allowed_ssid(&cfg.dorm_ssids) {
            return Self::default();
        }
        let mut network = Self {
            allowed: cfg.dorm_gateway_macs.is_empty(),
            prefixes: vec![],
        };
        for iface in netdev::get_interfaces()
            .into_iter()
            .filter(|i| i.is_up() && !i.is_loopback())
        {
            if iface.default
                && let Some(gateway) = iface.gateway
                && gateway.mac_addr.octets() != [0; 6]
            {
                network.allowed |= cfg
                    .dorm_gateway_macs
                    .iter()
                    .any(|m| m.replace('-', ":").eq_ignore_ascii_case(&gateway.mac_addr.to_string()));
            }
            for prefix in iface.ipv6 {
                if prefix.prefix_len() >= 64 {
                    network
                        .prefixes
                        .push((u128::from(prefix.addr()), 128 - u32::from(prefix.prefix_len())));
                }
            }
        }
        network
    }
    fn local(&self, ip: std::net::IpAddr) -> bool {
        self.allowed
            && match ip {
                std::net::IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
                std::net::IpAddr::V6(ip) => {
                    ip.is_unicast_link_local()
                        || self
                            .prefixes
                            .iter()
                            .any(|&(addr, shift)| (addr >> shift) == (u128::from(ip) >> shift))
                }
            }
    }
}
fn mode(id: EndpointId, conn: &Connection, cfg: &Config, network: &Network) -> Mode {
    if VIDEO.borrow().contains_key(&id) {
        return Mode::RemoteDesktop;
    }
    if cfg.kvm_enabled
        && conn.paths().iter().any(|p| {
            p.is_selected()
                && matches!(p.remote_addr(), TransportAddr::Ip(a)
            if network.local(a.ip().to_canonical()))
                && !p.rtt().is_zero()
                && p.rtt().as_secs_f64() * 1000. < cfg.kvm_rtt_ms
        })
    {
        Mode::DormKvm
    } else {
        Mode::Standby
    }
}

const MODIFIERS: [u16; 8] = [0x1d, 0xe01d, 0x38, 0xe038, 0x2a, 0x36, 0xe05b, 0xe05c];
struct Output(crate::inject::Injector);
impl Output {
    fn flush(&mut self) {
        self.0.release_all("KVM handoff");
        for scan in MODIFIERS {
            self.0.key(scan, false);
        }
    }
    fn apply(&mut self, msg: Msg) {
        match msg {
            Msg::MouseMove { x, y } => self.0.move_to(x, y),
            Msg::MouseButton { button, down } if button < 5 => {
                self.0.button(button, down);
            }
            Msg::Wheel { delta, horizontal } => self.0.wheel(delta, horizontal),
            Msg::Key { scan, down } => self.0.key(scan, down),
            Msg::ReleaseAll => self.flush(),
            _ => {}
        }
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.flush();
    }
}

// State-machine tests must never synthesize keyboard events on the test host.
#[cfg(not(test))]
use native::release as release_local_input;
#[cfg(test)]
fn release_local_input() {}

// A hook must never wait on the network. A full queue releases capture.
struct Capture {
    tx: mpsc::Sender<Msg>,
    enabled: Arc<AtomicBool>,
    remote: bool,
    edge: Edge,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}
impl Capture {
    fn event(&mut self, msg: Msg) -> bool {
        if !self.remote || !self.enabled.load(Ordering::Acquire) {
            return false;
        }
        if matches!(msg, Msg::Key { scan: 0x58, down: true }) || self.tx.try_send(msg).is_err() {
            self.leave();
        }
        true
    }
    fn leave(&mut self) {
        if self.remote {
            self.remote = false;
            release_local_input();
            if self.tx.try_send(Msg::ReleaseAll).is_err() {
                self.enabled.store(false, Ordering::Release);
            }
        }
    }
    fn motion(&mut self, x: i32, y: i32, dx: i32, dy: i32) -> bool {
        if !self.enabled.load(Ordering::Acquire) {
            self.leave();
            return false;
        }
        let (w, h) = (self.width - 1, self.height - 1);
        if !self.remote {
            let at_edge = match self.edge {
                Edge::Left => x <= 0 && dx < 0,
                Edge::Right => x >= w && dx > 0,
                Edge::Top => y <= 0 && dy < 0,
                Edge::Bottom => y >= h && dy > 0,
            };
            if !at_edge {
                return false;
            }
            self.remote = true;
            release_local_input();
            self.event(Msg::ReleaseAll);
            (self.x, self.y) = match self.edge {
                Edge::Left => (w - 1, y),
                Edge::Right => (1, y),
                Edge::Top => (x, h - 1),
                Edge::Bottom => (x, 1),
            };
        } else {
            self.x += dx;
            self.y += dy;
            if match self.edge {
                Edge::Left => self.x > w,
                Edge::Right => self.x < 0,
                Edge::Top => self.y > h,
                Edge::Bottom => self.y < 0,
            } {
                self.leave();
                return false;
            }
        }
        self.x = self.x.clamp(0, w);
        self.y = self.y.clamp(0, h);
        self.event(Msg::MouseMove {
            x: (self.x as i64 * 65535 / w as i64) as u16,
            y: (self.y as i64 * 65535 / h as i64) as u16,
        })
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.leave();
    }
}

pub fn connect(device: &str, cfg: Config) -> Result<()> {
    ensure!(cfg.kvm_enabled, "first enable Dorm KVM on both devices");
    let (id, _) = client::find(device)?;
    crate::runtime()?.block_on(async {
        let session = client::connect(id, Open::basic(What::KvmInput, String::new(), String::new())).await?;
        let r = run(
            id,
            &session.conn,
            session.send,
            session.recv,
            &crate::net::default_key_path(),
            false,
            false,
        )
        .await;
        client::bye(&session.conn, &session.ep).await;
        r
    })
}

pub async fn serve(
    id: EndpointId,
    conn: &Connection,
    mut send: SendStream,
    recv: RecvStream,
    key: &Path,
    service: bool,
) -> Result<()> {
    static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _slot = SLOT.try_acquire()?;
    ensure!(Config::load(key)?.kvm_enabled, "KVM disabled");
    protocol::write_frame(&mut send, protocol::READY, rc_proto::extensions::KVM_READY).await?;
    run(id, conn, send, recv, key, true, service).await
}

struct Stop(Arc<AtomicBool>);
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

// Keep the injector on a single native thread (Win32 handles are thread local).
fn output(enabled: Arc<AtomicBool>) -> mpsc::Sender<Msg> {
    let (tx, mut rx) = mpsc::channel(128);
    std::thread::spawn(move || {
        let mut out = Output(native::injector());
        out.flush();
        while let Some(m) = rx.blocking_recv() {
            if !enabled.load(Ordering::Acquire) {
                break;
            }
            out.apply(m);
        }
    });
    tx
}

async fn run(
    id: EndpointId,
    conn: &Connection,
    mut send: SendStream,
    mut recv: RecvStream,
    key: &Path,
    host: bool,
    service: bool,
) -> Result<()> {
    let mut cfg = Config::load(key)?;
    let initial = cfg.clone();
    let mut network = tokio::task::spawn_blocking(move || Network::snapshot(&initial)).await?;
    let mut video = VIDEO.subscribe();
    let mut timer = tokio::time::interval(Duration::from_millis(250));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut tick = 0u32;
    let mut local = Mode::Standby;
    let mut peer = false;
    let mut capture: Option<Stop> = None;
    let mut sink: Option<mpsc::Sender<Msg>> = None;
    let mut clip: Option<Arc<ClipSync>> = None;
    let (_initial, mut rx) = mpsc::channel::<Msg>(128);
    let (offers, mut outgoing) = mpsc::unbounded_channel();
    let mut last = tokio::time::Instant::now();
    let mut serial = 0u32;
    let mut received = 0u32;
    // Keep partial reads across select iterations.
    let mut read = Box::pin(packet(&mut recv));
    loop {
        let mut wire = None;
        tokio::select! {
            _ = conn.closed() => break,
            _ = video.changed() => { local = mode(id,conn,&cfg,&network); wire = Some(vec![u8::from(local == Mode::DormKvm)]); }
            _ = timer.tick() => {
                tick = tick.wrapping_add(1);
                if tick % 4 == 0 {
                    cfg = Config::load(key)?;
                    let fresh = cfg.clone();
                    if !fresh.dorm_gateway_macs.is_empty() || !fresh.dorm_ssids.is_empty()
                        || crate::net::direct_addr(conn).is_some_and(|addr| addr.is_ipv6()) {
                        network = tokio::time::timeout(Duration::from_millis(900),
                            tokio::task::spawn_blocking(move ||Network::snapshot(&fresh))).await??;
                    } else { network.allowed = true; }
                    ensure!(cfg.kvm_enabled, "KVM disabled");
                }
                ensure!(last.elapsed() < Duration::from_secs(2), "KVM heartbeat timeout");
                local = mode(id,conn,&cfg,&network);
                wire = Some(vec![u8::from(local == Mode::DormKvm)]);
            }
            result = &mut read => {
                let data = result?;
                drop(read);
                read = Box::pin(packet(&mut recv));
                match data.as_slice() {
                    [state @ 0..=1] => { peer = *state == 1; last = tokio::time::Instant::now(); }
                    [2, payload @ ..] => {
                        let msg = Msg::decode(payload)?;
                        if let Msg::ClipOffer { seq, .. } = msg {
                            if let Some(c) = &clip { c.on_offer(seq); }
                        } else if let Some(out) = &sink && mode(id,conn,&cfg,&network)==Mode::DormKvm {
                            out.try_send(msg).map_err(|_| anyhow::anyhow!("KVM queue full"))?;
                        }
                    }
                    _ => bail!("unknown KVM frame"),
                }
            }
            data = conn.read_datagram(), if host => {
                let data = data?;
                if data.len() == 8 && let Some(out) = &sink && mode(id,conn,&cfg,&network)==Mode::DormKvm {
                    let seq = u32::from_be_bytes(data[..4].try_into()?);
                    if seq.wrapping_sub(received) as i32 > 0 {
                        received = seq;
                        out.try_send(Msg::MouseMove { x: u16::from_be_bytes(data[4..6].try_into()?),
                            y: u16::from_be_bytes(data[6..].try_into()?) }).map_err(|_| anyhow::anyhow!("KVM queue full"))?;
                    }
                }
            }
            stream = conn.accept_uni() => {
                let mut stream = stream?;
                if let Some(c) = &clip {
                    let weak = Arc::downgrade(c);
                    let conn = conn.clone();
                    tokio::spawn(async move {
                        let mut tag = [0];
                        if stream.read_exact(&mut tag).await.is_ok() && tag[0] == crate::proto::STREAM_CLIPBOARD {
                            crate::clipsync::handle_incoming_stream(stream,Some(weak),conn).await;
                        }
                    });
                }
            }
            Some(msg) = outgoing.recv() => { wire = Some(control(msg)); }
            Some(msg) = rx.recv(), if !host => {
                if let Msg::MouseMove { x,y } = msg {
                    serial = serial.wrapping_add(1);
                    let mut bytes = serial.to_be_bytes().to_vec();
                    bytes.extend(x.to_be_bytes());
                    bytes.extend(y.to_be_bytes());
                    if conn.send_datagram(bytes.into()).is_err() { wire = Some(control(msg)); }
                } else { wire = Some(control(msg)); }
            }
        }
        let active = peer && local == Mode::DormKvm && mode(id, conn, &cfg, &network) == Mode::DormKvm;
        if active && capture.is_none() {
            let enabled = Arc::new(AtomicBool::new(true));
            capture = Some(Stop(enabled.clone()));
            if host {
                sink = Some(output(enabled));
            } else {
                let (tx, new_rx) = mpsc::channel(128);
                rx = new_rx;
                let edge = cfg.kvm_edge;
                let sender = tx;
                std::thread::spawn(move || {
                    let mut state = Capture {
                        tx: sender,
                        enabled: enabled.clone(),
                        remote: false,
                        edge,
                        x: 0,
                        y: 0,
                        width: 2,
                        height: 2,
                    };
                    if let Err(e) = native::capture(&mut state) {
                        eprintln!("KVM capture: {e:#}");
                    }
                    enabled.store(false, Ordering::Release);
                });
            }
            clip = ClipSync::start_clip(conn, offers.clone(), host, service).ok();
        } else if !active && capture.is_some() {
            capture = None;
            sink = None;
            clip = None;
            let (_tx, new_rx) = mpsc::channel(128);
            rx = new_rx;
        }
        if let Some(stop) = &capture {
            ensure!(stop.0.load(Ordering::Acquire), "KVM capture ended");
        }
        if let Some(data) = wire {
            let mut buf = vec![data.len() as u8];
            buf.extend(data);
            tokio::time::timeout(Duration::from_millis(500), send.write_all(&buf)).await??;
        }
    }
    Ok(())
}

fn control(msg: Msg) -> Vec<u8> {
    let mut data = vec![2];
    data.extend(msg.encode());
    data
}

async fn packet(recv: &mut RecvStream) -> Result<Vec<u8>> {
    let mut n = [0u8; 1];
    recv.read_exact(&mut n).await?;
    ensure!((1..=64).contains(&n[0]), "invalid KVM frame");
    let mut buf = vec![0; n[0] as usize];
    recv.read_exact(&mut buf).await?;
    Ok(buf)
}

#[cfg(all(test, win_mac_desktop))]
mod tests {
    use super::*;

    #[test]
    fn kvm_network_local_matches_private_v4_and_same_v6_prefix() {
        let addr = "2001:db8:1:2::1".parse::<std::net::Ipv6Addr>().unwrap();
        let mut network = Network {
            allowed: true,
            prefixes: vec![(u128::from(addr), 64)],
        };
        let cases = [
            ("10.0.0.1", true),
            ("172.16.42.1", true),
            ("192.168.1.1", true),
            ("169.254.1.2", true),
            ("8.8.8.8", false),
            ("fe80::1", true),
            ("2001:db8:1:2:ffff::2", true),
            ("2001:db8:1:3::1", false),
        ];
        for (ip, expected) in cases {
            assert_eq!(network.local(ip.parse().unwrap()), expected, "{ip}");
        }
        network.allowed = false;
        for (ip, _) in cases {
            assert!(!network.local(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn capture_crosses_each_edge_and_returns_through_the_opposite_edge() {
        for (edge, (x, y), (dx, dy), entry) in [
            (Edge::Left, (0, 40), (-1, 0), (99, 40)),
            (Edge::Right, (100, 40), (1, 0), (1, 40)),
            (Edge::Top, (50, 0), (0, -1), (50, 79)),
            (Edge::Bottom, (50, 80), (0, 1), (50, 1)),
        ] {
            let (tx, mut rx) = mpsc::channel(8);
            let mut capture = Capture {
                tx,
                enabled: Arc::new(AtomicBool::new(true)),
                remote: false,
                edge,
                x: 0,
                y: 0,
                width: 101,
                height: 81,
            };
            assert!(!capture.motion(50, 40, dx, dy), "{edge:?}");
            assert!(!capture.motion(x, y, -dx, -dy), "{edge:?}");
            assert!(rx.is_empty());

            assert!(capture.motion(x, y, dx, dy), "{edge:?}");
            assert!(capture.remote);
            assert_eq!((capture.x, capture.y), entry);
            assert_eq!(rx.try_recv().unwrap(), Msg::ReleaseAll);
            assert_eq!(
                rx.try_recv().unwrap(),
                Msg::MouseMove {
                    x: (entry.0 * 65535 / 100) as u16,
                    y: (entry.1 * 65535 / 80) as u16,
                }
            );

            // Reaching the remote boundary is still remote. Crossing it hands input back.
            assert!(capture.motion(x, y, -dx, -dy));
            assert!(matches!(rx.try_recv(), Ok(Msg::MouseMove { .. })));
            assert!(!capture.motion(x, y, -dx, -dy), "{edge:?}");
            assert!(!capture.remote);
            assert_eq!(rx.try_recv().unwrap(), Msg::ReleaseAll);
            assert!(rx.is_empty());
        }
    }
}
