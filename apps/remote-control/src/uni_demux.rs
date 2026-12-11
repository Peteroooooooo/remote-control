//! Unidirectional QUIC stream demultiplexer for clipboard transfers and lossless audio.

use std::sync::Weak;

use bytes::Bytes;
use iroh::endpoint::Connection;
use tokio::sync::mpsc;

use crate::{
    clipsync::ClipSync,
    log,
    proto::{STREAM_AUDIO, STREAM_CLIPBOARD},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamKind {
    Clipboard,
    Audio,
    Unknown(u8),
}

pub(crate) fn classify_stream(tag: u8) -> StreamKind {
    match tag {
        STREAM_CLIPBOARD => StreamKind::Clipboard,
        STREAM_AUDIO => StreamKind::Audio,
        other => StreamKind::Unknown(other),
    }
}

/// Accepts incoming unidirectional streams on `conn`, dispatching clipboard
/// transfers to `clip` (when alive) and lossless audio frames to `audio_tx`.
pub async fn accept_uni_loop(
    conn: Connection,
    clip: Option<Weak<ClipSync>>,
    audio_tx: Option<mpsc::UnboundedSender<Bytes>>,
) {
    loop {
        let mut recv = tokio::select! {
            _ = conn.closed() => break,
            r = conn.accept_uni() => match r {
                Ok(r) => r,
                Err(_) => break,
            },
        };
        let (clip, conn, audio_tx) = (clip.clone(), conn.clone(), audio_tx.clone());
        tokio::spawn(async move {
            let mut kind = [0u8; 1];
            if recv.read_exact(&mut kind).await.is_err() {
                return;
            }
            match classify_stream(kind[0]) {
                StreamKind::Clipboard => {
                    crate::clipsync::handle_incoming_stream(recv, clip, conn).await;
                }
                StreamKind::Audio => {
                    if let Some(tx) = audio_tx {
                        crate::audio::wasapi::recv_lossless_stream(recv, tx).await;
                    } else {
                        let _ = recv.stop(0u32.into());
                    }
                }
                StreamKind::Unknown(other) => {
                    let _ = recv.stop(0u32.into());
                    log!("uni stream: unknown kind {other}");
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_stream_kinds() {
        assert_eq!(classify_stream(STREAM_CLIPBOARD), StreamKind::Clipboard);
        assert_eq!(classify_stream(STREAM_AUDIO), StreamKind::Audio);
        assert_eq!(classify_stream(0xFF), StreamKind::Unknown(0xFF));
    }
}
