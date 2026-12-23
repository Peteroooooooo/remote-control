//! macOS: Wi-Fi background scans are the system's business; nothing to hold.

/// Held while streaming (Windows turns off WLAN background scans).
pub struct LowLatency;

impl LowLatency {
    pub fn enter() -> Self {
        LowLatency
    }
}

#[link(name="CoreWLAN",kind="framework")]
unsafe extern "C" {}

pub(crate) fn allowed_ssid(names:&[String]) -> bool {
    use objc2::{class, msg_send, rc::{Retained,autoreleasepool}, runtime::AnyObject};
    autoreleasepool(|_| unsafe {
        let client: Retained<AnyObject> = msg_send![class!(CWWiFiClient), sharedWiFiClient];
        let interface: Option<Retained<AnyObject>> = msg_send![&*client, interface];
        let Some(interface) = interface else { return false };
        let ssid: Option<Retained<objc2_foundation::NSString>> = msg_send![&*interface, ssid];
        ssid.is_some_and(|s| !s.is_empty() && names.contains(&s.to_string()))
    })
}
