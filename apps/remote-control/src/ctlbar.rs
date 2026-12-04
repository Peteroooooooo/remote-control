//! The bar at the top of the host's screen while it is being controlled
//! (`target-plan` 6.5): "「name」正在控制 00:12 [断开]". It shows in full for
//! a moment when the session starts, then folds up into a thin red tab at
//! the top edge, so it covers nothing; it slides down again while the
//! pointer is at the top edge above it or on it, and folds up a second
//! after the pointer leaves. Only its 断开 button ends the session.
//!
//! It answers only the mouse of the person at this computer: a low-level
//! mouse hook tells their moves from the viewer's (injected ones). While the
//! viewer moves the pointer the bar stays folded and lets clicks through to
//! what is under it, so the viewer neither opens it nor clicks it by
//! mistake (the viewer has its own controls).
//!
//! A layered window (see-through, and click-through, outside its shape) with
//! its own thread and message loop, like the confirmation popup.

use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicIsize, Ordering},
    },
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{InvalidateRect, UpdateWindow},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, w},
};

use crate::{
    gdi::{self, Canvas, coverage, rect, rgb},
    i18n::{is_en, tr},
    log, theme,
    window::HOOK_TEST_MARK,
};

pub struct Bar {
    hwnd: Arc<AtomicIsize>,
    gone: Arc<AtomicBool>,
}

impl Drop for Bar {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::SeqCst);
        let h = self.hwnd.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Window units (96 DPI).
const HEIGHT: i32 = 36;
const FLOAT_Y: i32 = 10;
const MIN_BUTTON_W: i32 = 48;
const BUTTON_H: i32 = 26;
const BUTTON_R: i32 = 5;
const TAB_W: i32 = 48;
const TAB_H: i32 = 4;
const TAB_Y: i32 = 5;
/// Shown in full this long when the session starts.
const FIRST_SHOW: Duration = Duration::from_millis(1500);
/// Folds up this long after the pointer left.
const LINGER: Duration = Duration::from_secs(1);
const SLIDE: f32 = 0.24;

const TIMER_ANIMATE: usize = 1;
const TIMER_WATCH: usize = 2;

/// The latest mouse event came from the person at this computer (not the viewer).
static LOCAL: AtomicBool = AtomicBool::new(true);

thread_local! {
    /// The bar and the mouse hook, on the bar's thread.
    static BAR: Cell<HWND> = Cell::new(HWND::default());
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
}

struct BarPal {
    tint: u32,
    tint_a: f32,
    solid: u32,
    text: u32,
    clock: u32,
    clock_a: f32,
    red: u32,
    dot_halo_a: f32,
    stop_bg: u32,
    stop_bg_a: f32,
    stop_fg: u32,
    stop_hot: u32,
    stop_down: u32,
}

const BAR_DARK: BarPal = BarPal {
    tint: 0x0b0e17,
    tint_a: 0.16,
    solid: 0x1b1d24,
    text: 0xf5f5f7,
    clock: 0xebebf5,
    clock_a: 0.65,
    red: 0xff453a,
    dot_halo_a: 0.24,
    stop_bg: 0xff453a,
    stop_bg_a: 0.22,
    stop_fg: 0xff756c,
    stop_hot: 0xe03b31,
    stop_down: 0xc42d24,
};

const BAR_LIGHT: BarPal = BarPal {
    tint: 0xffffff,
    tint_a: 0.38,
    solid: 0xf3f4f7,
    text: 0x1d1d1f,
    clock: 0x3c3c43,
    clock_a: 0.68,
    red: 0xe0352b,
    dot_halo_a: 0.16,
    stop_bg: 0xff3b30,
    stop_bg_a: 0.14,
    stop_fg: 0xd92d20,
    stop_hot: 0xe0352b,
    stop_down: 0xc42820,
};

fn bar_pal() -> &'static BarPal {
    if theme::light() { &BAR_LIGHT } else { &BAR_DARK }
}

struct State {
    name: String,
    on_click: Box<dyn Fn() + Send>,
    started: Instant,
    /// Width in pixels, and the parts' places (from `recompute_layout`).
    width: i32,
    text_w: i32,
    clock_w: i32,
    button_w: i32,
    /// 0 folded up, 1 down.
    t: f32,
    open: bool,
    last_frame: Instant,
    /// The pointer was at the top edge or on the bar.
    last_near: Instant,
    hover_button: bool,
    pressed: bool,
    /// The timer's text last drawn.
    shown_clock: String,
    x: i32,
    y: i32,
    glass: bool,
    bar_visible: bool,
    tab_hwnd: isize,
    tab_visible: bool,
}

impl State {
    fn tab(&self) -> Option<HWND> {
        (self.tab_hwnd != 0).then_some(HWND(self.tab_hwnd as *mut _))
    }
}

/// Shows the bar until the returned value is dropped.
pub fn show(name: &str, on_click: impl Fn() + Send + 'static) -> Bar {
    let hwnd = Arc::new(AtomicIsize::new(0));
    let now = Instant::now();
    let st = State {
        name: name.to_string(),
        on_click: Box::new(on_click),
        started: now,
        width: 0,
        text_w: 0,
        clock_w: 0,
        button_w: 0,
        t: 0.0,
        open: true,
        last_frame: now,
        last_near: now,
        hover_button: false,
        pressed: false,
        shown_clock: String::new(),
        x: 0,
        y: 0,
        glass: false,
        bar_visible: false,
        tab_hwnd: 0,
        tab_visible: false,
    };
    let gone = Arc::new(AtomicBool::new(false));
    let (h, g) = (hwnd.clone(), gone.clone());
    let r = std::thread::Builder::new().name("control-bar".into()).spawn(move || {
        let mut st = st;
        // A window stays on the desktop it was made on: a bar made on the
        // lock screen would stay there after a remote unlock, unseen by the
        // person at this computer. So wait for their desktop, then show it.
        if crate::desktop::enabled() {
            while !crate::desktop::user_desktop_shown() {
                if g.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            st.last_near = Instant::now();
        }
        if let Err(e) = crate::desktop::follow() {
            log!("control bar: {e:#}");
        }
        if let Err(e) = run(st, &h, &g) {
            log!("control bar could not open: {e:#}");
        }
    });
    if let Err(e) = r {
        log!("control bar thread: {e}");
    }
    Bar { hwnd, gone }
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

fn label(name: &str) -> String {
    if is_en() {
        format!("{name} is controlling this PC")
    } else {
        format!("「{name}」正在控制")
    }
}

fn button_label() -> &'static str {
    tr("断开", "Disconnect")
}

fn recompute_layout(hwnd: HWND, st: &mut State) {
    let px = gdi::scale(hwnd);
    let pal = bar_pal();
    let mut m = Canvas::offscreen(1, 1, rgb(pal.solid));
    let f = m.font(px(12), false);
    let clock_sample = if st.started.elapsed().as_secs() >= 3600 { "0:00:00" } else { "00:00" };
    st.text_w = m.text_width(&label(&st.name), f);
    st.clock_w = m.text_width(clock_sample, f);
    st.button_w = px(MIN_BUTTON_W).max(m.text_width(button_label(), f) + px(22));
    let text_x = if is_en() { px(28) } else { px(26) };
    st.width = text_x + st.text_w + px(8) + st.clock_w + px(14) + st.button_w + px(5);
    st.x = (unsafe { GetSystemMetrics(SM_CXSCREEN) } - st.width) / 2;
    st.y = 0;
}

unsafe extern "system" fn tab_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn run(mut st: State, hwnd_out: &AtomicIsize, gone: &AtomicBool) -> windows::core::Result<()> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let class = w!("remote-control-bar");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let tab_class = w!("remote-control-bar-tab");
        let tab_wc = WNDCLASSW {
            lpfnWndProc: Some(tab_wndproc),
            hInstance: inst.into(),
            lpszClassName: tab_class,
            ..Default::default()
        };
        RegisterClassW(&tab_wc);

        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let style = WS_POPUP | WS_THICKFRAME | WS_CLIPCHILDREN;
        let hwnd = CreateWindowExW(ex, class, &HSTRING::from("remote control"), style, 0, 0, 10, 10, None, None, Some(inst.into()), None)?;
        st.glass = theme::floating_backdrop(hwnd);

        let tab_ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
        let tab_hwnd = CreateWindowExW(tab_ex, tab_class, &HSTRING::from(""), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None)?;
        st.tab_hwnd = tab_hwnd.0 as isize;

        recompute_layout(hwnd, &mut st);
        let ptr = Box::into_raw(Box::new(st));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
        sync_windows(hwnd, &mut *ptr);
        SetTimer(Some(hwnd), TIMER_ANIMATE, 15, None);
        SetTimer(Some(hwnd), TIMER_WATCH, 50, None);
        hwnd_out.store(hwnd.0 as isize, Ordering::SeqCst);
        BAR.set(hwnd);
        LOCAL.store(true, Ordering::Relaxed);
        match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), Some(inst.into()), 0) {
            Ok(h) => HOOK.set(Some(h)),
            Err(e) => log!("control bar: no mouse hook, it answers every pointer: {e}"),
        }
        if gone.load(Ordering::SeqCst) {
            let _ = DestroyWindow(hwnd);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Some(h) = HOOK.take() {
            let _ = UnhookWindowsHookEx(h);
        }
        hwnd_out.store(0, Ordering::SeqCst);
        Ok(())
    }
}

/// How far the bar is down, eased.
fn eased(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// The button's place in the bar's client coordinates.
fn button_rect(st: &State, px: &impl Fn(i32) -> i32) -> windows::Win32::Foundation::RECT {
    let (bw, bh) = (st.button_w, px(BUTTON_H));
    let l = st.width - px(5) - bw;
    let t = (px(HEIGHT) - bh) / 2;
    rect(l, t, l + bw, t + bh)
}

fn bar_y(st: &State, px: &impl Fn(i32) -> i32) -> i32 {
    let travel = px(FLOAT_Y) + px(HEIGHT) + px(14);
    let off = ((1.0 - eased(st.t)) * travel as f32).round() as i32;
    st.y + px(FLOAT_Y) - off
}

fn draw_tab(hwnd: HWND, st: &mut State, tab_a: f32) {
    let Some(tab_hwnd) = st.tab() else {
        return;
    };
    if tab_a <= 0.01 {
        if st.tab_visible {
            unsafe {
                let _ = ShowWindow(tab_hwnd, SW_HIDE);
            }
            st.tab_visible = false;
        }
        return;
    }
    let px = gdi::scale(hwnd);
    let th = px(TAB_H).max(3);
    let tw = px(TAB_W);
    let pad = px(4);
    let (w, h) = (tw + pad * 2, th + pad * 2);
    let c = Canvas::offscreen(w, h, rgb(0x000000));
    let tr = [pad as f32, pad as f32, (pad + tw) as f32, (pad + th) as f32];
    let rad = th as f32 / 2.0;
    c.present_layered_with(tab_hwnd, st.x + (st.width - w) / 2, st.y + px(TAB_Y) - pad, |x, y, _| {
        let cov = coverage(tr, rad, x, y) * tab_a;
        let a = cov * 0.80;
        ([255.0 * a, 69.0 * a, 58.0 * a], a)
    });
    if !st.tab_visible {
        unsafe {
            let _ = ShowWindow(tab_hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(tab_hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        st.tab_visible = true;
    }
}

fn sync_windows(hwnd: HWND, st: &mut State) {
    let px = gdi::scale(hwnd);
    let e = eased(st.t);
    let show_bar = e > 0.02;
    if show_bar {
        let y = bar_y(st, &px);
        let h = px(HEIGHT);
        unsafe {
            let mut flags = SWP_NOACTIVATE;
            if !st.bar_visible {
                flags |= SWP_SHOWWINDOW;
                st.bar_visible = true;
            }
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), st.x, y, st.width, h, flags);
            let _ = InvalidateRect(Some(hwnd), None, false);
            let _ = UpdateWindow(hwnd);
        }
    } else if st.bar_visible {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        st.bar_visible = false;
    }
    draw_tab(hwnd, st, (1.0 - e * 1.4).clamp(0.0, 1.0));
}

fn paint_bar(hwnd: HWND, st: &mut State) {
    let px = gdi::scale(hwnd);
    let pal = bar_pal();
    let (tint, tint_a) = if st.glass && theme::transparency_enabled() { (pal.tint, pal.tint_a) } else { (pal.solid, 1.0) };
    let mut c = Canvas::begin_glass(hwnd, rgb(tint), tint_a);
    let ph = px(HEIGHT);
    let cy = ph / 2;
    c.circle_alpha(px(15), cy, px(6), Some((rgb(pal.red), pal.dot_halo_a)), None);
    c.circle(px(15), cy, px(3) + 1, Some(rgb(pal.red)), None);
    let f = c.font(px(12), false);
    let text_x = if is_en() { px(28) } else { px(26) };
    c.text(&rect(text_x, 0, text_x + st.text_w + 2, ph), &label(&st.name), f, rgb(pal.text), false);
    st.shown_clock = clock(st.started.elapsed());
    let cx = text_x + st.text_w + px(8);
    c.text_alpha(&rect(cx, 0, cx + st.clock_w + 2, ph), &st.shown_clock, f, rgb(pal.clock), pal.clock_a, false);
    let b = button_rect(st, &px);
    let (fill, fill_a, fg) = if st.hover_button {
        (if st.pressed { pal.stop_down } else { pal.stop_hot }, 0.95, 0xffffff)
    } else {
        (pal.stop_bg, pal.stop_bg_a, pal.stop_fg)
    };
    c.round_alpha(&b, px(BUTTON_R), Some((rgb(fill), fill_a)), None);
    c.text(&b, button_label(), f, rgb(fg), true);
}

fn repaint(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = UpdateWindow(hwnd);
    }
}

unsafe fn state<'a>(hwnd: HWND) -> Option<&'a mut State> {
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State).as_mut() }
}

/// Sees every mouse event before it moves the pointer. The viewer's come
/// injected: from them on the bar lets clicks through, until the person
/// here moves the mouse again. (Changing the style here, before the event
/// goes on, means the click that follows already passes through.)
unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        let injected = m.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) != 0;
        let local = !injected || m.dwExtraInfo == HOOK_TEST_MARK;
        if LOCAL.swap(local, Ordering::Relaxed) != local {
            let hwnd = BAR.get();
            unsafe {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let t = WS_EX_TRANSPARENT.0 as isize;
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, if local { ex & !t } else { ex | t });
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// The local person's pointer is at the top edge above the bar, or on it.
fn near(hwnd: HWND, st: &State) -> bool {
    if !LOCAL.load(Ordering::Relaxed) {
        return false;
    }
    let px = gdi::scale(hwnd);
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return false;
    }
    let (l, r) = (st.x - px(40), st.x + st.width + px(40));
    let at_edge = p.y >= st.y && p.y <= st.y + px(TAB_Y + TAB_H + 5) && p.x >= l && p.x < r;
    let down = st.t > 0.5 && p.x >= st.x && p.x < st.x + st.width && p.y >= st.y && p.y < st.y + px(FLOAT_Y + HEIGHT) + px(6);
    at_edge || down
}

fn watch(hwnd: HWND, st: &mut State) {
    let now = Instant::now();
    if near(hwnd, st) {
        st.last_near = now;
    }
    let open = st.started.elapsed() < FIRST_SHOW || now - st.last_near < LINGER;
    if open != st.open {
        st.open = open;
        st.last_frame = now;
        unsafe {
            SetTimer(Some(hwnd), TIMER_ANIMATE, 15, None);
        }
    }
    if st.t > 0.0 {
        let next = clock(st.started.elapsed());
        if next != st.shown_clock {
            if next.len() != st.shown_clock.len() {
                recompute_layout(hwnd, st);
                sync_windows(hwnd, st);
            } else {
                repaint(hwnd);
            }
        }
    }
}

fn animate(hwnd: HWND, st: &mut State) {
    let now = Instant::now();
    let dt = (now - st.last_frame).as_secs_f32().min(0.05);
    st.last_frame = now;
    let target = if st.open { 1.0 } else { 0.0 };
    let step = dt / SLIDE;
    st.t = if st.t < target { (st.t + step).min(target) } else { (st.t - step).max(target) };
    sync_windows(hwnd, st);
    if st.t == target {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_ANIMATE);
        }
    }
}

fn on_button(hwnd: HWND, st: &State, lp: LPARAM) -> bool {
    let px = gdi::scale(hwnd);
    let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
    st.t > 0.9 && gdi::inside(&button_rect(st, &px), x, y)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCCALCSIZE => LRESULT(0),
            WM_NCHITTEST => LRESULT(HTCLIENT as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_NCACTIVATE => DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(1), lp),
            WM_PAINT => {
                if let Some(s) = state(hwnd) {
                    paint_bar(hwnd, s);
                }
                LRESULT(0)
            }
            WM_TIMER => {
                if let Some(s) = state(hwnd) {
                    match wp.0 {
                        TIMER_ANIMATE => animate(hwnd, s),
                        TIMER_WATCH => watch(hwnd, s),
                        _ => {}
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR => {
                let hand = state(hwnd).is_some_and(|s| s.hover_button);
                if let Ok(c) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                    SetCursor(Some(c));
                }
                LRESULT(1)
            }
            WM_MOUSEMOVE => {
                if let Some(s) = state(hwnd) {
                    let on = on_button(hwnd, s, lp);
                    if on != s.hover_button {
                        s.hover_button = on;
                        repaint(hwnd);
                    }
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut t);
                }
                LRESULT(0)
            }
            0x02A3 /* WM_MOUSELEAVE */ => {
                if let Some(s) = state(hwnd)
                    && (s.hover_button || s.pressed)
                {
                    s.hover_button = false;
                    s.pressed = false;
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                if let Some(s) = state(hwnd)
                    && on_button(hwnd, s, lp)
                {
                    s.pressed = true;
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if let Some(s) = state(hwnd) {
                    let was = std::mem::take(&mut s.pressed);
                    if was && on_button(hwnd, s, lp) {
                        (s.on_click)();
                    }
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                if let Some(s) = state(hwnd) {
                    recompute_layout(hwnd, s);
                    sync_windows(hwnd, s);
                }
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                let light_changed = theme::refresh_light();
                let trans_changed = theme::refresh_transparency();
                if light_changed || trans_changed {
                    theme::refresh_floating_backdrop(hwnd);
                    repaint(hwnd);
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                if let Some(s) = state(hwnd)
                    && let Some(tab) = s.tab()
                {
                    let _ = DestroyWindow(tab);
                    s.tab_hwnd = 0;
                }
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_NCDESTROY => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
                if !p.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(p));
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
