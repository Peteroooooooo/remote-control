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
// Only use an extended READY when OPEN explicitly advertised a platform.
// Legacy clients require an exact match on KVM_READY.
pub const KVM_READY_MAC: &[u8] = b"v2/rcy/kvm/1/macos";
pub const KVM_READY_PC: &[u8] = b"v2/rcy/kvm/1/windows";

pub fn kvm_ready(client: &str) -> &'static [u8] {
    match client {
        "macos" | "windows" if cfg!(target_os = "macos") => KVM_READY_MAC,
        "macos" | "windows" => KVM_READY_PC,
        _ => KVM_READY,
    }
}

#[test]
fn kvm_legacy_ready_is_not_extended() {
    assert_eq!(kvm_ready(""), KVM_READY);
    assert_eq!(kvm_ready("unknown"), KVM_READY);
    assert_ne!(kvm_ready("macos"), KVM_READY);
}
pub const SYNC_KIND: u8 = Channel::FileSync as u8;
pub const SYNC_READY: &[u8] = b"v2/rcy/file-sync/1";
pub const BROWSE_KIND: u8 = Channel::FileBrowse as u8;
pub const BROWSE_READY: &[u8] = b"v2/rcy/file-browse/1";
