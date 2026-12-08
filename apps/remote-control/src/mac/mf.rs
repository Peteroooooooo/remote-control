//! macOS: the codec names and Annex B helpers of `mf.rs` (Media Foundation
//! itself is Windows only; VideoToolbox encodes and decodes on the Mac).

#![allow(dead_code)]

use anyhow::Result;

/// Nothing to set up per thread on the Mac (Windows: COM and Media Foundation).
pub fn init_thread() -> Result<()> {
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
}

impl Codec {
    pub fn name(self) -> &'static str {
        match self {
            Codec::H264 => "H.264",
            Codec::Hevc => "HEVC",
        }
    }

    /// The NAL unit type of a header byte.
    pub fn nal_type(self, header: u8) -> u8 {
        match self {
            Codec::H264 => header & 0x1f,
            Codec::Hevc => (header >> 1) & 0x3f,
        }
    }

    /// Whether `nal_type` is the first parameter set in front of a key frame
    /// (SPS for H.264, VPS for HEVC).
    pub fn is_stream_header(self, nal_type: u8) -> bool {
        match self {
            Codec::H264 => nal_type == 7,
            Codec::Hevc => nal_type == 32,
        }
    }

    /// Whether `nal_type` is a CBR filler data NAL unit (H.264 type 12, HEVC FD_NUT type 38).
    pub fn is_filler(self, nal_type: u8) -> bool {
        match self {
            Codec::H264 => nal_type == 12,
            Codec::Hevc => nal_type == 38,
        }
    }
}

/// Removes CBR filler data NAL units (H.264 type 12, HEVC type 38) from an Annex B
/// stream in-place, returning the number of bytes removed (start codes included).
/// Fast path does zero allocations when no filler NAL unit is present.
pub fn strip_filler_nalus(data: &mut Vec<u8>, codec: Codec) -> usize {
    let b = data.as_slice();
    let mut has_filler = false;
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 {
            if codec.is_filler(codec.nal_type(b[i + 3])) {
                has_filler = true;
                break;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    if !has_filler {
        return 0;
    }
    // Collect `(start_code_begin, header_byte)` for each NAL unit.
    let mut units: Vec<(usize, u8)> = Vec::new();
    let mut prev_body = 0usize;
    let mut j = 0;
    while j + 3 < b.len() {
        if b[j] == 0 && b[j + 1] == 0 && b[j + 2] == 1 {
            let sc_start = if j > prev_body && b[j - 1] == 0 { j - 1 } else { j };
            units.push((sc_start, b[j + 3]));
            j += 3;
            prev_body = j;
        } else {
            j += 1;
        }
    }
    let old_len = b.len();
    let mut out = Vec::with_capacity(old_len);
    if let Some(&(first_sc, _)) = units.first()
        && first_sc > 0
    {
        out.extend_from_slice(&b[..first_sc]);
    }
    for (idx, &(sc_start, hdr)) in units.iter().enumerate() {
        let end = units.get(idx + 1).map_or(old_len, |&(next_sc, _)| next_sc);
        if !codec.is_filler(codec.nal_type(hdr)) {
            out.extend_from_slice(&b[sc_start..end]);
        }
    }
    let removed = old_len.saturating_sub(out.len());
    *data = out;
    removed
}

/// Bytes taken by filler data NAL units (type 12), start codes included.
/// CBR encoders pad frames with them; a decoder ignores them.
pub fn filler_bytes(b: &[u8]) -> usize {
    nal_units(b).filter(|u| u.first().is_some_and(|h| h & 0x1f == 12)).map(|u| u.len() + 3).sum()
}

/// The NAL units of an Annex B stream, without start codes.
pub fn nal_units(b: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 2 < b.len() {
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&s| {
            // A four-byte start code leaves one more zero at the end of the unit before.
            let e = s - 3;
            if e > 0 && b[e - 1] == 0 { e - 1 } else { e }
        })
        .chain(std::iter::once(b.len()))
        .collect();
    starts.into_iter().zip(ends).map(move |(s, e)| &b[s..e.max(s)])
}

/// Types of the NAL units in an Annex B byte stream.
pub fn nal_types(b: &[u8], codec: Codec) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 {
            out.push(codec.nal_type(b[i + 3]));
            i += 3;
        } else {
            i += 1;
        }
    }
    out
}

/// Whether an Annex B byte stream contains a stream header NAL unit
/// (SPS for H.264, VPS for HEVC), without allocating or scanning past the first match.
pub fn has_stream_header(b: &[u8], codec: Codec) -> bool {
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 {
            if codec.is_stream_header(codec.nal_type(b[i + 3])) {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}

