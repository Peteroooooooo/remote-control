//! macOS: telling viewers that the host is going away (as `goaway.rs` does on
//! Windows). Who asks: Ctrl+C, `kill`, and logout, restart or shutdown (launchd
//! sends SIGTERM to the user's processes). Waking from sleep is reported too,
//! so the node looks for its network again (`subscribe_resume`).

use std::{
    ffi::c_void,
    sync::{Condvar, Mutex, OnceLock},
    time::Duration,
};

use tokio::sync::watch;

use crate::{log, net};

/// Windows service events; unused on a Mac.
pub const HELPER_STOP: &str = "remote-control-helper-stop";
pub const HELPER_SHUTDOWN: &str = "remote-control-helper-shutdown";
pub const HELPER_HANDOFF: &str = "remote-control-helper-handoff";

/// Time for the sessions' close frames to go out before the process ends.
const GRACE: Duration = Duration::from_secs(2);

fn code() -> &'static watch::Sender<u32> {
    static CODE: OnceLock<watch::Sender<u32>> = OnceLock::new();
    CODE.get_or_init(|| watch::channel(0).0)
}

fn resume_tx() -> &'static watch::Sender<u64> {
    static RESUME: OnceLock<watch::Sender<u64>> = OnceLock::new();
    RESUME.get_or_init(|| watch::channel(0).0)
}

/// Counts wakes from sleep.
pub fn subscribe_resume() -> watch::Receiver<u64> {
    ensure_power_watch();
    resume_tx().subscribe()
}

fn notify_resume() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    resume_tx().send_modify(|n| *n = n.wrapping_add(1));
}

static DONE: Mutex<bool> = Mutex::new(false);
static DONE_CV: Condvar = Condvar::new();

/// Asks the host to close its sessions with `close_code` and stop. The first request counts.
pub fn request(close_code: u32) {
    code().send_if_modified(|c| {
        let first = *c == 0;
        if first {
            *c = close_code;
        }
        first
    });
}

pub fn requested() -> bool {
    *code().borrow() != 0
}

/// Process exit code after `goaway` completes (Windows has a sign-out handoff code).
pub fn exit_code() -> i32 {
    0
}

/// Resolves with the close code once someone asks the host to go away.
pub async fn wait() -> u32 {
    let mut rx = code().subscribe();
    *rx.wait_for(|c| *c != 0).await.expect("the sender is static")
}

/// The sessions are closed: an asker waiting in `request_and_wait` may return.
pub fn done() {
    *DONE.lock().unwrap() = true;
    DONE_CV.notify_all();
}

fn request_and_wait(close_code: u32) {
    request(close_code);
    let g = DONE.lock().unwrap();
    let _ = DONE_CV.wait_timeout_while(g, GRACE, |d| !*d);
}

static SIGNAL_PIPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

extern "C" fn on_signal(sig: libc::c_int) {
    let fd = SIGNAL_PIPE.load(std::sync::atomic::Ordering::Relaxed);
    if fd >= 0 {
        let b = sig as u8;
        unsafe { libc::write(fd, &b as *const u8 as *const c_void, 1) };
    }
}

/// SIGINT, SIGTERM and SIGHUP close the sessions with a reason, then end the
/// process as the signal would have.
pub fn install(_helper: bool) {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let mut fds = [0i32; 2];
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            log!("goaway: no pipe for signals");
            return;
        }
        SIGNAL_PIPE.store(fds[1], std::sync::atomic::Ordering::Relaxed);
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            unsafe { libc::signal(sig, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t) };
        }
        let read_fd = fds[0];
        let _ = std::thread::Builder::new().name("goaway-signals".into()).spawn(move || {
            let mut b = 0u8;
            loop {
                let n = unsafe { libc::read(read_fd, &mut b as *mut u8 as *mut c_void, 1) };
                if n == 1 {
                    break;
                }
                if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
            let sig = b as i32;
            let c = if sig == libc::SIGTERM { net::CLOSE_SHUTDOWN } else { net::CLOSE_STOPPED };
            log!("signal {sig}: closing the sessions");
            request_and_wait(c);
            unsafe {
                libc::signal(sig, libc::SIG_DFL);
                libc::raise(sig);
            }
        });
    });
    ensure_power_watch();
}

// ---- sleep and wake (IOKit system power notifications)

type IoConnect = u32;
type IoNotificationPortRef = *mut c_void;
type IoServiceInterestCallback = extern "C" fn(refcon: *mut c_void, service: u32, msg_type: u32, arg: *mut c_void);

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IORegisterForSystemPower(
        refcon: *mut c_void,
        port: *mut IoNotificationPortRef,
        callback: IoServiceInterestCallback,
        notifier: *mut u32,
    ) -> IoConnect;
    fn IONotificationPortGetRunLoopSource(port: IoNotificationPortRef) -> *mut c_void;
    fn IOAllowPowerChange(kernel_port: IoConnect, notification_id: isize) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRun();
    static kCFRunLoopDefaultMode: *const c_void;
}

const K_IO_MESSAGE_CAN_SYSTEM_SLEEP: u32 = 0xe000_0270;
const K_IO_MESSAGE_SYSTEM_WILL_SLEEP: u32 = 0xe000_0280;
const K_IO_MESSAGE_SYSTEM_HAS_POWERED_ON: u32 = 0xe000_0300;

static ROOT_PORT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

extern "C" fn on_power(_refcon: *mut c_void, _service: u32, msg_type: u32, arg: *mut c_void) {
    match msg_type {
        K_IO_MESSAGE_CAN_SYSTEM_SLEEP | K_IO_MESSAGE_SYSTEM_WILL_SLEEP => unsafe {
            IOAllowPowerChange(ROOT_PORT.load(std::sync::atomic::Ordering::Relaxed), arg as isize);
        },
        K_IO_MESSAGE_SYSTEM_HAS_POWERED_ON => {
            log!("the Mac woke from sleep: refreshing network");
            notify_resume();
        }
        _ => {}
    }
}

fn ensure_power_watch() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = std::thread::Builder::new().name("power-watch".into()).spawn(|| unsafe {
            let mut port: IoNotificationPortRef = std::ptr::null_mut();
            let mut notifier = 0u32;
            let root = IORegisterForSystemPower(std::ptr::null_mut(), &mut port, on_power, &mut notifier);
            if root == 0 || port.is_null() {
                log!("sleep and wake notifications are not available");
                return;
            }
            ROOT_PORT.store(root, std::sync::atomic::Ordering::Relaxed);
            CFRunLoopAddSource(CFRunLoopGetCurrent(), IONotificationPortGetRunLoopSource(port), kCFRunLoopDefaultMode);
            CFRunLoopRun();
        });
    });
}
