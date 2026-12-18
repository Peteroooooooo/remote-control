use anyhow::bail;
use rc_proto::proto::{MAX_MSG, Msg};

const TAG_UNLOCK_MAC: u8 = 97;

fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: `b` is a valid, aligned mutable reference within `buf`.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

struct ZeroizeBufGuard {
    buf: Vec<u8>,
    force: bool,
}

impl Drop for ZeroizeBufGuard {
    fn drop(&mut self) {
        if self.force || self.buf.first().copied() == Some(TAG_UNLOCK_MAC) {
            zeroize_bytes(&mut self.buf);
        }
    }
}

/// Reads one message from the control stream.
pub async fn read_msg(recv: &mut iroh::endpoint::RecvStream) -> anyhow::Result<rc_proto::proto::Msg> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_MSG {
        bail!("control message of {len} bytes is too large");
    }
    let mut guard = ZeroizeBufGuard { buf: vec![0u8; len], force: false };
    recv.read_exact(&mut guard.buf).await?;
    let res = Msg::decode(&guard.buf);
    if matches!(res, Ok(Msg::UnlockMac { .. })) {
        guard.force = true;
    }
    res
}
