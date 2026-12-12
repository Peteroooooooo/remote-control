//! H.264 desktop sender. Apply congestion control before encoding; never drop
//! an encoded reference frame to shorten the render queue.
use std::{
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use tokio::sync::{mpsc, watch};

use super::Frame;
use crate::{
    codec::Encoder,
    proto::{FrameHeader, Msg, Quality, Streaming},
    video_tx::{OutputFence, Plan, VideoTx},
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Format {
    width: u32,
    height: u32,
    fps: u32,
    max_bps: u32,
}

impl Format {
    fn choose(width: u32, height: u32, q: Quality) -> Result<Self> {
        ensure!(width >= 16 && height >= 16, "desktop image too small");
        let mut scale = 1.0_f64;
        for (size, limit) in [(width, q.fit_w), (height, q.fit_h), (width.min(height), q.short)] {
            if limit != 0 {
                scale = scale.min(f64::from(limit) / f64::from(size));
            }
        }
        let width = (f64::from(width) * scale) as u32 & !1;
        let height = (f64::from(height) * scale) as u32 & !1;
        ensure!(width >= 16 && height >= 16, "requested picture too small");
        let fps = if q.fps == 0 { 60 } else { q.fps.min(60) as u32 };
        let max_bps = if q.kbps == 0 { 20_000_000 } else { q.kbps.clamp(128, 100_000) * 1000 };
        Ok(Self { width, height, fps, max_bps })
    }

    fn info(self) -> Msg {
        Msg::Info {
            width: self.width as u16,
            height: self.height as u16,
            encoder: "Linux FFmpeg H.264".into(),
            streaming: Streaming {
                fps: self.fps as u8, max_kbps: self.max_bps / 1000, ..Default::default()
            },
        }
    }
}

pub(super) struct Video {
    pub tx: Arc<VideoTx>,
    pub key: Arc<AtomicBool>,
    pub ready: Arc<AtomicBool>,
    pub output: Arc<OutputFence>,
    pub response: mpsc::Sender<Msg>,
}

impl Video {
    pub fn run(self, mut frames: mpsc::Receiver<Frame>, settings: watch::Receiver<Quality>) -> Result<()> {
        let mut stream: Option<(Format, Encoder)> = None;
        let mut bitrate = 0;
        let mut last = Instant::now() - Duration::from_secs(1);
        while let Some(frame) = frames.blocking_recv() {
            let started = Instant::now();
            let generation = self.output.generation();
            if !self.output.permits(generation) {
                continue;
            }
            if self.tx.is_paused() {
                continue;
            }
            let format = Format::choose(frame.width, frame.height, *settings.borrow())?;
            if stream.as_ref().is_none_or(|(current, _)| *current != format) {
                self.tx.configure(format.fps, f64::from(format.max_bps));
                bitrate = (self.tx.bitrate() as u32).min(format.max_bps);
                let encoder = Encoder::new(format.width, format.height, format.fps, bitrate)?;
                self.response.blocking_send(format.info())?;
                stream = Some((format, encoder));
                self.key.store(true, Ordering::Release);
            }
            if !self.key.load(Ordering::Acquire)
                && (self.tx.key_frame_queued() || started.duration_since(last).as_micros() + 750 < 1_000_000 / u128::from(format.fps))
            {
                continue;
            }
            let Plan::Encode { chosen, normal } = self.tx.plan(bitrate) else { continue };
            let (_, encoder) = stream.as_mut().expect("configured above");
            let chosen = chosen.min(format.max_bps);
            if chosen.abs_diff(bitrate) > bitrate / 5 {
                encoder.set_bitrate(chosen)?;
                bitrate = chosen;
            }
            if self.key.swap(false, Ordering::AcqRel) {
                encoder.request_key();
            }
            let encode = Instant::now();
            let packet = encoder.encode(&frame)?;
            let encode_us = encode.elapsed().as_micros() as u32;
            let host_us = started.elapsed().as_micros() as u32;
            let header = FrameHeader {
                width: format.width as u16, height: format.height as u16,
                hevc: false, yuv444: false, key: packet.key, host_us,
            };
            let budget = (bitrate / 8 / format.fps).max(1) as usize;
            self.tx.submit(generation, header, &packet.data, normal, budget, host_us, encode_us);
            self.ready.store(true, Ordering::Release);
            last = started;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_respects_even_dimensions_and_both_viewer_bounds() {
        let q = Quality { fit_w: 1281, fit_h: 900, short: 720, fps: 30, kbps: 8_000, ..Default::default() };
        let f = Format::choose(1920, 1080, q).unwrap();
        assert_eq!((f.width, f.height, f.fps, f.max_bps), (1280, 720, 30, 8_000_000));
        let f = Format::choose(801, 601, q).unwrap();
        assert_eq!((f.width, f.height), (800, 600));
        assert!(Format::choose(0, 480, q).is_err());
    }
}
