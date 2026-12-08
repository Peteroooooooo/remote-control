//! macOS: no privacy screen (it needs a virtual display and blanking the
//! physical ones). The controller is told it is not allowed.

#![allow(dead_code)]

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Result, bail};

use crate::vdisplay::VirtualDisplayManager;

pub const RECONNECT_GRACE: Duration = Duration::from_secs(12);
pub const TIMEOUT_RECONNECT_GRACE: Duration = Duration::from_secs(4);

pub fn recovery_path(key_path: &Path) -> PathBuf {
    key_path.with_file_name("privacy.recover")
}

#[derive(Clone, Default)]
pub struct PrivacyController;

impl PrivacyController {
    pub fn new(_key_path: PathBuf, _service: bool, _vdisplay: Option<VirtualDisplayManager>) -> Self {
        PrivacyController
    }

    pub fn is_active(&self) -> bool {
        false
    }

    pub fn recover_if_needed(&self) {}

    pub fn enable(&self, _peer_id: &str, _peer_name: &str) -> Result<String> {
        bail!("{}", crate::i18n::tr("这台 Mac 暂不支持隐私屏", "Privacy screen is not supported on this Mac yet"))
    }

    pub fn disable(&self, _lock_first: bool) -> Result<()> {
        Ok(())
    }

    pub fn protected_display(&self) -> Option<String> {
        None
    }

    pub fn lock_error(&self) -> String {
        String::new()
    }

    pub fn on_peer_connected(&self, _peer_id: &str) -> bool {
        false
    }

    /// Locks the Mac after the controller left (the viewer's "lock on disconnect").
    pub fn lock_on_disconnect(&self, peer_id: &str, grace: Duration) {
        let peer = peer_id.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(grace);
            crate::log!("privacy: {peer} left with lock-on-disconnect: locking the screen");
            lock_screen();
        });
    }

    pub fn on_peer_disconnected(&self, _peer_id: &str, _grace: Duration) {}

    pub fn on_host_disconnect(&self) {}

    pub fn shutdown(&self, _os_shutdown: bool) {}
}

/// Locks the screen (as Ctrl+Cmd+Q does): `SACLockScreenImmediate` from the
/// system's private login framework, looked up at run time; else the display
/// sleeps (which locks when a password is required after sleep).
pub fn lock_screen() {
    const LOGIN: &std::ffi::CStr = c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login";
    unsafe {
        let lib = libc::dlopen(LOGIN.as_ptr(), libc::RTLD_LAZY);
        if !lib.is_null() {
            let f = libc::dlsym(lib, c"SACLockScreenImmediate".as_ptr());
            if !f.is_null() {
                let lock: extern "C" fn() -> i32 = std::mem::transmute(f);
                lock();
                return;
            }
        }
    }
    let _ = std::process::Command::new("/usr/bin/pmset").arg("displaysleepnow").status();
}
