//! Desktop video queue and diagnostics. Transport, repair and ordering live in rc-viewer.

use std::{
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
    time::Duration,
};

use iroh::endpoint::Connection;
pub use rc_proto::reorder::Delivered;
use rc_viewer::video_rx::{self, FramePush, Sample};
use tokio::sync::mpsc;

use crate::proto::Msg;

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
    first_video: Arc<AtomicBool>,
    ctrl: mpsc::UnboundedSender<Msg>,
    counters: Arc<Mutex<RxCounters>>,
    mut sim: Option<crate::lossim::LossSim>,
    audio: Option<mpsc::UnboundedSender<bytes::Bytes>>,
) {
    let mut last_first: Option<u32> = None;
    let mut first = Some(first_video);
    video_rx::run(
        conn,
        ctrl,
        |f| {
            if !frames.push(f) { return FramePush::Closed; }
            if let Some(flag) = first.take() { flag.store(true, Ordering::Relaxed); }
            FramePush::Queued
        },
        |d| {
            if let Some(a) = &audio {
                let _ = a.send(d);
            }
        },
        || {
            let drop = sim.as_mut().is_some_and(|s| s.drop_next());
            if drop {
                counters.lock().unwrap().sim_dropped += 1;
            }
            drop
        },
        |sample| match sample {
            Sample::Shard(h) => {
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
            Sample::Complete(frame) => crate::trace::mark(frame, "complete", None),
            Sample::Picture { frame, host_us, bytes, recovered } => {
                if crate::trace::on() {
                    crate::trace::value(frame, "host_us", host_us as i64);
                    crate::trace::value(frame, "bytes", bytes as i64);
                }
                let mut k = counters.lock().unwrap();
                k.frames += 1;
                k.bytes += bytes as u64;
                k.recovered += recovered as u64;
            }
            Sample::Recovered(after, still) => crate::log!(
                "video: key frame {} ms after the loss was noticed, picture still for {} ms",
                after.as_millis(),
                still.map_or(0, |s| s.as_millis())
            ),
            Sample::Loss { missing: Some(f), asked: true } => crate::log!("video: frame {f} lost, asking for a key frame"),
            Sample::Loss { missing: Some(f), asked: false } => crate::log!("video: frame {f} lost, key frame asked for shortly before"),
            Sample::Loss { missing: None, .. } => crate::log!("video: asking for a key frame again"),
            Sample::Report { key_requests, lost, resend_asked, resend_saved, failed } => {
                let mut k = counters.lock().unwrap();
                k.key_requests += key_requests;
                k.lost += lost;
                k.resend_asked += resend_asked;
                k.resend_saved += resend_saved;
                k.failed += failed as u64;
            }
        },
    ).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::FrameHeader;
    use std::time::Instant;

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
