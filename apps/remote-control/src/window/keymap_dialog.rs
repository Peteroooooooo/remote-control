//! Layered custom-drawn key mapping dialog matching `unlock_dialog.rs`.
//!
//! 100% local two-step recording:
//! 1. Press any single physical key on the local keyboard (`WH_KEYBOARD_LL` swallows down+up).
//! 2. Click the target key on the rendered host virtual keyboard (Mac / Windows / Linux).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU16, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
    VK_PACKET,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GW_OWNER, GetCursorPos,
    GetWindow, GetWindowRect, HHOOK, IDC_ARROW, IDC_HAND, IsWindow, IsWindowVisible,
    KBDLLHOOKSTRUCT, KillTimer, LLKHF_EXTENDED, LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED, LLKHF_UP,
    LoadCursorW, PostMessageW, RegisterClassW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetCursor, SetTimer, SetWindowPos, SetWindowsHookExW, ShowWindow,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_CAPTURECHANGED, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_SETCURSOR, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use super::{WM_APP_KEYMAP_DIALOG, hwnd, picture};
use crate::gdi::{Canvas, ease_out, rgb};
use crate::i18n::{is_en, tr};
use crate::keymap::{
    KeyCap, KeyMap, KeyboardTarget, LAYOUT_COLS, LAYOUT_ROWS, layout_for, local_scan_name,
    resolve_wire_scan, target_scan_name,
};
use crate::theme;

const CLASS: PCWSTR = w!("RemoteControlKeymapDialog");
const WIDTH: f32 = 684.0;
const SIDE: f32 = 44.0;
const TOP: f32 = 26.0;
const BOTTOM: f32 = 58.0;
const PAD: f32 = 22.0;
const RADIUS: f32 = 14.0;
const OPEN_ANIM: Duration = Duration::from_millis(160);
const TIMER_ANIM: usize = 1;
const WM_APP_KEYMAP_CAPTURED: u32 = WM_APP + 61;
const WM_APP_KEYMAP_UNHOOK: u32 = WM_APP + 62;

const REC_SWALLOW_DONE: u16 = u16::MAX;
static REC_HOOK: AtomicIsize = AtomicIsize::new(0);
static REC_HWND: AtomicIsize = AtomicIsize::new(0);
static REC_SWALLOW_SCAN: AtomicU16 = AtomicU16::new(0);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode { #[default] Idle, Step1AwaitLocal, Step2PickTarget { src: u16 } }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit { Close, SwapToggle, AddOrCancel, ResetDefault, RemoveChip(u16), Key(u16) }

struct Look {
    bg: COLORREF,
    surface: COLORREF,
    surface_hover: COLORREF,
    surface_edge: COLORREF,
    title: COLORREF,
    body: COLORREF,
    muted: COLORREF,
    well_bg: COLORREF,
    well_edge: COLORREF,
    key_alpha_bg: COLORREF,
    key_mod_bg: COLORREF,
    key_lip: COLORREF,
    key_edge: COLORREF,
    key_mapped_bg: COLORREF,
    chip_bg: COLORREF,
    chip_edge: COLORREF,
    hover_bg: COLORREF,
    switch_off: COLORREF,
    primary: [COLORREF; 3],
    secondary: ([COLORREF; 3], COLORREF),
    accent: COLORREF,
    white: COLORREF,
    edge: ([f32; 3], f32),
    shadow: (f32, f32, f32),
}

fn look() -> Look {
    let light = theme::viewer_light();
    let d = theme::derive_theme(theme::axes(), light);
    let (p_base, p_hover, p_fg) = if d.tinted {
        (theme::rgb_u32(d.btn_primary), theme::rgb_u32(d.btn_hover), theme::rgb_u32(d.on_accent))
    } else if light {
        (0x167be8, 0x1068c8, 0xffffff)
    } else {
        (0x4b8ef5, 0x5c9aff, 0xffffff)
    };
    let accent = rgb(if d.tinted { p_base } else if light { 0x167be8 } else { 0x5b9cff });
    let primary = [rgb(p_base), rgb(p_hover), rgb(p_fg)];
    let white = rgb(0xffffff);
    if light {
        Look {
            bg: rgb(0xfafafb), surface: rgb(0xf2f3f7), surface_hover: rgb(0xeaebf1),
            surface_edge: rgb(0xe0e2ea), title: rgb(0x1b1c20), body: rgb(0x5a5d68),
            muted: rgb(0x888c98), well_bg: rgb(0xebedf3), well_edge: rgb(0xd7dbe5),
            key_alpha_bg: white, key_mod_bg: rgb(0xf4f5f9), key_lip: rgb(0xc7cbd6),
            key_edge: rgb(0xd6dae3), key_mapped_bg: rgb(0xe3edfe), chip_bg: rgb(0xf0f2f7),
            chip_edge: rgb(0xd6dae5), hover_bg: rgb(0xe9ecf2), switch_off: rgb(0xc6cad4),
            primary, secondary: ([rgb(0xf1f2f6), rgb(0xe6e8ee), rgb(0x1b1c20)], rgb(0xd5d8e2)),
            accent, white, edge: ([0.0; 3], 0.12), shadow: (0.22, 16.0, 40.0),
        }
    } else {
        Look {
            bg: rgb(0x1e2026), surface: rgb(0x262831), surface_hover: rgb(0x2c2f3a),
            surface_edge: rgb(0x343744), title: rgb(0xf4f5f7), body: rgb(0xa2a5b2),
            muted: rgb(0x747886), well_bg: rgb(0x14151a), well_edge: rgb(0x2b2e38),
            key_alpha_bg: rgb(0x30333f), key_mod_bg: rgb(0x252731), key_lip: rgb(0x0d0e12),
            key_edge: rgb(0x3f4352), key_mapped_bg: rgb(0x1f324d), chip_bg: rgb(0x2a2d38),
            chip_edge: rgb(0x3d4150), hover_bg: rgb(0x2e313d), switch_off: rgb(0x3c404f),
            primary, secondary: ([rgb(0x2a2d37), rgb(0x343845), rgb(0xf4f5f7)], rgb(0x3e4250)),
            accent, white, edge: ([255.0; 3], 0.10), shadow: (0.48, 18.0, 48.0),
        }
    }
}

fn dpi_k(hwnd: HWND) -> f32 { unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0 }

fn current_target() -> Option<KeyboardTarget> {
    let q = crate::quality::current();
    q.host_mac_state()?;
    Some(if q.show_swap_ctrl_cmd() {
        KeyboardTarget::Mac
    } else if q.host_linux() {
        KeyboardTarget::Linux
    } else {
        KeyboardTarget::Windows
    })
}

struct Geo { cx: f32, cy: f32, k: f32, card_h: f32 }

impl Geo {
    fn new(dpi: f32, scale: f32, card_h: f32) -> Self {
        Self { cx: (SIDE + WIDTH / 2.0) * dpi, cy: (TOP + card_h / 2.0) * dpi, k: dpi * scale, card_h }
    }
    fn x(&self, u: f32) -> f32 { self.cx + (u - WIDTH / 2.0) * self.k }
    fn y(&self, v: f32) -> f32 { self.cy + (v - self.card_h / 2.0) * self.k }
    fn rect(&self, [l, t, r, b]: [f32; 4]) -> RECT {
        RECT {
            left: self.x(l).round() as i32,
            top: self.y(t).round() as i32,
            right: self.x(r).round() as i32,
            bottom: self.y(b).round() as i32,
        }
    }
    fn back(&self, px: f32, py: f32) -> (f32, f32) {
        ((px - self.cx) / self.k + WIDTH / 2.0, (py - self.cy) / self.k + self.card_h / 2.0)
    }
}

struct ChipLayout { src: u16, label: String, rect: [f32; 4], close_rect: [f32; 4] }

struct Layout {
    card_h: f32,
    close: [f32; 4],
    swap_card: Option<[f32; 4]>,
    swap_switch: Option<[f32; 4]>,
    rules_heading: [f32; 4],
    add_btn: [f32; 4],
    reset_btn: Option<[f32; 4]>,
    chips_top: f32,
    chips: Vec<ChipLayout>,
    banner: Option<[f32; 4]>,
    kbd_well: [f32; 4],
    keys: Vec<(u16, [f32; 4], &'static str, bool)>,
}

fn is_alpha_key(cap: &KeyCap) -> bool {
    cap.scan == 0x39
        || (cap.label.chars().count() == 1
            && !matches!(cap.label.chars().next(), Some('↑' | '↓' | '←' | '→')))
}

fn chip_width(label: &str) -> f32 {
    let text_w: f32 = label.chars().map(|ch| if ch.is_ascii() { 6.8 } else { 12.5 }).sum();
    (text_w + 36.0).clamp(112.0, WIDTH - 2.0 * PAD)
}

fn compute_layout(
    target: KeyboardTarget,
    host_mac: bool,
    swap_ctrl_cmd: bool,
    keymap: &KeyMap,
    show_banner: bool,
) -> Layout {
    let close = [WIDTH - PAD - 28.0, 16.0, WIDTH - PAD, 44.0];
    let mut y = 54.0;
    let (swap_card, swap_switch) = if host_mac {
        let card = [PAD, y, WIDTH - PAD, y + 50.0];
        let sw = [card[2] - 50.0, y + 15.0, card[2] - 14.0, y + 35.0];
        y += 64.0;
        (Some(card), Some(sw))
    } else {
        (None, None)
    };

    let has_reset = !keymap.is_empty() || (host_mac && !swap_ctrl_cmd);
    let rules_heading = [PAD, y + 3.0, PAD + 220.0, y + 25.0];
    let add_btn = [WIDTH - PAD - 102.0, y, WIDTH - PAD, y + 28.0];
    let reset_btn = has_reset.then(|| [add_btn[0] - 86.0, y, add_btn[0] - 8.0, y + 28.0]);
    y += 38.0;

    let chips_top = y;
    let mut chips = Vec::with_capacity(keymap.len());
    let (mut cx, mut cy, max_x) = (PAD, y, WIDTH - PAD);
    for (&src, &dst) in keymap {
        let label = format!("{} → {}", local_scan_name(src), target_scan_name(dst, target));
        let w = chip_width(&label);
        if cx > PAD && cx + w > max_x {
            cx = PAD;
            cy += 33.0;
        }
        let rect = [cx, cy, (cx + w).min(max_x), cy + 26.0];
        let close_rect = [rect[2] - 24.0, rect[1], rect[2], rect[3]];
        chips.push(ChipLayout { src, label, rect, close_rect });
        cx = rect[2] + 8.0;
    }
    if !chips.is_empty() {
        y = cy + 38.0;
    } else if !show_banner {
        y += 28.0;
    }

    let banner = show_banner.then(|| {
        let r = [PAD, y, WIDTH - PAD, y + 34.0];
        y += 46.0;
        r
    });

    let (well_pad, gap, key_h) = (12.0, 4.5, 36.0);
    let inner_w = WIDTH - 2.0 * PAD - 2.0 * well_pad;
    let unit = (inner_w + gap) / LAYOUT_COLS;
    let kbd_h = f32::from(LAYOUT_ROWS) * key_h + (f32::from(LAYOUT_ROWS) - 1.0) * gap;
    let kbd_well = [PAD, y, WIDTH - PAD, y + 2.0 * well_pad + kbd_h + 1.5];

    let keys = layout_for(target)
        .iter()
        .map(|cap| {
            let kx = PAD + well_pad + cap.x * unit;
            let kw = (cap.w * unit - gap).max(16.0);
            let ky = y + well_pad + f32::from(cap.row) * (key_h + gap);
            (cap.scan, [kx, ky, kx + kw, ky + key_h], cap.label, is_alpha_key(cap))
        })
        .collect();

    Layout {
        card_h: kbd_well[3] + 22.0,
        close,
        swap_card,
        swap_switch,
        rules_heading,
        add_btn,
        reset_btn,
        chips_top,
        chips,
        banner,
        kbd_well,
        keys,
    }
}

fn hit_rect([l, t, r, b]: [f32; 4], x: f32, y: f32) -> bool { x >= l && x < r && y >= t && y < b }

fn hit_test(l: &Layout, mode: Mode, x: f32, y: f32) -> Option<Hit> {
    if hit_rect(l.close, x, y) { return Some(Hit::Close); }
    if l.swap_card.is_some_and(|r| hit_rect(r, x, y)) { return Some(Hit::SwapToggle); }
    if hit_rect(l.add_btn, x, y) { return Some(Hit::AddOrCancel); }
    if l.reset_btn.is_some_and(|r| hit_rect(r, x, y)) { return Some(Hit::ResetDefault); }
    if let Some(c) = l.chips.iter().find(|c| hit_rect(c.close_rect, x, y)) {
        return Some(Hit::RemoveChip(c.src));
    }
    if matches!(mode, Mode::Step2PickTarget { .. }) {
        if let Some(&(scan, _, _, _)) = l.keys.iter().find(|&&(_, kr, _, _)| hit_rect(kr, x, y)) {
            return Some(Hit::Key(scan));
        }
    }
    None
}

#[derive(Default)]
struct DialogData {
    at: (i32, i32),
    size: (i32, i32),
    anim: Option<Instant>,
    drag: Option<(POINT, (i32, i32))>,
    mode: Mode,
    status: String,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    tracking_mouse: bool,
}

impl DialogData {
    fn reset(&mut self) {
        self.mode = Mode::Idle;
        self.status.clear();
        self.hover = None;
        self.pressed = None;
        self.drag = None;
        self.anim = None;
    }

    fn motion(&self) -> (f32, f32, bool) {
        let Some(since) = self.anim else { return (1.0, 1.0, false) };
        let t = since.elapsed().as_secs_f32() / OPEN_ANIM.as_secs_f32();
        if t >= 1.0 { return (1.0, 1.0, false); }
        let e = ease_out(t);
        (0.98 + 0.02 * e, e, true)
    }
}

pub(crate) struct KeymapState {
    open_req: AtomicBool,
    open: AtomicBool,
}

impl KeymapState {
    pub(crate) fn new() -> Self {
        Self { open_req: AtomicBool::new(false), open: AtomicBool::new(false) }
    }
    pub(super) fn has_pending(&self) -> bool { self.open_req.load(Ordering::Acquire) }
}

pub(crate) struct KeymapDialogState {
    hwnd: Cell<HWND>,
    data: RefCell<DialogData>,
}

impl KeymapDialogState {
    pub(crate) fn new() -> Self {
        Self { hwnd: Cell::new(HWND::default()), data: RefCell::new(DialogData::default()) }
    }
}

pub fn open() {
    let win = super::current_instance();
    win.keymap.open_req.store(true, Ordering::Release);
    let owner = hwnd();
    if !owner.is_invalid() && win.is_tab_visible() {
        unsafe { let _ = PostMessageW(Some(owner), WM_APP_KEYMAP_DIALOG, WPARAM(0), LPARAM(0)); }
    }
}

pub fn is_active() -> bool { super::current_instance().keymap.open.load(Ordering::Acquire) }
pub(super) fn hide() { if is_active() { hide_dialog(); } }

pub(super) fn process_on_ui(owner: HWND) {
    if super::current_instance().keymap.open_req.swap(false, Ordering::AcqRel) {
        show_dialog(owner);
    }
}

pub(super) fn destroy_on_ui() {
    let win = super::current_instance();
    win.keymap.open_req.store(false, Ordering::Release);
    let state = &super::ui_ctx().keymap;
    let h = state.hwnd.replace(HWND::default());
    uninstall_record_hook_for(h);
    if !h.is_invalid() && unsafe { IsWindow(Some(h)).as_bool() } {
        unsafe { let _ = DestroyWindow(h); }
    } else {
        win.keymap.open.store(false, Ordering::Release);
        if let Ok(mut d) = state.data.try_borrow_mut() { d.reset(); }
    }
}

fn uninstall_record_hook() {
    let raw = REC_HOOK.swap(0, Ordering::AcqRel);
    REC_HWND.store(0, Ordering::Release);
    REC_SWALLOW_SCAN.store(0, Ordering::Release);
    if raw != 0 {
        unsafe { let _ = UnhookWindowsHookEx(HHOOK(raw as *mut _)); }
    }
}

fn install_record_hook(dlg: HWND) -> bool {
    uninstall_record_hook();
    REC_HWND.store(dlg.0 as isize, Ordering::Release);
    unsafe {
        if let Ok(h) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(record_ll_hook), None, 0) {
            REC_HOOK.store(h.0 as isize, Ordering::Release);
            true
        } else {
            REC_HWND.store(0, Ordering::Release);
            false
        }
    }
}

fn uninstall_record_hook_for(dlg: HWND) {
    if !dlg.is_invalid() && REC_HWND.load(Ordering::Acquire) == dlg.0 as isize {
        uninstall_record_hook();
    }
}

#[derive(Debug, PartialEq, Eq)]
enum RecAction { Pass, Swallow, Capture(u16), Unhook }

/// Single-key capture state machine: `0` = armed, `scan` = holding captured key,
/// `REC_SWALLOW_DONE` = released and awaiting async unhook (never re-arms).
fn record_step(slot: &AtomicU16, scan: u16, is_esc: bool, down: bool) -> RecAction {
    if scan == 0 || scan == REC_SWALLOW_DONE { return RecAction::Pass; }
    let swallowed = slot.load(Ordering::Acquire);
    if swallowed == 0 && down {
        slot.store(scan, Ordering::Release);
        return RecAction::Capture(if is_esc { 0 } else { scan });
    }
    if swallowed == scan {
        if !down {
            slot.store(REC_SWALLOW_DONE, Ordering::Release);
            return RecAction::Unhook;
        }
        return RecAction::Swallow;
    }
    RecAction::Pass
}

unsafe extern "system" fn record_ll_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && REC_HOOK.load(Ordering::Acquire) != 0 {
        let kb = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if kb.flags.0 & (LLKHF_INJECTED.0 | LLKHF_LOWER_IL_INJECTED.0) == 0
            && kb.vkCode != u32::from(VK_PACKET.0)
        {
            let dlg = HWND(REC_HWND.load(Ordering::Acquire) as *mut _);
            if !dlg.is_invalid() {
                let down = kb.flags.0 & LLKHF_UP.0 == 0;
                let scan = super::input::event_scan(kb.vkCode, kb.scanCode, kb.flags.0 & LLKHF_EXTENDED.0 != 0);
                match record_step(&REC_SWALLOW_SCAN, scan, kb.vkCode == u32::from(VK_ESCAPE.0), down) {
                    RecAction::Capture(payload) => {
                        unsafe { let _ = PostMessageW(Some(dlg), WM_APP_KEYMAP_CAPTURED, WPARAM(payload as usize), LPARAM(0)); }
                        return LRESULT(1);
                    }
                    RecAction::Unhook => {
                        unsafe { let _ = PostMessageW(Some(dlg), WM_APP_KEYMAP_UNHOOK, WPARAM(0), LPARAM(0)); }
                        return LRESULT(1);
                    }
                    RecAction::Swallow => return LRESULT(1),
                    RecAction::Pass => {}
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

fn card_size(dpi: f32, card_h: f32) -> (i32, i32) {
    (((WIDTH + 2.0 * SIDE) * dpi).round() as i32, ((card_h + TOP + BOTTOM) * dpi).round() as i32)
}

fn current_layout(mode: Mode, has_status: bool) -> (Option<KeyboardTarget>, bool, bool, KeyMap, Layout) {
    let q = crate::quality::current();
    let target = current_target();
    let host_mac = q.show_swap_ctrl_cmd();
    let swap = q.effective_swap_ctrl_cmd();
    let keymap = q.keymap();
    let show_banner = !matches!(mode, Mode::Idle) || has_status || target.is_none();
    let layout = compute_layout(target.unwrap_or(KeyboardTarget::Windows), host_mac, swap, &keymap, show_banner);
    (target, host_mac, swap, keymap, layout)
}

struct DrawnFrame {
    canvas: Canvas,
    at: (i32, i32),
    card: [f32; 4],
    scale: f32,
    edge: ([f32; 3], f32),
    shadow: (f32, f32, f32),
    opacity: f32,
    moving: bool,
}

fn with_data<R>(f: impl FnOnce(&mut DialogData) -> R) -> R {
    let ctx = super::ui_ctx();
    let mut d = ctx.keymap.data.borrow_mut();
    f(&mut d)
}

fn try_with_data<R>(f: impl FnOnce(&mut DialogData) -> R) -> Option<R> {
    let ctx = super::ui_ctx();
    ctx.keymap.data.try_borrow_mut().ok().map(|mut d| f(&mut d))
}

fn present(hwnd: HWND) {
    let Some(Some(frame)) = try_with_data(|d| {
        let (target, _, swap, keymap, layout) = current_layout(d.mode, !d.status.is_empty());
        d.size = card_size(dpi_k(hwnd), layout.card_h);
        (d.size.0 > 1 && d.size.1 > 1).then(|| draw(hwnd, d, target, swap, &keymap, &layout))
    }) else {
        return;
    };
    frame.canvas.present_card_layered(
        hwnd, frame.at, frame.card, RADIUS, frame.scale, frame.edge, frame.shadow, frame.opacity,
    );
    if !frame.moving {
        unsafe { let _ = KillTimer(Some(hwnd), TIMER_ANIM); }
    }
}

fn show_dialog(owner: HWND) {
    if super::boss_hidden() { return; }
    let Some(dlg) = ensure_dialog(owner) else { return };
    let was_visible = unsafe { IsWindowVisible(dlg).as_bool() };
    with_data(|d| {
        if !was_visible {
            d.reset();
            d.anim = Some(Instant::now());
        }
        let (_, _, _, _, layout) = current_layout(d.mode, !d.status.is_empty());
        let dpi = dpi_k(dlg);
        d.size = card_size(dpi, layout.card_h);
        if !was_visible {
            let mut r = RECT::default();
            let target = if !picture().is_invalid() { picture() } else { owner };
            if unsafe { GetWindowRect(target, &mut r) }.is_ok() {
                if target != owner { r.top += super::video_top_px(target); }
                d.at = (
                    (r.left + r.right) / 2 - ((SIDE + WIDTH / 2.0) * dpi).round() as i32,
                    (r.top + r.bottom) / 2 - ((TOP + layout.card_h / 2.0) * dpi).round() as i32,
                );
            }
        }
    });
    present(dlg);
    unsafe {
        if !was_visible { let _ = SetTimer(Some(dlg), TIMER_ANIM, 10, None); }
        let _ = ShowWindow(dlg, SW_SHOW);
        super::current_instance().keymap.open.store(true, Ordering::Release);
        let _ = SetFocus(Some(dlg));
    }
}

fn hide_dialog() {
    let ctx = super::ui_ctx();
    let dlg = ctx.keymap.hwnd.get();
    uninstall_record_hook_for(dlg);
    super::current_instance().keymap.open.store(false, Ordering::Release);
    if let Ok(mut d) = ctx.keymap.data.try_borrow_mut() { d.reset(); }
    if !dlg.is_invalid() && unsafe { IsWindow(Some(dlg)).as_bool() } {
        unsafe {
            let _ = KillTimer(Some(dlg), TIMER_ANIM);
            let _ = ShowWindow(dlg, SW_HIDE);
        }
    }
}

fn ensure_dialog(owner: HWND) -> Option<HWND> {
    let state = &super::ui_ctx().keymap;
    unsafe {
        let existing = state.hwnd.get();
        if !existing.is_invalid() && IsWindow(Some(existing)).as_bool() {
            if GetWindow(existing, GW_OWNER).ok() == Some(owner) { return Some(existing); }
            let _ = DestroyWindow(existing);
        }
        let inst: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(dlg_proc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: theme::icon(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let dlg = CreateWindowExW(
            WS_EX_LAYERED, CLASS, w!(""), WS_POPUP, 0, 0, 1, 1, Some(owner), None, Some(inst), None,
        ).ok()?;
        state.hwnd.set(dlg);
        Some(dlg)
    }
}

fn draw_x(c: &mut Canvas, r: RECT, arm: f32, stroke: f32, col: COLORREF) {
    let (cx, cy) = ((r.left + r.right) as f32 * 0.5, (r.top + r.bottom) as f32 * 0.5);
    c.lines(&[(cx - arm, cy - arm), (cx + arm, cy + arm)], stroke, col);
    c.lines(&[(cx + arm, cy - arm), (cx - arm, cy + arm)], stroke, col);
}

fn draw(
    hwnd: HWND,
    d: &mut DialogData,
    target: Option<KeyboardTarget>,
    swap: bool,
    keymap: &KeyMap,
    l: &Layout,
) -> DrawnFrame {
    let (scale, opacity, moving) = d.motion();
    if !moving { d.anim = None; }
    let lk = look();
    let g = Geo::new(dpi_k(hwnd), scale, l.card_h);
    let mut c = Canvas::offscreen(d.size.0, d.size.1, lk.bg);
    let px = |v: f32| (v * g.k).round() as i32;
    let pf = |v: f32| v * g.k;
    let edge_w = g.k.round().max(1.0) as i32;
    let is_hot = |hit: Hit| d.hover == Some(hit) || d.pressed == Some(hit);

    let f_title = c.font_weight(px(16.0), 600);
    let f_section = c.font_weight(px(12.5), 600);
    let f_btn = c.font_weight(px(11.5), 500);
    let f_body = c.font(px(12.0), false);
    let f_small = c.font(px(11.0), false);
    let f_badge = c.font_weight(px(10.5), 600);
    let f_key_char = c.font_weight(px(12.5), 500);
    let f_key_mod = c.font_weight(px(10.5), 500);

    // Header title + close button.
    let title = match target {
        Some(KeyboardTarget::Mac) => tr("按键映射 · 这台 Mac", "Key Mapping · This Mac"),
        Some(KeyboardTarget::Linux) => tr("按键映射 · 这台 Linux", "Key Mapping · This Linux"),
        Some(KeyboardTarget::Windows) => tr("按键映射 · 这台 Windows", "Key Mapping · This Windows"),
        None => tr("按键映射", "Key Mapping"),
    };
    c.text(&g.rect([PAD, 18.0, WIDTH - PAD - 36.0, 42.0]), title, f_title, lk.title, false);

    let close_r = g.rect(l.close);
    let close_hot = is_hot(Hit::Close);
    if close_hot { c.round(&close_r, px(7.0), Some(lk.hover_bg), None); }
    draw_x(&mut c, close_r, pf(4.5), pf(1.5), if close_hot { lk.title } else { lk.body });

    // Base Mac swap setting card with pill toggle switch.
    if let (Some(card), Some(sw)) = (l.swap_card, l.swap_switch) {
        let card_r = g.rect(card);
        c.round(
            &card_r, px(10.0),
            Some(if is_hot(Hit::SwapToggle) { lk.surface_hover } else { lk.surface }),
            Some((lk.surface_edge, edge_w)),
        );
        c.text(
            &g.rect([card[0] + 14.0, card[1] + 7.0, sw[0] - 12.0, card[1] + 25.0]),
            tr("互换 Ctrl 与 Win", "Swap Ctrl & Win"), f_section, lk.title, false,
        );
        let sub_text = if swap {
            tr("左 Ctrl → Command · 左 Win → Control", "Left Ctrl → Command · Left Win → Control")
        } else {
            tr("Ctrl → Control · Win → Command", "Ctrl → Control · Win → Command")
        };
        c.text(&g.rect([card[0] + 14.0, card[1] + 26.0, sw[0] - 12.0, card[1] + 43.0]), sub_text, f_small, lk.muted, false);
        c.round(&g.rect(sw), px(10.0), Some(if swap { lk.accent } else { lk.switch_off }), None);
        let knob_cx = if swap { sw[2] - 10.0 } else { sw[0] + 10.0 };
        c.circle(g.x(knob_cx).round() as i32, g.y((sw[1] + sw[3]) * 0.5).round() as i32, px(7.5), Some(lk.white), None);
    }

    // Custom rules header + count badge + action buttons.
    c.text(&g.rect(l.rules_heading), tr("自定义规则", "Custom Rules"), f_section, lk.title, false);
    if !l.chips.is_empty() {
        let bx = if is_en() { PAD + 88.0 } else { PAD + 72.0 };
        let badge_r = g.rect([bx, l.rules_heading[1] + 2.0, bx + 22.0, l.rules_heading[1] + 20.0]);
        c.round_alpha(&badge_r, px(9.0), Some((lk.accent, 0.16)), None);
        c.text(&badge_r, &l.chips.len().to_string(), f_badge, lk.accent, true);
    }

    let ([s_fill, s_lit, s_fg], s_edge) = lk.secondary;
    if let Some(rr) = l.reset_btn {
        let b = g.rect(rr);
        c.round(&b, px(7.0), Some(if is_hot(Hit::ResetDefault) { s_lit } else { s_fill }), Some((s_edge, edge_w)));
        c.text(&b, tr("恢复默认", "Reset"), f_btn, s_fg, true);
    }
    let add_r = g.rect(l.add_btn);
    let add_lit = is_hot(Hit::AddOrCancel);
    if !matches!(d.mode, Mode::Idle) {
        c.round(&add_r, px(7.0), Some(if add_lit { s_lit } else { s_fill }), Some((s_edge, edge_w)));
        c.text(&add_r, tr("取消录制", "Cancel"), f_btn, s_fg, true);
    } else {
        let [p_fill, p_hover, p_fg] = lk.primary;
        c.round(&add_r, px(7.0), Some(if add_lit { p_hover } else { p_fill }), None);
        c.text(&add_r, tr("+ 添加映射", "+ Add Mapping"), f_btn, p_fg, true);
    }

    // Active custom rule chips or single compact idle hint.
    if l.chips.is_empty() && l.banner.is_none() {
        c.text(
            &g.rect([PAD, l.chips_top, WIDTH - PAD, l.chips_top + 20.0]),
            tr(
                "暂无自定义规则 · 点击「+ 添加映射」按本机单键，再点下方键盘选目标键",
                "No custom rules yet · Click \"+ Add Mapping\", press a local key, then pick a target below",
            ),
            f_small, lk.muted, false,
        );
    } else {
        for chip in &l.chips {
            let r = g.rect(chip.rect);
            let del_hot = is_hot(Hit::RemoveChip(chip.src));
            c.round(&r, px(7.0), Some(lk.chip_bg), Some((lk.chip_edge, edge_w)));
            let mut text_r = r;
            text_r.left += px(10.0);
            text_r.right -= px(24.0);
            c.text(&text_r, &chip.label, f_small, lk.title, false);
            let xr = g.rect(chip.close_rect);
            if del_hot {
                c.circle((xr.left + xr.right) / 2, (xr.top + xr.bottom) / 2, px(7.5), Some(lk.hover_bg), None);
            }
            draw_x(&mut c, xr, pf(3.0), pf(1.3), if del_hot { lk.title } else { lk.muted });
        }
    }

    // Dynamic recording or status banner (hidden when idle with no status).
    if let Some(br) = l.banner {
        let banner_r = g.rect(br);
        match d.mode {
            Mode::Step1AwaitLocal | Mode::Step2PickTarget { .. } => {
                c.round_alpha(&banner_r, px(8.0), Some((lk.accent, 0.14)), Some((lk.accent, 0.45, edge_w)));
                let pill_r = g.rect([br[0] + 10.0, br[1] + 7.0, br[0] + 44.0, br[3] - 7.0]);
                c.round(&pill_r, px(10.0), Some(lk.accent), None);
                let (step, prompt) = match d.mode {
                    Mode::Step1AwaitLocal => (
                        "1/2",
                        tr("请按下本机键盘上的任意单键…（按 Esc 取消）", "Press any single key on your local keyboard... (Esc to cancel)").to_owned(),
                    ),
                    Mode::Step2PickTarget { src } => (
                        "2/2",
                        if !d.status.is_empty() {
                            d.status.clone()
                        } else if is_en() {
                            format!("Local [{}] captured — click the target key below (Esc to cancel)", local_scan_name(src))
                        } else {
                            format!("已捕获本机 [{}] — 请点击下方键盘上的目标键（Esc 取消）", local_scan_name(src))
                        },
                    ),
                    Mode::Idle => unreachable!(),
                };
                c.text(&pill_r, step, f_badge, lk.white, true);
                c.text(&g.rect([br[0] + 54.0, br[1], br[2] - 12.0, br[3]]), &prompt, f_body, lk.title, false);
            }
            Mode::Idle => {
                c.round(&banner_r, px(8.0), Some(lk.surface), Some((lk.surface_edge, edge_w)));
                let msg = if !d.status.is_empty() {
                    d.status.as_str()
                } else {
                    tr("正在识别远端系统，收到连接信息后即可录制按键映射…", "Detecting remote OS; recording will unlock once connected...")
                };
                c.text(&banner_r, msg, f_small, lk.body, true);
            }
        }
    }

    // Virtual keyboard well + tactile two-tone keycaps.
    let pick_mode = matches!(d.mode, Mode::Step2PickTarget { .. });
    let well_r = g.rect(l.kbd_well);
    if pick_mode {
        c.round_alpha(&well_r, px(10.0), Some((lk.well_bg, 1.0)), Some((lk.accent, 0.55, edge_w)));
    } else {
        c.round(&well_r, px(10.0), Some(lk.well_bg), Some((lk.well_edge, edge_w)));
    }

    for &(scan, kr, label, is_alpha) in &l.keys {
        let r = g.rect(kr);
        let lip_r = g.rect([kr[0], kr[1] + 1.5, kr[2], kr[3] + 1.5]);
        let is_target = keymap.values().any(|&v| v == scan);
        let hot = pick_mode && is_hot(Hit::Key(scan));
        let base_fill = if is_alpha { lk.key_alpha_bg } else { lk.key_mod_bg };
        let (fill, border, fg) = if hot {
            (lk.accent, lk.accent, lk.white)
        } else if is_target {
            (lk.key_mapped_bg, lk.accent, lk.title)
        } else if is_alpha || pick_mode {
            (base_fill, lk.key_edge, lk.title)
        } else {
            (base_fill, lk.key_edge, lk.body)
        };
        c.round(&lip_r, px(5.5), Some(lk.key_lip), None);
        c.round(&r, px(5.5), Some(fill), Some((border, edge_w)));
        c.text(&r, label, if label.chars().count() == 1 { f_key_char } else { f_key_mod }, fg, true);
        if is_target && !hot {
            c.circle(r.right - px(6.5), r.top + px(6.5), px(2.2).max(2), Some(lk.accent), None);
        }
    }

    DrawnFrame {
        canvas: c,
        at: d.at,
        card: [g.x(0.0), g.y(0.0), g.x(WIDTH), g.y(l.card_h)],
        scale: g.k,
        edge: lk.edge,
        shadow: lk.shadow,
        opacity,
        moving,
    }
}

fn mouse_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32)
}

fn hit_at(hwnd: HWND, d: &DialogData, x: i32, y: i32) -> (Option<Hit>, bool) {
    let (_, _, _, _, layout) = current_layout(d.mode, !d.status.is_empty());
    let (cx, cy) = Geo::new(dpi_k(hwnd), d.motion().0, layout.card_h).back(x as f32 + 0.5, y as f32 + 0.5);
    (hit_test(&layout, d.mode, cx, cy), hit_rect([0.0, 0.0, WIDTH, layout.card_h], cx, cy))
}

unsafe extern "system" fn dlg_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    super::dispatch_ui(hwnd, msg, wp, lp, dlg_proc_message)
}

unsafe fn dlg_proc_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_SETTINGCHANGE | WM_DPICHANGED => { present(hwnd); LRESULT(0) }
        WM_TIMER if wp.0 == TIMER_ANIM => { present(hwnd); LRESULT(0) }
        WM_APP_KEYMAP_CAPTURED => {
            let scan = wp.0 as u16;
            with_data(|d| {
                if d.mode == Mode::Step1AwaitLocal {
                    d.mode = if scan == 0 { Mode::Idle } else { Mode::Step2PickTarget { src: scan } };
                    d.status.clear();
                }
            });
            present(hwnd);
            LRESULT(0)
        }
        WM_APP_KEYMAP_UNHOOK => { uninstall_record_hook_for(hwnd); LRESULT(0) }
        WM_KILLFOCUS => {
            uninstall_record_hook_for(hwnd);
            if with_data(|d| {
                if d.mode == Mode::Step1AwaitLocal { d.mode = Mode::Idle; true } else { false }
            }) {
                present(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wp.0 == usize::from(VK_ESCAPE.0) {
                let was_idle = with_data(|d| {
                    if d.mode == Mode::Idle {
                        true
                    } else {
                        d.mode = Mode::Idle;
                        d.status.clear();
                        false
                    }
                });
                if was_idle {
                    hide_dialog();
                } else {
                    uninstall_record_hook_for(hwnd);
                    present(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let mut pt = POINT::default();
            let hit = unsafe { GetCursorPos(&mut pt).is_ok() && ScreenToClient(hwnd, &mut pt).as_bool() }
                .then(|| with_data(|d| hit_at(hwnd, d, pt.x, pt.y).0))
                .flatten();
            unsafe {
                if let Ok(c) = LoadCursorW(None, if hit.is_some() { IDC_HAND } else { IDC_ARROW }) {
                    let _ = SetCursor(Some(c));
                }
            }
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lp);
            let moved = with_data(|d| {
                if let Some((start_pt, start_at)) = d.drag {
                    let mut cur = POINT::default();
                    if unsafe { GetCursorPos(&mut cur) }.is_ok() {
                        d.at = (start_at.0 + (cur.x - start_pt.x), start_at.1 + (cur.y - start_pt.y));
                    }
                    return (Some(d.at), false);
                }
                if !d.tracking_mouse {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe { let _ = TrackMouseEvent(&mut t); }
                    d.tracking_mouse = true;
                }
                let hit = hit_at(hwnd, d, x, y).0;
                let changed = d.hover != hit;
                d.hover = hit;
                (None, changed)
            });
            if let Some((nx, ny)) = moved.0 {
                unsafe { let _ = SetWindowPos(hwnd, None, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE); }
            } else if moved.1 {
                present(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if with_data(|d| { d.tracking_mouse = false; d.hover.take().is_some() }) {
                present(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lp);
            let (hit, in_card, at) = with_data(|d| {
                let (hit, in_card) = hit_at(hwnd, d, x, y);
                (hit, in_card, d.at)
            });
            unsafe { let _ = SetFocus(Some(hwnd)); }
            match hit {
                Some(btn) => {
                    with_data(|d| d.pressed = Some(btn));
                    unsafe { let _ = SetCapture(hwnd); }
                    present(hwnd);
                }
                None if in_card => {
                    let mut pt = POINT::default();
                    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                        with_data(|d| d.drag = Some((pt, at)));
                        unsafe { let _ = SetCapture(hwnd); }
                    }
                }
                None => {}
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lp);
            let (was_drag, action) = with_data(|d| {
                if d.drag.take().is_some() {
                    (true, None)
                } else {
                    let pressed = d.pressed.take();
                    let hit = hit_at(hwnd, d, x, y).0;
                    d.hover = hit;
                    (false, pressed.filter(|p| Some(*p) == hit))
                }
            });
            unsafe { let _ = ReleaseCapture(); }
            if !was_drag {
                let q = crate::quality::current();
                handle_click(hwnd, current_target(), q.show_swap_ctrl_cmd(), q.effective_swap_ctrl_cmd(), action);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if with_data(|d| { d.drag = None; d.pressed.take().is_some() }) {
                present(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            uninstall_record_hook_for(hwnd);
            super::current_instance().keymap.open.store(false, Ordering::Release);
            unsafe { let _ = KillTimer(Some(hwnd), TIMER_ANIM); }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn handle_click(dlg: HWND, target: Option<KeyboardTarget>, host_mac: bool, swap: bool, action: Option<Hit>) {
    let save_err = || tr("保存失败，请重试", "Failed to save, please retry").to_owned();
    let set_status = |s: String| with_data(|d| d.status = s);
    match action {
        Some(Hit::Close) => hide_dialog(),
        Some(Hit::SwapToggle) => {
            set_status(if crate::view::actions::toggle_swap_ctrl_cmd().is_none() { save_err() } else { String::new() });
            crate::toolbar::refresh();
            present(dlg);
        }
        Some(Hit::AddOrCancel) => {
            if with_data(|d| d.mode == Mode::Idle) {
                if target.is_none() {
                    set_status(tr("正在识别远端系统，请稍候…", "Detecting remote OS, please wait...").to_owned());
                } else if install_record_hook(dlg) {
                    with_data(|d| { d.mode = Mode::Step1AwaitLocal; d.status.clear(); });
                } else {
                    set_status(tr("无法启动按键录制，请重试", "Unable to start key capture, please retry").to_owned());
                }
            } else {
                uninstall_record_hook_for(dlg);
                with_data(|d| { d.mode = Mode::Idle; d.status.clear(); });
            }
            present(dlg);
        }
        Some(Hit::ResetDefault) => {
            uninstall_record_hook_for(dlg);
            let ok = crate::quality::current().update_display_pref(|p| {
                p.keymap.clear();
                if host_mac { p.swap_ctrl_cmd = Some(true); }
            });
            with_data(|d| {
                d.mode = Mode::Idle;
                d.status = if ok {
                    tr("已恢复默认映射", "Restored default mapping").to_owned()
                } else {
                    tr("恢复默认失败，请重试", "Failed to restore defaults, please retry").to_owned()
                };
            });
            crate::toolbar::refresh();
            present(dlg);
        }
        Some(Hit::RemoveChip(src)) => {
            let ok = crate::quality::current().remove_keymap_entry(src);
            set_status(if !ok {
                save_err()
            } else if is_en() {
                format!("Removed mapping for {}", local_scan_name(src))
            } else {
                format!("已移除 {} 的映射", local_scan_name(src))
            });
            crate::toolbar::refresh();
            present(dlg);
        }
        Some(Hit::Key(dst)) => {
            let Some(target) = target else { return; };
            let Mode::Step2PickTarget { src } = with_data(|d| d.mode) else { return };
            let default_dst = resolve_wire_scan(src, &BTreeMap::new(), host_mac && !swap);
            let q = crate::quality::current();
            let (ok, status) = if dst == default_dst {
                let ok = q.remove_keymap_entry(src);
                let s = if !ok { save_err() } else if is_en() {
                    format!("Restored {} to default", local_scan_name(src))
                } else {
                    format!("{} 与默认一致，已恢复默认", local_scan_name(src))
                };
                (ok, s)
            } else {
                let ok = q.set_keymap_entry(src, dst);
                let s = if !ok { save_err() } else if is_en() {
                    format!("Saved: {} → {}", local_scan_name(src), target_scan_name(dst, target))
                } else {
                    format!("已保存：{} → {}", local_scan_name(src), target_scan_name(dst, target))
                };
                (ok, s)
            };
            with_data(|d| {
                if ok { d.mode = Mode::Idle; }
                d.status = status;
            });
            crate::toolbar::refresh();
            present(dlg);
        }
        None => present(dlg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_step_never_rearms_before_unhook_and_cancels_on_esc() {
        let slot = AtomicU16::new(0);
        assert_eq!(record_step(&slot, 0x1E, false, true), RecAction::Capture(0x1E));
        assert_eq!(record_step(&slot, 0x1E, false, true), RecAction::Swallow);
        assert_eq!(record_step(&slot, 0x1E, false, false), RecAction::Unhook);
        // Second key arriving before async unhook must pass through untouched.
        assert_eq!(record_step(&slot, 0x30, false, true), RecAction::Pass);
        assert_eq!(record_step(&slot, 0x30, false, false), RecAction::Pass);

        // Fresh arming: Esc cancels (payload 0) and also never re-arms.
        slot.store(0, Ordering::Release);
        assert_eq!(record_step(&slot, 0x01, true, true), RecAction::Capture(0));
        assert_eq!(record_step(&slot, 0x01, true, false), RecAction::Unhook);
        assert_eq!(record_step(&slot, 0x1E, false, true), RecAction::Pass);
    }
}
