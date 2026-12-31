//! Native pull output. The decode worker owns the stream; AAudio's callback only reads PCM.
mod ring;

use rc_mobile::audio::AudioSink;
use ring::{Fade, Ring};
use std::{
    cell::UnsafeCell,
    ffi::c_void,
    ptr,
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};

type Handle = *mut c_void;
type DataCallback = unsafe extern "C" fn(Handle, Handle, Handle, i32) -> i32;
type ErrorCallback = unsafe extern "C" fn(Handle, Handle, i32);

const LOW_LATENCY: i32 = 12;
const NONE: i32 = 10;

#[link(name = "aaudio")]
unsafe extern "C" {
    fn AAudio_createStreamBuilder(out: *mut Handle) -> i32;
    fn AAudioStreamBuilder_delete(b: Handle) -> i32;
    fn AAudioStreamBuilder_setSampleRate(b: Handle, rate: i32);
    fn AAudioStreamBuilder_setChannelCount(b: Handle, ch: i32);
    fn AAudioStreamBuilder_setFormat(b: Handle, format: i32);
    fn AAudioStreamBuilder_setSharingMode(b: Handle, mode: i32);
    fn AAudioStreamBuilder_setUsage(b: Handle, usage: i32);
    fn AAudioStreamBuilder_setPerformanceMode(b: Handle, mode: i32);
    fn AAudioStreamBuilder_setDataCallback(b: Handle, cb: DataCallback, data: Handle);
    fn AAudioStreamBuilder_setErrorCallback(b: Handle, cb: ErrorCallback, data: Handle);
    fn AAudioStreamBuilder_openStream(b: Handle, out: *mut Handle) -> i32;
    fn AAudioStream_getFramesPerBurst(s: Handle) -> i32;
    fn AAudioStream_getPerformanceMode(s: Handle) -> i32;
    fn AAudioStream_getSharingMode(s: Handle) -> i32;
    fn AAudioStream_getBufferSizeInFrames(s: Handle) -> i32;
    fn AAudioStream_setBufferSizeInFrames(s: Handle, frames: i32) -> i32;
    fn AAudioStream_getXRunCount(s: Handle) -> i32;
    fn AAudioStream_requestStart(s: Handle) -> i32;
    fn AAudioStream_close(s: Handle) -> i32;
}

struct State {
    ring: Ring,
    fade: UnsafeCell<Fade>,
    disconnected: AtomicBool,
}

// Only AAudio's serialized data callback accesses fade; the shared ring and flag are atomic.
unsafe impl Sync for State {}

unsafe extern "C" fn render(_: Handle, userdata: Handle, output: Handle, frames: i32) -> i32 {
    // AAudio lends a whole interleaved float buffer, with exactly the configured channel count.
    let s = unsafe { &*userdata.cast::<State>() };
    let out = unsafe { std::slice::from_raw_parts_mut(output.cast::<f32>(), frames as usize * s.ring.channels) };
    s.ring.render(out, unsafe { &mut *s.fade.get() });
    0 // AAUDIO_CALLBACK_RESULT_CONTINUE
}

unsafe extern "C" fn on_error(_: Handle, userdata: Handle, _: i32) {
    unsafe { &*userdata.cast::<State>() }.disconnected.store(true, Ordering::Release);
}

struct Stream {
    handle: Handle,
    state: Arc<State>,
    rate: u32,
    burst: i32,
    tuned_bursts: i32,
    xruns: i32,
    read: usize,
    progress: Instant,
    route_changed: bool,
}

// Only the worker uses the handle (via &mut Sink, or Drop); shared queries read the ring/format.
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}

impl Stream {
    fn open(rate: u32, ch: u8) -> Option<Self> {
        let state = Arc::new(State { ring: Ring::new(rate, ch), fade: UnsafeCell::new(Fade::new(rate)), disconnected: false.into() });
        let data = Arc::as_ptr(&state).cast_mut().cast::<c_void>();
        let mut b = ptr::null_mut();
        // The builder borrows callback data. It stays alive until the last stream is closed.
        unsafe {
            if AAudio_createStreamBuilder(&mut b) != 0 { return None; }
            AAudioStreamBuilder_setSampleRate(b, rate as i32);
            AAudioStreamBuilder_setChannelCount(b, i32::from(ch));
            AAudioStreamBuilder_setFormat(b, 2); // PCM_FLOAT
            AAudioStreamBuilder_setUsage(b, 14); // GAME (bypasses OEM movie post-processing)
            AAudioStreamBuilder_setSharingMode(b, 0); // EXCLUSIVE (auto-falls back to SHARED)
            // Default output direction and unspecified callback size. Native AAudio has
            // no SRC quality selector; Android handles conversion at the requested rate.
            AAudioStreamBuilder_setDataCallback(b, render, data);
            AAudioStreamBuilder_setErrorCallback(b, on_error, data);
            let mut result = None;
            for mode in [LOW_LATENCY, NONE] {
                let mut h = ptr::null_mut();
                state.disconnected.store(false, Ordering::Relaxed);
                AAudioStreamBuilder_setPerformanceMode(b, mode);
                if AAudioStreamBuilder_openStream(b, &mut h) != 0 { continue; }
                let burst = AAudioStream_getFramesPerBurst(h);
                let actual_perf = AAudioStream_getPerformanceMode(h);
                let actual_sharing = AAudioStream_getSharingMode(h);
                // The requested mode is not the negotiated mode. In particular, leave
                // legacy/Bluetooth buffer sizes entirely under Android's control.
                let tune = actual_perf == LOW_LATENCY && burst > 0;
                if tune { AAudioStream_setBufferSizeInFrames(h, 2 * burst); }
                if AAudioStream_requestStart(h) == 0 {
                    let buf_frames = AAudioStream_getBufferSizeInFrames(h);
                    tracing::info!(
                        "aaudio open: rate={} ch={} perf={} sharing={} burst={} buf_frames={}",
                        rate, ch, actual_perf, actual_sharing, burst, buf_frames
                    );
                    result = Some(Self { handle: h, state, rate, burst, tuned_bursts: if tune { 2 } else { 0 },
                        xruns: if tune { AAudioStream_getXRunCount(h) } else { 0 }, read: 0, progress: Instant::now(), route_changed: false });
                    break;
                }
                AAudioStream_close(h);
            }
            AAudioStreamBuilder_delete(b);
            result
        }
    }

    fn healthy(&mut self, now: Instant) -> bool {
        if self.state.disconnected.load(Ordering::Acquire) {
            self.route_changed = true;
            return false;
        }
        let (read, queued) = self.state.ring.position();
        if queued == 0 || read != self.read {
            self.read = read;
            self.progress = now;
        } else if now.duration_since(self.progress) >= Duration::from_millis(750) {
            self.route_changed = true;
            return false;
        }
        if (2..4).contains(&self.tuned_bursts) {
            // The producer alone owns these AAudio operations.
            unsafe {
                let xruns = AAudioStream_getXRunCount(self.handle);
                if xruns > self.xruns {
                    self.tuned_bursts += 1;
                    AAudioStream_setBufferSizeInFrames(self.handle, self.tuned_bursts * self.burst);
                }
                self.xruns = xruns;
            }
        }
        true
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Stop/quiesce callbacks before releasing their State. Never called on an AAudio thread.
        unsafe { AAudioStream_close(self.handle); }
        if self.route_changed || self.state.disconnected.load(Ordering::Acquire) {
            super::on_audio_route_changed();
        }
    }
}

#[derive(Default)]
pub(super) struct Sink(Option<Stream>);

impl AudioSink for Sink {
    fn ensure_stream(&mut self, rate: u32, ch: u8) -> bool {
        if !self.0.as_ref().is_some_and(|s| s.rate == rate && s.state.ring.channels == ch as usize) {
            self.stop();
            self.0 = Stream::open(rate, ch);
        }
        self.0.is_some()
    }

    fn queued_frames(&self) -> usize {
        self.0.as_ref().map_or(0, |s| s.state.ring.position().1)
    }

    fn min_headroom_ms(&self) -> u32 {
        self.0.as_ref().map_or(0, |s| (2 * s.burst.max(0) as u32 * 1000).div_ceil(s.rate))
    }

    fn push_f32(&mut self, interleaved: &[f32]) -> usize {
        self.0.as_ref().map_or(0, |s| s.state.ring.push(interleaved))
    }

    fn flush(&mut self) {
        if let Some(s) = &self.0 {
            s.state.ring.clear();
        }
    }

    fn stop(&mut self) { self.0 = None; }

    fn check_health(&mut self, now: Instant) -> bool {
        self.0.as_mut().is_none_or(|s| s.healthy(now))
    }
}
