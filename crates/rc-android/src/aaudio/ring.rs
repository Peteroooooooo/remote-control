use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};

/// One worker publishes whole interleaved frames; one AAudio callback consumes them.
pub(super) struct Ring {
    slots: Box<[AtomicU32]>,
    written: AtomicUsize,
    read: AtomicUsize,
    flush_to: AtomicUsize,
    flush_pending: AtomicBool,
    pub(super) channels: usize,
}

impl Ring {
    pub(super) fn new(rate: u32, channels: u8) -> Self {
        let channels = channels as usize;
        let cap = ((rate as usize * 160 / 1000).next_power_of_two()) * channels;
        Self {
            slots: (0..cap).map(|_| AtomicU32::new(0)).collect(),
            written: 0.into(),
            read: 0.into(),
            flush_to: 0.into(),
            flush_pending: false.into(),
            channels,
        }
    }

    /// Discards all currently queued samples without closing the AAudio stream.
    /// Any samples pushed after `clear()` remain playable.
    pub(super) fn clear(&self) {
        let w = self.written.load(Relaxed);
        self.flush_to.store(w, Relaxed);
        self.flush_pending.store(true, Release);
    }

    pub(super) fn position(&self) -> (usize, usize) {
        let r = self.read.load(Acquire);
        let w = self.written.load(Relaxed);
        let eff_r = if self.flush_pending.load(Acquire) {
            let f = self.flush_to.load(Relaxed);
            if f.wrapping_sub(r) <= w.wrapping_sub(r) { f } else { r }
        } else {
            r
        };
        (r, w.wrapping_sub(eff_r) / self.channels)
    }

    pub(super) fn push(&self, src: &[f32]) -> usize {
        let w = self.written.load(Relaxed);
        let room = self.slots.len() - w.wrapping_sub(self.read.load(Acquire));
        let frames = src.len().min(room) / self.channels;
        let n = frames * self.channels;
        let mask = self.slots.len() - 1; // mono or stereo
        for (i, x) in src[..n].iter().enumerate() {
            self.slots[w.wrapping_add(i) & mask].store(x.to_bits(), Relaxed);
        }
        self.written.store(w.wrapping_add(n), Release);
        frames
    }

    pub(super) fn render(&self, out: &mut [f32], fade: &mut Fade) {
        let mut r = self.read.load(Relaxed);
        if self.flush_pending.swap(false, AcqRel) {
            let f = self.flush_to.load(Acquire);
            let w = self.written.load(Acquire);
            if f.wrapping_sub(r) <= w.wrapping_sub(r) {
                r = f;
                self.read.store(r, Release);
            }
        }
        let w = self.written.load(Acquire);
        let n = out.len().min(w.wrapping_sub(r));
        let mask = self.slots.len() - 1;
        let (live, missing) = out.split_at_mut(n);
        for (i, x) in live.iter_mut().enumerate() {
            *x = f32::from_bits(self.slots[r.wrapping_add(i) & mask].load(Relaxed));
        }
        self.read.store(r.wrapping_add(n), Release);
        if let Some(frame) = live.chunks_exact(self.channels).next_back() {
            fade.last[..self.channels].copy_from_slice(frame);
            fade.left = fade.frames;
        }
        let ramp_samples = missing.len().min(fade.left * self.channels);
        let (ramp, silence) = missing.split_at_mut(ramp_samples);
        silence.fill(0.0);
        for frame in ramp.chunks_exact_mut(self.channels) {
            fade.left -= 1;
            let gain = fade.left as f32 / fade.frames as f32;
            for (x, last) in frame.iter_mut().zip(fade.last) { *x = last * gain; }
        }
    }
}

pub(super) struct Fade {
    last: [f32; 2],
    frames: usize,
    left: usize,
}

impl Fade {
    pub(super) fn new(rate: u32) -> Self {
        Self { last: [0.0; 2], frames: rate as usize * 4 / 1000, left: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_and_full_never_split_a_stereo_frame() {
        let q = Ring::new(1000, 2);
        let mut fade = Fade::new(1000);
        q.read.store(usize::MAX - 5, Relaxed);
        q.written.store(usize::MAX - 5, Relaxed);
        let src: Vec<_> = (0..517).map(|i| i as f32).collect();
        assert_eq!(q.push(&src), 256);
        assert_eq!(q.push(&src), 0);
        let mut out = [0.0; 10];
        q.render(&mut out, &mut fade);
        assert_eq!(&out, &src[..10]);
        assert_eq!(q.push(&src[512..]), 2);
        assert_eq!(q.position().1, 253);
        let mut rest = vec![0.0; 506];
        q.render(&mut rest, &mut fade);
        assert_eq!(rest, src[10..516]);
    }

    #[test]
    fn underrun_fades_last_stereo_frame_across_callback_boundaries() {
        let q = Ring::new(1000, 2);
        let mut fade = Fade::new(1000);
        q.push(&[1.0, -0.5]);
        let mut first = [0.0; 4];
        q.render(&mut first, &mut fade);
        assert_eq!(first, [1.0,-0.5,0.75,-0.375]);
        let mut rest = [1.0; 8];
        q.render(&mut rest, &mut fade);
        assert_eq!(rest, [0.5,-0.25,0.25,-0.125,0.0,0.0,0.0,0.0]);
        assert_eq!(q.position().1, 0);
    }

    #[test]
    fn clear_drops_stale_samples_and_preserves_subsequent_push() {
        let q = Ring::new(1000, 2);
        let mut fade = Fade::new(1000);
        q.push(&[1.0, 1.0, 2.0, 2.0]);
        q.clear();
        assert_eq!(q.position().1, 0);
        q.push(&[3.0, 4.0]);
        assert_eq!(q.position().1, 1);
        let mut out = [0.0; 2];
        q.render(&mut out, &mut fade);
        assert_eq!(out, [3.0, 4.0]);
        assert_eq!(q.position().1, 0);
    }
}
