//! Bidirectional clipboard sync over the session connection (`rc/desktop/3`).
//!
//! Wire format matches `apps/remote-control/src/clipsync.rs` identically:
//! - Control stream: `Msg::ClipOffer { seq, seen, format, bytes }` announces a local copy.
//! - Data stream: unidirectional stream at priority `-1` (below input/video/audio):
//!   `[u8 STREAM_CLIPBOARD][u32 BE seq][u32 BE seen][u8 format][u32 BE len][data]`.
//!
//! Supported formats on mobile controllers:
//! - `FORMAT_TEXT` (`1`): UTF-8 text (up to `MAX_TEXT`, 16 MiB).
//! - `FORMAT_PNG` (`2`): PNG image bytes (up to `MAX_TRANSFER`, 64 MiB).
//! - `FORMAT_FILES` (`3`): Windows file-list transfers are politely ignored on mobile.

use std::sync::{Arc, Mutex};

use iroh::endpoint::{Connection, RecvStream};
use rc_proto::proto::{Msg, STREAM_CLIPBOARD};
use tokio::{sync::mpsc, task::AbortHandle};

use crate::session::Callback;

/// Wire clipboard format: UTF-8 plain text.
pub const FORMAT_TEXT: u8 = 1;
/// Wire clipboard format: PNG image bytes.
pub const FORMAT_PNG: u8 = 2;
/// Wire clipboard format: desktop file list (unsupported on mobile).
pub const FORMAT_FILES: u8 = 3;

/// Largest UTF-8 text accepted/sent (16 MiB, matching desktop `clipboard.rs`).
pub const MAX_TEXT: usize = 16 << 20;
/// Largest clipboard transfer accepted/sent (64 MiB, matching desktop `clipboard.rs`).
pub const MAX_TRANSFER: usize = 64 << 20;

/// Cap initial buffer pre-allocation so a corrupt/oversized header cannot OOM before data arrives.
const INITIAL_RESERVE_CAP: usize = 1 << 20;

/// Returns true when `(format, len)` is supported and within protocol limits.
pub fn validate_payload(format: u8, len: usize) -> bool {
    match format {
        FORMAT_TEXT => len > 0 && len <= MAX_TEXT,
        FORMAT_PNG => len > 0 && len <= MAX_TRANSFER,
        _ => false,
    }
}

/// Encodes the 14-byte unidirectional clipboard stream header.
pub fn encode_stream_header(seq: u32, seen: u32, format: u8, len: u32) -> [u8; 14] {
    let mut head = [0u8; 14];
    head[0] = STREAM_CLIPBOARD;
    head[1..5].copy_from_slice(&seq.to_be_bytes());
    head[5..9].copy_from_slice(&seen.to_be_bytes());
    head[9] = format;
    head[10..14].copy_from_slice(&len.to_be_bytes());
    head
}

/// Decodes the 13-byte header following the leading `STREAM_CLIPBOARD` kind byte.
pub fn decode_stream_header(head: &[u8; 13]) -> (u32, u32, u8, usize) {
    let seq = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
    let seen = u32::from_be_bytes([head[4], head[5], head[6], head[7]]);
    let format = head[8];
    let len = u32::from_be_bytes([head[9], head[10], head[11], head[12]]) as usize;
    (seq, seen, format, len)
}

/// Causal ordering state machine for bidirectional clipboard sync.
///
/// Matches `apps/remote-control/src/clipsync.rs::Order`: each side numbers its own
/// copies starting at 1 and tags each copy with the latest remote `seq` it had heard
/// of (`seen`). When both sides copy concurrently (neither knew of the other), the
/// host (`host = true`) wins so both sides converge to the same clipboard content.
#[derive(Debug, Clone)]
pub struct ClipOrder {
    host: bool,
    local: u32,
    local_seen: u32,
    remote: u32,
    applied: u32,
}

impl ClipOrder {
    pub fn new(host: bool) -> Self {
        Self { host, local: 0, local_seen: 0, remote: 0, applied: 0 }
    }

    /// Numbers a new local copy and returns `(seq, seen)`.
    pub fn local_copy(&mut self) -> (u32, u32) {
        self.local = self.local.saturating_add(1);
        self.local_seen = self.remote;
        (self.local, self.local_seen)
    }

    /// Rolls back the last numbered copy if it could not be offered.
    pub fn unsent(&mut self) {
        self.local = self.local.saturating_sub(1);
    }

    /// Records that the peer announced or started sending copy `seq`.
    pub fn heard(&mut self, seq: u32) {
        self.remote = self.remote.max(seq);
    }

    /// Whether remote copy `seq` can still win (if false, stop receiving it early).
    pub fn wanted(&self, seq: u32) -> bool {
        seq >= self.remote && seq > self.applied && self.local_seen < seq
    }

    /// Decides whether a fully received remote copy `(seq, seen)` should be applied.
    pub fn apply(&mut self, seq: u32, seen: u32) -> bool {
        self.heard(seq);
        let ok = self.wanted(seq) && (seen >= self.local || !self.host);
        if ok {
            self.applied = seq;
        }
        ok
    }
}

/// Per-connection clipboard sync controller (viewer side: `host = false`).
///
/// Created fresh on every QUIC connection (including redials and route switches)
/// because the Windows host starts a new `ClipSync` with `seq = 1` per connection.
pub struct ClipSession {
    conn: Connection,
    ctrl_tx: mpsc::UnboundedSender<Msg>,
    order: Mutex<ClipOrder>,
    current_send: Mutex<Option<AbortHandle>>,
}

impl ClipSession {
    pub fn new(conn: Connection, ctrl_tx: mpsc::UnboundedSender<Msg>) -> Self {
        Self {
            conn,
            ctrl_tx,
            order: Mutex::new(ClipOrder::new(false)),
            current_send: Mutex::new(None),
        }
    }

    /// Records an incoming `Msg::ClipOffer` from the host.
    pub fn on_offer(&self, seq: u32) {
        self.order.lock().unwrap_or_else(|e| e.into_inner()).heard(seq);
    }

    /// Announces and streams a local clipboard copy to the host.
    pub fn send_local(&self, format: u8, data: Vec<u8>) {
        if !validate_payload(format, data.len()) {
            return;
        }
        let Ok(bytes_len) = u32::try_from(data.len()) else {
            return;
        };
        let (seq, seen) = self.order.lock().unwrap_or_else(|e| e.into_inner()).local_copy();
        if self.ctrl_tx.send(Msg::ClipOffer { seq, seen, format, bytes: bytes_len }).is_err() {
            self.order.lock().unwrap_or_else(|e| e.into_inner()).unsent();
            return;
        }
        let conn = self.conn.clone();
        let handle = tokio::spawn(async move {
            let _ = send_one(&conn, seq, seen, format, &data).await;
        })
        .abort_handle();

        let mut slot = self.current_send.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = slot.replace(handle) {
            prev.abort();
        }
    }

    /// Receives one `STREAM_CLIPBOARD` unidirectional stream from the host and
    /// delivers it to `cb.on_clipboard` if it is still the newest copy.
    pub async fn receive_stream(&self, mut r: RecvStream, cb: Arc<dyn Callback>, token: u64) {
        let mut head = [0u8; 13];
        if r.read_exact(&mut head).await.is_err() {
            return;
        }
        let (seq, seen, format, len) = decode_stream_header(&head);
        if !validate_payload(format, len) {
            let _ = r.stop(0u32.into());
            return;
        }
        self.order.lock().unwrap_or_else(|e| e.into_inner()).heard(seq);

        let mut data = Vec::with_capacity(len.min(INITIAL_RESERVE_CAP));
        while data.len() < len {
            let still_wanted = self.order.lock().unwrap_or_else(|e| e.into_inner()).wanted(seq);
            if !still_wanted {
                let _ = r.stop(0u32.into());
                return;
            }
            match r.read_chunk(len - data.len()).await {
                Ok(Some(chunk)) => data.extend_from_slice(&chunk),
                Ok(None) | Err(_) => return,
            }
        }
        if data.len() != len {
            return;
        }
        let should_apply = self.order.lock().unwrap_or_else(|e| e.into_inner()).apply(seq, seen);
        if should_apply {
            cb.on_clipboard(token, format, &data);
        }
    }

    pub fn abort_pending(&self) {
        if let Some(h) = self.current_send.lock().unwrap_or_else(|e| e.into_inner()).take() {
            h.abort();
        }
    }
}

impl Drop for ClipSession {
    fn drop(&mut self) {
        self.abort_pending();
    }
}

async fn send_one(conn: &Connection, seq: u32, seen: u32, format: u8, data: &[u8]) -> Result<(), ()> {
    let mut s = conn.open_uni().await.map_err(|_| ())?;
    let _ = s.set_priority(-1);
    let head = encode_stream_header(seq, seen, format, data.len() as u32);
    s.write_all(&head).await.map_err(|_| ())?;
    s.write_all(data).await.map_err(|_| ())?;
    s.finish().map_err(|_| ())?;
    let _ = s.stopped().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_alternating_copies_both_sides_converge() {
        let (mut host, mut viewer) = (ClipOrder::new(true), ClipOrder::new(false));

        let (v1, v1_seen) = viewer.local_copy();
        assert_eq!((v1, v1_seen), (1, 0));
        assert!(host.apply(v1, v1_seen));

        let (h1, h1_seen) = host.local_copy();
        assert_eq!((h1, h1_seen), (1, 1));
        viewer.heard(h1);
        assert!(viewer.apply(h1, h1_seen));

        let (v2, v2_seen) = viewer.local_copy();
        assert_eq!((v2, v2_seen), (2, 1));
        assert!(host.apply(v2, v2_seen));
    }

    #[test]
    fn order_simultaneous_copies_host_wins_tie() {
        let (mut host, mut viewer) = (ClipOrder::new(true), ClipOrder::new(false));
        let (h1, h1_seen) = host.local_copy();
        let (v1, v1_seen) = viewer.local_copy();
        assert_eq!((h1, h1_seen), (1, 0));
        assert_eq!((v1, v1_seen), (1, 0));

        // Viewer accepts host's tie-breaking copy; host rejects viewer's concurrent copy.
        assert!(viewer.apply(h1, h1_seen));
        assert!(!host.apply(v1, v1_seen));
    }

    #[test]
    fn order_local_copy_after_hearing_offer_cancels_in_flight_remote() {
        let (mut host, mut viewer) = (ClipOrder::new(true), ClipOrder::new(false));
        let (h1, h1_seen) = host.local_copy();
        viewer.heard(h1);

        // User copies locally on iOS before host's large PNG finishes downloading.
        let (v1, v1_seen) = viewer.local_copy();
        assert_eq!(v1_seen, 1);
        assert!(!viewer.wanted(h1));
        assert!(!viewer.apply(h1, h1_seen));
        assert!(host.apply(v1, v1_seen));
    }

    #[test]
    fn order_unsent_rolls_back_seq() {
        let mut viewer = ClipOrder::new(false);
        assert_eq!(viewer.local_copy(), (1, 0));
        viewer.unsent();
        assert_eq!(viewer.local_copy(), (1, 0));
    }

    #[test]
    fn wire_header_roundtrip() {
        let head = encode_stream_header(42, 7, FORMAT_PNG, 123_456);
        assert_eq!(head[0], STREAM_CLIPBOARD);
        let tail: [u8; 13] = head[1..14].try_into().unwrap();
        assert_eq!(decode_stream_header(&tail), (42, 7, FORMAT_PNG, 123_456));
    }

    #[test]
    fn validate_payload_checks_format_and_bounds() {
        assert!(!validate_payload(FORMAT_TEXT, 0));
        assert!(validate_payload(FORMAT_TEXT, 1));
        assert!(validate_payload(FORMAT_TEXT, MAX_TEXT));
        assert!(!validate_payload(FORMAT_TEXT, MAX_TEXT + 1));

        assert!(!validate_payload(FORMAT_PNG, 0));
        assert!(validate_payload(FORMAT_PNG, MAX_TRANSFER));
        assert!(!validate_payload(FORMAT_PNG, MAX_TRANSFER + 1));

        assert!(!validate_payload(FORMAT_FILES, 128));
        assert!(!validate_payload(99, 16));
    }
}
