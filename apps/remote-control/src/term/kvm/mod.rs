//! Dedicated, explicitly admitted terminal connection. No desktop pipeline.
use super::{client, protocol};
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
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};
mod daemon;
use daemon::Runtime;
#[allow(unused_imports)]
pub(crate) use daemon::{RuntimePhase, RuntimeSnapshot, status_snapshot};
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
    async fn refresh(cfg: &Config) -> Result<Self> {
        let cfg = cfg.clone();
        Ok(tokio::time::timeout(
            Duration::from_millis(900),
            tokio::task::spawn_blocking(move || Self::snapshot(&cfg)),
        )
        .await??)
    }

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
            native::release();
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
            native::release();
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
    if !cfg.kvm_enabled {
        return Ok(());
    }
    // Resolve a name only once. A retry must never switch to a different peer.
    let (id, _) = client::find(device)?;
    crate::runtime()?.block_on(daemon::maintain(id))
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
    if !Config::load(key)?.kvm_enabled {
        conn.close(crate::net::CLOSE_DENIED.into(), b"KVM disabled");
        return Ok(());
    }
    let mut runtime = Runtime::new(id);
    protocol::write_frame(&mut send, protocol::READY, rc_proto::extensions::KVM_READY).await?;
    run(&mut runtime, conn, send, recv, key, true, service).await?;
    Ok(())
}

struct Stop(Arc<AtomicBool>);
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

// Each activation owns its channels. A delayed event from before a desktop
// handoff cannot be delivered to the next hook, injector or clipboard.
struct Active {
    stop: Stop,
    worker: std::thread::JoinHandle<Result<()>>,
    sink: Option<mpsc::Sender<Msg>>,
    input: Option<mpsc::Receiver<Msg>>,
    clip: Option<Arc<ClipSync>>,
    outgoing: mpsc::UnboundedReceiver<Msg>,
    transfers: tokio::task::JoinSet<()>,
}

impl Active {
    fn start(conn: &Connection, edge: Edge, host: bool, service: bool, peer_rtf: bool) -> Result<Self> {
        let enabled = Arc::new(AtomicBool::new(true));
        let stop = Stop(enabled.clone());
        let (tx, mut rx) = mpsc::channel(128);
        let (worker, sink, input) = if host {
            // Keep the injector on one native thread (Win32 handles are thread local).
            let worker = std::thread::Builder::new().name("kvm-output".into()).spawn(move || {
                let mut out = Output(native::injector());
                out.flush();
                while let Some(msg) = rx.blocking_recv() {
                    if !enabled.load(Ordering::Acquire) {
                        break;
                    }
                    out.apply(msg);
                }
                Ok(())
            })?;
            (worker, Some(tx), None)
        } else {
            let worker = std::thread::Builder::new().name("kvm-hook".into()).spawn(move || {
                native::capture(&mut Capture {
                    tx,
                    enabled,
                    remote: false,
                    edge,
                    x: 0,
                    y: 0,
                    width: 2,
                    height: 2,
                })
            })?;
            (worker, None, Some(rx))
        };
        let (offers, outgoing) = mpsc::unbounded_channel();
        let clip = ClipSync::start_clip(conn, offers, host, service).ok();
        if peer_rtf && let Some(c) = &clip {
            c.on_offer(0);
        }
        Ok(Self {
            stop,
            worker,
            sink,
            input,
            clip,
            outgoing,
            transfers: Default::default(),
        })
    }

    async fn next(&mut self) -> Option<Msg> {
        tokio::select! {
            Some(msg) = self.outgoing.recv() => Some(msg),
            Some(msg) = async { self.input.as_mut()?.recv().await } => Some(msg),
            else => None,
        }
    }

    fn receive_clipboard(&mut self, conn: &Connection, mut stream: RecvStream) {
        let Some(clip) = &self.clip else { return };
        let weak = Arc::downgrade(clip);
        let conn = conn.clone();
        while self.transfers.try_join_next().is_some() {}
        self.transfers.spawn(async move {
            let mut tag = [0];
            if stream.read_exact(&mut tag).await.is_ok() && tag[0] == crate::proto::STREAM_CLIPBOARD {
                crate::clipsync::handle_incoming_stream(stream, Some(weak), conn).await;
            }
        });
    }

    async fn shutdown(mut self) -> Result<()> {
        drop(self.stop);
        drop(self.sink); // wake blocking_recv
        drop(self.input);
        self.transfers.shutdown().await;
        drop(self.clip);
        tokio::task::spawn_blocking(move || self.worker.join())
            .await?
            .map_err(|_| anyhow::anyhow!("KVM worker panicked"))?
    }
}

enum SessionEnd {
    Disabled,
    Disconnected,
}

async fn run(
    runtime: &mut Runtime,
    conn: &Connection,
    send: SendStream,
    recv: RecvStream,
    key: &Path,
    host: bool,
    service: bool,
) -> Result<SessionEnd> {
    let mut session = Session {
        runtime,
        conn,
        host,
        service,
        active: None,
    };
    let result = session.exchange(send, recv, key).await;
    // This also covers read/write errors, heartbeat timeouts and a failed reload.
    session.deactivate().await?;
    result
}

struct Session<'a> {
    runtime: &'a mut Runtime,
    conn: &'a Connection,
    host: bool,
    service: bool,
    active: Option<Active>,
}

impl Session<'_> {
    async fn deactivate(&mut self) -> Result<()> {
        if let Some(active) = self.active.take() {
            active.shutdown().await?;
        }
        Ok(())
    }

    async fn exchange(&mut self, mut send: SendStream, mut recv: RecvStream, key: &Path) -> Result<SessionEnd> {
        let id = self.runtime.id;
        let conn = self.conn;
        let mut cfg = Config::load(key)?;
        if !cfg.kvm_enabled {
            conn.close(crate::net::CLOSE_DENIED.into(), b"KVM disabled");
            return Ok(SessionEnd::Disabled);
        }
        let mut network = Network::refresh(&cfg).await?;
        let mut video = VIDEO.subscribe();
        let mut timer = tokio::time::interval(Duration::from_millis(250));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut tick = 0u32;
        let mut local = Mode::Standby;
        let mut peer = false;
        let mut peer_paused = false;
        // Capability belongs to this connection, even across desktop handoffs.
        let mut peer_rtf = false;
        let mut last = Instant::now();
        let mut off_lan = None;
        let mut serial = 0u32;
        let mut received = 0u32;
        // Keep partial reads across select iterations.
        let mut read = Box::pin(packet(&mut recv));
        loop {
            let mut heartbeat = false;
            let mut outgoing = None;
            let mut incoming = None;
            tokio::select! {
                _ = conn.closed() => return Ok(SessionEnd::Disconnected),
                _ = video.changed() => heartbeat = true,
                _ = timer.tick() => {
                    tick = tick.wrapping_add(1);
                    if tick % 4 == 0 {
                        cfg = Config::load(key)?;
                        if !cfg.kvm_enabled {
                            conn.close(crate::net::CLOSE_DENIED.into(), b"KVM disabled");
                            return Ok(SessionEnd::Disabled);
                        }
                        if !cfg.dorm_gateway_macs.is_empty() || !cfg.dorm_ssids.is_empty()
                            || crate::net::direct_addr(conn).is_some_and(|addr| addr.is_ipv6()) {
                            network = Network::refresh(&cfg).await?;
                        } else { network.allowed = true; }
                    }
                    ensure!(last.elapsed() < Duration::from_secs(2), "KVM heartbeat timeout");
                    heartbeat = true;
                }
                result = &mut read => {
                    let data = result?;
                    drop(read);
                    read = Box::pin(packet(&mut recv));
                    match data.as_slice() {
                        [state @ 0..=1] => {
                            peer = *state == 1;
                            self.runtime.heartbeat();
                            last = Instant::now();
                        }
                        [2, payload @ ..] => match decode_control(payload)? {
                            Msg::Paused { on } => peer_paused = on,
                            Msg::ClipOffer { seq, .. } => {
                                peer_rtf |= seq == 0;
                                if let Some(c) = self.active.as_ref().and_then(|a| a.clip.as_ref()) {
                                    c.on_offer(seq);
                                }
                            }
                            msg => incoming = Some(msg),
                        },
                        _ => bail!("unknown KVM frame"),
                    }
                }
                data = conn.read_datagram(), if self.host => {
                    let data = data?;
                    if data.len() == 8 {
                        let seq = u32::from_be_bytes(data[..4].try_into()?);
                        if seq.wrapping_sub(received) as i32 > 0 {
                            received = seq;
                            incoming = Some(Msg::MouseMove { x: u16::from_be_bytes(data[4..6].try_into()?),
                                y: u16::from_be_bytes(data[6..].try_into()?) });
                        }
                    }
                }
                stream = conn.accept_uni() => {
                    let stream = stream?;
                    if let Some(active) = &mut self.active {
                        active.receive_clipboard(conn, stream);
                    }
                }
                Some(msg) = async { self.active.as_mut()?.next().await } => outgoing = Some(msg),
            }
            let current = mode(id, conn, &cfg, &network);
            let paused = current == Mode::RemoteDesktop;
            let phase = if paused || peer_paused {
                RuntimePhase::PausedByDesktop
            } else if current == Mode::DormKvm && peer {
                RuntimePhase::DormKvm
            } else {
                RuntimePhase::Standby
            };
            if phase != RuntimePhase::DormKvm {
                self.deactivate().await?;
            } else if let Some(active) = &self.active {
                ensure!(
                    active.stop.0.load(Ordering::Acquire) && !active.worker.is_finished(),
                    "KVM capture ended"
                );
                if let (Some(out), Some(msg)) = (&active.sink, incoming) {
                    out.try_send(msg).map_err(|_| anyhow::anyhow!("KVM queue full"))?;
                }
            } else {
                self.active = Some(Active::start(conn, cfg.kvm_edge, self.host, self.service, peer_rtf)?);
            }
            self.runtime.set(phase);

            // A QUIC connection may survive a Wi-Fi change on a relay. Allow
            // time for direct path selection, but never keep polling it there.
            if current == Mode::Standby
                && !crate::net::direct_addr(conn).is_some_and(|a| network.local(a.ip().to_canonical()))
            {
                if off_lan.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(2) {
                    return Ok(SessionEnd::Disconnected);
                }
            } else {
                off_lan = None;
            }

            if heartbeat || current != local {
                write_packet(&mut send, &[u8::from(current == Mode::DormKvm)]).await?;
                // v1 peers still see a normal zero heartbeat during desktop use.
                if paused != (local == Mode::RemoteDesktop) {
                    write_packet(&mut send, &control(Msg::Paused { on: paused })).await?;
                }
                local = current;
            }
            if let Some(msg) = outgoing
                && self.active.is_some()
            {
                if let Msg::MouseMove { x, y } = msg {
                    serial = serial.wrapping_add(1);
                    let mut bytes = serial.to_be_bytes().to_vec();
                    bytes.extend(x.to_be_bytes());
                    bytes.extend(y.to_be_bytes());
                    if conn.send_datagram(bytes.into()).is_ok() {
                        continue;
                    }
                }
                write_packet(&mut send, &control(msg)).await?;
            }
        }
    }
}

async fn write_packet(send: &mut SendStream, data: &[u8]) -> Result<()> {
    let mut buf = vec![data.len() as u8];
    buf.extend(data);
    tokio::time::timeout(Duration::from_millis(500), send.write_all(&buf)).await??;
    Ok(())
}

fn control(msg: Msg) -> Vec<u8> {
    // KVM already frames the packet. The v1 reader expects the message tag
    // immediately after the control byte, without Msg::encode's u32 length.
    let mut data = vec![2];
    data.extend_from_slice(&msg.encode()[4..]);
    data
}

fn decode_control(payload: &[u8]) -> Result<Msg> {
    // Older v1 writers included the inner length. Zero is not a message tag.
    if let [0, 0, 0, length, body @ ..] = payload {
        ensure!(usize::from(*length) == body.len(), "invalid KVM control length");
        return Msg::decode(body);
    }
    Msg::decode(payload)
}

async fn packet(recv: &mut RecvStream) -> Result<Vec<u8>> {
    let mut n = [0u8; 1];
    recv.read_exact(&mut n).await?;
    ensure!((1..=64).contains(&n[0]), "invalid KVM frame");
    let mut buf = vec![0; n[0] as usize];
    recv.read_exact(&mut buf).await?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kvm_controls_round_trip_with_both_v1_frame_layouts() {
        for msg in [
            Msg::ClipOffer {
                seq: 0,
                seen: 0,
                format: 4,
                bytes: 0,
            },
            Msg::Paused { on: true },
            Msg::ReleaseAll,
            Msg::Key {
                scan: 0xe01d,
                down: false,
            },
            Msg::MouseMove { x: 0, y: u16::MAX },
        ] {
            let packet = control(msg.clone());
            assert_eq!(packet[0], 2);
            assert_eq!(Msg::decode(&packet[1..]).unwrap(), msg);
            assert_eq!(decode_control(&packet[1..]).unwrap(), msg);
            assert_eq!(decode_control(&msg.encode()).unwrap(), msg);
        }
        assert!(decode_control(&[0, 0, 0, 2, 6]).is_err());
    }
}
