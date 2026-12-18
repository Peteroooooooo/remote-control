//! Control-stream wire encoding. Queue scheduling and takeover policy stay with the endpoint.

use rc_proto::proto::Msg;

/// Stale across a writer change on both desktop and mobile. Lock-key sync,
/// touch frames and releases have endpoint-specific rules.
pub fn is_common_input(m: &Msg) -> bool {
    matches!(
        m,
        Msg::MouseMove { .. }
            | Msg::MouseDelta { .. }
            | Msg::MouseButton { .. }
            | Msg::Pen { .. }
            | Msg::Wheel { .. }
            | Msg::Key { .. }
            | Msg::TextInput { .. }
            | Msg::GamepadState(_)
    )
}

/// Control message paired with its enqueue-time `InputTick` timestamp (if input).
#[derive(Debug)]
pub struct StampedMsg {
    pub msg: Msg,
    pub tick_ms: Option<u32>,
}

impl StampedMsg {
    pub fn plain(msg: Msg) -> Self {
        Self { msg, tick_ms: None }
    }
}

impl Drop for StampedMsg {
    fn drop(&mut self) {
        zeroize_msg(&mut self.msg);
    }
}

pub(crate) fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: `b` is a valid, aligned mutable reference within `buf`.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

pub fn zeroize_string(s: &mut String) {
    // SAFETY: zeroing raw UTF-8 bytes before clearing leaves an empty valid UTF-8 `String`.
    unsafe { zeroize_bytes(s.as_bytes_mut()) };
    s.clear();
}

/// Wipes the password of a `Msg::UnlockMac`; any other message is left as it is.
pub fn zeroize_msg(msg: &mut Msg) {
    if let Msg::UnlockMac { password } = msg {
        zeroize_string(password);
    }
}

/// Zeroizes any `Msg::UnlockMac` passwords left in `batch` and clears the vector.
pub fn zeroize_and_clear_stamped_batch(batch: &mut Vec<StampedMsg>) {
    for item in batch.iter_mut() {
        zeroize_msg(&mut item.msg);
    }
    batch.clear();
}

/// Owned wire buffer for a single sensitive frame (`Msg::UnlockMac`), allocated at exact
/// capacity (no `Vec` reallocation copies) and volatile-zeroized on drop.
pub struct SensitiveWire(Vec<u8>);

impl SensitiveWire {
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for SensitiveWire {
    fn drop(&mut self) {
        zeroize_bytes(&mut self.0);
        self.0.clear();
    }
}

/// One wire chunk produced by [`encode_next_chunk`].
pub enum EncodedChunk<'a> {
    Shared(&'a [u8]),
    Sensitive(SensitiveWire),
}

impl EncodedChunk<'_> {
    pub fn as_slice(&self) -> &[u8] {
        match self {
            Self::Shared(b) => b,
            Self::Sensitive(s) => s.as_slice(),
        }
    }
}

/// Encodes the next chunk from `batch[*cursor..]`, isolating each `Msg::UnlockMac` into its
/// own exact-capacity [`SensitiveWire`] frame (wiped on drop) and wiping the message's
/// password once encoded, so plaintext password bytes never enter the reusable `wire`
/// buffer, which outlives the batch and is not wiped. Ordinary messages between `UnlockMac`
/// frames are batched into `wire` as usual while preserving `last_tick`. This covers only
/// buffers owned here: the QUIC stream may keep its own copy of a frame it was given.
pub fn encode_next_chunk<'a>(
    wire: &'a mut Vec<u8>,
    batch: &mut [StampedMsg],
    cursor: &mut usize,
    last_tick: &mut Option<u32>,
) -> Option<EncodedChunk<'a>> {
    if *cursor >= batch.len() {
        return None;
    }
    if matches!(batch[*cursor].msg, Msg::UnlockMac { .. }) {
        let frame = batch[*cursor].msg.encode();
        zeroize_msg(&mut batch[*cursor].msg);
        *cursor += 1;
        return Some(EncodedChunk::Sensitive(SensitiveWire(frame)));
    }
    wire.clear();
    while *cursor < batch.len() && !matches!(batch[*cursor].msg, Msg::UnlockMac { .. }) {
        let item = &batch[*cursor];
        if let Some(ms) = item.tick_ms {
            if *last_tick != Some(ms) {
                Msg::InputTick { ms }.append_encoded(wire);
                *last_tick = Some(ms);
            }
        } else if matches!(item.msg, Msg::Throttle { .. }) {
            *last_tick = None;
        }
        item.msg.append_encoded(wire);
        *cursor += 1;
    }
    Some(EncodedChunk::Shared(wire.as_slice()))
}

/// Encodes a batch of stamped control messages into one wire buffer, emitting
/// `Msg::InputTick` before any stamped input message whenever its enqueue
/// timestamp changes (or after `Msg::Throttle`, which may reset `InputGuard`
/// on the host).
pub fn encode_stamped_batch(wire: &mut Vec<u8>, items: impl IntoIterator<Item = StampedMsg>) {
    let mut last_tick: Option<u32> = None;
    for item in items {
        if let Some(ms) = item.tick_ms {
            if last_tick != Some(ms) {
                Msg::InputTick { ms }.append_encoded(wire);
                last_tick = Some(ms);
            }
        } else if matches!(item.msg, Msg::Throttle { .. }) {
            last_tick = None;
        }
        item.msg.append_encoded(wire);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_wire(mut buf: &[u8]) -> Vec<Msg> {
        let mut out = Vec::new();
        while !buf.is_empty() {
            let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            out.push(Msg::decode(&buf[4..4 + len]).unwrap());
            buf = &buf[4 + len..];
        }
        out
    }

    #[test]
    fn encode_next_chunk_isolates_unlock_mac_without_reallocation() {
        let mut batch = vec![
            StampedMsg { msg: Msg::MouseMove { x: 1, y: 2 }, tick_ms: Some(10) },
            StampedMsg::plain(Msg::UnlockMac { password: "S3cr3tPassword!".into() }),
            StampedMsg { msg: Msg::Key { scan: 0x1e, down: true }, tick_ms: Some(10) },
            StampedMsg::plain(Msg::UnlockMac { password: "SecondPassword!".into() }),
        ];
        let mut wire = Vec::with_capacity(64);
        let mut cursor = 0;
        let mut last_tick = None;

        // Chunk 1: ordinary frame before first UnlockMac.
        let c1 = encode_next_chunk(&mut wire, &mut batch, &mut cursor, &mut last_tick).unwrap();
        assert!(matches!(c1, EncodedChunk::Shared(_)));
        assert_eq!(decode_wire(c1.as_slice()), vec![Msg::InputTick { ms: 10 }, Msg::MouseMove { x: 1, y: 2 }]);

        // Chunk 2: first UnlockMac isolated in its own exact-capacity SensitiveWire.
        let c2 = encode_next_chunk(&mut wire, &mut batch, &mut cursor, &mut last_tick).unwrap();
        match c2 {
            EncodedChunk::Sensitive(s) => {
                assert_eq!(s.0.len(), s.0.capacity());
                assert_eq!(decode_wire(s.as_slice()), vec![Msg::UnlockMac { password: "S3cr3tPassword!".into() }]);
            }
            EncodedChunk::Shared(_) => panic!("expected Sensitive chunk for UnlockMac"),
        }
        assert!(matches!(&batch[1].msg, Msg::UnlockMac { password } if password.is_empty()));

        // Chunk 3: ordinary frame after first UnlockMac (reuses last_tick = Some(10)).
        let c3 = encode_next_chunk(&mut wire, &mut batch, &mut cursor, &mut last_tick).unwrap();
        assert!(matches!(c3, EncodedChunk::Shared(_)));
        assert_eq!(decode_wire(c3.as_slice()), vec![Msg::Key { scan: 0x1e, down: true }]);

        // Chunk 4: second UnlockMac isolated.
        let c4 = encode_next_chunk(&mut wire, &mut batch, &mut cursor, &mut last_tick).unwrap();
        match c4 {
            EncodedChunk::Sensitive(s) => {
                assert_eq!(s.0.len(), s.0.capacity());
                assert_eq!(decode_wire(s.as_slice()), vec![Msg::UnlockMac { password: "SecondPassword!".into() }]);
            }
            EncodedChunk::Shared(_) => panic!("expected Sensitive chunk for second UnlockMac"),
        }
        assert!(encode_next_chunk(&mut wire, &mut batch, &mut cursor, &mut last_tick).is_none());
    }

    #[test]
    fn stamped_msg_drop_and_early_exit_guard_zeroize_tail_unlock_mac() {
        assert!(std::mem::needs_drop::<StampedMsg>());

        let mut secret = String::from("TailS3cr3tPass!");
        let len = secret.len();
        zeroize_string(&mut secret);
        assert!(secret.is_empty());
        assert!(secret.capacity() >= len);
        // Look at the old bytes through the owner, not through a pointer kept across
        // the `&mut` borrow `zeroize_string` took (that would be UB under Stacked Borrows).
        // SAFETY: the buffer is unchanged and its first `len` bytes were initialized,
        // then zeroed (valid UTF-8); the length goes back to 0 before `secret` is used again.
        let bytes = unsafe {
            let bytes = secret.as_mut_vec();
            bytes.set_len(len);
            bytes
        };
        assert!(bytes.iter().all(|&b| b == 0));
        bytes.clear();

        let mut msg = Msg::UnlockMac { password: "MsgS3cr3t!".into() };
        zeroize_msg(&mut msg);
        assert_eq!(msg, Msg::UnlockMac { password: String::new() });
        let mut other = Msg::Key { scan: 0x1e, down: true };
        zeroize_msg(&mut other);
        assert_eq!(other, Msg::Key { scan: 0x1e, down: true });

        struct BatchZeroizeGuard<'a>(&'a mut Vec<StampedMsg>);
        impl Drop for BatchZeroizeGuard<'_> {
            fn drop(&mut self) {
                zeroize_and_clear_stamped_batch(self.0);
            }
        }

        let mut batch = vec![
            StampedMsg { msg: Msg::MouseMove { x: 3, y: 4 }, tick_ms: Some(20) },
            StampedMsg::plain(Msg::UnlockMac { password: "TailUnlockPassword!".into() }),
        ];
        {
            let guard = BatchZeroizeGuard(&mut batch);
            let mut wire = Vec::with_capacity(64);
            let mut cursor = 0;
            let mut last_tick = None;
            // Encode only the first chunk, then simulate cancellation before the tail UnlockMac.
            let c1 = encode_next_chunk(&mut wire, guard.0, &mut cursor, &mut last_tick).unwrap();
            assert!(matches!(c1, EncodedChunk::Shared(_)));
            assert_eq!(cursor, 1);
            assert!(matches!(&guard.0[1].msg, Msg::UnlockMac { password } if !password.is_empty()));
        }
        assert!(batch.is_empty());
    }
}
