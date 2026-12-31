//! Audio reception, Opus + lossless PCM24 decoding, RED/jitter/PLC, volume scaling,
//! and dedicated PCM16 output worker for viewer controllers.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, TrySendError},
    },
    time::{Duration, Instant},
};

use bytes::Bytes;
use iroh::endpoint::RecvStream;
use rc_audio::{
    AudioPlayout, CODEC_OPUS, CODEC_PCM24, DecodedFrame, IdleAction, PlayoutPacket, PushEvent,
    SAMPLE_RATE, apply_gain_ramp, gain_step_15ms, next_gain, normalize_lossless_rate,
    pcm24_samples, volume_gain,
};
use rc_proto::proto::{AudioCfg, HOST_VOL_UNCHANGED};
use serde::{Deserialize, Serialize};

use crate::session::Callback;

/// A single decode worker owns the producer; the platform callback consumes its ring.
pub trait AudioSink: Send + Sync {
    fn ensure_stream(&mut self, rate: u32, ch: u8) -> bool;
    fn queued_frames(&self) -> usize;
    fn min_headroom_ms(&self) -> u32;
    /// Returns the number of complete frames published.
    fn push_f32(&mut self, interleaved: &[f32]) -> usize;
    /// Discards queued PCM without tearing down the underlying audio stream.
    fn flush(&mut self) {}
    fn stop(&mut self);
    fn check_health(&mut self, now: Instant) -> bool;
}

pub type AudioSinkFactory = Arc<dyn Fn() -> Box<dyn AudioSink> + Send + Sync>;

/// Maximum lossless audio frame payload size accepted over the uni-stream (64 KB).
const MAX_LOSSLESS_FRAME: usize = 65_536;
/// Playback buffer kept beyond the jitter target.
const PLAYOUT_HEADROOM_MS: u32 = 35;

fn default_true() -> bool {
    true
}
fn default_audio_vol() -> u8 {
    100
}
fn default_audio_ch() -> u8 {
    2
}
fn default_host_volume() -> u8 {
    HOST_VOL_UNCHANGED
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioPref {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_audio_vol")]
    pub volume: u8,
    #[serde(default = "default_audio_ch")]
    pub channels: u8,
    #[serde(default)]
    pub lossless: bool,
    #[serde(default = "default_host_volume")]
    pub host_volume: u8,
}

impl Default for AudioPref {
    fn default() -> Self {
        Self {
            enabled: true,
            volume: 100,
            channels: 2,
            lossless: false,
            host_volume: HOST_VOL_UNCHANGED,
        }
    }
}

impl AudioPref {
    pub fn normalized(mut self) -> Self {
        self.volume = if self.volume == 0 {
            100
        } else {
            self.volume.min(100)
        };
        self.channels = self.channels.clamp(1, 2);
        if self.host_volume > 100 {
            self.host_volume = HOST_VOL_UNCHANGED;
        }
        self
    }

    pub fn to_cfg(&self, max_rate_hz: u32) -> AudioCfg {
        let host_volume = if self.host_volume <= 100 {
            self.host_volume
        } else {
            HOST_VOL_UNCHANGED
        };
        AudioCfg {
            enabled: self.enabled,
            channels: self.channels.clamp(1, 2),
            lossless: self.lossless,
            max_rate_hz,
            host_volume,
        }
    }
}

/// Converts interleaved `f32` samples clamped to `[-1.0, 1.0]` into little-endian `i16` bytes.
pub fn pcm_f32_to_i16_le(samples: &[f32], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(samples.len() * 2);
    for &s in samples {
        out.extend_from_slice(&pcm16(s));
    }
}

fn pcm16(sample: f32) -> [u8; 2] {
    ((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()
}

/// Incoming audio packet queued for the dedicated audio worker thread.
#[derive(Clone, Debug)]
pub enum AudioPacket {
    Opus {
        seq: u16,
        ch: u8,
        payload: Bytes,
        is_redundant: bool,
    },
    Pcm24 {
        seq: u16,
        ch: u8,
        rate: u32,
        payload: Bytes,
    },
}

/// Shared lock-free runtime audio controls observed by the worker thread.
pub struct AudioRuntime {
    pub enabled: AtomicBool,
    pub volume: AtomicU8,
    pub active_rate_hz: AtomicU32,
    pub away: AtomicBool,
    pub reset: AtomicBool,
    generation: AtomicU64,
    slot_freed: tokio::sync::Notify,
}

impl AudioRuntime {
    pub fn new(enabled: bool, volume: u8) -> Self {
        Self {
            enabled: AtomicBool::new(enabled),
            volume: AtomicU8::new(volume.min(100)),
            active_rate_hz: AtomicU32::new(SAMPLE_RATE),
            away: AtomicBool::new(false),
            reset: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            slot_freed: tokio::sync::Notify::new(),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_volume(&self, volume: u8) {
        self.volume.store(volume.min(100), Ordering::Relaxed);
    }

    pub fn volume(&self) -> u8 {
        self.volume.load(Ordering::Relaxed)
    }

    pub fn set_active_rate_hz(&self, rate_hz: u32) -> bool {
        let rate = rate_hz.clamp(44_100, 192_000);
        self.active_rate_hz.swap(rate, Ordering::Relaxed) != rate
    }

    pub fn set_away(&self, away: bool) {
        self.away.store(away, Ordering::Relaxed);
    }

    pub fn is_away(&self) -> bool {
        self.away.load(Ordering::Relaxed)
    }

    pub fn request_reset(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.reset.store(true, Ordering::Release);
        self.slot_freed.notify_waiters();
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn take_reset(&self) -> bool {
        self.reset.swap(false, Ordering::AcqRel)
    }
}

/// Reads the lossless PCM24 frames of one `STREAM_AUDIO` uni stream (its kind
/// byte already read) and forwards them to `tx`.
pub async fn recv_lossless_stream(mut r: RecvStream, tx: Sender<AudioPacket>) {
    while let Some(packet) = read_lossless_packet(&mut r).await {
        if tx.send(packet).is_err() { break; }
    }
}

pub(crate) async fn recv_bounded_lossless(
    mut r: RecvStream,
    tx: SyncSender<AudioPacket>,
    runtime: Arc<AudioRuntime>,
    generation: u64,
) {
    while let Some(mut packet) = read_lossless_packet(&mut r).await {
        loop {
            if runtime.generation() != generation {
                return;
            }
            let notified = runtime.slot_freed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            match tx.try_send(packet) {
                Ok(()) => break,
                Err(TrySendError::Disconnected(_)) => return,
                Err(TrySendError::Full(p)) => {
                    packet = p;
                    // Only the reliable audio stream waits; cancellation-safe so aborting
                    // or resetting the connection drops the pending packet instead of leaking it.
                    notified.await;
                }
            }
        }
    }
}

async fn read_lossless_packet(r: &mut RecvStream) -> Option<AudioPacket> {
    let mut len_buf = [0u8; 4];
    loop {
        if r.read_exact(&mut len_buf).await.is_err() {
            return None;
        }
        let len = u32::from_be_bytes(len_buf) as usize;
        if !(8..=MAX_LOSSLESS_FRAME).contains(&len) {
            let _ = r.stop(0u32.into());
            return None;
        }
        let mut body = vec![0u8; len];
        if r.read_exact(&mut body).await.is_err() {
            return None;
        }
        if body[0] != CODEC_PCM24 {
            continue;
        }
        let seq = u16::from_be_bytes([body[1], body[2]]);
        let ch = body[3].clamp(1, 2);
        let raw_rate = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
        let rate = normalize_lossless_rate(raw_rate);
        let payload = Bytes::from(body).slice(8..);
        return Some(AudioPacket::Pcm24 { seq, ch, rate, payload });
    }
}

fn drain_rx(rx: &Receiver<AudioPacket>, slot_freed: &tokio::sync::Notify) -> bool {
    let mut drained = false;
    loop {
        match rx.try_recv() {
            Ok(_) => drained = true,
            Err(TryRecvError::Empty) => {
                if drained {
                    slot_freed.notify_waiters();
                }
                return true;
            }
            Err(TryRecvError::Disconnected) => return false,
        }
    }
}

fn pcm24_to_pcm16(bytes: &[u8], ch: usize, rate: u32, gain: &mut f32, target: f32, out: &mut Vec<u8>) -> usize {
    let frames = bytes.chunks_exact(ch * 3);
    let n = frames.len();
    out.clear();
    out.reserve(n * ch * 2);
    let step = gain_step_15ms(rate);
    for frame in frames {
        let g = next_gain(gain, target, step);
        for s in pcm24_samples(frame) { out.extend_from_slice(&pcm16(s * g)); }
    }
    n
}

#[cfg(any(target_os = "android", target_env = "ohos"))]
pub(crate) fn set_thread_nice(nice: i32) {
    unsafe extern "C" { fn setpriority(which: i32, who: u32, prio: i32) -> i32; }
    // PRIO_PROCESS and who=0 select the calling Linux thread. Permission is best-effort.
    unsafe { setpriority(0, 0, nice); }
}

/// Spawns the dedicated OS thread that consumes queued audio packets, decodes Opus / PCM24,
/// applies jitter buffering / PLC / gain and feeds a native sink or the PCM16 callback.
pub fn spawn_audio_worker(
    rx: Receiver<AudioPacket>,
    runtime: Arc<AudioRuntime>,
    stop: Arc<AtomicBool>,
    cb: Arc<dyn Callback>,
    on_rate_changed: Arc<dyn Fn(u32) + Send + Sync>,
    session_token: u64,
    sink: Option<Box<dyn AudioSink>>,
    native_live: Arc<AtomicBool>,
) {
    let _ = std::thread::Builder::new()
        .name("rc-audio-worker".into())
        .spawn(move || {
            #[cfg(any(target_os = "android", target_env = "ohos"))]
            set_thread_nice(-16);
            run_audio_worker(rx, &runtime, &stop, &native_live, sink,
                |rate, ch, bytes| cb.on_audio_pcm(session_token, rate as i32, ch as i32, bytes),
                |rate| on_rate_changed(rate));
        });
}

fn run_audio_worker(
    rx: Receiver<AudioPacket>,
    runtime: &AudioRuntime,
    stop: &AtomicBool,
    native_live: &AtomicBool,
    mut sink: Option<Box<dyn AudioSink>>,
    pcm_callback: impl Fn(u32, u8, &[u8]),
    on_rate_changed: impl Fn(u32),
) {
    let Ok(mut playout) = AudioPlayout::new(true) else {
        tracing::warn!("failed to initialize Opus decoder");
        return;
    };

    let native = sink.is_some();
    let active = || runtime.is_enabled() && !runtime.is_away()
        && (!native || (native_live.load(Ordering::Acquire) && runtime.volume() > 0));
    let mut pcm_f32 = Vec::new();
    let mut pcm16_out: Vec<u8> = Vec::new();
    let mut playout_end: Option<Instant> = None;
    let mut cur_gain: f32 = 0.0;
    // A packet the wait at the end of the loop already took off the channel.
    let mut next_pkt: Option<AudioPacket> = None;

    'worker: while !stop.load(Ordering::Relaxed) {
        if runtime.take_reset() {
            if let Some(s) = &mut sink { s.stop(); }
            playout.reset();
            playout_end = None;
            cur_gain = 0.0;
        }

        if !active() {
            if let Some(s) = &mut sink { s.stop(); }
            if !drain_rx(&rx, &runtime.slot_freed) {
                break;
            }
            playout.reset();
            playout_end = None;
            cur_gain = 0.0;
            // Nothing plays: sleep until the next packet (or the session's end);
            // a packet carried over from before is dropped with the rest.
            match rx.recv() {
                Ok(pkt) => {
                    runtime.slot_freed.notify_waiters();
                    next_pkt = Some(pkt);
                }
                Err(_) => break,
            }
            continue;
        }

        // Drain all incoming packets into the sequence-ordered reorder map.
        loop {
            let got = match next_pkt.take() {
                Some(pkt) => Ok(pkt),
                None => {
                    let r = rx.try_recv();
                    if r.is_ok() {
                        runtime.slot_freed.notify_waiters();
                    }
                    r
                }
            };
            match got {
                Ok(pkt) => {
                    let pkt = match pkt {
                        AudioPacket::Opus { seq, ch, payload, is_redundant } => PlayoutPacket {
                            codec: CODEC_OPUS,
                            seq,
                            ch: ch.clamp(1, 2),
                            rate: SAMPLE_RATE,
                            payload,
                            is_redundant,
                        },
                        AudioPacket::Pcm24 { seq, ch, rate, payload } => PlayoutPacket {
                            codec: CODEC_PCM24,
                            seq,
                            ch: ch.clamp(1, 2),
                            rate: normalize_lossless_rate(rate),
                            payload,
                            is_redundant: false,
                        },
                    };
                    let now = Instant::now();
                    let event = playout.push_packet(pkt, now, sink.as_ref().is_none_or(|s| s.queued_frames() == 0));
                    match event {
                        PushEvent::None => {}
                        PushEvent::RateChanged(new_rate) => {
                            if let Some(s) = &mut sink { s.stop(); }
                            if runtime.set_active_rate_hz(new_rate) {
                                on_rate_changed(new_rate);
                            }
                            playout_end = None;
                            cur_gain = 0.0;
                        }
                        PushEvent::ChannelChanged(_) => {
                            if let Some(s) = &mut sink { s.stop(); }
                            playout_end = None;
                            cur_gain = 0.0;
                        }
                        PushEvent::CodecChanged | PushEvent::SeqJump => {
                            if let Some(s) = &mut sink { s.flush(); }
                            playout_end = None;
                            cur_gain = 0.0;
                        }
                        PushEvent::StaleReset => {
                            // Ring is already empty on StaleReset; keep the native stream warm
                            // so silence gaps resume without a 60-200 ms HAL reopen dropout.
                            playout_end = None;
                            cur_gain = 0.0;
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break 'worker,
            }
        }

        let now = Instant::now();
        playout.tick_and_prime(now);
        let playout_ceiling_ms = playout.target_ms() + PLAYOUT_HEADROOM_MS;
        let rate = playout.active_rate();
        let frame_ms = if playout.cur_codec() == CODEC_PCM24 { 10 } else { 20 };

        if playout.is_primed() {
            if let Some(s) = &mut sink && !s.check_health(now) {
                s.stop();
                cur_gain = 0.0;
                continue;
            }
            let mut emitted_any = false;
            loop {
                if stop.load(Ordering::Relaxed) || !active() {
                    break;
                }
                let now = Instant::now();
                let (buffered_ms, ceiling_ms) = match sink.as_ref() {
                    Some(s) => ((s.queued_frames() as u64 * 1000 / u64::from(rate)) as u32,
                                (playout.target_ms() + frame_ms).max(s.min_headroom_ms() + frame_ms)),
                    None => (playout_end.map_or(0, |t| t.saturating_duration_since(now).as_millis() as u32),
                             playout_ceiling_ms),
                };
                if buffered_ms >= ceiling_ms {
                    break;
                }

                let target_gain = volume_gain(runtime.volume());
                let Some(frame) = playout.next_frame(now, buffered_ms) else {
                    break;
                };
                if let Some(s) = &mut sink {
                    let (ch, samples) = match frame {
                        DecodedFrame::Pcm24 { ch, payload, .. } => {
                            rc_audio::decode_pcm24(&payload, &mut pcm_f32);
                            pcm_f32.truncate(pcm_f32.len() / ch as usize * ch as usize);
                            (ch, pcm_f32.as_mut_slice())
                        }
                        DecodedFrame::Opus { ch, samples } => (ch, samples),
                    };
                    if !s.ensure_stream(rate, ch) { cur_gain = 0.0; break; }
                    apply_gain_ramp(samples, ch as usize, rate, &mut cur_gain, target_gain);
                    emitted_any |= s.push_f32(samples) != 0;
                } else {
                    let (ch, n) = match frame {
                        DecodedFrame::Pcm24 { ch, payload, .. } => (ch, pcm24_to_pcm16(
                            &payload, ch as usize, rate, &mut cur_gain, target_gain, &mut pcm16_out)),
                        DecodedFrame::Opus { ch, samples } => {
                            apply_gain_ramp(samples, ch as usize, rate, &mut cur_gain, target_gain);
                            pcm_f32_to_i16_le(samples, &mut pcm16_out);
                            (ch, samples.len() / ch as usize)
                        }
                    };
                    if n > 0 {
                        pcm_callback(rate, ch, &pcm16_out);
                        let dur = Duration::from_secs_f64(n as f64 / rate as f64);
                        playout_end = Some(playout_end.filter(|&t| t > now).unwrap_or(now) + dur);
                        emitted_any = true;
                    }
                }
            }

            let now_after = Instant::now();
            let playout_empty = sink.as_ref().map_or_else(|| playout_end.is_none_or(|t| t <= now_after),
                                                          |s| s.queued_frames() == 0);
            let idle = playout.check_idle(now_after, true, playout_empty);
            match idle {
                IdleAction::FullReset => {
                    playout_end = None;
                    cur_gain = 0.0;
                }
                IdleAction::Unprimed => {
                    playout_end = None;
                }
                IdleAction::None => {
                    if !playout.has_pending() && !emitted_any && playout_empty {
                        playout.arm_underrun();
                    }
                }
            }
        }

        // Sleep until the next packet or the next thing to do: room under the
        // playout ceiling, the stream-pause checks above, or a 4 ms re-check while
        // priming or waiting out a gap. Once the stream went quiet only a packet wakes it.
        let now = Instant::now();
        let ceiling = Duration::from_millis(playout_ceiling_ms as u64);
        let wake_at = if let Some(s) = sink.as_ref() {
            let native_ceiling = (playout.target_ms() + frame_ms).max(s.min_headroom_ms() + frame_ms) as u64;
            let buffered_ms = s.queued_frames() as u64 * 1000 / u64::from(rate);
            if playout.has_pending() {
                let wait_ms = if playout.is_primed() {
                    buffered_ms.saturating_sub(native_ceiling).clamp(2, 10)
                } else {
                    4
                };
                Some(now + Duration::from_millis(wait_ms))
            } else if playout.is_primed() {
                let poll = now + Duration::from_millis(if buffered_ms > 0 { buffered_ms.clamp(4, 20) } else { 50 });
                [
                    Some(poll),
                    playout.last_rx_at().map(|t| t + Duration::from_millis(120)),
                    playout.last_rx_at().map(|t| t + Duration::from_millis(250)),
                ]
                .into_iter()
                .flatten()
                .filter(|&t| t > now)
                .min()
            } else {
                // Keep a 50 ms poll while native sink may be open across idle silence so
                // mute / background / disconnect still tears down the stream promptly.
                Some(now + Duration::from_millis(50))
            }
        } else if playout.has_pending() {
            match playout_end {
                Some(end) if playout.is_primed() && end > now + ceiling => Some(end - ceiling),
                _ => Some(now + Duration::from_millis(4)),
            }
        } else if playout.is_primed() {
            [
                playout_end,
                playout.last_rx_at().map(|t| t + Duration::from_millis(120)),
                playout.last_rx_at().map(|t| t + Duration::from_millis(250)),
            ]
            .into_iter()
            .flatten()
            .filter(|&t| t > now)
            .min()
        } else {
            None
        };
        let got = match wake_at {
            Some(t) => rx.recv_timeout(t - now),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match got {
            Ok(pkt) => {
                runtime.slot_freed.notify_waiters();
                next_pkt = Some(pkt);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Some(s) = &mut sink { s.stop(); }
    drop(rx);
    runtime.slot_freed.notify_waiters();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    enum SinkEvent { Open, Pcm(f32), Stop }

    struct TestSink {
        events: Sender<SinkEvent>,
        queued: Arc<std::sync::atomic::AtomicUsize>,
        failed: Arc<AtomicBool>,
        open: bool,
        floor: u32,
    }

    impl AudioSink for TestSink {
        fn ensure_stream(&mut self, rate: u32, ch: u8) -> bool {
            assert_eq!((rate, ch), (48_000, 1));
            if !self.open {
                self.open = true;
                self.events.send(SinkEvent::Open).unwrap();
            }
            true
        }
        fn queued_frames(&self) -> usize { self.queued.load(Ordering::Acquire) }
        fn min_headroom_ms(&self) -> u32 { self.floor }
        fn push_f32(&mut self, samples: &[f32]) -> usize {
            self.queued.fetch_add(samples.len(), Ordering::Release);
            self.events.send(SinkEvent::Pcm(*samples.last().unwrap())).unwrap();
            samples.len()
        }
        fn stop(&mut self) {
            if self.open {
                self.open = false;
                self.queued.store(0, Ordering::Release);
                self.events.send(SinkEvent::Stop).unwrap();
            }
        }
        fn check_health(&mut self, _: Instant) -> bool { !self.failed.swap(false, Ordering::AcqRel) }
    }

    fn packet(seq: u16) -> AudioPacket {
        // One PCM24 LSB: a PCM16 round-trip would lose the entire signal.
        AudioPacket::Pcm24 { seq, ch: 1, rate: 48_000, payload: [1,0,0].repeat(480).into() }
    }

    #[test]
    fn native_ring_paces_pcm24_and_reopens_after_health_failure() {
        use std::sync::mpsc::channel;
        for (floor, ceiling_packets) in [(0, 2), (60, 7)] {
            let (tx, rx) = channel();
            let (events, ev) = channel();
            let queued = Arc::default();
            let failed = Arc::default();
            let sink = TestSink { events, queued: Arc::clone(&queued), failed: Arc::clone(&failed), open: false, floor };
            for seq in 0..10 { tx.send(packet(seq)).unwrap(); }
            let worker = std::thread::spawn(move || run_audio_worker(rx, &AudioRuntime::new(true, 100),
                &false.into(), &true.into(), Some(Box::new(sink)), |_,_,_| panic!("unexpected PCM16"), |_| {}));
            let next = || ev.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(matches!(next(), SinkEvent::Open));
            for i in 0..ceiling_packets {
                let SinkEvent::Pcm(last) = next() else { panic!("expected PCM"); };
                if i > 0 { assert_eq!(last, 1.0 / 8_388_608.0); }
            }
            assert!(matches!(ev.recv_timeout(Duration::from_millis(45)), Err(RecvTimeoutError::Timeout)));
            assert_eq!(queued.fetch_sub(480, Ordering::AcqRel), 480 * ceiling_packets);
            assert!(matches!(next(), SinkEvent::Pcm(_)));
            failed.store(true, Ordering::Release);
            assert!(matches!(next(), SinkEvent::Stop));
            assert!(matches!(next(), SinkEvent::Open));
            assert!(matches!(next(), SinkEvent::Pcm(x) if x > 0.0 && x < 1.0 / 8_388_608.0));
            drop(tx);
            worker.join().unwrap();
        }
    }

    #[test]
    fn native_stops_on_mute_away_pause_disable_and_stays_warm_on_idle() {
        use std::sync::mpsc::channel;
        let runtime = AudioRuntime::new(true, 100);
        let live = AtomicBool::new(true);
        for gate in 0..5 {
            let (tx, rx) = channel();
            let (events, ev) = channel();
            let queued = Arc::default();
            let sink = TestSink { events, queued: Arc::clone(&queued), failed: Arc::default(), open: false, floor: 0 };
            runtime.set_volume(100);
            runtime.set_away(false);
            runtime.set_enabled(true);
            live.store(true, Ordering::Release);
            std::thread::scope(|scope| {
                scope.spawn(|| run_audio_worker(rx, &runtime, &false.into(), &live, Some(Box::new(sink)),
                    |_,_,_| panic!("unexpected PCM16"), |_| {}));
                tx.send(packet(1)).unwrap();
                let next = || ev.recv_timeout(Duration::from_secs(2)).unwrap();
                assert!(matches!(next(), SinkEvent::Open));
                assert!(matches!(next(), SinkEvent::Pcm(_)));
                match gate {
                    0 => runtime.set_volume(0),
                    1 => runtime.set_away(true),
                    2 => live.store(false, Ordering::Release),
                    3 => runtime.set_enabled(false),
                    _ => queued.store(0, Ordering::Release),
                }
                if gate < 4 {
                    assert!(matches!(ev.recv_timeout(Duration::from_millis(110)), Ok(SinkEvent::Stop)), "gate {gate}");
                } else {
                    // Brief silence / idle must keep the AAudio stream warm (no HAL reopen dropout).
                    assert!(matches!(ev.recv_timeout(Duration::from_millis(320)), Err(RecvTimeoutError::Timeout)), "idle should not stop stream");
                }
                drop(tx);
            });
        }
    }

    #[test]
    fn fused_pcm24_matches_reference_for_partial_stereo_and_gain_changes() {
        let bytes: Vec<u8> = (0..187).map(|i| (i * 97) as u8).collect();
        let (mut fused_gain, mut ref_gain) = (0.0, 0.0);
        for target in [1.0, 0.25, 0.0] {
            let mut f32s = Vec::new();
            rc_audio::decode_pcm24(&bytes, &mut f32s);
            f32s.truncate(f32s.len() / 2 * 2);
            apply_gain_ramp(&mut f32s, 2, 48_000, &mut ref_gain, target);
            let (mut reference, mut fused) = (Vec::new(), Vec::new());
            pcm_f32_to_i16_le(&f32s, &mut reference);
            assert_eq!(pcm24_to_pcm16(&bytes, 2, 48_000, &mut fused_gain, target, &mut fused), f32s.len() / 2);
            assert_eq!(fused, reference);
            assert_eq!(fused_gain, ref_gain);
        }
    }

    #[test]
    fn pcm_f32_to_i16_le_clamps_and_packs_le() {
        let mut out = Vec::new();
        pcm_f32_to_i16_le(&[-1.5, -1.0, 0.0, 0.5, 1.0, 2.0], &mut out);
        assert_eq!(out.len(), 12);
        let vals: Vec<i16> = out
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(vals[0], -32767);
        assert_eq!(vals[1], -32767);
        assert_eq!(vals[2], 0);
        assert!((vals[3] - 16384).abs() <= 1);
        assert_eq!(vals[4], 32767);
        assert_eq!(vals[5], 32767);
    }

    #[test]
    fn audio_pref_serde_defaults_and_normalization() {
        let empty: AudioPref = serde_json::from_str("{}").unwrap();
        assert_eq!(
            empty,
            AudioPref {
                enabled: true,
                volume: 100,
                channels: 2,
                lossless: false,
                host_volume: HOST_VOL_UNCHANGED,
            }
        );
        let empty_cfg = empty.normalized().to_cfg(48_000);
        assert_eq!(empty_cfg.host_volume, HOST_VOL_UNCHANGED);

        let zero_vol: AudioPref =
            serde_json::from_str(r#"{"enabled":false,"volume":0,"channels":9,"host_volume":0,"lossless":true}"#)
                .unwrap();
        let norm = zero_vol.normalized();
        assert!(!norm.enabled);
        assert_eq!(norm.volume, 100);
        assert_eq!(norm.channels, 2);
        assert_eq!(norm.host_volume, 0);
        assert!(norm.lossless);

        let cfg = norm.to_cfg(96_000);
        assert!(!cfg.enabled);
        assert_eq!(cfg.channels, 2);
        assert_eq!(cfg.host_volume, 0);
        assert!(cfg.lossless);
        assert_eq!(cfg.max_rate_hz, 96_000);

        let explicit: AudioPref = serde_json::from_str(r#"{"host_volume":40}"#).unwrap();
        let norm_explicit = explicit.normalized();
        assert_eq!(norm_explicit.host_volume, 40);
        let cfg_explicit = norm_explicit.to_cfg(48_000);
        assert_eq!(cfg_explicit.host_volume, 40);

        let out_of_range: AudioPref = serde_json::from_str(r#"{"host_volume":200}"#).unwrap();
        assert_eq!(out_of_range.normalized().host_volume, HOST_VOL_UNCHANGED);
    }

    #[test]
    fn apply_gain_ramp_unity_fast_path_and_ramps() {
        // (a) Steady unity gain leaves samples bit-identical.
        let mut samples = vec![-1.0f32, -0.25, -0.0, 0.0, 0.375, 0.999_999, 1.0, -0.75];
        let before_bits: Vec<u32> = samples.iter().map(|s| s.to_bits()).collect();
        let mut cur_gain = 1.0f32;
        apply_gain_ramp(&mut samples, 2, 48_000, &mut cur_gain, 1.0);
        let after_bits: Vec<u32> = samples.iter().map(|s| s.to_bits()).collect();
        assert_eq!(after_bits, before_bits);
        assert_eq!(cur_gain, 1.0);

        // (b) Ramp-in from 0.0 -> 1.0 ramps smoothly over 15 ms (720 frames @ 48 kHz)
        // and lands at exact 1.0 so subsequent frames hit the unity fast path.
        let mut ramp_in = vec![1.0f32; 960 * 2];
        let mut cur_gain = 0.0f32;
        apply_gain_ramp(&mut ramp_in, 2, 48_000, &mut cur_gain, 1.0);
        assert!(ramp_in[0] > 0.0 && ramp_in[0] < 0.01);
        assert_eq!(ramp_in[0], ramp_in[1]);
        assert!(ramp_in[360 * 2] > 0.45 && ramp_in[360 * 2] < 0.55);
        assert!(ramp_in[0] < ramp_in[360 * 2] && ramp_in[360 * 2] < ramp_in[719 * 2]);
        assert_eq!(ramp_in[959 * 2], 1.0);
        assert_eq!(cur_gain, 1.0);

        // (c) Ramp-down from 1.0 -> 0.5 ramps smoothly and snaps to exact 0.5.
        let mut ramp_down = vec![1.0f32; 960 * 2];
        apply_gain_ramp(&mut ramp_down, 2, 48_000, &mut cur_gain, 0.5);
        assert!(ramp_down[0] < 1.0 && ramp_down[0] > 0.99);
        assert_eq!(ramp_down[0], ramp_down[1]);
        assert!(ramp_down[180 * 2] > 0.70 && ramp_down[180 * 2] < 0.80);
        assert!(ramp_down[0] > ramp_down[180 * 2] && ramp_down[180 * 2] > ramp_down[360 * 2]);
        assert_eq!(ramp_down[959 * 2], 0.5);
        assert_eq!(cur_gain, 0.5);
    }
}
