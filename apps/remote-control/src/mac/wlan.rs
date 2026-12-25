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

pub(crate) fn ssids() -> Vec<(String, String)> {
    use objc2::{class, msg_send, rc::{Retained,autoreleasepool}, runtime::AnyObject};
    autoreleasepool(|_| unsafe {
        let client: Retained<AnyObject> = msg_send![class!(CWWiFiClient), sharedWiFiClient];
        let interface: Option<Retained<AnyObject>> = msg_send![&*client, interface];
        let Some(interface) = interface else { return Vec::new() };
        let ssid: Option<Retained<objc2_foundation::NSString>> = msg_send![&*interface, ssid];
        let name: Option<Retained<objc2_foundation::NSString>> = msg_send![&*interface, interfaceName];
        match (name, ssid) {
            (Some(name), Some(ssid)) if !ssid.is_empty() => vec![(name.to_string(), ssid.to_string())],
            _ => {
                static ONCE: std::sync::Once = std::sync::Once::new();
                ONCE.call_once(|| crate::log!("Dorm KVM: Wi-Fi name unavailable. Check the Wi-Fi connection and allow Location Services for rcY in System Settings > Privacy & Security."));
                Vec::new()
            }
        }
    })
}
