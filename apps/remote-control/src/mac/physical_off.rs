//! macOS: switches the physical displays off while a controller uses a virtual
//! display as the whole desktop (`Msg::SetVirtualMain`), and back on after it.
//!
//! macOS has no public call to disconnect a display. The private
//! `CGSConfigureDisplayEnabled` does it inside an ordinary display transaction;
//! it is looked up at run time, and without it the feature is not offered. A
//! display switched off leaves the online list, so its id has to be remembered
//! to bring it back: nobody can see a Mac whose only screen stays dark, so
//! three parties can do it, each without the others:
//!
//! 1. The helper process (`physical-off`, `run_helper`) switches the displays
//!    off, keeps them off, and switches them on when the host says so, dies,
//!    goes silent, or has no virtual display left.
//! 2. The host (`Helper::stop`, or the manager's thread when the helper ends
//!    unasked) does it from the ledger file if the helper did not.
//! 3. The next host to start (`recover_at_start`) finds a leftover ledger.
//!
//! The changes last for the login session at most: logging out or restarting
//! undoes them too.

use std::{
    ffi::c_void,
    io::{BufRead, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::{
    macsys::{self, CGDirectDisplayID},
    store,
    vdisplay_driver::is_rc_display,
};

/// `log!` panics when nobody is left to read it, which is exactly when the
/// helper still has displays to switch on.
macro_rules! note {
    ($($t:tt)*) => {
        if HELPER.load(Ordering::Relaxed) {
            let _ = writeln!(std::io::stderr(), "display helper: {}", format_args!($($t)*));
        } else {
            crate::log!($($t)*);
        }
    };
}

/// This process is the helper.
static HELPER: AtomicBool = AtomicBool::new(false);

type CGDisplayConfigRef = *mut c_void;
type SetEnabled = unsafe extern "C" fn(CGDisplayConfigRef, CGDirectDisplayID, bool) -> i32;

const CONFIGURE_FOR_SESSION: u32 = 1; // kCGConfigureForSession

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGBeginDisplayConfiguration(config: *mut CGDisplayConfigRef) -> i32;
    fn CGCompleteDisplayConfiguration(config: CGDisplayConfigRef, option: u32) -> i32;
    fn CGCancelDisplayConfiguration(config: CGDisplayConfigRef) -> i32;
    fn CGConfigureDisplayOrigin(config: CGDisplayConfigRef, display: CGDirectDisplayID, x: i32, y: i32) -> i32;
    fn CGConfigureDisplayMirrorOfDisplay(config: CGDisplayConfigRef, display: CGDirectDisplayID, master: CGDirectDisplayID) -> i32;
    fn CGRestorePermanentDisplayConfiguration();
}

/// How long a change may take to show in the display list.
const SETTLE: Duration = Duration::from_secs(4);
/// The helper's whole start: the arrangement, then the switch.
const START_BUDGET: Duration = Duration::from_secs(15);
/// The helper's whole way back: up to three rounds of `SETTLE`, and the arrangement.
const STOP_BUDGET: Duration = Duration::from_secs(20);
/// Silence after which the helper takes the host for hung. The host pings every second.
const PING_TIMEOUT: Duration = Duration::from_secs(20);
/// Changing a virtual display's scale can take it away for a moment.
const NO_VIRTUAL_GRACE: Duration = Duration::from_secs(3);
/// Another display tool that wants the display on acts within this time:
/// BetterDisplay connects everything when no physical display is left.
const STEADY: Duration = Duration::from_millis(1200);
/// A display that comes back more often than this is not ours to switch off.
const MAX_REPEATS: u32 = 3;
/// The helper's answer when that happens right at the start.
const CAME_BACK: &str = "back";

fn set_enabled() -> Option<SetEnabled> {
    static SYMBOL: OnceLock<usize> = OnceLock::new();
    let symbol = *SYMBOL.get_or_init(|| {
        [c"CGSConfigureDisplayEnabled", c"SLSConfigureDisplayEnabled"].into_iter()
            .map(|name| unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) } as usize)
            .find(|&symbol| symbol != 0).unwrap_or(0)
    });
    (symbol != 0).then(|| unsafe { std::mem::transmute::<usize, SetEnabled>(symbol) })
}

/// This system can switch a display off.
pub(crate) fn supported() -> bool {
    set_enabled().is_some()
}

/// One transaction: either everything in it happens or nothing does.
fn configure(change: impl FnOnce(CGDisplayConfigRef) -> Result<()>) -> Result<()> {
    let mut config: CGDisplayConfigRef = std::ptr::null_mut();
    let status = unsafe { CGBeginDisplayConfiguration(&mut config) };
    ensure!(status == 0 && !config.is_null(), "CGBeginDisplayConfiguration failed ({status})");
    if let Err(e) = change(config) {
        unsafe { CGCancelDisplayConfiguration(config) };
        return Err(e);
    }
    let status = unsafe { CGCompleteDisplayConfiguration(config, CONFIGURE_FOR_SESSION) };
    ensure!(status == 0, "CGCompleteDisplayConfiguration failed ({status})");
    Ok(())
}

fn checked(status: i32, what: &str, id: CGDirectDisplayID) -> Result<()> {
    ensure!(status == 0, "{what} failed for display {id} ({status})");
    Ok(())
}

/// One online display's place on the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Placed {
    id: CGDirectDisplayID,
    x: i32,
    y: i32,
    /// The display it mirrors, or 0.
    mirrors: CGDirectDisplayID,
    ours: bool,
}

type Layout = Vec<Placed>;

fn layout() -> Result<Layout> {
    Ok(macsys::try_online_displays()?.into_iter().map(|id| {
        let bounds = macsys::display_bounds(id);
        let mirrors = unsafe { macsys::CGDisplayMirrorsDisplay(id) };
        Placed { id, x: bounds.left, y: bounds.top, mirrors, ours: is_rc_display(id) }
    }).collect())
}

fn others(layout: &[Placed]) -> Vec<CGDirectDisplayID> {
    layout.iter().filter(|p| !p.ours).map(|p| p.id).collect()
}

/// Our displays with the chosen one at the origin, which makes it the main one.
fn around_main(layout: &[Placed], main: CGDirectDisplayID) -> Option<Layout> {
    let (x, y) = layout.iter().find(|p| p.ours && p.id == main).map(|p| (p.x, p.y))?;
    Some(layout.iter().filter(|p| p.ours).map(|p| Placed { x: p.x - x, y: p.y - y, mirrors: 0, ..*p }).collect())
}

/// What has to move for `now` to look like `before` again; displays that came
/// or went in between are left to the system.
fn moved(before: &[Placed], now: &[Placed]) -> Layout {
    let here = |id| now.iter().any(|p| p.id == id);
    let wanted: Layout = before.iter().filter(|p| here(p.id) && (p.mirrors == 0 || here(p.mirrors))).copied().collect();
    let same = wanted.iter().all(|w| now.iter().any(|p| {
        p.id == w.id && p.mirrors == w.mirrors && (w.mirrors != 0 || (p.x, p.y) == (w.x, w.y))
    }));
    if same { Vec::new() } else { wanted }
}

fn place(wanted: &[Placed]) -> Result<()> {
    configure(|config| {
        for p in wanted {
            checked(unsafe { CGConfigureDisplayMirrorOfDisplay(config, p.id, p.mirrors) }, "mirroring", p.id)?;
            if p.mirrors == 0 {
                checked(unsafe { CGConfigureDisplayOrigin(config, p.id, p.x, p.y) }, "moving", p.id)?;
            }
        }
        Ok(())
    })
}

/// Waits, and lets display news in. A process learns of what others do to the
/// displays only through AppKit's event queue: without it the helper would go
/// on seeing its own last change. In the host the main thread sees to that.
fn pump(wait: Duration) {
    use objc2_app_kit::{NSApplication, NSEventMask};
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode};
    let main = objc2::MainThreadMarker::new().filter(|_| HELPER.load(Ordering::Relaxed));
    let Some(main) = main else { return thread::sleep(wait) };
    let app = NSApplication::sharedApplication(main);
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let more = objc2::rc::autoreleasepool(|_| {
            let until = NSDate::dateWithTimeIntervalSinceNow(left.as_secs_f64());
            let mode = unsafe { NSDefaultRunLoopMode };
            let event = app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&until), mode, true);
            event.map(|event| app.sendEvent(&event)).is_some()
        });
        if !more && Instant::now() >= deadline { return; }
    }
}

fn wait_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if done() { return true; }
        if Instant::now() >= deadline { return false; }
        pump(Duration::from_millis(100));
    }
}

fn online(id: CGDirectDisplayID) -> bool {
    macsys::try_online_displays().is_ok_and(|ids| ids.contains(&id))
}

fn switch(ids: &[CGDirectDisplayID], on: bool) -> Result<()> {
    let set = set_enabled().context("this macOS has no CGSConfigureDisplayEnabled")?;
    configure(|config| {
        let mut failed = None;
        let mut done = 0;
        for &id in ids {
            match checked(unsafe { set(config, id, on) }, if on { "switching on" } else { "switching off" }, id) {
                Ok(()) => done += 1,
                // One display unplugged meanwhile must not keep the others dark.
                Err(e) if on => { note!("physical displays: {e:#}"); failed = Some(e); }
                Err(e) => return Err(e),
            }
        }
        match failed { Some(e) if done == 0 => Err(e), _ => Ok(()) }
    })
}

/// Never switches off one of ours, and nothing at all unless `main` is there to look at.
fn switch_off(ids: &[CGDirectDisplayID], main: CGDirectDisplayID) -> Result<()> {
    ensure!(is_rc_display(main) && macsys::try_active_displays()?.contains(&main), "virtual display {main} is not ready");
    let ids: Vec<_> = ids.iter().copied().filter(|&id| !is_rc_display(id)).collect();
    if ids.is_empty() { return Ok(()); }
    switch(&ids, false)?;
    ensure!(wait_until(SETTLE, || !ids.iter().any(|&id| online(id))), "displays {ids:?} are still on");
    Ok(())
}

/// Success is a display somebody can look at; one unplugged meanwhile stays away.
fn switch_on(ledger: &Ledger) -> Result<()> {
    let ids = &ledger.off;
    if ids.is_empty() { return Ok(()); }
    for _ in 0..3 {
        let missing: Vec<_> = ids.iter().copied().filter(|&id| !online(id)).collect();
        if missing.is_empty() { break; }
        if let Err(e) = switch(&missing, true) { note!("physical displays: {e:#}"); }
        if wait_until(SETTLE, || missing.iter().all(|&id| online(id))) { break; }
    }
    let visible = || layout().is_ok_and(|now| !others(&now).is_empty());
    if !visible() {
        note!("physical displays: none came back; asking for the saved display settings");
        unsafe { CGRestorePermanentDisplayConfiguration() };
        ensure!(wait_until(SETTLE, visible), "displays {ids:?} did not come back");
    }
    // The system brings its own idea of the arrangement a moment later.
    let mut last = layout().unwrap_or_default();
    wait_until(SETTLE, || {
        pump(Duration::from_millis(400));
        let now = layout().unwrap_or_default();
        std::mem::replace(&mut last, now) == last
    });
    let wanted = moved(&ledger.before, &last);
    if !wanted.is_empty() && let Err(e) = place(&wanted) {
        note!("physical displays: back on, but not where they were: {e:#}");
    }
    Ok(())
}

/// What the way back needs, on disk before the first display goes dark.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ledger {
    /// The helper that owns the change.
    pid: u32,
    off: Vec<CGDirectDisplayID>,
    before: Layout,
}

pub(crate) fn ledger_path(config: &Path) -> PathBuf {
    config.with_file_name("physical-off.txt")
}

impl Ledger {
    fn text(&self) -> String {
        let mut out = format!("pid\t{}\n", self.pid);
        for id in &self.off { out += &format!("off\t{id}\n"); }
        for p in &self.before { out += &format!("at\t{}\t{}\t{}\t{}\t{}\n", p.id, p.x, p.y, p.mirrors, p.ours as u8); }
        out
    }

    fn parse(text: &str) -> Self {
        let mut ledger = Self::default();
        for line in text.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            let number = |i: usize| fields.get(i).and_then(|f| f.parse::<i64>().ok());
            let id = |i| number(i).and_then(|n| u32::try_from(n).ok());
            match fields[0] {
                "pid" => ledger.pid = id(1).unwrap_or(0),
                "off" => ledger.off.extend(id(1).filter(|&id| id != 0)),
                "at" => if let (Some(id), Some(x), Some(y), Some(mirrors), Some(ours)) = (id(1), number(2), number(3), id(4), number(5)) {
                    ledger.before.push(Placed { id, x: x as i32, y: y as i32, mirrors, ours: ours != 0 });
                },
                _ => {}
            }
        }
        ledger
    }

    fn load(path: &Path) -> Option<Self> {
        std::fs::read_to_string(path).ok().map(|text| Self::parse(&text))
    }

    fn save(&self, path: &Path) -> Result<()> {
        store::write_atomic(path, self.text().as_bytes())
    }
}

fn remove_ledger(path: &Path) {
    if let Err(e) = std::fs::remove_file(path) && e.kind() != std::io::ErrorKind::NotFound {
        note!("physical displays: cannot remove {}: {e}", path.display());
    }
}

/// Serializes host-side ledger recovery and helper lifecycle transitions so a
/// background startup recovery cannot race with a newly started helper.
static LEDGER_LOCK: Mutex<()> = Mutex::new(());

/// Brings back what a helper left dark. Nothing to do without a ledger.
fn recover(path: &Path) -> Result<()> {
    let Some(ledger) = Ledger::load(path) else { return Ok(()) };
    note!("physical displays: switching {:?} back on from the host", ledger.off);
    switch_on(&ledger)?;
    remove_ledger(path);
    Ok(())
}

/// A pid alone may belong to anybody by now.
fn is_helper(pid: u32) -> bool {
    if pid == 0 { return false; }
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 { return false; }
    let path = Path::new(std::str::from_utf8(&buf[..n as usize]).unwrap_or(""));
    std::env::current_exe().is_ok_and(|exe| exe.file_name() == path.file_name())
}

/// A host that starts and finds a ledger: the last one ended with the displays
/// off. Its helper, if alive, is already on it.
pub(crate) fn recover_at_start(ledger: PathBuf) {
    if !ledger.exists() { return; }
    let work = move || {
        let deadline = Instant::now() + PING_TIMEOUT + STOP_BUDGET;
        loop {
            let _guard = LEDGER_LOCK.lock().unwrap();
            let live_helper = Ledger::load(&ledger)
                .is_some_and(|l| l.pid != std::process::id() && is_helper(l.pid));
            if !live_helper {
                if let Err(e) = recover(&ledger) { note!("physical displays: {e:#}"); }
                return;
            }
            drop(_guard);
            if Instant::now() >= deadline {
                note!("physical displays: another host has them off; leaving them");
                return;
            }
            thread::sleep(Duration::from_millis(500));
        }
    };
    if let Err(e) = thread::Builder::new().name("physical-recover".into()).spawn(work) {
        note!("physical displays: cannot start the recovery: {e}");
    }
}

/// Another program switched the displays on again at once.
fn came_back() -> anyhow::Error {
    use crate::i18n::tr;
    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;
    let better_display = NSString::from_str("pro.betterdisplay.BetterDisplay");
    if NSRunningApplication::runningApplicationsWithBundleIdentifier(&better_display).is_empty() {
        anyhow!("{}", tr("刚关掉就被那台 Mac 上的其他软件重新打开了", "another program on that Mac switched them back on at once"))
    } else {
        anyhow!("{}", tr("刚关掉就被那台 Mac 上的 BetterDisplay 重新打开了，请先退出它再试",
            "BetterDisplay on that Mac switched them back on at once; quit it there and try again"))
    }
}

/// The host's end of a running helper.
pub(crate) struct Helper {
    child: Child,
    stdin: Option<ChildStdin>,
    ledger: PathBuf,
}

impl Helper {
    /// Returns once the physical displays are off and `main` is the main display.
    pub(crate) fn start(main: CGDirectDisplayID, ledger: &Path) -> Result<Self> {
        use std::os::unix::process::CommandExt;
        let _guard = LEDGER_LOCK.lock().unwrap();
        // An earlier failure to bring the displays back comes first: a new
        // ledger would forget them.
        recover(ledger)?;
        let mut child = Command::new(std::env::current_exe()?)
            .arg("physical-off").arg(format!("--main={main}")).arg("--ledger").arg(ledger)
            // A terminal's ^C ends the host; the helper must outlive it.
            .process_group(0)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit())
            .spawn().context("starting the display helper")?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().context("the display helper has no stdout")?;
        let mut helper = Self { child, stdin, ledger: ledger.to_owned() };
        let (tx, rx) = mpsc::channel();
        let reader = thread::Builder::new().name("physical-off-start".into()).spawn(move || {
            let mut line = String::new();
            let _ = std::io::BufReader::new(stdout).read_line(&mut line);
            let _ = tx.send(line);
        });
        let answer = match reader {
            Ok(_) => rx.recv_timeout(START_BUDGET).map_err(|_| anyhow!("the display helper did not answer")),
            Err(e) => Err(e.into()),
        };
        let error = match answer {
            Ok(line) if line.starts_with("ready") => {
                note!("physical displays: off, virtual display {main} is the main one ({})", line.trim());
                return Ok(helper);
            }
            Ok(line) if line.trim() == CAME_BACK => came_back(),
            Ok(line) if line.trim().is_empty() => anyhow!("the display helper ended"),
            Ok(line) => anyhow!("{}", line.trim().trim_start_matches("error: ").to_owned()),
            Err(e) => e,
        };
        if let Err(e) = helper.stop_locked() { note!("physical displays: {e:#}"); }
        Err(error)
    }

    /// Tells the helper the host is alive. False: the helper is gone.
    pub(crate) fn ping(&mut self) -> bool {
        if !matches!(self.child.try_wait(), Ok(None)) { return false; }
        self.stdin.as_mut().is_some_and(|stdin| stdin.write_all(b"ping\n").is_ok())
    }

    /// Returns once the physical displays are back, whoever brought them.
    pub(crate) fn stop(&mut self) -> Result<()> {
        let _guard = LEDGER_LOCK.lock().unwrap();
        self.stop_locked()
    }

    fn stop_locked(&mut self) -> Result<()> {
        if let Some(mut stdin) = self.stdin.take() { let _ = stdin.write_all(b"off\n"); }
        let deadline = Instant::now() + STOP_BUDGET;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
                state => {
                    note!("physical displays: the helper does not end ({state:?}); killing it");
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
        recover(&self.ledger)
    }
}

static STOP: AtomicBool = AtomicBool::new(false);
static LAST_PING: Mutex<Option<Instant>> = Mutex::new(None);

extern "C" fn on_signal(_signal: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// When the helper switches a display off again, and when it lets it be.
#[derive(Default)]
struct Repeats {
    seen: Option<Instant>,
    last: Option<Instant>,
    count: u32,
}

impl Repeats {
    /// `back`: a display that should be off is on. True: switch it off now.
    /// A second's wait leaves the system time to finish bringing it up.
    fn due(&mut self, back: bool, now: Instant) -> bool {
        if !back {
            self.seen = None;
            // It took: the next one is a new event, hours into the session maybe.
            if self.last.is_some_and(|t| now.duration_since(t) >= Duration::from_secs(60)) { *self = Self::default(); }
            return false;
        }
        if now.duration_since(*self.seen.get_or_insert(now)) < Duration::from_secs(1) { return false; }
        self.seen = None;
        self.last = Some(now);
        self.count += 1;
        true
    }
}

/// The helper process (`physical-off`). It ends with the displays on again,
/// whatever makes it end.
pub fn run_helper(main: CGDirectDisplayID, path: &Path) -> Result<()> {
    HELPER.store(true, Ordering::Relaxed);
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        unsafe { libc::signal(signal, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t) };
    }
    // Outside the terminal's foreground group a log line may meet `stty tostop`.
    unsafe { libc::signal(libc::SIGTTOU, libc::SIG_IGN) };
    *LAST_PING.lock().unwrap() = Some(Instant::now());
    thread::Builder::new().name("physical-off-stdin".into()).spawn(|| {
        for line in std::io::stdin().lock().lines() {
            match line.as_deref() {
                Ok("ping") => *LAST_PING.lock().unwrap() = Some(Instant::now()),
                _ => break, // "off", or the host is gone
            }
        }
        STOP.store(true, Ordering::SeqCst);
    })?;
    if let Some(main) = objc2::MainThreadMarker::new() {
        use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
        let app = NSApplication::sharedApplication(main);
        app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
        app.finishLaunching();
    }
    macsys::ensure_display_reconfig_watch();

    let mut ledger = Ledger { pid: std::process::id(), off: Vec::new(), before: Vec::new() };
    let started: Result<bool> = (|| {
        ensure!(supported(), "this macOS cannot switch a display off");
        ledger.before = layout()?;
        ledger.off = others(&ledger.before);
        let ours = around_main(&ledger.before, main).context("the virtual display is gone")?;
        // Nothing goes dark unless the way back is on disk.
        ledger.save(path).context("cannot write the recovery file")?;
        if let Err(e) = place(&ours) { note!("physical displays: cannot make display {main} the main one first: {e:#}"); }
        if STOP.load(Ordering::SeqCst) { bail!("cancelled"); }
        switch_off(&ledger.off, main)?;
        Ok(!wait_until(STEADY, || ledger.off.iter().any(|&id| online(id))))
    })();
    let mut stdout = std::io::stdout();
    let _ = match &started {
        Ok(true) => writeln!(stdout, "ready: {:?} off", ledger.off),
        Ok(false) => writeln!(stdout, "{CAME_BACK}"),
        Err(e) => writeln!(stdout, "error: {e:#}"),
    }.and_then(|()| stdout.flush());

    if matches!(started, Ok(true)) { keep_off(&mut ledger, main, path); }
    switch_on(&ledger)?;
    remove_ledger(path);
    note!("physical displays: {:?} back on", ledger.off);
    Ok(())
}

/// Returns when it is time to switch the displays on.
fn keep_off(ledger: &mut Ledger, main: CGDirectDisplayID, path: &Path) {
    let mut repeats = Repeats::default();
    let mut no_virtual: Option<Instant> = None;
    let (mut looked, mut generation) = (Instant::now(), macsys::display_config_gen());
    loop {
        pump(Duration::from_millis(250));
        if STOP.load(Ordering::SeqCst) { return; }
        if LAST_PING.lock().unwrap().is_none_or(|t| t.elapsed() >= PING_TIMEOUT) {
            note!("physical displays: no word from the host for {} s", PING_TIMEOUT.as_secs());
            return;
        }
        let quiet = repeats.seen.is_none() && no_virtual.is_none() && generation == macsys::display_config_gen();
        if quiet && looked.elapsed() < Duration::from_secs(2) { continue; }
        (looked, generation) = (Instant::now(), macsys::display_config_gen());
        let Ok(now) = layout() else { continue };
        let ours = now.iter().find(|p| p.ours && p.id == main).or_else(|| now.iter().find(|p| p.ours));
        let Some(ours) = ours else {
            if no_virtual.get_or_insert_with(Instant::now).elapsed() < NO_VIRTUAL_GRACE { continue; }
            note!("physical displays: no virtual display is left");
            return;
        };
        no_virtual = None;
        // Plugged in, or switched on again by a wake from sleep.
        let back = others(&now);
        if !back.is_empty() && repeats.count >= MAX_REPEATS {
            note!("physical displays: {back:?} keep coming back; leaving them on");
            return;
        }
        if !repeats.due(!back.is_empty(), Instant::now()) { continue; }
        for &id in &back { if !ledger.off.contains(&id) { ledger.off.push(id); } }
        let result = ledger.save(path).and_then(|()| switch_off(&back, ours.id));
        note!("physical displays: {back:?} came back; {}", match &result {
            Ok(()) => "off again".to_owned(),
            Err(e) => format!("cannot switch them off: {e:#}"),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(id: u32, x: i32, y: i32, mirrors: u32, ours: bool) -> Placed { Placed { id, x, y, mirrors, ours } }

    #[test]
    fn the_chosen_virtual_display_takes_the_origin_and_only_foreign_displays_go_off() {
        // Two screens (one mirroring the other), and two virtual displays to their right.
        let before = [at(1, 0, 0, 0, false), at(2, 0, 0, 1, false), at(7, 1920, 100, 0, true), at(8, 3840, 100, 7, true)];
        assert_eq!(others(&before), [1, 2]);
        assert_eq!(around_main(&before, 7).unwrap(), [at(7, 0, 0, 0, true), at(8, 1920, 0, 0, true)]);
        // Never a physical display, nor one that is gone.
        assert!(around_main(&before, 1).is_none());
        assert!(around_main(&before, 9).is_none());
    }

    #[test]
    fn only_a_changed_arrangement_is_put_back_and_only_for_displays_still_here() {
        let before = [at(1, 0, 0, 0, false), at(2, -1920, 0, 0, false), at(3, 0, 0, 1, false), at(7, 1920, 0, 0, true)];
        assert!(moved(&before, &before).is_empty());
        // The virtual display kept the origin; screen 2 was unplugged, 9 is new.
        let now = [at(7, 0, 0, 0, true), at(1, -1920, 0, 0, false), at(3, 5, 5, 0, false), at(9, 9, 9, 0, false)];
        assert_eq!(moved(&before, &now), [before[0], before[2], before[3]]);
        // A mirror's own position is its master's business.
        let now = [at(1, 0, 0, 0, false), at(2, -1920, 0, 0, false), at(3, 7, 7, 1, false)];
        assert!(moved(&before, &now).is_empty());
        // Its master is gone: there is nothing to mirror.
        assert!(moved(&[at(3, 0, 0, 1, false)], &[at(3, 0, 0, 0, false)]).is_empty());
    }

    #[test]
    fn the_ledger_survives_the_file_and_garbage_names_no_display() {
        let ledger = Ledger { pid: 42, off: vec![1, 5], before: vec![at(1, 0, 0, 0, false), at(5, -1500, 20, 1, false), at(7, 9, 9, 0, true)] };
        assert_eq!(Ledger::parse(&ledger.text()), ledger);
        assert_eq!(Ledger::parse("off\t0\noff\tx\noff\nat\t1\t2\n\npid\t-1\n"), Ledger::default());
    }

    #[test]
    fn a_display_that_insists_is_counted_until_it_rests() {
        let (mut repeats, start) = (Repeats::default(), Instant::now());
        let at = |ms: u64| start + Duration::from_millis(ms);
        assert!(!repeats.due(false, at(0)));
        assert!(!repeats.due(true, at(0)));
        assert!(!repeats.due(true, at(900)));
        // Gone by itself: the wait starts over.
        assert!(!repeats.due(false, at(950)));
        assert!(!repeats.due(true, at(1500)));
        assert!(repeats.due(true, at(2500)));
        for i in 1..MAX_REPEATS as u64 {
            assert!(!repeats.due(true, at(10_000 * i)));
            assert!(repeats.due(true, at(10_000 * i + 1000)));
        }
        assert_eq!(repeats.count, MAX_REPEATS);
        // Off again but not for long: still the same quarrel. Off for a while: a new start.
        assert!(!repeats.due(false, at(MAX_REPEATS as u64 * 10_000)));
        assert_eq!(repeats.count, MAX_REPEATS);
        assert!(!repeats.due(false, at(900_000)));
        assert_eq!(repeats.count, 0);
    }

    #[test]
    fn a_ledger_of_a_dead_helper_is_not_taken_for_a_live_one() {
        assert!(!is_helper(0));
        assert!(is_helper(std::process::id())); // same program name
        assert!(!is_helper(1));
    }
}
