//! Opt-in foreground mouse capture. All OS ownership lives on the viewer's UI thread.
use super::*;
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RID_INPUT, RIDEV_REMOVE, RIM_TYPEMOUSE, RegisterRawInputDevices,
};

pub(super) const TIMER: usize = 0x524d;
static CONNECTED: AtomicBool = AtomicBool::new(false);
// Upper bits: last capture transition in local InputTick milliseconds. Low bit: relative mode.
static MODE: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static LOCK: Cell<Option<RECT>> = const { Cell::new(None) };
    static BUTTONS: Cell<u8> = const { Cell::new(0) };
    // A physical Up can arrive after focus/keyboard capture has been reset.
    static RELEASED_BUTTONS: Cell<u8> = const { Cell::new(0) };
    static MOTION: Cell<Motion> = const { Cell::new(Motion::EMPTY) };
}

pub(super) fn active() -> bool { MODE.load(Ordering::Acquire) & 1 != 0 }

fn set_active(on: bool) {
    if let Some(s) = STATE.get() {
        MODE.store((s.ctrl.elapsed_ms() << 1) | u64::from(on), Ordering::Release);
    }
}

/// Discard queued motion from the previous capture and stale game turns, not buttons/keys.
pub(crate) fn accepts_motion(relative: bool, tick: Option<u32>, now: u64) -> bool {
    (!relative || CONNECTED.load(Ordering::Acquire)) && permits(MODE.load(Ordering::Acquire), relative, tick, now)
}

fn permits(mode: u64, relative: bool, tick: Option<u32>, now: u64) -> bool {
    if relative != (mode & 1 != 0) { return false; }
    let Some(tick) = tick else { return !relative };
    let age = (now as u32).wrapping_sub(tick) as u64;
    age <= now.saturating_sub(mode >> 1) && (!relative || age < 250)
}

pub(crate) fn connected(on: bool) {
    CONNECTED.store(on, Ordering::Release);
    if !on { request_stop(); }
}

/// Reports from the network thread are handled by the thread that owns the mouse.
pub(super) fn request_stop() {
    let owner = hwnd();
    if !owner.is_invalid() {
        unsafe { let _ = PostMessageW(Some(owner), WM_APP_GAME_MOUSE, WPARAM(0), LPARAM(0)); }
    }
}

fn register(target: Option<HWND>) -> windows::core::Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1, usUsage: 2, // generic desktop / mouse; foreground only, keep legacy buttons and wheel
        dwFlags: if target.is_some() { Default::default() } else { RIDEV_REMOVE },
        hwndTarget: target.unwrap_or_default(),
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

pub(super) fn start() {
    let pic = picture();
    if active() || !CONNECTED.load(Ordering::Acquire) || !captured() || no_display()
        || !HAS_FRAME.load(Ordering::Acquire) || crate::toolbar::has_popup()
        || unsafe { GetForegroundWindow() } != hwnd() || pic.is_invalid()
    { return; }
    unsafe {
        let _ = SetFocus(Some(pic));
        if GetFocus() != pic { return; }
        let mut r = RECT::default();
        if GetWindowRect(pic, &mut r).is_err() || r.right - r.left < 8 || r.bottom - r.top < 8 { return; }
        let x = r.left + (r.right - r.left) / 2;
        let y = r.top + (r.bottom - r.top) / 2;
        let anchor = RECT { left: x, top: y, right: x + 1, bottom: y + 1 };
        // Never trap the pointer if registration fails; never recenter it per event.
        if let Err(e) = register(Some(pic)) { log!("game mouse: raw input unavailable: {e}"); return; }
        if let Err(e) = ClipCursor(Some(&anchor)) {
            let _ = register(None);
            log!("game mouse: cursor confinement unavailable: {e}"); return;
        }
        let mut applied = anchor;
        let _ = GetClipCursor(&mut applied);
        LOCK.set(Some(applied));
        set_active(true);
        SetCursor(None);
    }
    show_title(hwnd());
}

pub(super) fn stop() {
    let Some(ours) = LOCK.take() else { return };
    set_active(false);
    unsafe {
        // Don't undo a *different* app's clip after it has taken foreground.
        let mut current = RECT::default();
        if GetForegroundWindow() == hwnd() || GetClipCursor(&mut current).is_err() || current == ours { let _ = ClipCursor(None); }
        let _ = register(None);
        let _ = KillTimer(Some(picture()), TIMER);
    }
    MOTION.set(Motion::EMPTY);
    let held = BUTTONS.replace(0);
    RELEASED_BUTTONS.set(RELEASED_BUTTONS.get() | held);
    for button in 0..5 {
        if held & (1 << button) != 0 { send(Msg::MouseButton { button, down: false }); }
    }
    show_title(hwnd());
    refresh_cursor(picture());
}

pub(super) fn stale_button_up(bit: u8, down: bool) -> bool {
    let old = RELEASED_BUTTONS.get();
    RELEASED_BUTTONS.set(old & !bit); // a later, fresh Down starts a new gesture
    !down && old & bit != 0
}

pub(super) fn button(button: u8, down: bool) {
    let mask = 1 << button;
    let held = BUTTONS.get();
    if (held & mask != 0) != down {
        BUTTONS.set(held ^ mask);
        send(Msg::MouseButton { button, down });
    }
}

#[derive(Clone, Copy)]
struct Motion {
    dx: i16, dy: i16,
    last: Option<Instant>,
}
impl Motion {
    const EMPTY: Self = Self { dx: 0, dy: 0, last: None };
    fn add(&mut self, x: i16, y: i16) -> bool {
        let (Some(dx), Some(dy)) = (self.dx.checked_add(x), self.dy.checked_add(y)) else { return false };
        (self.dx, self.dy) = (dx, dy);
        true
    }
}

/// One tail timer during movement only. First motion is immediate; don't overwrite
/// deltas like absolute positions. Flush before each click, wheel or key.
pub(super) fn flush() {
    let m = MOTION.get();
    if (m.dx, m.dy) != (0, 0) {
        MOTION.set(Motion { last: Some(Instant::now()), ..Motion::EMPTY });
        unsafe { let _ = KillTimer(Some(picture()), TIMER); }
        if CONNECTED.load(Ordering::Acquire) && super::active() && let Some(s) = STATE.get() {
            let _ = s.ctrl.send(Msg::MouseDelta { dx: m.dx, dy: m.dy });
        }
    }
}

pub(super) fn raw(lp: LPARAM) {
    if !active() || !CONNECTED.load(Ordering::Acquire) || !super::active() { return; }
    let mut r = RAWINPUT::default();
    let mut n = size_of::<RAWINPUT>() as u32;
    let m = unsafe {
        if GetRawInputData(HRAWINPUT(lp.0 as _), RID_INPUT, Some((&raw mut r).cast()), &mut n,
            size_of::<RAWINPUTHEADER>() as u32) != size_of::<RAWINPUT>() as u32 || r.header.dwType != RIM_TYPEMOUSE.0
        { return; }
        r.data.mouse
    };
    if m.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 != 0 { return; } // digitizer, not a relative mouse
    let cap = |x: i32| x.clamp(i16::MIN as _, i16::MAX as _) as i16;
    let (x, y) = (cap(m.lLastX), cap(m.lLastY));
    if (x, y) == (0, 0) { return; }
    let mut pending = MOTION.get();
    let mut needs_timer = (pending.dx, pending.dy) == (0, 0);
    if !pending.add(x, y) {
        needs_timer = true;
        flush();
        pending = MOTION.get();
        pending.add(x, y);
    }
    MOTION.set(pending);
    if (pending.dx, pending.dy) == (0, 0) {
        unsafe { let _ = KillTimer(Some(picture()), TIMER); }
    } else if pending.last.is_none_or(|last| last.elapsed() >= Duration::from_millis(4)) {
        flush();
    } else if needs_timer && unsafe { SetTimer(Some(picture()), TIMER, 4, None) } == 0 {
        flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_mouse_accumulates_both_axes_without_partial_overflow() {
        let mut p = Motion::EMPTY;
        assert!(p.add(-1200, 32000));
        assert!(p.add(2200, -100));
        assert!(!p.add(7, 1000));
        assert_eq!((p.dx, p.dy), (1000, 31900));
        assert!(p.add(-1000, -31900));
        assert_eq!((p.dx, p.dy), (0, 0));
    }

    #[test]
    fn game_mouse_drops_old_motion_after_capture_release_and_reentry() {
        let mode = |ms: u64, on: bool| (ms << 1) | u64::from(on);
        assert!(permits(0, false, Some(10), 12));
        assert!(!permits(mode(20, true), false, Some(19), 26)); // paced desktop move
        assert!(permits(mode(20, true), true, Some(25), 26));
        assert!(!permits(mode(20, true), true, Some(25), 300)); // blocked network write
        assert!(!permits(mode(300, false), true, Some(299), 300));
        assert!(permits(mode(300, false), false, Some(300), 301));
        assert!(!permits(mode(315, true), true, Some(299), 317)); // previous game capture
        let wrap = 1u64 << 32;
        assert!(permits(mode(wrap - 10, true), true, Some(u32::MAX), wrap + 1));
    }
}
