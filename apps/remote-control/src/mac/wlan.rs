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

// CoreLocation delivers permission changes on the creating thread's run
// loop. Keep the manager alive there for the asynchronous system prompt.
fn request_location() {
    use objc2::{msg_send, rc::{Retained, autoreleasepool}, runtime::{AnyClass, AnyObject}};
    use objc2_foundation::{NSBundle, NSString};

    thread_local! {
        static MANAGER: std::cell::OnceCell<Retained<AnyObject>> = const { std::cell::OnceCell::new() };
    }
    let request = || autoreleasepool(|_| unsafe {
        // Do not trigger a TCC termination for a bare CLI without Info.plist.
        let bundle = NSBundle::mainBundle();
        let usage: Option<Retained<AnyObject>> = msg_send![
            &*bundle, objectForInfoDictionaryKey: &*NSString::from_str("NSLocationUsageDescription")
        ];
        if usage.is_none() {
            return;
        }
        let path = c"/System/Library/Frameworks/CoreLocation.framework/CoreLocation";
        if libc::dlopen(path.as_ptr(), libc::RTLD_LAZY).is_null() {
            return;
        }
        let Some(class) = AnyClass::get(c"CLLocationManager") else { return };
        let status: i32 = msg_send![class, authorizationStatus];
        if status == 0 { // kCLAuthorizationStatusNotDetermined
            MANAGER.with(|manager| {
                let location = manager.get_or_init(|| msg_send![class, new]);
                let _: () = msg_send![&**location, requestWhenInUseAuthorization];
            });
        }
    });
    if objc2::MainThreadMarker::new().is_some() {
        request();
    } else {
        dispatch2::DispatchQueue::main().exec_async(request);
    }
}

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
                ONCE.call_once(|| {
                    request_location();
                    crate::log!("{}", crate::i18n::tr(
                        "宿舍 KVM 无法读取 Wi-Fi 名称。请检查 Wi-Fi 并在系统设置 → 隐私与安全性 → 定位服务中允许 rcY。",
                        "Dorm KVM cannot read the Wi-Fi name. Check Wi-Fi and allow rcY in System Settings → Privacy & Security → Location Services.",
                    ));
                });
                Vec::new()
            }
        }
    })
}
