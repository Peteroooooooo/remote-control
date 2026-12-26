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
// OPEN.cwd is unused by legacy KVM servers. Keep OPEN.text and READY
// unchanged so a new controller can still discover a v1 host's platform.
pub const KVM_BOUNDS: &str = "rcy/kvm-bounds/1";
pub const KVM_BOUNDS_AUTO: &str = "rcy/kvm-bounds/1/auto";

pub fn kvm_bounds_offer(cwd: &str) -> Option<bool> {
    match cwd {
        KVM_BOUNDS => Some(false),
        KVM_BOUNDS_AUTO => Some(true),
        _ => None,
    }
}

// Only a controller that explicitly offered KVM_BOUNDS may receive these
// frames. Width and height stay in native coordinates (points on a Mac).
pub const KVM_BOUNDS_FRAME: u8 = 3;
pub const KVM_REVERSE_FRAME: u8 = 4;

pub fn kvm_bounds_frame(width: i32, height: i32, reciprocal: bool) -> [u8; 10] {
    let mut frame = [0; 10];
    frame[0] = KVM_BOUNDS_FRAME;
    frame[1] = u8::from(reciprocal);
    frame[2..6].copy_from_slice(&width.to_be_bytes());
    frame[6..].copy_from_slice(&height.to_be_bytes());
    frame
}

pub fn decode_kvm_bounds(frame: &[u8]) -> Option<((i32, i32), bool)> {
    let [KVM_BOUNDS_FRAME, flag @ 0..=1, bytes @ ..] = frame else { return None };
    if bytes.len() != 8 {
        return None;
    }
    let width = i32::from_be_bytes(bytes[..4].try_into().ok()?);
    let height = i32::from_be_bytes(bytes[4..].try_into().ok()?);
    let valid = 2..=1_048_576;
    (valid.contains(&width) && valid.contains(&height)).then_some(((width, height), *flag == 1))
}

#[test]
fn kvm_bounds_frames_validate_lengths_and_reject_degenerate_desktops() {
    let mut frame = kvm_bounds_frame(7680, 2160, true);
    assert_eq!(&frame[..2], &[3, 1]);
    assert_eq!(decode_kvm_bounds(&frame), Some(((7680, 2160), true)));
    assert_eq!(decode_kvm_bounds(&frame[..9]), None);
    frame[1] = 2;
    assert_eq!(decode_kvm_bounds(&frame), None);
    for bad in [-1, 0, 1, i32::MAX] {
        assert_eq!(decode_kvm_bounds(&kvm_bounds_frame(bad, 1080, false)), None);
        assert_eq!(decode_kvm_bounds(&kvm_bounds_frame(1920, bad, false)), None);
    }
}

#[test]
fn kvm_bounds_requires_an_explicit_versioned_offer() {
    assert_eq!(kvm_bounds_offer(""), None);
    assert_eq!(kvm_bounds_offer("rcy/kvm-bounds/2"), None);
    assert_eq!(kvm_bounds_offer(KVM_BOUNDS), Some(false));
    assert_eq!(kvm_bounds_offer(KVM_BOUNDS_AUTO), Some(true));
}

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
