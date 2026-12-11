//! Viewer side of the video stream: rebuilds frames from shards, acks them at
//! once (the host's rate control needs that), and hands them to the decoder in
//! order (`rc_proto::reorder`, shared with the Android viewer).

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use iroh::endpoint::Connection;
use rc_proto::reorder::{CHECK_EVERY, FRAME_LINGER, PROBE_DONE, REPORT_EVERY, RESEND_SLACK, Reorder};
pub use rc_proto::reorder::Delivered;
use rc_stream::{
    fec::Assembler,
    wire::{self, Ack, ProbeResult, Resend, ShardHeader, T_AUDIO, T_AUDIO_RED, T_PROBE},
};
use tokio::sync::mpsc;

use crate::proto::{FrameHeader, Msg};

#[derive(Default)]
pub struct RxCounters {
    pub frames: u64,
    pub bytes: u64,
    pub recovered: u64,
    pub key_requests: u64,
    pub lost: u64,
    /// Frames that never had enough shards (from the FEC assembler).
    pub failed: u64,
    /// Datagrams dropped by `--sim-loss`.
    pub sim_dropped: u64,
    /// Frames asked for again, and of those completed in time.
    pub resend_asked: u64,
    pub resend_saved: u64,
    /// Parity shards per 100 data shards of the largest frame.
    pub fec_pct: u32,
    largest: u16,
}

/// Wakeable queue between `video_rx::run` and `view::render_loop`: lets window
/// resize / quit events wake the renderer immediately instead of waiting on a
/// 30 ms `mpsc::recv_timeout`.
#[derive(Default)]
pub struct FrameQueue {
    inner: Mutex<FrameQueueState>,
    cv: std::sync::Condvar,
}

#[derive(Default)]
struct FrameQueueState {
    frames: Vec<Delivered>,
    woken: bool,
    closed: bool,
}

impl FrameQueue {
    pub fn push(&self, f: Delivered) -> bool {
        let mut s = self.inner.lock().unwrap();
        if s.closed {
            return false;
        }
        if f.header.key {
            s.frames.clear();
        }
        s.frames.push(f);
        self.cv.notify_one();
        true
    }

    pub fn wake(&self) {
        let mut s = self.inner.lock().unwrap();
        s.woken = true;
        self.cv.notify_one();
    }

    pub fn close(&self) {
        let mut s = self.inner.lock().unwrap();
        s.closed = true;
        self.cv.notify_all();
    }

    /// Blocks until at least one frame arrives, `wake()` is called, the queue
    /// closes, or `timeout` elapses. Returns `None` once closed and empty.
    /// A drain contains at most one keyframe, at the front: `push` drops its predecessors.
    pub fn take_wait(&self, timeout: Duration) -> Option<Vec<Delivered>> {
        let mut s = self.inner.lock().unwrap();
        if s.frames.is_empty() && !s.woken && !s.closed {
            let (guard, _) = self.cv.wait_timeout(s, timeout).unwrap();
            s = guard;
        }
        s.woken = false;
        if s.frames.is_empty() && s.closed {
            return None;
        }
        Some(std::mem::take(&mut s.frames))
    }
}

/// Runs until the connection closes. Decodable frames go to `frames`; key
/// frame requests go to the control stream writer through `ctrl`.
/// `sim` drops some received video datagrams (for tests).
pub async fn run(
    conn: Connection,
    frames: Arc<FrameQueue>,
    ctrl: mpsc::UnboundedSender<Msg>,
    counters: Arc<Mutex<RxCounters>>,
    mut sim: Option<crate::lossim::LossSim>,
    audio: Option<mpsc::UnboundedSender<bytes::Bytes>>,
) {
    let mut asm = Assembler::new(FRAME_LINGER);
    let mut ro = Reorder::default();
    let mut tick = tokio::time::interval(REPORT_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut check = tokio::time::interval(CHECK_EVERY);
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_first: Option<u32> = None;
    let mut recent_acked = std::collections::VecDeque::<u32>::with_capacity(64);
    let mut prev_key_requests = 0u64;
    let mut prev_lost = 0u64;
    let mut prev_resends = (0u64, 0u64);
    // Video and probe datagram bytes received so far (what the host counts
    // as sent while it probes), and the probe arriving: its number, first
    // and last datagram's arrival and the count at each.
    let mut total = 0u64;
    let mut probe: Option<(u16, Instant, u64, Instant, u64)> = None;
    let mut probe_again: Option<ProbeResult> = None;
    loop {
        // Both timers stop while there is nothing to look for or report.
        let busy = ro.busy();
        let reporting = busy || asm.has_partials() || probe.is_some() || probe_again.is_some();
        tokio::select! {
            d = conn.read_datagram() => {
                let Ok(d) = d else { return };
                if matches!(d.first(), Some(&T_AUDIO | &T_AUDIO_RED)) {
                    if let Some(a) = &audio {
                        let _ = a.send(d);
                    }
                    continue;
                }
                if d.first() == Some(&T_PROBE) && d.len() >= 3 {
                    total += d.len() as u64;
                    let (id, now) = (u16::from_be_bytes([d[1], d[2]]), Instant::now());
                    match probe.as_mut() {
                        Some(p) if p.0 == id => (p.3, p.4) = (now, total),
                        _ => {
                            if let Some(p) = probe.take() {
                                probe_again = send_probe_result(&conn, p);
                            }
                            probe = Some((id, now, total, now, total));
                        }
                    }
                    continue;
                }
                if !wire::is_shard(&d) {
                    continue;
                }
                if sim.as_mut().is_some_and(|s| s.drop_next()) {
                    counters.lock().unwrap().sim_dropped += 1;
                    continue;
                }
                total += d.len() as u64;
                let now = Instant::now();
                if let Some((h, payload)) = ShardHeader::parse(&d) {
                    let key_hint = if h.index == 0 {
                        FrameHeader::parse(payload).map(|(fh, _)| fh.key)
                    } else {
                        None
                    };
                    ro.on_shard_meta(h.frame, h.index, h.data, key_hint, now);
                    if h.index == 0 || h.index == h.data {
                        let mut k = counters.lock().unwrap();
                        if h.data >= k.largest {
                            k.largest = h.data;
                            k.fec_pct = h.parity as u32 * 100 / h.data.max(1) as u32;
                        }
                    }
                    if crate::trace::on() && last_first.is_none_or(|f| h.frame > f) {
                        last_first = Some(h.frame);
                        crate::trace::mark(h.frame, "first_shard", None);
                    }
                }
                let Some(c) = asm.push(&d, now) else { continue };
                crate::trace::mark(c.frame, "complete", None);
                let mut prev_mask = 0u32;
                for &f in &recent_acked {
                    let diff = c.frame.wrapping_sub(f);
                    if (1..=32).contains(&diff) {
                        prev_mask |= 1u32 << (diff - 1);
                    }
                }
                if recent_acked.len() == 64 {
                    recent_acked.pop_front();
                }
                recent_acked.push_back(c.frame);
                let _ = conn.send_datagram(bytes::Bytes::copy_from_slice(
                    &Ack { frame: c.frame, recovered: c.recovered, resent: c.resent, prev_mask }.encode(),
                ));
                let Some((header, body)) = FrameHeader::parse(&c.data) else { continue };
                let body_at = c.data.len() - body.len();
                if crate::trace::on() {
                    // Capture-to-send time on the host and the frame's size, so
                    // capture cadence and network jitter can be told apart.
                    crate::trace::value(c.frame, "host_us", header.host_us as i64);
                    crate::trace::value(c.frame, "bytes", c.data.len() as i64);
                }
                {
                    let mut k = counters.lock().unwrap();
                    k.frames += 1;
                    k.bytes += c.data.len() as u64;
                    k.recovered += c.recovered as u64;
                }
                let d = Delivered { header, data: bytes::Bytes::from(c.data).slice(body_at..), complete_at: now, frame: c.frame };
                for f in ro.push(c.frame, d, now) {
                    if !frames.push(f) {
                        return;
                    }
                }
                if let Some((after, still)) = ro.recovered.take() {
                    crate::log!(
                        "video: key frame {} ms after the loss was noticed, picture still for {} ms",
                        after.as_millis(),
                        still.map_or(0, |s| s.as_millis())
                    );
                }
            }
            _ = check.tick(), if busy => {
                let now = Instant::now();
                for f in ro.resends(now) {
                    if let Some(shards) = asm.wanted(f) {
                        let _ = conn.send_datagram(Resend { frame: f, shards }.encode().into());
                    }
                }
                let lost = ro.lost;
                let asked = ro.tick(now);
                if asked {
                    let _ = ctrl.send(Msg::RequestKeyframe);
                }
                match (ro.lost > lost, asked) {
                    (true, true) => crate::log!("video: frame {} lost, asking for a key frame", ro.next().unwrap_or(0)),
                    (true, false) => crate::log!("video: frame {} lost, key frame asked for shortly before", ro.next().unwrap_or(0)),
                    (false, true) => crate::log!("video: asking for a key frame again"),
                    (false, false) => {}
                }
            }
            _ = tick.tick(), if reporting => {
                let now = Instant::now();
                ro.rtt = Duration::from_secs_f64(crate::net::selected_path_kind_rtt(&conn).1.max(0.0) / 1000.0);
                // Shards sent again must still find their frame.
                asm.set_linger(FRAME_LINGER.max(ro.rtt * 2 + RESEND_SLACK));
                asm.expire(now);
                let r = asm.take_report();
                if r.shards_expected > 0 {
                    let _ = conn.send_datagram(r.encode().into());
                }
                if let Some(r) = probe_again.take() {
                    let _ = conn.send_datagram(bytes::Bytes::copy_from_slice(&r.encode()));
                }
                if let Some(p) = probe.take_if(|p| now.duration_since(p.3) >= PROBE_DONE) {
                    probe_again = send_probe_result(&conn, p);
                }
                let mut k = counters.lock().unwrap();
                k.key_requests += ro.key_requests - prev_key_requests;
                k.lost += ro.lost - prev_lost;
                k.resend_asked += ro.resend_asked - prev_resends.0;
                k.resend_saved += ro.resend_saved - prev_resends.1;
                prev_key_requests = ro.key_requests;
                prev_lost = ro.lost;
                prev_resends = (ro.resend_asked, ro.resend_saved);
                k.failed += r.frames_failed as u64;
            }
        }
    }
}

/// Tells the host what arrived while its probe did (`rc_stream::rate`):
/// the bytes after the probe's first datagram up to its last, and the time
/// between them. `p`: number, first arrival and byte count, last ones.
/// Returns the answer, to be sent once more a report interval later: it is
/// one datagram, and a lost answer wastes the probe.
fn send_probe_result(conn: &Connection, p: (u16, Instant, u64, Instant, u64)) -> Option<ProbeResult> {
    let (id, first, first_total, last, last_total) = p;
    let span = last.duration_since(first);
    if span.is_zero() {
        return None;
    }
    let r = ProbeResult {
        id,
        bytes: (last_total - first_total).min(u32::MAX as u64) as u32,
        span_us: span.as_micros().min(u32::MAX as u128) as u32,
    };
    let _ = conn.send_datagram(bytes::Bytes::copy_from_slice(&r.encode()));
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_frame(frame: u32, key: bool) -> Delivered {
        Delivered {
            header: FrameHeader {
                key,
                hevc: false,
                yuv444: false,
                width: 1920,
                height: 1080,
                host_us: 0,
            },
            data: bytes::Bytes::new(),
            complete_at: Instant::now(),
            frame,
        }
    }

    #[test]
    fn frame_queue_clears_superseded_frames_on_keyframe() {
        let q = FrameQueue::default();
        assert!(q.push(mk_frame(1, true)));
        assert!(q.push(mk_frame(2, false)));
        assert!(q.push(mk_frame(3, false)));
        // Keyframe supersedes all older queued frames.
        assert!(q.push(mk_frame(4, true)));
        // Subsequent delta frames stay behind the new keyframe.
        assert!(q.push(mk_frame(5, false)));

        let batch = q.take_wait(Duration::ZERO).expect("queue open");
        let ids: Vec<u32> = batch.iter().map(|f| f.frame).collect();
        assert_eq!(ids, vec![4, 5]);

        // Pushing P-frames without a keyframe preserves all of them in order.
        assert!(q.push(mk_frame(6, false)));
        assert!(q.push(mk_frame(7, false)));
        let batch = q.take_wait(Duration::ZERO).expect("queue open");
        let ids: Vec<u32> = batch.iter().map(|f| f.frame).collect();
        assert_eq!(ids, vec![6, 7]);
        assert!(q.take_wait(Duration::ZERO).expect("queue open").is_empty());

        // Back-to-back keys after a fresh drain retain only the latest.
        assert!(q.push(mk_frame(8, true)));
        assert!(q.push(mk_frame(9, true)));
        let batch = q.take_wait(Duration::ZERO).expect("queue open");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].frame, 9);
        assert!(batch[0].header.key);

        q.close();
        assert!(!q.push(mk_frame(10, true)));
        assert!(q.take_wait(Duration::ZERO).is_none());
    }
}
