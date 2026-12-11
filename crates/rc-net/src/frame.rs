use anyhow::bail;
use rc_proto::proto::{MAX_MSG, Msg};

/// Reads one message from the control stream.
pub async fn read_msg(recv: &mut iroh::endpoint::RecvStream) -> anyhow::Result<rc_proto::proto::Msg> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_MSG {
        bail!("control message of {len} bytes is too large");
    }
    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf).await?;
    Msg::decode(&buf)
}
