//! Forward error correction for one video frame.
//!
//! A frame is cut into equal data shards that each fit in one datagram, and
//! Reed-Solomon parity shards are added. The receiver can rebuild the frame from
//! any `data` of the `data + parity` shards, so a lost datagram does not cost a
//! retransmission round trip.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use reed_solomon_simd::ReedSolomonEncoder;

use crate::wire::{Report, SHARD_HDR, ShardHeader, T_SHARD_RESENT};

/// Upper bound on data shards per frame (about 45 MB at 1400-byte datagrams).
const MAX_DATA_SHARDS: usize = 32_768;

/// Parity shards for `data` data shards at `parity_pct` percent; at least
/// `min_parity` when FEC is on, so one-datagram frames are protected too.
pub fn parity_count(data: usize, parity_pct: u32, min_parity: u16) -> usize {
    if parity_pct == 0 {
        return 0;
    }
    (data * parity_pct as usize).div_ceil(100).max(min_parity as usize).min(MAX_DATA_SHARDS)
}

/// Reusable Reed-Solomon frame encoder that caches its working buffers across
/// frames and writes each shard directly into its outgoing datagram buffer.
#[derive(Default)]
pub struct FrameEncoder {
    rs: Option<ReedSolomonEncoder>,
}

impl FrameEncoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Splits `data` into datagrams of at most `max_datagram` bytes (header included),
    /// data shards first, then parity shards.
    ///
    /// Panics if `max_datagram` leaves no room for payload or the frame would need
    /// more than 32 768 data shards.
    pub fn encode_frame(
        &mut self,
        frame: u32,
        data: &[u8],
        max_datagram: usize,
        parity_pct: u32,
        min_parity: u16,
    ) -> Vec<Vec<u8>> {
        self.encode_frame_parts(frame, &[], data, max_datagram, parity_pct, min_parity)
    }

    /// Splits the logical concatenation of `header` and `body` into datagrams of
    /// at most `max_datagram` bytes (shard header included) without copying them
    /// into an intermediate buffer; data shards first, then parity shards.
    ///
    /// Panics if `max_datagram` leaves no room for payload or the frame would need
    /// more than 32 768 data shards.
    pub fn encode_frame_parts(
        &mut self,
        frame: u32,
        header: &[u8],
        body: &[u8],
        max_datagram: usize,
        parity_pct: u32,
        min_parity: u16,
    ) -> Vec<Vec<u8>> {
        assert!(max_datagram >= SHARD_HDR + 2, "datagram too small");
        let total_len = header.len().checked_add(body.len()).expect("frame length overflow");
        // The Reed-Solomon library needs shard sizes that are a multiple of 2.
        let max_shard = (max_datagram - SHARD_HDR) & !1;
        let k = total_len.div_ceil(max_shard).max(1);
        assert!(k <= MAX_DATA_SHARDS, "frame too large");
        let shard_len = (total_len.div_ceil(k).max(2) + 1) & !1;
        let m = parity_count(k, parity_pct, min_parity).min(u16::MAX as usize - k);

        let mut rs = if m > 0 {
            if self.rs.as_mut().is_none_or(|rs| rs.reset(k, m, shard_len).is_err()) {
                self.rs = Some(ReedSolomonEncoder::new(k, m, shard_len).expect("shard counts and sizes are valid"));
            }
            self.rs.as_mut()
        } else {
            None
        };

        let mut datagrams = Vec::with_capacity(k + m);
        for i in 0..k {
            let mut d = Vec::with_capacity(SHARD_HDR + shard_len);
            ShardHeader {
                frame,
                index: i as u16,
                data: k as u16,
                parity: m as u16,
                frame_len: total_len as u32,
            }
            .write(&mut d);
            let start = (i * shard_len).min(total_len);
            let end = (start + shard_len).min(total_len);
            if start < header.len() {
                d.extend_from_slice(&header[start..end.min(header.len())]);
            }
            if end > header.len() {
                d.extend_from_slice(&body[start.saturating_sub(header.len())..end - header.len()]);
            }
            d.resize(SHARD_HDR + shard_len, 0);
            if let Some(rs) = rs.as_mut() {
                rs.add_original_shard(&d[SHARD_HDR..]).expect("shard count and size are valid");
            }
            datagrams.push(d);
        }

        if let Some(rs) = rs {
            let result = rs.encode().expect("shard counts and sizes are valid");
            for (j, parity_shard) in result.recovery_iter().enumerate() {
                let mut d = Vec::with_capacity(SHARD_HDR + shard_len);
                ShardHeader {
                    frame,
                    index: u16::try_from(k + j).expect("total shards fit in u16"),
                    data: k as u16,
                    parity: m as u16,
                    frame_len: total_len as u32,
                }
                .write(&mut d);
                d.extend_from_slice(parity_shard);
                datagrams.push(d);
            }
        }

        datagrams
    }
}

/// Splits `data` into datagrams of at most `max_datagram` bytes (header included),
/// data shards first, then parity shards.
///
/// Panics if `max_datagram` leaves no room for payload or the frame would need
/// more than 32 768 data shards.
pub fn encode_frame(frame: u32, data: &[u8], max_datagram: usize, parity_pct: u32, min_parity: u16) -> Vec<Vec<u8>> {
    FrameEncoder::new().encode_frame(frame, data, max_datagram, parity_pct, min_parity)
}

/// A frame the receiver can hand to the decoder.
#[derive(Debug)]
pub struct Completed {
    pub frame: u32,
    pub data: Vec<u8>,
    /// Parity shards were needed.
    pub recovered: bool,
    /// Shards sent again were needed.
    pub resent: bool,
}

struct Partial {
    data: u16,
    parity: u16,
    frame_len: u32,
    shard_len: usize,
    /// Every shard's payload at `index * shard_len`, data shards first, so
    /// the frame is the start of it and is handed out without a copy.
    slab: Vec<u8>,
    /// Shards here, sent first or again.
    seen: Vec<bool>,
    /// Shards that came the first time they were sent: what the loss report counts.
    first: Vec<bool>,
    received: u16,
    data_received: u16,
    resent_used: bool,
    /// When the latest shard of this frame came in.
    last_at: Instant,
    /// `Some(recovered)` once the frame has been handed out.
    done: Option<bool>,
}

impl Partial {
    fn assemble(&mut self) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.slab);
        out.truncate((self.frame_len as usize).min(self.data as usize * self.shard_len));
        out
    }

    fn try_recover(&mut self) -> Option<Vec<u8>> {
        let (k, sl) = (self.data as usize, self.shard_len);
        let here = self.slab.chunks_exact(sl).zip(&self.seen).enumerate();
        let here = here.filter(|(_, (_, seen))| **seen).map(|(i, (s, _))| (i, s));
        let originals = here.clone().filter(|&(i, _)| i < k);
        let parity = here.filter(|&(i, _)| i >= k).map(|(i, s)| (i - k, s));
        let restored = reed_solomon_simd::decode(k, self.parity as usize, originals, parity).ok()?;
        for (i, s) in restored {
            self.slab[i * sl..(i + 1) * sl].copy_from_slice(&s);
        }
        Some(self.assemble())
    }
}

/// Collects shards and hands out each frame as soon as it can be decoded.
/// Nothing is held back for ordering: a frame that completes is returned at once.
pub struct Assembler {
    frames: HashMap<u32, Partial>,
    retired: HashSet<u32>,
    newest_retired: u32,
    linger: Duration,
    pending: Report,
}

impl Assembler {
    /// `linger`: how long a frame is kept after its latest shard, to count late
    /// shards, before it goes into the loss report. Counting from the latest
    /// shard rather than the first lets a large frame on a slow link finish
    /// arriving instead of being written off half way.
    pub fn new(linger: Duration) -> Self {
        Assembler { frames: HashMap::new(), retired: HashSet::new(), newest_retired: 0, linger, pending: Report::default() }
    }

    /// See `new`.
    pub fn set_linger(&mut self, linger: Duration) {
        self.linger = linger;
    }

    /// Whether some frame is still kept (see `new`) and will go into a report.
    pub fn has_partials(&self) -> bool {
        !self.frames.is_empty()
    }

    pub fn push(&mut self, datagram: &[u8], now: Instant) -> Option<Completed> {
        let (h, body) = ShardHeader::parse(datagram)?;
        if self.retired.contains(&h.frame) {
            return None;
        }
        let resent = datagram[0] == T_SHARD_RESENT;
        let total = h.data as usize + h.parity as usize;
        let p = self.frames.entry(h.frame).or_insert_with(|| Partial {
            data: h.data,
            parity: h.parity,
            frame_len: h.frame_len,
            shard_len: body.len(),
            slab: vec![0; total * body.len()],
            seen: vec![false; total],
            first: vec![false; total],
            received: 0,
            data_received: 0,
            resent_used: false,
            last_at: now,
            done: None,
        });
        let i = h.index as usize;
        if p.data != h.data || p.parity != h.parity || p.shard_len != body.len() {
            return None;
        }
        if !resent {
            p.first[i] = true;
        }
        if p.seen[i] {
            return None;
        }
        p.seen[i] = true;
        p.last_at = now;
        p.received += 1;
        if i < p.data as usize {
            p.data_received += 1;
        }
        if p.done.is_some() {
            return None;
        }
        p.resent_used |= resent;
        p.slab[i * p.shard_len..(i + 1) * p.shard_len].copy_from_slice(body);
        let (data, recovered) = if p.data_received == p.data {
            (p.assemble(), false)
        } else if p.parity > 0 && p.received >= p.data {
            (p.try_recover()?, true)
        } else {
            return None;
        };
        p.done = Some(recovered);
        Some(Completed { frame: h.frame, data, recovered, resent: p.resent_used })
    }

    /// The shards of `frame` to ask for again: as many of the missing ones
    /// as it still needs (data shards first) and one more, in case one of
    /// them is lost too. Empty when nothing of it came: then all its data
    /// shards. `None` when it is complete or already given up.
    pub fn wanted(&self, frame: u32) -> Option<Vec<u16>> {
        if self.retired.contains(&frame) {
            return None;
        }
        let Some(p) = self.frames.get(&frame) else { return Some(Vec::new()) };
        if p.done.is_some() {
            return None;
        }
        let need = (p.data.saturating_sub(p.received)).max(1) as usize + 1;
        Some(
            (0..p.seen.len())
                .filter(|&i| !p.seen[i])
                .take(need.min(crate::wire::RESEND_MAX))
                .map(|i| i as u16)
                .collect(),
        )
    }

    /// Moves frames with no shard for more than `linger` into the report.
    pub fn expire(&mut self, now: Instant) {
        let linger = self.linger;
        let old: Vec<u32> =
            self.frames.iter().filter(|(_, p)| now.duration_since(p.last_at) > linger).map(|(f, _)| *f).collect();
        for f in old {
            let p = self.frames.remove(&f).expect("listed above");
            let r = &mut self.pending;
            r.shards_expected += p.data as u32 + p.parity as u32;
            r.shards_received += p.first.iter().filter(|&&s| s).count() as u32;
            let run = p.first.split(|&s| s).map(<[bool]>::len).max().unwrap_or(0);
            r.max_run = r.max_run.max(run.min(u8::MAX as usize) as u8);
            // A frame saved by shards sent again was more than parity could
            // repair: the sender should hear of it like of a lost one.
            match p.done {
                Some(_) if p.resent_used => r.frames_failed += 1,
                Some(false) => r.frames_ok += 1,
                Some(true) => r.frames_recovered += 1,
                None => r.frames_failed += 1,
            }
            self.retired.insert(f);
            self.newest_retired = self.newest_retired.max(f);
        }
        if self.retired.len() > 4096 {
            let floor = self.newest_retired.saturating_sub(2048);
            self.retired.retain(|f| *f >= floor);
        }
    }

    /// Counts since the last call.
    pub fn take_report(&mut self) -> Report {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_bytes(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + 3) as u8).collect()
    }

    #[test]
    fn splits_to_fit_datagrams() {
        let data = frame_bytes(41_666);
        let pkts = encode_frame(1, &data, 1200, 20, 2);
        let (h, _) = ShardHeader::parse(&pkts[0]).unwrap();
        assert!(pkts.iter().all(|p| p.len() <= 1200));
        assert_eq!(h.data as usize + h.parity as usize, pkts.len());
        assert_eq!(h.parity as usize, (h.data as usize * 20).div_ceil(100));
    }

    #[test]
    fn decodes_in_order_without_parity() {
        let data = frame_bytes(5000);
        let pkts = encode_frame(3, &data, 1200, 0, 2);
        let mut a = Assembler::new(Duration::from_millis(100));
        let now = Instant::now();
        let mut out = None;
        for p in &pkts {
            if let Some(c) = a.push(p, now) {
                out = Some(c);
            }
        }
        let c = out.expect("complete");
        assert_eq!(c.data, data);
        assert!(!c.recovered);
    }

    #[test]
    fn recovers_from_losses_up_to_parity() {
        let data = frame_bytes(41_666);
        let pkts = encode_frame(5, &data, 1400, 20, 2);
        let (h, _) = ShardHeader::parse(&pkts[0]).unwrap();
        let lose = h.parity as usize;
        let mut a = Assembler::new(Duration::from_millis(100));
        let t0 = Instant::now();
        let mut out = None;
        // Drop the first `lose` data shards, then deliver the rest in reverse order.
        for p in pkts.iter().skip(lose).rev() {
            if let Some(c) = a.push(p, t0) {
                out = Some(c);
            }
        }
        let c = out.expect("recovered");
        assert!(c.recovered);
        assert_eq!(c.data, data);
        a.expire(t0 + Duration::from_millis(200));
        let r = a.take_report();
        assert_eq!((r.frames_ok, r.frames_recovered, r.frames_failed), (0, 1, 0));
        assert_eq!(r.shards_expected as usize, pkts.len());
        assert_eq!(r.shards_received as usize, pkts.len() - lose);
        assert_eq!(r.max_run as usize, lose, "the first `lose` shards in a row");
    }

    #[test]
    fn slow_large_frame_is_not_written_off_while_arriving() {
        let data = frame_bytes(60_000);
        let pkts = encode_frame(4, &data, 1400, 0, 2);
        let mut a = Assembler::new(Duration::from_millis(100));
        let t0 = Instant::now();
        let mut out = None;
        // One shard every 10 ms: the whole frame takes far longer than `linger`.
        for (i, p) in pkts.iter().enumerate() {
            let t = t0 + Duration::from_millis(10 * i as u64);
            a.expire(t);
            if let Some(c) = a.push(p, t) {
                out = Some(c);
            }
        }
        assert!(pkts.len() * 10 > 300);
        assert_eq!(out.expect("completes").data, data);
        assert_eq!(a.take_report().frames_failed, 0);
    }

    #[test]
    fn reports_failed_frame_when_too_many_lost() {
        let data = frame_bytes(10_000);
        let pkts = encode_frame(9, &data, 1400, 20, 2);
        let (h, _) = ShardHeader::parse(&pkts[0]).unwrap();
        let mut a = Assembler::new(Duration::from_millis(100));
        let t0 = Instant::now();
        for p in pkts.iter().skip(h.parity as usize + 1) {
            assert!(a.push(p, t0).is_none());
        }
        a.expire(t0 + Duration::from_millis(200));
        let r = a.take_report();
        assert_eq!((r.frames_failed, r.max_run as u16), (1, h.parity + 1));
        // Shards arriving after the frame was reported are ignored.
        assert!(a.push(&pkts[0], t0 + Duration::from_millis(300)).is_none());
        a.expire(t0 + Duration::from_millis(500));
        assert_eq!(a.take_report(), Report::default());
    }

    #[test]
    fn shards_sent_again_complete_a_frame_but_not_the_loss_count() {
        let data = frame_bytes(10_000);
        let pkts = encode_frame(9, &data, 1400, 20, 2);
        let (h, _) = ShardHeader::parse(&pkts[0]).unwrap();
        let lost = h.parity as usize + 2;
        let mut a = Assembler::new(Duration::from_millis(100));
        let t0 = Instant::now();
        assert_eq!(a.wanted(9), Some(vec![]), "nothing came: all of it");
        for p in &pkts[lost..] {
            assert!(a.push(p, t0).is_none());
        }
        // Two shards short: the first three missing ones.
        assert_eq!(a.wanted(9), Some(vec![0, 1, 2]));
        assert!(a.push(&crate::wire::resent_shard(&pkts[0]), t0).is_none());
        let c = a.push(&crate::wire::resent_shard(&pkts[2]), t0).expect("complete");
        assert_eq!((c.data, c.resent), (data, true));
        assert_eq!(a.wanted(9), None);
        a.expire(t0 + Duration::from_millis(200));
        let r = a.take_report();
        assert_eq!(r.shards_received as usize, pkts.len() - lost, "resent shards are not first arrivals");
        assert_eq!((r.frames_failed, r.max_run as usize), (1, lost));
        assert_eq!(a.wanted(9), None, "given up");
    }

    #[test]
    fn small_frame_gets_min_parity() {
        let pkts = encode_frame(1, &[1, 2, 3], 1400, 20, 2);
        assert_eq!(pkts.len(), 3);
        let mut a = Assembler::new(Duration::from_millis(100));
        let c = a.push(&pkts[2], Instant::now()).expect("one parity shard is enough for one data shard");
        assert_eq!(c.data, vec![1, 2, 3]);
    }

    #[test]
    fn rejects_u16_overflow_shard_header() {
        let mut pkt = Vec::new();
        ShardHeader { frame: 1, index: 0, data: 32_768, parity: 32_768, frame_len: 100 }.write(&mut pkt);
        pkt.extend_from_slice(&[0u8; 4]);
        let mut a = Assembler::new(Duration::from_millis(100));
        assert!(a.push(&pkt, Instant::now()).is_none());
    }

    #[test]
    fn encode_frame_clamps_total_shards_to_u16_max() {
        let data = vec![0x5a; 65_536];
        let pkts = encode_frame(1, &data, SHARD_HDR + 2, 100, 2);
        assert_eq!(pkts.len(), u16::MAX as usize);
        let (first, _) = ShardHeader::parse(&pkts[0]).expect("first shard parses");
        assert_eq!(first.data, 32_768);
        assert_eq!(first.parity, 32_767);
        let (last, _) = ShardHeader::parse(pkts.last().unwrap()).expect("last shard parses");
        assert_eq!(last.index, u16::MAX - 1);
    }

    #[test]
    fn frame_encoder_reuses_across_varying_sizes_and_parity() {
        let mut enc = FrameEncoder::new();
        let cases: &[(u32, usize, usize, u32, u16)] = &[
            (1, 0, 1400, 20, 2),
            (2, 3, 1400, 20, 2),
            (3, 5_000, 1200, 0, 2),
            (4, 41_666, 1400, 20, 2),
            (5, 1_200, 1400, 50, 2),
            (6, 90_000, 1200, 10, 2),
            (7, 10_000, 1400, 0, 2),
            (8, 25_000, 1400, 35, 2),
        ];

        for &(frame, len, max_datagram, parity_pct, min_parity) in cases {
            let data = frame_bytes(len);
            let reused = enc.encode_frame(frame, &data, max_datagram, parity_pct, min_parity);
            let fresh = encode_frame(frame, &data, max_datagram, parity_pct, min_parity);
            assert_eq!(reused, fresh, "mismatch on frame {frame} (len={len}, parity={parity_pct})");

            let (h, _) = ShardHeader::parse(&reused[0]).unwrap();
            let mut a = Assembler::new(Duration::from_millis(100));
            let now = Instant::now();
            // Drop up to `h.parity` data shards when parity is enabled to verify RS recovery.
            let drop_count = (h.parity as usize).min(h.data as usize);
            let mut out = None;
            for p in reused.iter().skip(drop_count) {
                if let Some(c) = a.push(p, now) {
                    out = Some(c);
                }
            }
            let c = out.expect("frame decodes");
            assert_eq!(c.frame, frame);
            assert_eq!(c.data, data);
        }
    }

    #[test]
    fn encode_frame_parts_matches_encode_frame_byte_for_byte() {
        let mut enc_parts = FrameEncoder::new();
        let mut enc_flat = FrameEncoder::new();
        // (frame, header_len, body_len, max_datagram, parity_pct, min_parity)
        let cases: &[(u32, usize, usize, usize, u32, u16)] = &[
            (1, 0, 0, 1400, 20, 2),                // both empty
            (2, 0, 3, 1400, 20, 2),                // empty header, single shard
            (3, 0, 5_000, 1200, 20, 2),            // empty header, multi-shard
            (4, 9, 0, 1400, 20, 2),                // empty body, single shard
            (5, 9, 0, SHARD_HDR + 2, 25, 2),       // empty body, header spans multiple shards
            (6, 9, 100, 1400, 20, 2),              // normal 9-byte header, single shard
            (7, 9, 41_666, 1200, 20, 2),           // normal 9-byte header, multi-shard with parity
            (8, 9, 12_345, 1200, 0, 2),            // normal 9-byte header, multi-shard without parity
            (9, 9, 5, SHARD_HDR + 2, 30, 2),       // header > shard_len, odd straddle across shard boundary
            (10, 8, 7, SHARD_HDR + 2, 30, 2),      // header > shard_len, exact shard boundary
            (11, 25, 31, SHARD_HDR + 4, 20, 2),    // header spans 7 shards + body
            (12, 9, 5_091, SHARD_HDR + 100, 20, 2),// exact shard-multiple total length (51 * 100)
        ];

        for &(frame, hdr_len, body_len, max_datagram, parity_pct, min_parity) in cases {
            let header: Vec<u8> = (0..hdr_len).map(|i| (i * 13 + 5) as u8).collect();
            let body = frame_bytes(body_len);
            let mut combined = Vec::with_capacity(hdr_len + body_len);
            combined.extend_from_slice(&header);
            combined.extend_from_slice(&body);

            let by_parts = enc_parts.encode_frame_parts(frame, &header, &body, max_datagram, parity_pct, min_parity);
            let flat = enc_flat.encode_frame(frame, &combined, max_datagram, parity_pct, min_parity);
            assert_eq!(
                by_parts, flat,
                "mismatch on frame {frame} (hdr={hdr_len}, body={body_len}, max_dgram={max_datagram})"
            );

            // Verify assembled payload matches `combined` even when dropping up to `parity` data shards.
            let (h, _) = ShardHeader::parse(&by_parts[0]).unwrap();
            let mut a = Assembler::new(Duration::from_millis(100));
            let now = Instant::now();
            let drop_count = (h.parity as usize).min(h.data as usize);
            let mut out = None;
            for p in by_parts.iter().skip(drop_count) {
                if let Some(c) = a.push(p, now) {
                    out = Some(c);
                }
            }
            assert_eq!(out.expect("frame decodes").data, combined);
        }
    }
}
