//! Additive OPEN kinds on rc/term/1. An explicit READY is required before raw data.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Channel {
    WslSsh = 6,
    KvmInput = 7,
    FileSync = 8,
    ClipboardExtended = 9,
    EnvTelemetry = 10,
    FileBrowse = 11,
}
pub const WSL_READY: &[u8] = b"v2/rcy/wsl-ssh/1";
pub const WSL_KIND: u8 = Channel::WslSsh as u8;
pub const KVM_KIND: u8 = Channel::KvmInput as u8;
pub const KVM_READY: &[u8] = b"v2/rcy/kvm/1";
pub const SYNC_KIND: u8 = Channel::FileSync as u8;
pub const SYNC_READY: &[u8] = b"v2/rcy/file-sync/1";
pub const BROWSE_KIND: u8 = Channel::FileBrowse as u8;
pub const BROWSE_READY: &[u8] = b"v2/rcy/file-browse/1";
