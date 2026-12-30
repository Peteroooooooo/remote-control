//! Host side of the video stream: projects native QUIC BBRv3 wire bandwidth
//! directly into encoder targets, selects forward-loss FEC, delivers recovery
//! keyframes on `STREAM_KEYFRAME`, and hands datagram shards straight to QUIC.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use bytes::Bytes;
use iroh::endpoint::{Connection, PathId};
use rc_stream::{
    fec::{FrameEncoder, ShardLayout},
    ledger::{AUDIO_CTRL_RESERVE_BPS, FecTracker, MIN_ENCODER_BPS, PLAYOUT_BUDGET, playout_bytes},
    wire::{self, Report, Resend, ShardHeader, T_REPORT, T_RESEND},
};
use tokio::task::AbortHandle;

use crate::{
    net::{self, SEND_BUFFER},
    proto::{HostStats, KeyframeStreamHeader, STREAM_KEYFRAME},
    stats::percentile,
};

const FRAME_DEADLINE: Duration = Duration::from_millis(250);
const MAX_DATAGRAM: usize = 1400;
const MIN_PAYLOAD_BYTES: usize = 512;
const INITIAL_WIRE_CAP_BPS: u64 = 1_800_000;
const BW_REFRESH_MIN: Duration = Duration::from_millis(25);
const PATH_LOSS_WINDOW: Duration = Duration::from_millis(500);
const PATH_LOSS_MIN_PKTS: u64 = 20;
const RESEND_KEEP: Duration = Duration::from_secs(2);
const RESEND_KEEP_BYTES: usize = 16 << 20;

/// Whether to hand the encoder a new bitrate now. Dynamic encoders (`!expensive`)
/// apply large drops (>20%) or jumps (>25%) immediately and debounce routine >10%
/// adjustments by 300 ms. Encoders that rekey or rebuild on rate changes (`expensive`)
/// wait at least 2 s and require a >25% change.
pub(crate) fn should_change(current: u32, wanted: u32, since_last: Duration, expensive: bool) -> bool {
    let cur = u64::from(current.max(1));
    let tgt = u64::from(wanted);
    let diff = tgt.abs_diff(cur);
    if !expensive {
        if tgt * 100 < cur * 80 || tgt * 4 > cur * 5 {
            return true;
        }
        return since_last >= Duration::from_millis(300) && diff * 100 > cur * 10;
    }
    since_last >= Duration::from_secs(2) && diff * 100 > cur * 25
}

/// Odd generations block output. Work begun before a privacy switch never becomes valid again.
#[derive(Default)]
pub struct OutputFence {
    generation: AtomicU64,
    pending: AtomicU64,
    closed: AtomicBool,
}

/// While queued, privacy enable owns an independent hold. Resuming an older
/// topology operation changes the generation, never the queued hold count.
pub(crate) struct PrivacyHold(Arc<OutputFence>);

impl Drop for PrivacyHold {
    fn drop(&mut self) { self.0.pending.fetch_sub(1, Ordering::Release); }
}

impl OutputFence {
    pub(crate) fn hold(self: &Arc<Self>) -> PrivacyHold {
        self.pending.fetch_add(1, Ordering::AcqRel);
        PrivacyHold(self.clone())
    }
    pub fn generation(&self) -> u64 { self.generation.load(Ordering::Acquire) }
    pub(crate) fn close(&self) { self.closed.store(true, Ordering::Release); }
    pub fn is_closed(&self) -> bool { self.closed.load(Ordering::Acquire) }
    pub fn permits(&self, generation: u64) -> bool {
        generation & 1 == 0 && self.pending.load(Ordering::Acquire) == 0
            && !self.closed.load(Ordering::Acquire) && self.generation() == generation
    }
    pub fn block(&self) -> bool { self.generation.fetch_or(1, Ordering::AcqRel) & 1 == 0 }
    pub fn block_generation(&self, generation: u64) -> Option<u64> {
        let blocked = generation.wrapping_add(1);
        (generation & 1 == 0 && self.generation.compare_exchange(
            generation, blocked, Ordering::AcqRel, Ordering::Acquire,
        ).is_ok()).then_some(blocked)
    }
    pub fn resume(&self) { self.generation.fetch_add(1, Ordering::Release); }
    pub fn resume_verified(&self, blocked: u64, verified: bool) -> bool {
        verified && blocked & 1 != 0 && self.generation.compare_exchange(
            blocked, blocked.wrapping_add(1), Ordering::Release, Ordering::Relaxed,
        ).is_ok()
    }
}

/// Codec changes are ordered within one authenticated stream. Zero is the
/// initial Hello; never exceed capabilities negotiated there.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CodecPreference {
    pub epoch: u32,
    hevc: bool,
    yuv444: bool,
}

impl CodecPreference {
    pub fn update(&mut self, hevc: bool, yuv444: bool, epoch: u32) -> bool {
        if epoch <= self.epoch { return false; }
        *self = Self { epoch, hevc, yuv444: hevc && yuv444 };
        true
    }

    pub fn allowed(self, hevc: bool, yuv444: bool) -> (bool, bool) {
        let h = hevc && (self.epoch == 0 || self.hevc);
        (h, h && yuv444 && (self.epoch == 0 || self.yuv444))
    }
}

pub enum Plan {
    Skip,
    /// Encode it. `chosen` is the target bitrate.
    Encode { chosen: u32 },
}

#[derive(Default)]
struct Second {
    sent: u64,
    skipped: u64,
    bytes: u64,
    host_us: Vec<f64>,
    encode_us: Vec<f64>,
    size_ratio: Vec<f64>,
    queued_max: usize,
    big: Vec<(usize, usize, bool)>,
    resend_requests: u64,
    resent_shards: u64,
}

/// Contiguous FEC shard slab shared with the resend cache.
#[derive(Clone)]
struct PacketSlab {
    slab: Bytes,
    pkt_len: usize,
    count: usize,
}

impl PacketSlab {
    fn new(slab: Bytes, pkt_len: usize) -> Self {
        let count = if pkt_len == 0 { 0 } else { slab.len() / pkt_len };
        Self { slab, pkt_len, count }
    }

    fn len(&self) -> usize { self.count }
    fn byte_len(&self) -> usize { self.slab.len() }

    fn slice_at(&self, i: usize) -> Option<&[u8]> {
        if i >= self.count { return None; }
        let start = i * self.pkt_len;
        Some(&self.slab[start..start + self.pkt_len])
    }

    fn packet(&self, i: usize) -> Option<Bytes> {
        if i >= self.count { return None; }
        let start = i * self.pkt_len;
        Some(self.slab.slice(start..start + self.pkt_len))
    }
}

struct SentEntry {
    frame: u32,
    sent_at: Instant,
    deadline: Instant,
    resent: bool,
    packets: PacketSlab,
}

/// Recent frames cached for bounded single-round selective retransmission.
#[derive(Default)]
struct Sent {
    generation: u64,
    frames: VecDeque<SentEntry>,
    bytes: usize,
}

impl Sent {
    fn add(&mut self, generation: u64, frame: u32, now: Instant, deadline: Instant, packets: PacketSlab) {
        if self.generation != generation { *self = Self { generation, ..Self::default() }; }
        self.bytes += packets.byte_len();
        self.frames.push_back(SentEntry {
            frame, sent_at: now, deadline, resent: false, packets,
        });
        while let Some(front) = self.frames.front()
            && (now.duration_since(front.sent_at) > RESEND_KEEP || self.bytes > RESEND_KEEP_BYTES)
        {
            self.bytes -= front.packets.byte_len();
            self.frames.pop_front();
        }
    }

    fn entry_mut(&mut self, frame: u32) -> Option<&mut SentEntry> {
        self.frames.iter_mut().rev().find(|e| e.frame == frame)
    }
}

impl SentEntry {
    fn data_count(&self) -> usize {
        self.packets.slice_at(0).and_then(ShardHeader::parse)
            .map_or(0, |(h, _)| usize::from(h.data).min(self.packets.len()))
    }

    fn wanted_bytes(&self, r: &Resend) -> usize {
        let count = if r.shards.is_empty() {
            self.data_count()
        } else {
            r.shards.iter().filter(|&&i| usize::from(i) < self.packets.len()).count()
        };
        count * self.packets.pkt_len
    }

    fn wanted(&self, r: &Resend) -> Vec<Bytes> {
        let pick = |p: &[u8]| Bytes::from(wire::resent_shard(p));
        if r.shards.is_empty() {
            (0..self.data_count()).filter_map(|i| self.packets.slice_at(i)).map(pick).collect()
        } else {
            r.shards.iter().filter_map(|&i| self.packets.slice_at(i as usize)).map(pick).collect()
        }
    }
}

struct State {
    fec: FecTracker,
    max_bps: u64,
    last_bw_bps: u64,
    last_bw_poll: Instant,
    frame: u32,
    sec: Second,
    /// Layer 2 recovery state: latest requested epoch, whether a `STREAM_KEYFRAME` send is
    /// still pending for it, and abort handle for cancelling a stale send task.
    recovery_epoch: u32,
    recovery_pending: bool,
    recovery_in_flight: bool,
    recovery_abort: Option<AbortHandle>,
    red_ctrl: crate::audio::red::RedLevelCtrl,
    started_at: Instant,
    last_path_loss: Option<(PathId, u64, u64, Instant)>,
}

impl State {
    fn effective_bps(&self, now: Instant) -> u64 {
        let (fec_k, fec_n) = self.fec.codec_share(now);
        let avail = self.last_bw_bps.saturating_sub(AUDIO_CTRL_RESERVE_BPS);
        let target = (u128::from(avail) * 95 / 100 * u128::from(fec_k) / u128::from(fec_n.max(1))) as u64;
        let floor = MIN_ENCODER_BPS.min(self.max_bps);
        target.clamp(floor, self.max_bps)
    }

    fn clamp_bw(&self, native_bps: u64) -> u64 {
        let floor = MIN_ENCODER_BPS.min(self.max_bps);
        let wire_cap = self.max_bps.saturating_mul(2);
        native_bps.clamp(floor, wire_cap)
    }

    fn seed_initial_bw(&mut self, selected_bw: Option<u64>) {
        self.last_bw_bps = match selected_bw.filter(|&bw| bw > 0) {
            Some(bw) => self.clamp_bw(bw),
            None => self.max_bps.min(INITIAL_WIRE_CAP_BPS),
        };
    }

    fn snap_bw(&mut self, native_bps: u64, now: Instant) {
        self.last_bw_bps = self.clamp_bw(native_bps);
        self.last_bw_poll = now;
    }
}

pub struct VideoTx {
    output: Arc<OutputFence>,
    conn: Connection,
    rt: tokio::runtime::Handle,
    st: Arc<Mutex<State>>,
    encoder: Mutex<FrameEncoder>,
    sent: Mutex<Sent>,
    fps: Arc<AtomicU32>,
    want_key: Arc<AtomicBool>,
    pub paused: AtomicBool,
    audio_red_level: Arc<AtomicU8>,
    /// Value-preserving signal flipped to `true` as soon as the first frame is
    /// accepted (`send_replace` retains the value even before any subscriber
    /// attaches).
    first_frame_tx: tokio::sync::watch::Sender<bool>,
}

pub(crate) enum SubmitOutcome {
    Accepted(u32),
    Rejected,
}

impl VideoTx {
    pub fn start(conn: Connection, fps: u32, max_bps: f64, want_key: Arc<AtomicBool>, output: Arc<OutputFence>) -> Arc<Self> {
        let fps = Arc::new(AtomicU32::new(fps.max(1)));
        let audio_red_level = Arc::new(AtomicU8::new(0));
        let (first_frame_tx, _) = tokio::sync::watch::channel(false);
        let now = Instant::now();
        let max_u64 = (max_bps.max(MIN_ENCODER_BPS as f64)) as u64;
        let init_bps = max_u64.min(INITIAL_WIRE_CAP_BPS);
        let tx = Arc::new(VideoTx {
            output,
            conn,
            rt: tokio::runtime::Handle::current(),
            st: Arc::new(Mutex::new(State {
                fec: FecTracker::new(),
                max_bps: max_u64,
                last_bw_bps: init_bps,
                last_bw_poll: now.checked_sub(BW_REFRESH_MIN).unwrap_or(now),
                frame: 0,
                sec: Second::default(),
                recovery_epoch: 0,
                recovery_pending: false,
                recovery_in_flight: false,
                recovery_abort: None,
                red_ctrl: crate::audio::red::RedLevelCtrl::new(),
                started_at: now,
                last_path_loss: None,
            })),
            encoder: Mutex::new(FrameEncoder::new()),
            sent: Mutex::new(Sent::default()),
            fps,
            want_key,
            paused: AtomicBool::new(false),
            audio_red_level,
            first_frame_tx,
        });
        tokio::spawn(tx.clone().read_feedback());
        tx
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn configure(&self, fps: u32, max_bps: f64) {
        self.fps.store(fps.max(1), Ordering::Relaxed);
        let max_u64 = (max_bps.max(MIN_ENCODER_BPS as f64)) as u64;
        let mut s = self.st.lock().unwrap();
        s.max_bps = max_u64;
        if s.frame == 0 {
            s.seed_initial_bw(net::selected_path_bw(&self.conn));
        } else {
            s.last_bw_bps = s.last_bw_bps.min(max_u64.saturating_mul(2));
        }
    }

    /// Viewer requested one reliable recovery keyframe for `epoch` (`0` = plain rekey without epoch advance).
    /// Returns `true` if a new keyframe was armed.
    pub fn on_need_key(&self, epoch: u32) -> bool {
        if epoch == 0 {
            self.want_key.store(true, Ordering::Release);
            return true;
        }
        let mut s = self.st.lock().unwrap();
        if epoch < s.recovery_epoch {
            return false;
        }
        if epoch > s.recovery_epoch {
            s.recovery_epoch = epoch;
            s.recovery_pending = true;
            s.recovery_in_flight = false;
            if let Some(abort) = s.recovery_abort.take() {
                abort.abort();
            }
            self.want_key.store(true, Ordering::Release);
            true
        } else if s.recovery_pending {
            self.want_key.store(true, Ordering::Release);
            true
        } else {
            false
        }
    }

    fn queued_bytes(&self) -> usize {
        transport_queued(self.conn.datagram_send_buffer_space())
    }

    pub fn bitrate(&self) -> f64 {
        self.st.lock().unwrap().effective_bps(Instant::now()) as f64
    }

    pub fn plan(&self) -> Plan {
        let now = Instant::now();
        let fps = self.fps.load(Ordering::Relaxed).max(1);
        let queued = self.queued_bytes();
        let mut s = self.st.lock().unwrap();
        s.sec.queued_max = s.sec.queued_max.max(queued);

        if now.saturating_duration_since(s.last_bw_poll) >= BW_REFRESH_MIN {
            let (bw, _, _) = net::pacing_path(&self.conn);
            if let Some(bw) = bw
                && bw > 0
            {
                s.snap_bw(bw, now);
            } else {
                s.last_bw_poll = now;
            }
        }

        let chosen = s.effective_bps(now).min(u32::MAX as u64) as u32;
        // One recovery IDR is needed on STREAM_KEYFRAME for the active recovery epoch.
        // STREAM_KEYFRAME is a priority-50 reliable stream that bypasses stale dead-epoch datagrams.
        // Bound the recovery IDR by Little's Law (cwnd / rtt) on the selected path so a sudden
        // bandwidth cliff does not encode a 25+ Mbps IDR while BBR's max_bw window ages out.
        if s.recovery_pending {
            self.want_key.store(true, Ordering::Release);
            let live_cap = self.conn.paths().iter()
                .find(|p| p.is_selected())
                .map(|p| p.stats())
                .filter(|st| st.cwnd > 0 && !st.rtt.is_zero())
                .map(|st| (u128::from(st.cwnd) * 8 * 1_000_000 / st.rtt.as_micros().max(1)) as u64);
            let floor = MIN_ENCODER_BPS.min(s.max_bps);
            let chosen = live_cap
                .map_or(chosen, |cap| u64::from(chosen).min(cap).clamp(floor, s.max_bps) as u32);
            return Plan::Encode { chosen };
        }

        // While STREAM_KEYFRAME is in flight, skip encoding successor P-frames until
        // send.stopped().await confirms delivery so K+1 never races ahead of the IDR.
        if s.recovery_in_flight {
            s.sec.skipped += 1;
            return Plan::Skip;
        }

        // Gate frames against real QUIC datagram backlog BEFORE encoding:
        // skipping before encode preserves the encoder reference chain with zero keyframes,
        // and capping datagram keyframes keeps the shared QUIC send buffer from starving control Msg::Pong.
        if queued > 0 {
            let max = self.conn.max_datagram_size().unwrap_or(1200).min(MAX_DATAGRAM);
            if self.want_key.load(Ordering::Relaxed) {
                let kf_cap = playout_bytes(s.last_bw_bps, Duration::from_millis(200), max)
                    .min(SEND_BUFFER / 4);
                if queued >= kf_cap {
                    s.sec.skipped += 1;
                    return Plan::Skip;
                }
            } else {
                let (fec_k, fec_n) = s.fec.codec_share(now);
                let expected_payload = ((u64::from(chosen) / (8 * u64::from(fps))) as usize).max(MIN_PAYLOAD_BYTES);
                let expected_wire = expected_payload.saturating_mul(fec_n as usize) / (fec_k as usize).max(1);
                let playout = playout_bytes(s.last_bw_bps, PLAYOUT_BUDGET, max);
                if p_frame_over_budget(queued, expected_wire, playout) {
                    s.sec.skipped += 1;
                    return Plan::Skip;
                }
            }
        }
        Plan::Encode { chosen }
    }

    pub fn submit(
        &self,
        generation: u64,
        header: crate::proto::FrameHeader,
        body: &[u8],
        budget: usize,
        host_us: u32,
        encode_us: u32,
    ) -> SubmitOutcome {
        if !self.output.permits(generation) || self.paused.load(Ordering::Relaxed) {
            // Encoder DPB already advanced past this frame; force next frame to be an IDR.
            self.want_key.store(true, Ordering::Release);
            return SubmitOutcome::Rejected;
        }
        let now = Instant::now();
        let max = self.conn.max_datagram_size().unwrap_or(1200).min(MAX_DATAGRAM);
        let is_key = header.key;
        let hdr = header.to_bytes();
        let payload_len = hdr.len() + body.len();

        // Check if this keyframe answers a Layer 2 NeedKey epoch via STREAM_KEYFRAME.
        let recovery_target = {
            let mut s = self.st.lock().unwrap();
            if is_key && s.recovery_pending {
                let f = s.frame;
                s.frame = s.frame.wrapping_add(1);
                let epoch = s.recovery_epoch;
                s.recovery_pending = false;
                s.recovery_in_flight = true;
                s.sec.sent += 1;
                s.sec.bytes += payload_len as u64;
                s.sec.host_us.push(host_us as f64);
                s.sec.encode_us.push(encode_us as f64);
                s.sec.size_ratio.push(payload_len as f64 / budget.max(1) as f64);
                Some((epoch, f))
            } else if !is_key && s.recovery_pending {
                self.want_key.store(true, Ordering::Release);
                return SubmitOutcome::Rejected;
            } else {
                None
            }
        };

        if let Some((epoch, f)) = recovery_target {
            let codec = if !header.hevc { 0 } else if header.yuv444 { 2 } else { 1 };
            let kf_hdr = KeyframeStreamHeader { epoch, codec, frame: f, len: payload_len as u32 };
            let mut payload = Vec::with_capacity(1 + KeyframeStreamHeader::SIZE + payload_len);
            payload.push(STREAM_KEYFRAME);
            payload.extend_from_slice(&kf_hdr.to_bytes());
            payload.extend_from_slice(&hdr);
            payload.extend_from_slice(body);
            let conn = self.conn.clone();
            let output = self.output.clone();
            let st = self.st.clone();
            let want_key = self.want_key.clone();
            let handle = self.rt.spawn(async move {
                let mut ok = false;
                if output.permits(generation)
                    && let Ok(mut send) = conn.open_uni().await
                {
                    let _ = send.set_priority(50);
                    if output.permits(generation)
                        && send.write_all(&payload).await.is_ok()
                        && send.finish().is_ok()
                        && matches!(send.stopped().await, Ok(None))
                    {
                        ok = true;
                    }
                }
                let mut s = st.lock().unwrap();
                if s.recovery_epoch == epoch {
                    s.recovery_in_flight = false;
                    if !ok {
                        s.recovery_pending = true;
                        s.recovery_abort = None;
                        want_key.store(true, Ordering::Release);
                    }
                }
            }).abort_handle();
            let mut s = self.st.lock().unwrap();
            if s.recovery_epoch == epoch {
                if let Some(old) = s.recovery_abort.replace(handle) {
                    old.abort();
                }
            } else {
                handle.abort();
            }
            if !*self.first_frame_tx.borrow() {
                let _ = self.first_frame_tx.send_replace(true);
            }
            return SubmitOutcome::Accepted(f);
        }

        // Ordinary datagram frame with forward-loss FEC (backlog admission ran pre-encode in plan()).
        let data_layout = ShardLayout::new(payload_len, max);
        let rtt_ms = net::selected_path_kind_rtt(&self.conn).1;
        let queued_now = self.queued_bytes();
        let (f, layout, bw_bps, max_bps) = {
            let mut s = self.st.lock().unwrap();
            let parity = s.fec.parity_for(data_layout.data_shards(), is_key, now);
            let f = s.frame;
            s.frame = s.frame.wrapping_add(1);
            (f, data_layout.with_parity(parity), s.last_bw_bps, s.max_bps)
        };

        let encoded = self.encoder.lock().unwrap().encode_frame_parts_with_layout(
            f, &hdr, body, layout,
        );
        let pkt_len = encoded.pkt_len;
        let packets = PacketSlab::new(Bytes::from(encoded.slab), pkt_len);
        let drain_bps = bw_bps.min(max_bps).max(MIN_ENCODER_BPS.min(max_bps));
        let wire_tx = Duration::from_secs_f64(
            (queued_now + packets.byte_len()) as f64 * 8.0 / drain_bps.max(MIN_ENCODER_BPS) as f64,
        );
        let rtx_window = FRAME_DEADLINE
            .max(Duration::from_secs_f64(rtt_ms.max(0.0) * 3.0 / 1000.0 + 0.08) + wire_tx)
            .min(Duration::from_secs(3));
        let deadline = now + rtx_window;

        let mut sent_shards = 0usize;
        for i in 0..packets.len() {
            if !self.output.permits(generation) { break; }
            let Some(p) = packets.packet(i) else { break };
            if self.conn.send_datagram(p).is_err() { break; }
            sent_shards += 1;
        }

        {
            let mut s = self.st.lock().unwrap();
            if sent_shards == 0 {
                s.sec.skipped += 1;
                self.want_key.store(true, Ordering::Release);
                return SubmitOutcome::Rejected;
            }
            s.sec.sent += 1;
            s.sec.bytes += payload_len as u64;
            s.sec.host_us.push(host_us as f64);
            s.sec.encode_us.push(encode_us as f64);
            let ratio = payload_len as f64 / budget.max(1) as f64;
            s.sec.size_ratio.push(ratio);
            if payload_len > 3 * budget {
                s.sec.big.push((payload_len, budget, is_key));
            }
        }

        self.sent.lock().unwrap().add(generation, f, now, deadline, packets);
        if !*self.first_frame_tx.borrow() {
            let _ = self.first_frame_tx.send_replace(true);
        }
        SubmitOutcome::Accepted(f)
    }

    /// Subscribes to the single value-preserving first-frame-accepted signal.
    pub fn subscribe_first_frame(&self) -> tokio::sync::watch::Receiver<bool> {
        self.first_frame_tx.subscribe()
    }

    pub fn take_stats(&self) -> HostStats {
        let now = Instant::now();
        let (pacing_bw, _, _) = net::pacing_path(&self.conn);
        let path_loss = net::selected_path_loss_stats(&self.conn);
        let (sec, rate) = {
            let mut s = self.st.lock().unwrap();
            if let Some(native_bps) = pacing_bw.filter(|&b| b > 0) {
                s.snap_bw(native_bps, now);
            }
            // Drive audio RED from selected QUIC path loss even when video is static (zero T_REPORTs).
            let now_ms = now.saturating_duration_since(s.started_at).as_millis() as u64;
            if let Some((pid, sent, lost)) = path_loss {
                match s.last_path_loss {
                    Some((prev_pid, _, _, _)) if prev_pid != pid => {
                        s.red_ctrl.on_path_change(now_ms);
                        s.last_path_loss = Some((pid, sent, lost, now));
                    }
                    Some((_, prev_sent, prev_lost, since)) => {
                        let d_sent = sent.saturating_sub(prev_sent);
                        let d_lost = lost.saturating_sub(prev_lost);
                        if now.saturating_duration_since(since) >= PATH_LOSS_WINDOW
                            && d_sent >= PATH_LOSS_MIN_PKTS
                        {
                            s.red_ctrl.on_report(
                                d_sent.min(u32::MAX as u64) as u32,
                                d_lost.min(u32::MAX as u64) as u32,
                                0,
                                now_ms,
                            );
                            s.last_path_loss = Some((pid, sent, lost, now));
                        }
                    }
                    None => {
                        s.last_path_loss = Some((pid, sent, lost, now));
                    }
                }
            }
            let red_lv = s.red_ctrl.tick(now_ms);
            self.audio_red_level.store(red_lv, Ordering::Relaxed);
            (std::mem::take(&mut s.sec), s.effective_bps(now) as f64)
        };
        let (cwnd, bw, lost, events) = net::path_congestion(&self.conn).unwrap_or_default();
        let big: Vec<String> = sec
            .big
            .iter()
            .map(|(b, budget, key)| format!("{}{}/{} KB", if *key { "key " } else { "" }, b / 1000, budget / 1000))
            .collect();
        crate::log!(
            "tx {} sent {} skipped, rate {:.1} Mbps, queue max {} KB, window {} KB, BBR estimate {:.1} Mbps, lost pkts {lost}, cc events {events}{}{}",
            sec.sent,
            sec.skipped,
            rate / 1e6,
            sec.queued_max / 1000,
            cwnd / 1000,
            bw.unwrap_or(0) as f64 / 1e6,
            if sec.resend_requests == 0 {
                String::new()
            } else {
                format!(", {} shards sent again for {} requests", sec.resent_shards, sec.resend_requests)
            },
            if big.is_empty() { String::new() } else { format!(", big frames: {}", big.join(", ")) },
        );
        let (path, rtt) = net::selected_path_kind_rtt(&self.conn);
        let path_rtt_us = (rtt * 1000.0) as u32;
        let due = (sec.sent + sec.skipped).max(1);
        HostStats {
            fps: sec.sent as u16,
            kbps: (sec.bytes * 8 / 1000) as u32,
            skipped_pm: (sec.skipped * 1000 / due) as u16,
            frame_rtt_p50_us: path_rtt_us,
            frame_rtt_p95_us: path_rtt_us,
            host_p50_us: percentile(&sec.host_us, 50.0) as u32,
            host_p95_us: percentile(&sec.host_us, 95.0) as u32,
            encode_p50_us: percentile(&sec.encode_us, 50.0) as u32,
            encode_p95_us: percentile(&sec.encode_us, 95.0) as u32,
            path: path.code(),
            path_rtt_us,
            rate_kbps: (rate / 1000.0) as u32,
            size_p50_pct: pct(percentile(&sec.size_ratio, 50.0)),
            size_max_pct: pct(sec.size_ratio.iter().copied().fold(0.0, f64::max)),
        }
    }

    pub fn audio_red_level(&self) -> Arc<AtomicU8> {
        self.audio_red_level.clone()
    }

    async fn read_feedback(self: Arc<Self>) {
        while let Ok(d) = self.conn.read_datagram().await {
            match d.first() {
                Some(&T_REPORT) => {
                    let Some(r) = Report::parse(&d) else { continue };
                    if r.shards_expected > 0 {
                        let now = Instant::now();
                        let queued = self.queued_bytes();
                        let mut s = self.st.lock().unwrap();
                        let playout = playout_bytes(s.last_bw_bps, PLAYOUT_BUDGET, MAX_DATAGRAM);
                        if queued <= playout {
                            s.fec.observe(r.shards_expected, r.shards_received, r.max_run, now);
                        }
                        let now_ms = now.saturating_duration_since(s.started_at).as_millis() as u64;
                        let lost = r.shards_expected.saturating_sub(r.shards_received);
                        s.red_ctrl.on_report(r.shards_expected, lost, r.max_run, now_ms);
                        self.audio_red_level.store(s.red_ctrl.level(), Ordering::Relaxed);
                    }
                }
                Some(&T_RESEND) => {
                    let Some(r) = Resend::parse(&d) else { continue };
                    let now = Instant::now();
                    let max = self.conn.max_datagram_size().unwrap_or(1200).min(MAX_DATAGRAM);
                    let rtt_ms = net::selected_path_kind_rtt(&self.conn).1;
                    let rtt = Duration::from_secs_f64(rtt_ms.max(1.0) / 1000.0);
                    let queued = self.queued_bytes();
                    let bw = {
                        let s = self.st.lock().unwrap();
                        s.last_bw_bps.min(s.max_bps).max(MIN_ENCODER_BPS.min(s.max_bps))
                    };
                    let rtx_budget = playout_bytes(bw, PLAYOUT_BUDGET.max(rtt).saturating_mul(2), max);
                    let (generation, again) = {
                        let mut sent = self.sent.lock().unwrap();
                        let generation = sent.generation;
                        if !self.output.permits(generation) { continue; }
                        let Some(entry) = sent.entry_mut(r.frame) else { continue };
                        let selected_bytes = entry.wanted_bytes(&r);
                        let admitted = !entry.resent
                            && selected_bytes > 0
                            && now < entry.deadline
                            && queued.saturating_add(selected_bytes) <= rtx_budget
                            && {
                                let avail = entry.deadline.duration_since(now).saturating_sub(rtt);
                                queued.saturating_add(selected_bytes) <= playout_bytes(bw, avail, 0)
                            };
                        if admitted {
                            entry.resent = true;
                        }
                        (generation, admitted.then(|| entry.wanted(&r)))
                    };
                    let Some(again) = again else { continue };
                    let mut resent_shards = 0u64;
                    for p in again {
                        if !self.output.permits(generation) { break; }
                        if self.conn.send_datagram(p).is_err() { break; }
                        resent_shards += 1;
                    }
                    if resent_shards > 0 {
                        let mut s = self.st.lock().unwrap();
                        s.sec.resend_requests += 1;
                        s.sec.resent_shards += resent_shards;
                    }
                }
                _ => {}
            }
        }
    }
}

/// Audio datagram backpressure guard: drop a fresh Opus datagram if the shared
/// QUIC datagram send queue already holds > 120ms of playout at current pacing bw.
pub(crate) fn audio_datagram_admitted(conn: &Connection, payload_len: usize) -> bool {
    let queued = transport_queued(conn.datagram_send_buffer_space());
    if queued == 0 {
        return true;
    }
    let (bw, _, _) = net::pacing_path(conn);
    let bw = bw.unwrap_or(MIN_ENCODER_BPS).max(MIN_ENCODER_BPS);
    let max_dgram = conn.max_datagram_size().unwrap_or(1200);
    let cap = playout_bytes(bw, Duration::from_millis(120), max_dgram).min(SEND_BUFFER / 4);
    queued.saturating_add(payload_len) <= cap
}

/// Cap existing backlog at 64 KiB; only the playout budget includes the new frame.
fn p_frame_over_budget(queued: usize, expected_wire: usize, playout: usize) -> bool {
    queued > 64 * 1024 || queued.saturating_add(expected_wire) > playout
}

/// noq-proto reserves space for one Datagram even when no payload is queued.
fn transport_queued(space: usize) -> usize {
    const EMPTY_SPACE: usize = SEND_BUFFER - size_of::<noq_proto::Datagram>();
    EMPTY_SPACE.saturating_sub(space)
}

fn pct(ratio: f64) -> u16 {
    if ratio.is_nan() { 0 } else { (ratio * 100.0).min(65535.0) as u16 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitrate_change_thresholds() {
        let change = |wanted, ms, expensive| {
            should_change(1000, wanted, Duration::from_millis(ms), expensive)
        };
        assert!(change(799, 0, false));
        assert!(!change(800, 299, false));
        assert!(change(800, 300, false));
        assert!(!change(1100, 300, false));
        assert!(change(1101, 300, false));
        assert!(!change(1250, 299, false));
        assert!(change(1250, 300, false));
        assert!(change(1251, 0, false));

        for wanted in [749, 1251] {
            assert!(!change(wanted, 1999, true));
            assert!(change(wanted, 2000, true));
        }
        assert!(!change(750, 2000, true));
        assert!(!change(1250, 2000, true));
    }

    #[test]
    fn fifo_resume_does_not_release_later_enable_or_revive_old_frames() {
        let out = Arc::new(OutputFence::default());
        let initial = out.generation();
        assert!(out.block());
        let one = out.hold();
        let two = out.hold();
        assert!(out.resume_verified(out.generation(), true));
        assert!(!out.permits(out.generation()));
        assert!(out.block());
        out.resume();
        drop(one);
        assert!(!out.permits(out.generation()));
        drop(two);
        assert!(!out.permits(initial));
        assert!(out.permits(out.generation()));
    }

    #[test]
    fn failed_enable_and_disconnect_stay_closed_after_queue_drops() {
        let out = Arc::new(OutputFence::default());
        let held = out.hold();
        assert!(out.block());
        assert!(!out.resume_verified(out.generation(), false));
        drop(held);
        assert!(!out.permits(out.generation()));
        let queued = out.hold();
        out.close();
        out.resume();
        drop(queued);
        assert!(!out.permits(out.generation()));
    }

    #[test]
    fn codec_refuses_stale_epochs_and_cannot_expand_hello() {
        let mut c = CodecPreference::default();
        assert_eq!(c.allowed(true, true), (true, true));
        assert!(c.update(false, true, 2));
        assert!(!c.update(true, true, 1));
        assert!(!c.update(true, true, 2));
        assert_eq!(c.allowed(true, true), (false, false));
        assert!(c.update(true, true, 3));
        assert_eq!(c.allowed(false, true), (false, false));
    }

    #[test]
    fn issue11_privacy_switch_never_revalidates_queued_output() {
        let fence = OutputFence::default();
        let old = fence.generation();
        fence.block();
        let blocked = fence.generation();
        assert!(!fence.permits(old) && !fence.permits(blocked));
        assert!(!fence.resume_verified(blocked, false));
        assert_eq!(fence.generation(), blocked);
        assert!(fence.resume_verified(blocked, true));
        assert!(!fence.permits(old) && !fence.permits(blocked) && fence.permits(fence.generation()));
        fence.block();
        assert!(!fence.resume_verified(blocked, true));
        assert!(!fence.permits(fence.generation()));
    }

    #[test]
    fn wanted_bytes_matches_materialized_resends() {
        let body = [0xab; 36];
        let layout = ShardLayout::new(body.len(), wire::SHARD_HDR + 16).with_parity(1);
        let encoded = FrameEncoder::new().encode_frame_parts_with_layout(7, &[], &body, layout);
        let now = Instant::now();
        let entry = SentEntry {
            frame: 7, sent_at: now, deadline: now, resent: false,
            packets: PacketSlab::new(Bytes::from(encoded.slab), encoded.pkt_len),
        };
        for (indices, expected) in [
            (&[][..], &[0, 1, 2][..]), (&[3, 0], &[3, 0]), (&[2, 4, 2], &[2, 2]), (&[4, u16::MAX], &[]),
        ] {
            let r = Resend { frame: 7, shards: indices.to_vec() };
            let packets = entry.wanted(&r);
            assert_eq!(entry.wanted_bytes(&r), packets.iter().map(Bytes::len).sum::<usize>());
            let order: Vec<_> = packets.iter().map(|p| ShardHeader::parse(p).unwrap().0.index).collect();
            assert_eq!(order, expected);
        }
    }

    #[test]
    fn p_frame_backlog_and_playout_have_separate_limits() {
        let lan = playout_bytes(20_000_000, PLAYOUT_BUDGET, MAX_DATAGRAM);
        let frame = 20_000_000 / (8 * 60);
        assert!(!p_frame_over_budget(30_000, frame, lan));
        assert!(!p_frame_over_budget(65_536, frame, lan));
        assert!(p_frame_over_budget(65_537, frame, lan));

        let weak = playout_bytes(6_000_000, PLAYOUT_BUDGET, MAX_DATAGRAM);
        let frame = 6_000_000 / (8 * 60);
        assert!(!p_frame_over_budget(40_000, frame, weak));
        assert!(p_frame_over_budget(40_001, frame, weak));
    }

    #[test]
    fn transport_queue_counts_payload_only() {
        let empty = SEND_BUFFER - size_of::<noq_proto::Datagram>();
        let threshold = MAX_DATAGRAM * 4;
        for bytes in [0, 1, MAX_DATAGRAM, threshold - 1, threshold, threshold + 1, empty - 1, empty] {
            assert_eq!(transport_queued(empty - bytes), bytes);
        }
        assert_eq!(transport_queued(empty + 1), 0);
        assert_eq!(transport_queued(SEND_BUFFER), 0);
    }

    #[test]
    fn stateless_projection_tracks_native_bbr_and_fec_immediately() {
        let t0 = Instant::now();
        let mut s = State {
            fec: FecTracker::new(),
            max_bps: 20_000_000,
            last_bw_bps: 4_000_000,
            last_bw_poll: t0,
            frame: 50,
            sec: Second::default(),
            recovery_epoch: 0,
            recovery_pending: false,
            recovery_in_flight: false,
            recovery_abort: None,
            red_ctrl: crate::audio::red::RedLevelCtrl::new(),
            started_at: t0,
            last_path_loss: None,
        };
        // Native BBRv3 updates snap immediately with no secondary EWMA damping.
        s.snap_bw(10_000_000, t0);
        assert_eq!(s.last_bw_bps, 10_000_000);
        let clean = s.effective_bps(t0);
        assert_eq!(clean, (10_000_000 - AUDIO_CTRL_RESERVE_BPS) * 95 / 100);

        // Forward burst-2 loss deducts 1/4 FEC share (3/4 payload ratio) before encoding.
        s.fec.observe(100, 92, 2, t0);
        let burst = s.effective_bps(t0);
        assert_eq!(burst, clean * 3 / 4);

        // Severe bottleneck clamps cleanly to MIN_ENCODER_BPS.
        s.snap_bw(5_000, t0);
        assert_eq!(s.last_bw_bps, MIN_ENCODER_BPS);
        assert_eq!(s.effective_bps(t0), MIN_ENCODER_BPS);
    }

    #[test]
    fn cold_init_uses_selected_estimate_or_safe_seed() {
        let t0 = Instant::now();
        let mut s = State {
            fec: FecTracker::new(),
            max_bps: 20_000_000,
            last_bw_bps: INITIAL_WIRE_CAP_BPS,
            last_bw_poll: t0,
            frame: 0,
            sec: Second::default(),
            recovery_epoch: 0,
            recovery_pending: false,
            recovery_in_flight: false,
            recovery_abort: None,
            red_ctrl: crate::audio::red::RedLevelCtrl::new(),
            started_at: t0,
            last_path_loss: None,
        };
        // Selected live path estimate is adopted immediately before opening the encoder.
        s.seed_initial_bw(Some(20_000_000));
        assert_eq!(s.last_bw_bps, 20_000_000);
        assert_eq!(s.effective_bps(t0), (20_000_000 - AUDIO_CTRL_RESERVE_BPS) * 95 / 100);

        // Weak measured path starts even more conservatively than INITIAL_WIRE_CAP_BPS.
        s.seed_initial_bw(Some(1_000_000));
        assert_eq!(s.last_bw_bps, 1_000_000);
        assert_eq!(s.effective_bps(t0), (1_000_000 - AUDIO_CTRL_RESERVE_BPS) * 95 / 100);

        // Missing or zero estimate falls back to INITIAL_WIRE_CAP_BPS.
        s.seed_initial_bw(None);
        assert_eq!(s.last_bw_bps, INITIAL_WIRE_CAP_BPS);
        assert_eq!(s.effective_bps(t0), (INITIAL_WIRE_CAP_BPS - AUDIO_CTRL_RESERVE_BPS) * 95 / 100);
        s.seed_initial_bw(Some(0));
        assert_eq!(s.last_bw_bps, INITIAL_WIRE_CAP_BPS);
    }

    #[tokio::test]
    async fn acked_recovery_epoch_does_not_reenter_recovery_on_normal_keyframe() {
        use iroh::{Endpoint, SecretKey, endpoint::presets};

        const TEST_ALPN: &[u8] = b"rc-video-tx-test";
        let server = Endpoint::builder(presets::Minimal)
            .secret_key(SecretKey::generate())
            .alpns(vec![TEST_ALPN.to_vec()])
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .bind()
            .await
            .unwrap();
        let client = Endpoint::builder(presets::Minimal)
            .secret_key(SecretKey::generate())
            .transport_config(net::transport_config())
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .bind()
            .await
            .unwrap();
        let addr = server.addr();
        let accept = tokio::spawn(async move {
            let conn = server.accept().await.unwrap().await.unwrap();
            (server, conn)
        });
        let conn = client.connect(addr, TEST_ALPN).await.unwrap();
        let (server, peer) = accept.await.unwrap();

        let want_key = Arc::new(AtomicBool::new(false));
        let output = Arc::new(OutputFence::default());
        let tx = VideoTx::start(conn, 60, 8_000_000.0, want_key.clone(), output.clone());
        let generation = output.generation();
        let hdr = crate::proto::FrameHeader { key: true, hevc: false, yuv444: false, width: 64, height: 64, host_us: 0 };

        tx.on_need_key(1);
        assert!(want_key.load(Ordering::Acquire));
        // Must work from an OS thread outside any Tokio runtime (the real 'capture' thread).
        let tx_cap = tx.clone();
        let SubmitOutcome::Accepted(_) = std::thread::spawn(move || {
            tx_cap.submit(generation, hdr, &[1u8; 64], 1024, 0, 0)
        })
        .join()
        .unwrap()
        else {
            panic!("recovery keyframe should be accepted");
        };
        assert!(!tx.st.lock().unwrap().recovery_pending);
        // While STREAM_KEYFRAME is in flight, successor P-frames are skipped so K+1 cannot race ahead of IDR.
        assert!(matches!(tx.plan(), Plan::Skip));

        // Peer drains STREAM_KEYFRAME to EOF so send.stopped().await completes and clears recovery_in_flight.
        let mut recv = peer.accept_uni().await.unwrap();
        let _ = recv.read_to_end(1024 * 1024).await.unwrap();
        let wait_deadline = Instant::now() + Duration::from_secs(2);
        while tx.st.lock().unwrap().recovery_in_flight && Instant::now() < wait_deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(!tx.st.lock().unwrap().recovery_in_flight);
        assert!(matches!(tx.plan(), Plan::Encode { .. }));
        want_key.store(false, Ordering::Release);

        // Subsequent normal keyframe must go via datagram path, not re-enter recovery mode.
        let SubmitOutcome::Accepted(_) = tx.submit(generation, hdr, &[2u8; 64], 1024, 0, 0) else {
            panic!("normal keyframe should be accepted");
        };
        assert!(!tx.st.lock().unwrap().recovery_pending);
        assert!(matches!(tx.plan(), Plan::Encode { .. }));
        tx.conn.close(0u32.into(), b"done");
        client.close().await;
        server.close().await;
    }

    #[tokio::test]
    async fn rejected_post_encode_p_frame_requests_keyframe_to_prevent_artifacting() {
        use iroh::{Endpoint, SecretKey, endpoint::presets};

        const TEST_ALPN: &[u8] = b"rc-video-tx-reject-test";
        let server = Endpoint::builder(presets::Minimal)
            .secret_key(SecretKey::generate())
            .alpns(vec![TEST_ALPN.to_vec()])
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .bind()
            .await
            .unwrap();
        let client = Endpoint::builder(presets::Minimal)
            .secret_key(SecretKey::generate())
            .transport_config(net::transport_config())
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .bind()
            .await
            .unwrap();
        let addr = server.addr();
        let accept = tokio::spawn(async move { server.accept().await.unwrap().await.unwrap() });
        let conn = client.connect(addr, TEST_ALPN).await.unwrap();
        let _peer = accept.await.unwrap();

        let want_key = Arc::new(AtomicBool::new(false));
        let output = Arc::new(OutputFence::default());
        let tx = VideoTx::start(conn, 60, 8_000_000.0, want_key.clone(), output.clone());
        let generation = output.generation();
        let key_hdr = crate::proto::FrameHeader { key: true, hevc: false, yuv444: false, width: 64, height: 64, host_us: 0 };
        let p_hdr = crate::proto::FrameHeader { key: false, ..key_hdr };

        // Frame 0 accepted as reference IDR.
        assert!(matches!(tx.plan(), Plan::Encode { .. }));
        assert!(matches!(tx.submit(generation, key_hdr, &[1u8; 64], 1024, 0, 0), SubmitOutcome::Accepted(0)));
        assert!(!want_key.load(Ordering::Acquire));

        // Encoder plans & encodes P-frame 1, then pause/fence/path-change rejects it post-encode.
        assert!(matches!(tx.plan(), Plan::Encode { .. }));
        tx.paused.store(true, Ordering::Relaxed);
        assert!(matches!(tx.submit(generation, p_hdr, &[2u8; 64], 1024, 0, 0), SubmitOutcome::Rejected));
        // Because encoder DPB already advanced past the rejected P-frame, want_key MUST be set;
        // otherwise the next P-frame gets contiguous frame id 1 and decodes against a stale reference (artifacting).
        assert!(want_key.load(Ordering::Acquire), "post-encode Rejected P-frame must set want_key");

        tx.conn.close(0u32.into(), b"done");
        client.close().await;
    }
}
