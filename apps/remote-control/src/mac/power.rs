//! macOS: keep the Mac and its display awake while someone is connected
//! (IOKit power assertions), and wake a sleeping display.

use std::{
    ffi::c_void,
    sync::atomic::{AtomicBool, Ordering},
};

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
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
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

/// Process-wide: nothing to do at start on the Mac (assertions are per session).
pub fn stay_awake_on_mains() {}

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
