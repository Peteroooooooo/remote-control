//! macOS: keep the Mac and its display awake while someone is connected
//! (IOKit power assertions), and wake a sleeping display. While the lobby
//! runs in the background, a Mac on mains power does not go to sleep: the
//! display still goes dark and the screen still locks as set in System
//! Settings, but the Mac stays reachable (Windows: the service's helper).

use std::{
    ffi::c_void,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use crate::log;

/// The lobby's "keep awake" setting (Windows: stay awake on mains power).
pub static STAY_AWAKE: AtomicBool = AtomicBool::new(true);

type IOPMAssertionID = u32;
type CFStringRef = *const c_void;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: CFStringRef,
        level: u32,
        name: CFStringRef,
        id: *mut IOPMAssertionID,
    ) -> i32;
    fn IOPMAssertionRelease(id: IOPMAssertionID) -> i32;
    fn IOPMAssertionDeclareUserActivity(name: CFStringRef, user_type: u32, id: *mut IOPMAssertionID) -> i32;
    fn IOPSCopyPowerSourcesInfo() -> *const c_void;
    fn IOPSGetProvidingPowerSourceType(snapshot: *const c_void) -> CFStringRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
    fn CFEqual(a: *const c_void, b: *const c_void) -> u8;
}

const K_IOPM_ASSERTION_LEVEL_ON: u32 = 255;

fn cfstr(s: &str) -> CFStringRef {
    crate::macsys::cf_string(s)
}

fn assert(kind: &str, why: &str) -> Option<IOPMAssertionID> {
    let (k, n) = (cfstr(kind), cfstr(why));
    let mut id = 0;
    let r = unsafe { IOPMAssertionCreateWithName(k, K_IOPM_ASSERTION_LEVEL_ON, n, &mut id) };
    unsafe {
        CFRelease(k);
        CFRelease(n);
    }
    (r == 0).then_some(id)
}

/// Whether the Mac runs on mains power (a Mac without a battery always does).
fn on_mains() -> bool {
    unsafe {
        let info = IOPSCopyPowerSourcesInfo();
        if info.is_null() {
            return true;
        }
        let kind = IOPSGetProvidingPowerSourceType(info);
        let ac = cfstr("AC Power");
        let on = kind.is_null() || CFEqual(kind, ac) != 0;
        CFRelease(ac);
        CFRelease(info);
        on
    }
}

/// Keeps the Mac from sleeping while it is plugged in and the setting is on,
/// for as long as this process runs (the assertion ends with it). Only system
/// sleep: the display sleeps and the screen locks as usual.
pub fn stay_awake_on_mains() {
    let r = std::thread::Builder::new().name("stay-awake".into()).spawn(|| {
        let mut was = None;
        let mut held: Option<IOPMAssertionID> = None;
        loop {
            let state = STAY_AWAKE.load(Ordering::SeqCst).then(on_mains);
            if was != state {
                if let Some(id) = held.take() {
                    unsafe { IOPMAssertionRelease(id) };
                }
                if state == Some(true) {
                    held = assert("PreventUserIdleSystemSleep", "remote-control: stay reachable on mains power");
                }
                match state {
                    Some(true) if held.is_some() => log!("on mains power: no sleep while remote-control runs"),
                    Some(true) => log!("on mains power: the Mac would not stay awake (IOPMAssertionCreateWithName failed)"),
                    Some(false) => log!("on battery: sleeps as usual"),
                    None => log!("stay awake disabled: sleeps as usual"),
                }
                was = state;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    if let Err(e) = r {
        log!("stay-awake thread: {e}");
    }
}

/// Lights the display up as if the user moved the mouse.
pub fn wake_screen() {
    let n = cfstr("remote-control: a viewer connected");
    let mut id = 0;
    unsafe {
        // kIOPMUserActiveLocal
        if IOPMAssertionDeclareUserActivity(n, 0, &mut id) == 0 {
            IOPMAssertionRelease(id);
        }
        CFRelease(n);
    }
}

/// Keeps the system and display awake while alive (a session is streaming).
pub struct DisplayAwakeGuard {
    ids: Vec<IOPMAssertionID>,
}

impl DisplayAwakeGuard {
    pub fn enter() -> Self {
        let mut ids = Vec::new();
        if STAY_AWAKE.load(Ordering::Relaxed) {
            ids.extend(assert("PreventUserIdleDisplaySleep", "remote-control: someone is connected"));
            ids.extend(assert("PreventUserIdleSystemSleep", "remote-control: someone is connected"));
        }
        DisplayAwakeGuard { ids }
    }
}

impl Drop for DisplayAwakeGuard {
    fn drop(&mut self) {
        for id in self.ids.drain(..) {
            unsafe { IOPMAssertionRelease(id) };
        }
    }
}
