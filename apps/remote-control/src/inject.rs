//! Replays the viewer's mouse, keyboard and stylus pen input on the host.
//!
//! Coordinates arrive as 0..=65535 over the streamed display and are mapped to
//! that display's place on the virtual desktop. Keys use scan codes, so the
//! host's keyboard layout decides what a key types, like a real keyboard.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use crate::proto::{MAX_TOUCH_CONTACTS, TouchFrame, TouchPhase};
use windows::Win32::{
    Foundation::{POINT, RECT},
    UI::{
        Controls::{
            CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
            POINTER_FEEDBACK_DEFAULT, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
        },
        Input::{
            KeyboardAndMouse::{
                GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
                KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS,
                MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
                MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
                MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP,
                MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_NUMLOCK,
            },
            Pointer::{
                InjectSyntheticPointerInput, POINTER_FLAG_CANCELED, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT,
                POINTER_FLAG_INRANGE, POINTER_FLAG_PRIMARY, POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_INFO,
                POINTER_FLAGS, POINTER_PEN_INFO, POINTER_TOUCH_INFO,
            },
        },
        WindowsAndMessaging::{
            GetCursorPos, GetSystemMetrics, MSG, PM_NOREMOVE, PeekMessageW, PEN_FLAG_BARREL, PEN_FLAG_ERASER, PEN_FLAG_NONE, PEN_MASK_NONE,
            PEN_MASK_PRESSURE, PEN_MASK_TILT_X, PEN_MASK_TILT_Y, PT_PEN, PT_TOUCH, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
            SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, XBUTTON1, XBUTTON2,
        },
    },
};

pub struct Injector {
    /// The streamed display in desktop pixels.
    display: RECT,
    /// Cached virtual desktop bounds (refreshed every 1 s).
    virt: RECT,
    virt_at: Instant,
    keys: HashSet<u16>,
    buttons: [bool; 5],
    pen_device: Option<Option<HSYNTHETICPOINTERDEVICE>>,
    touch_device: Option<HSYNTHETICPOINTERDEVICE>,
    touch_slots: TouchSlots,
    touch_flush_at: Option<Instant>,
    pen_down: bool,
    pen_last_pos: (i32, i32),
}

static REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn follow_desktop(force: bool) {
    static FAILED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let r = if force {
        crate::desktop::follow()
    } else {
        crate::desktop::follow_cached(Duration::from_millis(100))
    };
    if let Err(e) = r {
        let count = FAILED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if count.is_power_of_two() {
            crate::log!("input: cannot follow the input desktop ({count} times): {e:#}");
        }
    }
}

fn send(inputs: &[INPUT]) {
    follow_desktop(false);
    let mut n = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if n as usize != inputs.len() && crate::desktop::enabled() {
        follow_desktop(true);
        n = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    }
    if n as usize != inputs.len() {
        let err = windows::core::Error::from_thread();
        let count = REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if count.is_power_of_two() {
            crate::log!("input refused by Windows ({count} times): {err}");
        }
    }
}

fn mouse(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

fn keyboard(scan: u16, vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn lock_key_input(vk: VIRTUAL_KEY, scan: u16, down: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS::default();
    if vk == VK_NUMLOCK {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    keyboard(scan & 0xff, vk, flags)
}

fn scan_key_input(scan: u16, down: bool) -> INPUT {
    if scan == 0xE045 {
        // Older viewers already send this identifier. Use a virtual Num
        // Lock key instead of asking Windows to replay the extended scan.
        return lock_key_input(VK_NUMLOCK, scan, down);
    }
    let mut flags = KEYEVENTF_SCANCODE;
    if scan & 0xFF00 == 0xE000 {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    keyboard(scan & 0xFF, VIRTUAL_KEY::default(), flags)
}

/// Moves the mouse one pixel and back: input, without a visible change.
pub fn nudge() {
    send(&[mouse(1, 0, 0, MOUSEEVENTF_MOVE), mouse(-1, 0, 0, MOUSEEVENTF_MOVE)]);
}

fn query_virtual_desktop() -> RECT {
    unsafe {
        let (vx, vy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        RECT {
            left: vx,
            top: vy,
            right: vx + GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
            bottom: vy + GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
        }
    }
}

fn touch_error(operation: &str, e: &windows::core::Error) {
    static FAILURES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = FAILURES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if n.is_power_of_two() { crate::log!("input: native touch {operation} failed ({n}): {e}"); }
}

/// Minimum interval after the first contact's `DOWN` before a standalone `UPDATE`
/// makes Windows `win32k` commit the gesture to the app (~8–10 ms threshold under
/// 1 ms timer resolution). Sending the first `UPDATE` earlier leaves the contact
/// buffered until drag/lift, and adding 2+ fingers before commit triggers OS
/// multi-finger gesture interception.
const TOUCH_COMMIT_DELAY: Duration = Duration::from_millis(12);
const TOUCH_POST_COMMIT_GAP: Duration = Duration::from_millis(1);

type TouchSlots = [Option<POINT>; MAX_TOUCH_CONTACTS];

fn touch_input(id: usize, flags: POINTER_FLAGS, point: POINT) -> POINTER_TYPE_INFO {
    POINTER_TYPE_INFO {
        r#type: PT_TOUCH,
        Anonymous: POINTER_TYPE_INFO_0 { touchInfo: POINTER_TOUCH_INFO {
            pointerInfo: POINTER_INFO {
                pointerType: PT_TOUCH, pointerId: id as u32 + 1,
                pointerFlags: flags, ptPixelLocation: point, ..Default::default()
            },
            ..Default::default()
        } },
    }
}

/// Prepare atomically: every old finger must be present, including when it lifts.
/// Keep the last successfully injected position for Windows' UP/CANCEL transition.
fn prepare_touch(
    active: &TouchSlots, frame: &TouchFrame, display: &RECT, virt: &RECT,
    out: &mut [POINTER_TYPE_INFO; MAX_TOUCH_CONTACTS],
) -> Option<TouchSlots> {
    let mut next = [None; MAX_TOUCH_CONTACTS];
    let mut remaining = *active;
    for (i, c) in frame.contacts().iter().enumerate() {
        let id = usize::from(c.id);
        let last = remaining[id].take();
        let (flags, point) = match (c.phase, last) {
            (TouchPhase::Down, None) | (TouchPhase::Move, Some(_)) => {
                let (x, y) = stream_to_desktop(display, c.x, c.y);
                let (x, y) = desktop_to_synthetic_pointer(virt, x, y);
                let point = POINT { x, y };
                next[id] = Some(point);
                let change = if last.is_none() { POINTER_FLAG_DOWN } else { POINTER_FLAG_UPDATE };
                (change | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT, point)
            }
            (TouchPhase::Up, Some(p)) => (POINTER_FLAG_UP, p),
            (TouchPhase::Cancel, Some(p)) => (POINTER_FLAG_CANCELED | POINTER_FLAG_UP, p),
            _ => return None,
        };
        out[i] = touch_input(id, flags, point);
    }
    remaining.iter().all(Option::is_none).then_some(next)
}

impl Injector {
    pub fn new(display: RECT) -> Injector {
        Injector {
            display,
            virt: query_virtual_desktop(),
            virt_at: Instant::now(),
            keys: HashSet::new(),
            buttons: [false; 5],
            pen_device: None,
            touch_device: None,
            touch_slots: [None; MAX_TOUCH_CONTACTS],
            touch_flush_at: None,
            pen_down: false,
            pen_last_pos: (0, 0),
        }
    }

    pub fn touching(&self) -> bool {
        self.touch_slots.iter().any(Option::is_some)
    }

    pub fn touch_flush_deadline(&self) -> Option<Instant> {
        self.touch_flush_at
    }

    fn touch_target_valid(&mut self, ready: &impl Fn(RECT) -> bool) -> bool {
        if ready(self.display) && crate::desktop::user_desktop_shown() && !crate::desktop::switched() {
            return true;
        }
        self.cancel_touch();
        false
    }

    /// Windows `win32k` holds a newly-injected `POINTER_FLAG_DOWN` until either a
    /// subsequent `UPDATE` frame or `UP` arrives. Sending a 0-delta `UPDATE`
    /// shortly after `DOWN` flushes `WM_POINTERDOWN` immediately for stationary taps/holds.
    pub fn flush_touch_update(&mut self, ready: &impl Fn(RECT) -> bool) {
        if self.touch_flush_at.take().is_none() || !self.touch_target_valid(ready) {
            return;
        }
        let Some(dev) = self.touch_device else { return; };
        let mut inputs = [POINTER_TYPE_INFO::default(); MAX_TOUCH_CONTACTS];
        let mut count = 0;
        for (id, slot) in self.touch_slots.iter().enumerate() {
            if let Some(p) = *slot {
                inputs[count] = touch_input(id, POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT, p);
                count += 1;
            }
        }
        if count > 0 {
            if let Err(e) = unsafe { InjectSyntheticPointerInput(dev, &inputs[..count]) } {
                touch_error("flushing touch update", &e);
                self.cancel_touch();
            } else {
                std::thread::sleep(TOUCH_POST_COMMIT_GAP);
            }
        }
    }

    pub fn cancel_touch(&mut self) {
        if let Some(dev) = self.touch_device.take() {
            // Never replay old contacts onto a new desktop.
            if self.touching() && crate::desktop::user_desktop_shown() && !crate::desktop::switched() {
                let contacts: Vec<_> = self.touch_slots.iter().enumerate().filter_map(|(id, p)| {
                    p.map(|p| touch_input(id, POINTER_FLAG_CANCELED | POINTER_FLAG_UP, p))
                }).collect();
                let _ = unsafe { InjectSyntheticPointerInput(dev, &contacts) };
            }
            unsafe { DestroySyntheticPointerDevice(dev) };
        }
        self.touch_slots.fill(None);
        self.touch_flush_at = None;
    }

    pub fn touch(&mut self, frame: &TouchFrame, ready: &impl Fn(RECT) -> bool) {
        if frame.contacts().is_empty() || self.display.right <= self.display.left
            || self.display.bottom <= self.display.top || !crate::desktop::user_desktop_shown()
        {
            self.cancel_touch();
            return;
        }
        if crate::desktop::switched() {
            self.cancel_touch();
            if !matches!(crate::desktop::follow(), Ok(Some(name)) if name.eq_ignore_ascii_case("Default")) {
                return;
            }
        }
        self.refresh_virtual_desktop(!self.touching());
        let was_touching = self.touching();
        let mut inputs = [POINTER_TYPE_INFO::default(); MAX_TOUCH_CONTACTS];
        let Some(next) = prepare_touch(&self.touch_slots, frame, &self.display, &self.virt, &mut inputs) else {
            // A MOVE arriving after a display change must not become a DOWN.
            self.cancel_touch();
            return;
        };
        if self.touch_device.is_none() {
            self.touch_device = unsafe { CreateSyntheticPointerDevice(PT_TOUCH, MAX_TOUCH_CONTACTS as u32, POINTER_FEEDBACK_DEFAULT) }
                .inspect_err(|e| touch_error("creating device", e)).ok();
        }
        let Some(dev) = self.touch_device else { return; };

        let has_down = frame.contacts().iter().any(|c| c.phase == TouchPhase::Down);

        // For a simultaneous first frame, commit finger 1 before submitting the rest.
        let simultaneous = !was_touching && frame.contacts().len() > 1;
        if simultaneous {
            let id = usize::from(frame.contacts()[0].id);
            if let Err(e) = unsafe { InjectSyntheticPointerInput(dev, &inputs[..1]) } {
                touch_error("injecting initial contact", &e);
                self.cancel_touch();
                return;
            }
            self.touch_slots[id] = next[id];
            self.touch_flush_at = Some(Instant::now() + TOUCH_COMMIT_DELAY);
            if let Some(p) = next[id] {
                inputs[0] = touch_input(id, POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT, p);
            }
        }

        if has_down && let Some(at) = self.touch_flush_at {
            std::thread::sleep(at.saturating_duration_since(Instant::now()));
            self.flush_touch_update(ready);
            if self.touch_device.is_none() || !self.touch_target_valid(ready) { return; }
        }

        match unsafe { InjectSyntheticPointerInput(dev, &inputs[..frame.contacts().len()]) } {
            Ok(()) => {
                self.touch_slots = next;
                if !self.touching() {
                    self.touch_flush_at = None;
                } else if !was_touching && !simultaneous && has_down {
                    self.touch_flush_at = Some(Instant::now() + TOUCH_COMMIT_DELAY);
                } else if let Some(at) = self.touch_flush_at
                    && !has_down
                    && Instant::now() >= at
                {
                    // A MOVE at or after the commit deadline already flushed win32k.
                    self.touch_flush_at = None;
                }
            }
            Err(e) => { touch_error("injecting frame", &e); self.cancel_touch(); }
        }
    }

    fn ensure_pen_device(&mut self) -> Option<HSYNTHETICPOINTERDEVICE> {
        if let Some(dev) = self.pen_device {
            return dev;
        }
        follow_desktop(true);
        let dev = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_DEFAULT) }
            .ok()
            .filter(|h| !h.is_invalid());
        if dev.is_some() {
            crate::log!("input: initialized CreateSyntheticPointerDevice(PT_PEN)");
        }
        self.pen_device = Some(dev);
        dev
    }

    /// Refreshes cached virtual desktop bounds and drops the pen device (made again on next use)
    /// if the monitor topology changed (e.g. virtual display added/removed) while idle.
    fn refresh_virtual_desktop(&mut self, force: bool) {
        if !force && self.virt_at.elapsed() < Duration::from_secs(1) {
            return;
        }
        let virt_now = query_virtual_desktop();
        let changed = virt_now != self.virt;
        if changed { self.cancel_touch(); }
        self.virt = virt_now;
        self.virt_at = Instant::now();
        if changed
            && !self.pen_down
            && let Some(Some(dev)) = self.pen_device.take()
        {
            unsafe { DestroySyntheticPointerDevice(dev) };
        }
    }

    /// Injects native Windows stylus/pen input (`phase`: 0 hover, 1 down, 2 move, 3 up, 4 cancel;
    /// `flags`: bit 0 barrel button, bit 1 eraser).
    pub fn pen(&mut self, phase: u8, x: u16, y: u16, pressure: u16, tilt_x: i8, tilt_y: i8, flags: u8) {
        self.refresh_virtual_desktop(false);
        let Some(dev) = self.ensure_pen_device() else {
            // Fallback to mouse for devices without pen injection.
            match phase {
                0 => self.move_to(x, y),
                1 => {
                    self.move_to(x, y);
                    self.button(0, true);
                }
                2 => self.move_to(x, y),
                3 | 4 => {
                    self.move_to(x, y);
                    self.button(0, false);
                }
                _ => {}
            }
            return;
        };

        let (px, py) = self.to_desktop(x, y);
        let (tx, ty) = desktop_to_synthetic_pointer(&self.virt, px, py);
        self.pen_last_pos = (tx, ty);
        let pflags = match phase {
            0 => POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_PRIMARY,
            1 => {
                self.pen_down = true;
                POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_PRIMARY
            }
            2 => {
                if self.pen_down {
                    POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_PRIMARY
                } else {
                    self.pen_down = true;
                    POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_PRIMARY
                }
            }
            3 => {
                if !self.pen_down {
                    return;
                }
                self.pen_down = false;
                POINTER_FLAG_UP | POINTER_FLAG_INRANGE | POINTER_FLAG_PRIMARY
            }
            4 => {
                if !self.pen_down {
                    return;
                }
                self.pen_down = false;
                POINTER_FLAG_UP | POINTER_FLAG_CANCELED | POINTER_FLAG_PRIMARY
            }
            _ => return,
        };

        let mut pen_flags = PEN_FLAG_NONE;
        if flags & 1 != 0 {
            pen_flags |= PEN_FLAG_BARREL;
        }
        if flags & 2 != 0 {
            pen_flags |= PEN_FLAG_ERASER;
        }
        let releasing = phase == 3 || phase == 4;
        let info = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            Anonymous: POINTER_TYPE_INFO_0 {
                penInfo: POINTER_PEN_INFO {
                    pointerInfo: POINTER_INFO {
                        pointerType: PT_PEN,
                        pointerId: 0,
                        pointerFlags: pflags,
                        ptPixelLocation: POINT { x: tx, y: ty },
                        ..Default::default()
                    },
                    penFlags: pen_flags,
                    penMask: if releasing {
                        PEN_MASK_NONE
                    } else {
                        PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y
                    },
                    pressure: if releasing { 0 } else { (pressure as u32).min(1024) },
                    rotation: 0,
                    tiltX: (tilt_x as i32).clamp(-90, 90),
                    tiltY: (tilt_y as i32).clamp(-90, 90),
                },
            },
        };
        follow_desktop(false);
        let _ = unsafe { InjectSyntheticPointerInput(dev, &[info]) };
    }

    pub fn set_display(&mut self, display: RECT) {
        if self.display != display {
            self.cancel_touch();
            self.display = display;
            self.refresh_virtual_desktop(true);
        }
    }

    /// Stream position (0..=65535) to desktop pixels.
    fn to_desktop(&self, x: u16, y: u16) -> (i32, i32) {
        stream_to_desktop(&self.display, x, y)
    }

    pub fn move_to(&mut self, x: u16, y: u16) {
        let (px, py) = self.to_desktop(x, y);
        self.refresh_virtual_desktop(false);
        let (ax, ay) = desktop_to_absolute(&self.virt, px, py);
        send(&[mouse(ax, ay, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)]);
    }

    /// Relative physical mouse movement (for Android `requestPointerCapture`).
    pub fn move_delta(&mut self, dx: i16, dy: i16) {
        if dx == 0 && dy == 0 {
            return;
        }
        send(&[mouse(dx as i32, dy as i32, 0, MOUSEEVENTF_MOVE)]);
    }

    pub fn button(&mut self, button: u8, down: bool) {
        let (flags, data) = match (button, down) {
            (0, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (0, false) => (MOUSEEVENTF_LEFTUP, 0),
            (1, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (1, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (2, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (2, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            (3, d) => (if d { MOUSEEVENTF_XDOWN } else { MOUSEEVENTF_XUP }, XBUTTON1 as i32),
            (4, d) => (if d { MOUSEEVENTF_XDOWN } else { MOUSEEVENTF_XUP }, XBUTTON2 as i32),
            _ => return,
        };
        self.buttons[button as usize] = down;
        send(&[mouse(0, 0, data, flags)]);
    }

    pub fn wheel(&self, delta: i16, horizontal: bool) {
        let flags = if horizontal { MOUSEEVENTF_HWHEEL } else { MOUSEEVENTF_WHEEL };
        send(&[mouse(0, 0, delta as i32, flags)]);
    }

    pub fn key(&mut self, scan: u16, down: bool) {
        if down {
            self.keys.insert(scan);
        } else {
            self.keys.remove(&scan);
        }
        send(&[scan_key_input(scan, down)]);
    }

    pub fn sync_lock_keys(&mut self, target: u8) {
        if crate::desktop::enabled() && crate::desktop::follow_cached(Duration::from_millis(100)).is_err() {
            return;
        }
        // The injection worker normally has no Windows message loop.
        // Create its input queue before asking Windows for toggle state.
        let mut msg = MSG::default();
        unsafe { let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE); }
        let changed = crate::keys::lock_keys() ^ target;
        let mut inputs = Vec::with_capacity(6);
        for &(bit, vk, scan) in &crate::keys::LOCK_KEYS {
            if changed & bit == 0 || self.keys.contains(&scan) || unsafe { GetAsyncKeyState(i32::from(vk.0)) } < 0 {
                continue;
            }
            inputs.extend([lock_key_input(vk, scan, true), lock_key_input(vk, scan, false)]);
        }
        if !inputs.is_empty() {
            send(&inputs);
        }
    }

    /// Injects arbitrary UTF-8 text directly via `KEYEVENTF_UNICODE`.
    pub fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut batch = Vec::<INPUT>::with_capacity(64);
        let flush = |buf: &mut Vec<INPUT>| {
            if !buf.is_empty() {
                send(buf);
                buf.clear();
            }
        };
        for ch in text.chars() {
            if ch == '\r' {
                continue;
            }
            if ch == '\n' {
                flush(&mut batch);
                self.key(0x1C, true);
                self.key(0x1C, false);
                continue;
            }
            let mut u16buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut u16buf).iter().copied() {
                batch.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: Default::default(),
                            wScan: unit,
                            dwFlags: KEYEVENTF_UNICODE,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
                batch.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: Default::default(),
                            wScan: unit,
                            dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
                if batch.len() >= 64 {
                    flush(&mut batch);
                }
            }
        }
        flush(&mut batch);
    }

    /// Lets go of everything the viewer pressed (focus lost or disconnected).
    pub fn release_all(&mut self) {
        self.cancel_touch();
        if self.pen_down
            && let Some(Some(dev)) = self.pen_device
        {
            let (px, py) = self.pen_last_pos;
            let info = POINTER_TYPE_INFO {
                r#type: PT_PEN,
                Anonymous: POINTER_TYPE_INFO_0 {
                    penInfo: POINTER_PEN_INFO {
                        pointerInfo: POINTER_INFO {
                            pointerType: PT_PEN,
                            pointerId: 0,
                            pointerFlags: POINTER_FLAG_UP | POINTER_FLAG_CANCELED | POINTER_FLAG_PRIMARY,
                            ptPixelLocation: POINT { x: px, y: py },
                            ..Default::default()
                        },
                        penFlags: PEN_FLAG_NONE,
                        penMask: PEN_MASK_NONE,
                        ..Default::default()
                    },
                },
            };
            let _ = unsafe { InjectSyntheticPointerInput(dev, &[info]) };
            self.pen_down = false;
        }
        for scan in std::mem::take(&mut self.keys) {
            self.key(scan, false);
            self.keys.remove(&scan);
        }
        for b in 0..5u8 {
            if self.buttons[b as usize] {
                self.button(b, false);
            }
        }
    }

    /// Where the pointer is, as a stream position.
    pub fn cursor(&self) -> (u16, u16) {
        follow_desktop(false);
        let mut p = POINT::default();
        if unsafe { GetCursorPos(&mut p) }.is_err() {
            follow_desktop(true);
            let _ = unsafe { GetCursorPos(&mut p) };
        }
        desktop_to_stream(&self.display, p.x, p.y)
    }
}

impl Drop for Injector {
    fn drop(&mut self) {
        self.release_all();
        if let Some(Some(dev)) = self.pen_device.take() {
            unsafe { DestroySyntheticPointerDevice(dev) };
        }
    }
}

/// Stream position (0..=65535 over `display`) to a desktop pixel.
fn stream_to_desktop(d: &RECT, x: u16, y: u16) -> (i32, i32) {
    let w = (d.right - d.left - 1).max(0) as i64;
    let h = (d.bottom - d.top - 1).max(0) as i64;
    (d.left + (x as i64 * w / 65535) as i32, d.top + (y as i64 * h / 65535) as i32)
}

/// Desktop pixel to stream position, clamped to `display`.
pub fn desktop_to_stream(d: &RECT, px: i32, py: i32) -> (u16, u16) {
    let w = (d.right - d.left - 1).max(1) as i64;
    let h = (d.bottom - d.top - 1).max(1) as i64;
    let x = ((px - d.left).clamp(0, w as i32) as i64 * 65535 / w) as u16;
    let y = ((py - d.top).clamp(0, h as i32) as i64 * 65535 / h) as u16;
    (x, y)
}

/// Desktop pixel to SendInput's absolute 0..=65535 over the virtual desktop `virt`.
fn desktop_to_absolute(virt: &RECT, px: i32, py: i32) -> (i32, i32) {
    let (vw, vh) = ((virt.right - virt.left).max(2) as i64, (virt.bottom - virt.top).max(2) as i64);
    let ax = (((px - virt.left) as i64 * 65536 + vw - 1) / vw).clamp(0, 65535) as i32;
    let ay = (((py - virt.top) as i64 * 65536 + vh - 1) / vh).clamp(0, 65535) as i32;
    (ax, ay)
}

/// Desktop pixel to `InjectSyntheticPointerInput` (`PT_PEN`) coordinates,
/// which Windows measures relative to the virtual screen top-left (`SM_XVIRTUALSCREEN`, `SM_YVIRTUALSCREEN`).
fn desktop_to_synthetic_pointer(virt: &RECT, px: i32, py: i32) -> (i32, i32) {
    let max_x = (virt.right - virt.left - 1).max(0);
    let max_y = (virt.bottom - virt.top - 1).max(0);
    ((px - virt.left).clamp(0, max_x), (py - virt.top).clamp(0, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_touch_flush_drops_contacts_on_a_retired_target() {
        let mut inj = Injector::new(RECT { left: 0, top: 0, right: 100, bottom: 100 });
        inj.touch_slots[0] = Some(POINT { x: 20, y: 20 });
        inj.touch_flush_at = Some(Instant::now());
        inj.flush_touch_update(&|_| false);
        assert!(!inj.touching());
        assert!(inj.touch_flush_deadline().is_none());
    }

    #[test]
    fn touch_keeps_ids_through_partial_lift_and_rejects_stale_streams() {
        use crate::proto::TouchContact;
        let c = |id, phase, x| TouchContact { id, phase, x, y: 0 };
        let make = |contacts| TouchFrame::new(contacts).unwrap();
        let empty = [None; MAX_TOUCH_CONTACTS];
        let display = RECT { left: -1920, top: 120, right: 0, bottom: 1200 };
        let virt = RECT { left: -1920, top: 0, right: 2560, bottom: 1440 };
        let mut out = [POINTER_TYPE_INFO::default(); MAX_TOUCH_CONTACTS];
        let down = make(vec![c(8, TouchPhase::Down, 0), c(2, TouchPhase::Down, u16::MAX)]);
        let held = prepare_touch(&empty, &down, &display, &virt, &mut out).unwrap();
        assert_eq!(held[8], Some(POINT { x: 0, y: 120 }));
        assert_eq!(held[2], Some(POINT { x: 1919, y: 120 }));
        let lift = make(vec![c(2, TouchPhase::Move, 300), c(8, TouchPhase::Up, u16::MAX)]);
        let one = prepare_touch(&held, &lift, &display, &virt, &mut out).unwrap();
        assert!(one[2].is_some() && one[8].is_none());
        let up = unsafe { out[1].Anonymous.touchInfo.pointerInfo };
        assert_eq!((up.pointerId, up.ptPixelLocation), (9, held[8].unwrap()));
        assert_eq!(up.pointerFlags, POINTER_FLAG_UP);
        let cancel = make(vec![c(2, TouchPhase::Cancel, 300)]);
        assert_eq!(prepare_touch(&one, &cancel, &display, &virt, &mut out), Some(empty));
        assert!(unsafe { out[0].Anonymous.touchInfo.pointerInfo.pointerFlags }.contains(POINTER_FLAG_CANCELED | POINTER_FLAG_UP));
        assert!(prepare_touch(&empty, &lift, &display, &virt, &mut out).is_none());
        assert!(prepare_touch(&held, &cancel, &display, &virt, &mut out).is_none()); // Missing held slot.
    }

    #[test]
    fn num_lock_injection_uses_virtual_key_without_rewriting_other_scans() {
        for down in [true, false] {
            let num = unsafe { scan_key_input(0xE045, down).Anonymous.ki };
            assert_eq!(num.wVk, VK_NUMLOCK);
            assert_eq!(num.wScan, 0x45);
            assert!(!num.dwFlags.contains(KEYEVENTF_SCANCODE));
            assert!(num.dwFlags.contains(KEYEVENTF_EXTENDEDKEY));
            assert_eq!(num.dwFlags.contains(KEYEVENTF_KEYUP), !down);
            let pause = unsafe { scan_key_input(0x0045, down).Anonymous.ki };
            assert!(pause.dwFlags.contains(KEYEVENTF_SCANCODE));
            assert!(!pause.dwFlags.contains(KEYEVENTF_EXTENDEDKEY));
            let arrow = unsafe { scan_key_input(0xE04B, down).Anonymous.ki };
            assert!(arrow.dwFlags.contains(KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY));
        }
    }

    fn windows_pixel(virt: &RECT, ax: i32, ay: i32) -> (i32, i32) {
        let (vw, vh) = ((virt.right - virt.left) as i64, (virt.bottom - virt.top) as i64);
        (virt.left + (ax as i64 * vw / 65536) as i32, virt.top + (ay as i64 * vh / 65536) as i32)
    }

    #[test]
    fn maps_onto_a_display_left_of_and_above_the_primary() {
        let left = RECT { left: -1080, top: -300, right: 0, bottom: 1620 };
        let primary = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        let virt = RECT { left: -1080, top: -300, right: 2560, bottom: 1620 };
        for (d, corners) in [
            (&left, [(-1080, -300), (-1, 1619)]),
            (&primary, [(0, 0), (2559, 1439)]),
        ] {
            assert_eq!(stream_to_desktop(d, 0, 0), corners[0]);
            assert_eq!(stream_to_desktop(d, 65535, 65535), corners[1]);
            for (x, y) in [(0u16, 0u16), (32768, 100), (65535, 65535), (12345, 54321)] {
                let (px, py) = stream_to_desktop(d, x, y);
                assert!(px >= d.left && px < d.right && py >= d.top && py < d.bottom);
                let (ax, ay) = desktop_to_absolute(&virt, px, py);
                assert_eq!(windows_pixel(&virt, ax, ay), (px, py), "stream ({x}, {y}) on {d:?}");
                let (sx, sy) = desktop_to_stream(d, px, py);
                assert!((sx as i32 - x as i32).abs() <= 65535 / (d.right - d.left - 1) + 1);
                assert!((sy as i32 - y as i32).abs() <= 65535 / (d.bottom - d.top - 1) + 1);
            }
        }
        assert_eq!(desktop_to_stream(&primary, -500, 700).0, 0);
        assert_eq!(desktop_to_stream(&left, 100, 2000), (65535, 65535));
    }

    #[test]
    fn every_pixel_of_a_wide_virtual_desktop_is_reachable() {
        let virt = RECT { left: -1920, top: 0, right: 3840, bottom: 1080 };
        for px in (-1920..3840).step_by(7).chain([3839]) {
            let (ax, _) = desktop_to_absolute(&virt, px, 0);
            assert_eq!(windows_pixel(&virt, ax, 0).0, px);
        }
    }

    #[test]
    fn synthetic_pointer_subtracts_negative_virtual_screen_origin() {
        // Exact layout of multi-monitor desktop with rotated DISPLAY2 above primary + ZakoVDD DISPLAY5
        let virt = RECT { left: 0, top: -666, right: 6412, bottom: 1894 };
        // DISPLAY1 (0, 0) 2560x1440
        assert_eq!(desktop_to_synthetic_pointer(&virt, 700, 900), (700, 1566));
        assert_eq!(desktop_to_synthetic_pointer(&virt, 0, 0), (0, 666));
        // DISPLAY2 (2560, -666) 1440x2560
        assert_eq!(desktop_to_synthetic_pointer(&virt, 3200, -200), (3200, 466));
        assert_eq!(desktop_to_synthetic_pointer(&virt, 2560, -666), (2560, 0));
        // DISPLAY5 ZakoVDD (4000, 0) 2412x1080
        assert_eq!(desktop_to_synthetic_pointer(&virt, 5206, 540), (5206, 1206));
        // Negative X monitor layout
        let virt_neg_x = RECT { left: -1920, top: -200, right: 2560, bottom: 1440 };
        assert_eq!(desktop_to_synthetic_pointer(&virt_neg_x, -1500, 300), (420, 500));
    }
}
