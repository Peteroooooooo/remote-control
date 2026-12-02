//! The viewer's controls: the line's quality ("直连 · 6 ms", a click shows
//! the numbers), switch display, Ctrl+Alt+Del, release keyboard and mouse,
//! 画面 (resolution, frame rate and bitrate, see quality.rs), terminal,
//! full screen, 断开. In a window they sit in the middle of its title bar, which is drawn
//! here along with the minimise, maximise and close buttons (window.rs hands
//! over the title bar's painting, hit testing and mouse). In full screen they
//! move into a bar at the top edge that shows for a moment, then slides up
//! leaving a 4 px edge; it comes down while the pointer is at the top edge
//! above it or on it, and goes up a moment after the pointer leaves. It stays
//! down while the numbers or the 画面 menu are open, input is released, the
//! picture is paused and once the session has ended.
//!
//! The numbers, the 画面 menu, the tips and the full-screen bar are in a layered window
//! owned by the session window (above it, gone with it), see-through and
//! click-through outside its shapes. It lives on the session window's thread
//! and message loop.

use std::{
    cell::RefCell,
    sync::{
        Mutex,
        atomic::{AtomicIsize, Ordering},
    },
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            ClientToScreen, GetMonitorInfoW, HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
            MonitorFromWindow, ScreenToClient,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{
                GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, w},
};

use crate::{
    audio,
    gdi::{self, Canvas, coverage, rect, rgb},
    i18n::{is_en, tr},
    log,
    proto::{
        AudioCfg, MonitorDesc, Msg, VDISP_KIND_AUTO, VDISP_KIND_PERSISTENT, VDRIVER_FAILED, VDRIVER_INSTALLED,
        VDRIVER_INSTALLING, VDRIVER_NOT_INSTALLED,
    },
    quality::{self, Res},
    theme,
    vdisplay::{
        DEFAULT_HEIGHT, DEFAULT_HZ, DEFAULT_WIDTH, MAX_HZ, MAX_LONG_SIDE, MAX_SHORT_SIDE, MAX_VIRTUAL_DISPLAYS,
        MIN_HZ, MIN_LONG_SIDE, MIN_SHORT_SIDE,
    },
    window,
};

/// The title bar's height (window units, 96 DPI, as below).
pub const CAPTION: i32 = 32;
/// A caption button (minimise, maximise, close).
const CAP_W: i32 = 46;
const BAR_H: i32 = 40;
const RADIUS: i32 = 12;
/// What is left of the full-screen bar when it is up.
const HANDLE: i32 = 4;
const STATS_W: i32 = 340;
const ROW_H: i32 = 22;
/// The 画面 menu: a row of chips per setting, its name on the left.
const MENU_ROW: i32 = 34;
const MENU_LABEL_W: i32 = 52;
const CHIP_H: i32 = 26;
/// The full-screen bar shows this long when full screen starts.
const FIRST_SHOW: Duration = Duration::from_millis(1500);
/// Goes up this long after the pointer left.
const LINGER: Duration = Duration::from_millis(1200);
const TIP_DELAY: Duration = Duration::from_millis(500);
const SLIDE: f32 = 0.26;

fn released_note() -> &'static str {
    tr("键鼠已释放，点画面继续", "Input released — click screen to resume")
}

fn disconnect_label() -> &'static str {
    tr("断开", "Disconnect")
}

const TIMER_ANIMATE: usize = 1;
const TIMER_WATCH: usize = 2;
const WM_APP_UPDATE: u32 = WM_APP + 1;
const WM_APP_FOLLOW: u32 = WM_APP + 2;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;

const FILL: u32 = theme::CHROME;
const EDGE: u32 = 0x3a3c42;
const GREEN: u32 = 0x3fb950;
const AMBER: u32 = 0xd29922;
const RED: u32 = 0xe5534b;
const DANGER: u32 = 0xff8a83;
const CLOSE_HOT: u32 = 0xc42b1c;
const CLOSE_DOWN: u32 = 0xa82a1c;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Good,
    Fair,
    Bad,
}

struct Info {
    tone: Tone,
    badge: String,
    rows: Vec<(String, String)>,
    /// Keep the full-screen bar down (picture paused, session over).
    hold: bool,
}

static INFO: Mutex<Info> = Mutex::new(Info { tone: Tone::Fair, badge: String::new(), rows: Vec::new(), hold: false });
static TOOLBAR: AtomicIsize = AtomicIsize::new(0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Badge,
    Monitor,
    Cad,
    Quality,
    Audio,
    AudioMenu,
    Terminal,
    Full,
    Disconnect,
}

/// A choice in the 画面 or 声音 menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Chip {
    Res(Res),
    Fps(u8),
    Mbps(u16),
    Sharp(bool),
    RelayOnly(bool),
    AudioLossless(bool),
    AudioCh(u8),
}

impl Chip {
    fn on(self, q: &quality::Choice, a: &AudioCfg) -> bool {
        match self {
            Chip::Res(r) => q.res == r,
            Chip::Fps(f) => q.fps == f,
            Chip::Mbps(m) => q.mbps == m,
            Chip::Sharp(s) => q.sharp == s,
            Chip::RelayOnly(r) => q.relay_only == r,
            Chip::AudioLossless(l) => a.lossless == l,
            Chip::AudioCh(ch) => a.channels == ch,
        }
    }

    fn choose(self) {
        match self {
            Chip::Res(r) => quality::choose(|c| c.res = r),
            Chip::Fps(f) => quality::choose(|c| c.fps = f),
            Chip::Mbps(m) => quality::choose(|c| c.mbps = m),
            Chip::Sharp(s) => quality::choose(|c| c.sharp = s),
            Chip::RelayOnly(r) => quality::choose(|c| c.relay_only = r),
            Chip::AudioLossless(l) => audio::config::choose(|c| c.lossless = l),
            Chip::AudioCh(ch) => audio::config::choose(|c| c.channels = ch),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MonAction {
    SelectMonitor(usize),
    CloseVirtual(String),
    OpenCreate,
    BackToList,
    SetPreset(MonPreset),
    PickRes(u16, u16),
    PickHz(u16),
    FocusField(CreateField),
    CreateSubmit,
    InstallDriver,
    DismissErr,
    OpenNoDisplayCreate,
    CancelNoDisplayCreate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MonPreset {
    Follow,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MonView {
    List,
    Create,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CreateField {
    Width,
    Height,
    Hz,
}

/// Something under the pointer that reacts to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hot {
    Part(Part),
    Min,
    Max,
    Close,
}

/// Sizes of the controls (window units): smaller in the title bar.
struct Metrics {
    font: i32,
    badge_h: i32,
    icon_w: i32,
    icon_h: i32,
    min_end_w: i32,
    end_h: i32,
    sep_h: i32,
}

const IN_CAPTION: Metrics = Metrics { font: 12, badge_h: 24, icon_w: 30, icon_h: 26, min_end_w: 48, end_h: 22, sep_h: 14 };
const IN_BAR: Metrics = Metrics { font: 13, badge_h: 28, icon_w: 30, icon_h: 30, min_end_w: 56, end_h: 26, sep_h: 20 };

/// What the controls show right now.
struct Look {
    tone: Tone,
    badge: String,
    rows: Vec<(String, String)>,
    hold: bool,
    input: bool,
    released: bool,
    full: bool,
    monitor_idx: usize,
    monitor_list: Vec<MonitorDesc>,
    vdriver_status: u8,
    vdriver_error: String,
    vdisplay_error: Option<String>,
    no_display: bool,
    audio_enabled: bool,
    audio_mute_host: bool,
}

fn look() -> Look {
    let i = INFO.lock().unwrap();
    let badge = if i.badge.is_empty() { tr("正在连接…", "Connecting…").to_string() } else { i.badge.clone() };
    let input = window::input();
    let (monitor_idx, monitor_list) = window::monitors_list();
    let (vdriver_status, vdriver_error) = window::vdriver_status();
    Look {
        tone: i.tone,
        badge,
        rows: i.rows.clone(),
        hold: i.hold,
        input,
        released: input && !window::captured(),
        full: window::fullscreen(),
        monitor_idx,
        monitor_list,
        vdriver_status,
        vdriver_error,
        vdisplay_error: window::vdisplay_error(),
        no_display: window::no_display(),
        audio_enabled: audio::config::viewer_enabled(),
        audio_mute_host: audio::config::host_muted(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SliderId {
    Viewer,
    Host,
}

#[derive(Clone, Copy)]
struct SliderRects {
    hit: RECT,
    track: RECT,
}

struct State {
    /// The session window.
    owner: HWND,
    /// Laid out for full screen (the bar) rather than the title bar.
    full: bool,
    /// When full screen started.
    started: Instant,
    /// The full-screen bar: 0 up, 1 down.
    t: f32,
    open: bool,
    last_frame: Instant,
    last_near: Instant,
    stats: bool,
    /// The 画面 menu is open; its chips in this window's pixels.
    menu: bool,
    /// The 声音 menu is open.
    audio_menu: bool,
    /// The 屏幕 / 虚拟屏 dropdown menu is open.
    monitor_menu: bool,
    mon_view: MonView,
    no_disp_create_open: bool,
    mon_preset: MonPreset,
    mon_w_buf: String,
    mon_h_buf: String,
    mon_hz_buf: String,
    mon_field: Option<CreateField>,
    mon_synced_dev: String,
    mon_hits: Vec<(MonAction, RECT)>,
    mon_hover: Option<usize>,
    mon_pressed: Option<usize>,
    chips: Vec<(Chip, RECT)>,
    chip_hover: Option<Chip>,
    chip_pressed: Option<Chip>,
    /// The 声音 menu's volume sliders in this window's pixels.
    sliders: Vec<(SliderId, SliderRects)>,
    slider_hover: Option<SliderId>,
    slider_drag: Option<SliderId>,
    hover: Option<(Hot, Instant)>,
    pressed: Option<Hot>,
    r_pressed: Option<Hot>,
    tip_shown: bool,
    /// The title bar's controls, in the session window's client pixels.
    caption: Vec<(Hot, RECT)>,
    /// What the last drawing of this window put where, in its pixels, and
    /// where it is on the screen.
    parts: Vec<(Part, RECT)>,
    bar: RECT,
    panel: Option<RECT>,
    origin: POINT,
    /// Whether the collapsed 4 px fullscreen handle has already been painted
    /// for `collapsed_geom` `(origin.x, origin.y, client_w, dpi)`.
    collapsed_drawn: bool,
    collapsed_geom: (i32, i32, i32, i32),
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The latest numbers (any thread).
pub fn update(tone: Tone, badge: String, rows: Vec<(String, String)>, hold: bool) {
    *INFO.lock().unwrap() = Info { tone, badge, rows, hold };
    post(WM_APP_UPDATE);
}

/// The session ended: `why` in red, until the window closes (any thread).
pub fn closed(why: &str) {
    {
        let mut i = INFO.lock().unwrap();
        i.tone = Tone::Bad;
        i.badge = why.to_string();
        i.hold = true;
    }
    post(WM_APP_UPDATE);
}

/// Draw again: capture, displays, title or full screen changed (any thread).
pub fn refresh() {
    post(WM_APP_UPDATE);
}

/// The session window moved or changed size.
pub fn follow() {
    post(WM_APP_FOLLOW);
}

/// The picture was clicked: the numbers and the menu close (session window's thread).
pub fn dismiss() {
    if with(|s| {
        let closed = std::mem::take(&mut s.stats)
            | std::mem::take(&mut s.menu)
            | std::mem::take(&mut s.audio_menu)
            | std::mem::take(&mut s.monitor_menu);
        if closed {
            s.sliders.clear();
            s.slider_hover = None;
            s.slider_drag = None;
            s.mon_view = MonView::List;
            s.mon_field = None;
            s.mon_hover = None;
            s.mon_pressed = None;
        }
        closed
    })
    .unwrap_or(false)
    {
        changed();
    }
}

pub fn on_no_display_changed(on: bool) {
    if !on {
        with(|s| {
            s.no_disp_create_open = false;
            s.mon_field = None;
        });
    }
    post(WM_APP_UPDATE);
}

pub fn wants_keyboard() -> bool {
    with(|s| {
        ((s.monitor_menu && s.mon_view == MonView::Create)
            || (window::no_display() && s.no_disp_create_open))
            && s.mon_preset == MonPreset::Custom
            && s.mon_field.is_some()
    })
    .unwrap_or(false)
}

pub fn has_modal_popup() -> bool {
    window::no_display()
}

pub fn on_char(ch: char) {
    if !ch.is_ascii_digit() {
        return;
    }
    let updated = with(|s| {
        let Some(field) = s.mon_field else { return false };
        let (buf, max_len) = match field {
            CreateField::Width => (&mut s.mon_w_buf, 4),
            CreateField::Height => (&mut s.mon_h_buf, 4),
            CreateField::Hz => (&mut s.mon_hz_buf, 3),
        };
        if buf.len() < max_len {
            buf.push(ch);
            true
        } else {
            false
        }
    })
    .unwrap_or(false);
    if updated {
        changed();
    }
}

pub fn on_key(vk: u32) {
    let handled = with(|s| {
        let Some(field) = s.mon_field else { return false };
        match vk {
            0x08 => {
                // VK_BACK
                let buf = match field {
                    CreateField::Width => &mut s.mon_w_buf,
                    CreateField::Height => &mut s.mon_h_buf,
                    CreateField::Hz => &mut s.mon_hz_buf,
                };
                buf.pop();
                true
            }
            0x09 => {
                // VK_TAB
                s.mon_field = Some(match field {
                    CreateField::Width => CreateField::Height,
                    CreateField::Height => CreateField::Hz,
                    CreateField::Hz => CreateField::Width,
                });
                true
            }
            0x0D => {
                // VK_RETURN
                if validate_mon_draft(s).is_none() {
                    submit_mon_create(s);
                }
                true
            }
            0x1B => {
                // VK_ESCAPE
                s.mon_field = None;
                true
            }
            _ => false,
        }
    })
    .unwrap_or(false);
    if handled {
        changed();
    }
}

fn post(msg: u32) {
    let h = toolbar();
    if !h.is_invalid() {
        unsafe {
            let _ = PostMessageW(Some(h), msg, WPARAM(0), LPARAM(0));
        }
    }
}

fn toolbar() -> HWND {
    HWND(TOOLBAR.load(Ordering::Relaxed) as *mut _)
}

/// Opens the layered window over `owner`, on its thread.
pub fn create(owner: HWND) {
    if let Err(e) = open(owner) {
        log!("toolbar could not open: {e}");
    }
}

fn open(owner: HWND) -> windows::core::Result<()> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let class = w!("remote-control-toolbar");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd =
            CreateWindowExW(ex, class, &HSTRING::from("remote control toolbar"), WS_POPUP, 0, 0, 10, 10, Some(owner), None, Some(inst.into()), None)?;
        let now = Instant::now();
        STATE.set(Some(State {
            owner,
            full: false,
            started: now,
            t: 0.0,
            open: false,
            last_frame: now,
            last_near: now,
            stats: false,
            menu: false,
            audio_menu: false,
            monitor_menu: false,
            mon_view: MonView::List,
            no_disp_create_open: false,
            mon_preset: MonPreset::Follow,
            mon_w_buf: DEFAULT_WIDTH.to_string(),
            mon_h_buf: DEFAULT_HEIGHT.to_string(),
            mon_hz_buf: DEFAULT_HZ.to_string(),
            mon_field: None,
            mon_synced_dev: String::new(),
            mon_hits: Vec::new(),
            mon_hover: None,
            mon_pressed: None,
            chips: Vec::new(),
            chip_hover: None,
            chip_pressed: None,
            sliders: Vec::new(),
            slider_hover: None,
            slider_drag: None,
            hover: None,
            pressed: None,
            r_pressed: None,
            tip_shown: false,
            caption: Vec::new(),
            parts: Vec::new(),
            bar: RECT::default(),
            panel: None,
            origin: POINT::default(),
            collapsed_drawn: false,
            collapsed_geom: (0, 0, 0, 0),
        }));
        TOOLBAR.store(hwnd.0 as isize, Ordering::Relaxed);
        SetTimer(Some(hwnd), TIMER_WATCH, 50, None);
        if window::no_display() {
            post(WM_APP_UPDATE);
        }
        Ok(())
    }
}

fn eased(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

fn redraw(hwnd: HWND) {
    with(|s| draw(hwnd, s));
}

/// Something shown changed: draw this window and, in windowed mode, the title bar again.
fn changed() {
    let hwnd = toolbar();
    if let Some((owner, full)) = with(|s| {
        draw(hwnd, s);
        (s.owner, s.full)
    }) && !full
    {
        invalidate_caption(owner);
    }
}

fn invalidate_caption(owner: HWND) {
    let px = gdi::scale(owner);
    let mut c = RECT::default();
    unsafe {
        let _ = GetClientRect(owner, &mut c);
        c.bottom = c.bottom.min(px(CAPTION));
        let _ = InvalidateRect(Some(owner), Some(&c), false);
    }
}

fn tip(part: Part, look: &Look) -> Option<String> {
    Some(match part {
        Part::Badge | Part::Disconnect => return None,
        Part::Monitor => {
            let (current, count) = window::monitors();
            if count == 0 {
                tr("屏幕：无可用屏幕", "Displays: none available").into()
            } else if is_en() {
                format!("Display {}/{count} (click to switch or add virtual)", current + 1)
            } else {
                format!("屏幕 {}/{count}（点开切换或新建虚拟屏）", current + 1)
            }
        }
        Part::Cad => tr("发送 Ctrl+Alt+Del（Ctrl+Alt+End）", "Send Ctrl+Alt+Del (Ctrl+Alt+End)").into(),
        Part::Quality => tr("画面：分辨率、帧率、码率", "Display: resolution, frame rate, bitrate").into(),
        Part::Audio => {
            let main = if look.audio_enabled {
                tr("传回本机：已开启", "Remote audio: on")
            } else {
                tr("传回本机：已关闭", "Remote audio: off")
            };
            if look.audio_mute_host {
                if is_en() {
                    format!("{main} · Host speakers muted")
                } else {
                    format!("{main} · 对方扬声器已静音")
                }
            } else {
                main.into()
            }
        }
        Part::AudioMenu => tr(
            "声音设置：传回音量、对方扬声器、音质、声道",
            "Audio settings: volume, host speakers, quality, channels",
        )
        .into(),
        Part::Terminal => tr("终端：在对方电脑上开 PowerShell", "Terminal: open PowerShell on remote PC").into(),
        Part::Full if look.full => tr("退出全屏", "Exit full screen").into(),
        Part::Full => tr("全屏", "Full screen").into(),
    })
}

fn has_tip(part: Part) -> bool {
    !matches!(part, Part::Badge | Part::Disconnect)
}

fn tone_color(t: Tone) -> u32 {
    match t {
        Tone::Good => GREEN,
        Tone::Fair => AMBER,
        Tone::Bad => RED,
    }
}

/// The controls left to right from `x0`, centred in a strip `h` pixels high.
struct Layout {
    parts: Vec<(Part, RECT)>,
    seps: Vec<i32>,
    note: Option<RECT>,
    right: i32,
}

#[allow(clippy::too_many_arguments)]
fn layout(px: &dyn Fn(i32) -> i32, m: &Metrics, h: i32, x0: i32, badge_w: i32, end_w: i32, note_w: i32, look: &Look) -> Layout {
    let span = |size: i32| ((h - px(size)) / 2, (h + px(size)) / 2);
    let (mut parts, mut seps) = (Vec::new(), Vec::new());
    let mut x = x0;
    let (t, b) = span(m.badge_h);
    let bw = px(22) + badge_w + px(8);
    parts.push((Part::Badge, rect(x, t, x + bw, b)));
    x += bw + px(5);
    seps.push(x);
    x += px(6);
    let mut icons = Vec::new();
    icons.push(Part::Monitor);
    if look.input {
        icons.push(Part::Cad);
    }
    icons.extend([Part::Quality, Part::Audio, Part::AudioMenu, Part::Terminal, Part::Full]);
    let (t, b) = span(m.icon_h);
    for p in icons {
        let w = if p == Part::AudioMenu { px(16) } else { px(m.icon_w) };
        let gap = if p == Part::Audio { 0 } else { px(2) };
        parts.push((p, rect(x, t, x + w, b)));
        x += w + gap;
    }
    x += px(3);
    seps.push(x);
    x += px(6);
    let (t, b) = span(m.end_h);
    parts.push((Part::Disconnect, rect(x, t, x + end_w, b)));
    x += end_w;
    let note = look.released.then(|| {
        let r = rect(x + px(10), 0, x + px(10) + note_w + 2, h);
        x = r.right;
        r
    });
    Layout { parts, seps, note, right: x }
}

impl Layout {
    fn shift(&mut self, dx: i32) {
        for (_, r) in self.parts.iter_mut() {
            r.left += dx;
            r.right += dx;
        }
        for s in self.seps.iter_mut() {
            *s += dx;
        }
        if let Some(r) = self.note.as_mut() {
            r.left += dx;
            r.right += dx;
        }
        self.right += dx;
    }
}

fn moved(r: &RECT, dx: i32, dy: i32) -> RECT {
    rect(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy)
}

struct Paint<'a> {
    px: &'a dyn Fn(i32) -> i32,
    pf: &'a dyn Fn(f32) -> f32,
    font: HFONT,
    hover: Option<Hot>,
    pressed: Option<Hot>,
    stats: bool,
    menu: bool,
    audio_menu: bool,
    monitor_menu: bool,
    /// The controls react (the bar is down).
    live: bool,
}

/// The controls, `dy` pixels down from where `lay` has them.
fn paint_parts(c: &Canvas, lay: &Layout, dy: i32, h: i32, m: &Metrics, look: &Look, p: &Paint) {
    let px = p.px;
    for (part, r) in &lay.parts {
        let r = moved(r, 0, dy);
        let hot = p.live && p.hover == Some(Hot::Part(*part));
        let down = hot && p.pressed == Some(Hot::Part(*part));
        match part {
            Part::Badge => {
                if hot || p.stats {
                    c.round(&r, px(6), Some(rgb(theme::BUTTON_HOVER)), None);
                }
                let cy = (r.top + r.bottom) / 2;
                c.circle(r.left + px(12), cy, px(4), Some(rgb(tone_color(look.tone))), None);
                c.text(&rect(r.left + px(22), r.top, r.right, r.bottom), &look.badge, p.font, gdi::TEXT, false);
            }
            Part::Disconnect => {
                let fill = match (hot, down) {
                    (true, true) => 0x4a2b2c,
                    (true, false) => 0x5a2f30,
                    _ => theme::BUTTON_HOVER,
                };
                c.round(&r, px(6), Some(rgb(fill)), None);
                c.text(&r, disconnect_label(), p.font, rgb(DANGER), true);
            }
            _ => {
                let open = (*part == Part::Quality && p.menu)
                    || (*part == Part::AudioMenu && p.audio_menu)
                    || (*part == Part::Monitor && p.monitor_menu);
                if open && !hot {
                    c.round(&r, px(6), Some(rgb(theme::BUTTON_HOVER)), None);
                }
                if hot {
                    c.round(&r, px(6), Some(rgb(if down { theme::BUTTON } else { theme::BUTTON_HOVER })), None);
                }
                let color = if hot || open { theme::TEXT } else { theme::DIM };
                icon(c, *part, &r, p.pf, rgb(color), look);
            }
        }
    }
    let cy = h / 2 + dy;
    for s in &lay.seps {
        c.fill(&rect(*s, cy - px(m.sep_h) / 2, *s + 1, cy + px(m.sep_h) / 2), rgb(EDGE));
    }
    if let Some(n) = lay.note {
        c.text(&moved(&n, 0, dy), released_note(), p.font, rgb(AMBER), false);
    }
}

/// The title bar of the session window `hwnd` (its WM_PAINT).
pub fn paint_caption(hwnd: HWND) {
    let px = gdi::scale(hwnd);
    let pf = |v: f32| v * px(96) as f32 / 96.0;
    let h = px(CAPTION);
    let mut c = Canvas::begin_top(hwnd, rgb(FILL), h);
    let look = look();
    if look.full {
        return;
    }
    let bold = c.font(px(IN_CAPTION.font), true);
    let f = c.font(px(IN_CAPTION.font), false);
    let name = window::name();
    let name_w = c.text_width(&name, bold);
    let badge_w = c.text_width(&look.badge, f);
    let end_w = px(IN_CAPTION.min_end_w).max(c.text_width(disconnect_label(), f) + px(18));
    let note_w = c.text_width(released_note(), f);
    let active = unsafe { GetForegroundWindow() } == hwnd;
    let left = px(12);
    let w = c.size.right;
    let cw = px(CAP_W);
    let mut lay = layout(&px, &IN_CAPTION, h, 0, badge_w, end_w, note_w, &look);
    // Centred like the full-screen bar, the released note hanging off the
    // right; a narrow window moves them left of the caption buttons, never
    // overlapping the caption buttons (name truncates with ellipsis).
    let controls_w = lay.parts.last().map_or(0, |(_, r)| r.right);
    let dx = ((w - controls_w) / 2).max(left + name_w + px(14)).min(w - cw * 3 - px(8) - lay.right);
    lay.shift(dx);
    let controls_left = lay.parts.first().map_or(w - cw * 3 - px(8), |(_, r)| r.left);
    let name_max_w = (controls_left - left - px(12)).max(px(32));
    c.text(&rect(left, 0, left + (name_w + 2).min(name_max_w), h), &name, bold, if active { gdi::TEXT } else { gdi::DIM }, false);
    let (hover, pressed, stats, menu, audio_menu, monitor_menu) = with(|s| {
        (s.hover.map(|h| h.0), s.pressed, s.stats, s.menu, s.audio_menu, s.monitor_menu)
    })
    .unwrap_or((None, None, false, false, false, false));
    let paint = Paint { px: &px, pf: &pf, font: f, hover, pressed, stats, menu, audio_menu, monitor_menu, live: true };
    paint_parts(&c, &lay, 0, h, &IN_CAPTION, &look, &paint);

    let caps = [(Hot::Min, rect(w - cw * 3, 0, w - cw * 2, h)), (Hot::Max, rect(w - cw * 2, 0, w - cw, h)), (Hot::Close, rect(w - cw, 0, w, h))];
    let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
    for (k, r) in &caps {
        // The caption buttons win over controls a narrow window pushes under them.
        c.fill(r, rgb(FILL));
        let hot = hover == Some(*k);
        paint_cap(&c, *k, r, hot, hot && pressed == Some(*k), zoomed, active, &pf);
    }
    let mut hits: Vec<(Hot, RECT)> = caps.to_vec();
    hits.extend(lay.parts.iter().filter(|(_, r)| r.right <= w - cw * 3).map(|(p, r)| (Hot::Part(*p), *r)));
    let need_follow = with(|s| {
        let changed = s.caption != hits;
        s.caption = hits;
        changed && (s.stats || s.menu || s.audio_menu || s.monitor_menu || s.tip_shown || window::no_display())
    })
    .unwrap_or(false);
    if need_follow {
        post(WM_APP_FOLLOW);
    }
}

/// A caption button with its glyph, drawn like Windows 11's.
#[allow(clippy::too_many_arguments)]
fn paint_cap(c: &Canvas, k: Hot, r: &RECT, hot: bool, down: bool, zoomed: bool, active: bool, pf: &dyn Fn(f32) -> f32) {
    let close = k == Hot::Close;
    if hot {
        let bg = match (close, down) {
            (true, false) => CLOSE_HOT,
            (true, true) => CLOSE_DOWN,
            (false, false) => theme::BUTTON_HOVER,
            (false, true) => theme::BUTTON,
        };
        c.fill(r, rgb(bg));
    }
    let color = rgb(if hot && close {
        0xffffff
    } else if active || hot {
        theme::TEXT
    } else {
        theme::DIM
    });
    let (cx, cy) = (((r.left + r.right) / 2) as f32 + 0.5, ((r.top + r.bottom) / 2) as f32 + 0.5);
    let s = pf(5.0).round();
    let w = pf(1.0);
    match k {
        Hot::Min => c.lines(&[(cx - s, cy), (cx + s, cy)], w, color),
        Hot::Max if zoomed => {
            let o = pf(2.0).round();
            c.lines(&[(cx - s, cy - s + o), (cx + s - o, cy - s + o), (cx + s - o, cy + s), (cx - s, cy + s), (cx - s, cy - s + o)], w, color);
            c.lines(&[(cx - s + o, cy - s + o), (cx - s + o, cy - s), (cx + s, cy - s), (cx + s, cy + s - o), (cx + s - o, cy + s - o)], w, color);
        }
        Hot::Max => c.lines(&[(cx - s, cy - s), (cx + s, cy - s), (cx + s, cy + s), (cx - s, cy + s), (cx - s, cy - s)], w, color),
        Hot::Close => {
            c.lines(&[(cx - s, cy - s), (cx + s, cy + s)], w, color);
            c.lines(&[(cx + s, cy - s), (cx - s, cy + s)], w, color);
        }
        Hot::Part(_) => {}
    }
}

fn caption_at(x: i32, y: i32) -> Option<Hot> {
    with(|s| s.caption.iter().find(|(_, r)| gdi::inside(r, x, y)).map(|(k, _)| *k)).flatten()
}

/// What the title bar has at (`x`, `y`) in client pixels, for WM_NCHITTEST:
/// the controls are client area, the rest drags the window.
pub fn caption_hit(x: i32, y: i32) -> u32 {
    match caption_at(x, y) {
        Some(Hot::Part(_)) => HTCLIENT,
        Some(Hot::Min) => HTMINBUTTON,
        Some(Hot::Max) => HTMAXBUTTON,
        Some(Hot::Close) => HTCLOSE,
        None => HTCAPTION,
    }
}

fn cap_of(ht: usize) -> Option<Hot> {
    match ht as u32 {
        HTMINBUTTON => Some(Hot::Min),
        HTMAXBUTTON => Some(Hot::Max),
        HTCLOSE => Some(Hot::Close),
        _ => None,
    }
}

fn set_hover(owner: HWND, k: Option<Hot>) {
    let changed = with(|s| {
        if s.hover.map(|h| h.0) == k {
            return false;
        }
        s.hover = k.map(|k| (k, Instant::now()));
        s.pressed = s.pressed.filter(|p| Some(*p) == k);
        s.r_pressed = s.r_pressed.filter(|p| Some(*p) == k);
        true
    })
    .unwrap_or(false);
    if changed {
        invalidate_caption(owner);
        redraw(toolbar());
    }
}

fn track(hwnd: HWND, nonclient: bool) {
    let flags = if nonclient { TME_LEAVE | TME_NONCLIENT } else { TME_LEAVE };
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: flags, hwndTrack: hwnd, dwHoverTime: 0 };
    unsafe {
        let _ = TrackMouseEvent(&mut t);
    }
}

/// The title bar's mouse messages; None to leave the message to Windows
/// (dragging, the window menu).
pub fn caption_mouse(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let point = || POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
    let client_at = || {
        let p = point();
        caption_at(p.x, p.y)
    };
    match msg {
        WM_MOUSEMOVE => {
            set_hover(hwnd, client_at().filter(|k| matches!(k, Hot::Part(_))));
            track(hwnd, false);
            Some(LRESULT(0))
        }
        WM_NCMOUSEMOVE => {
            set_hover(hwnd, cap_of(wp.0));
            track(hwnd, true);
            // Windows would draw its old buttons over the caption buttons.
            cap_of(wp.0).map(|_| LRESULT(0))
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            // Leaving the client area for the caption buttons (or back) sends
            // a leave too: what is under the pointer now decides.
            let mut p = POINT::default();
            let mut k = None;
            unsafe {
                if GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == hwnd {
                    let _ = ScreenToClient(hwnd, &mut p);
                    k = caption_at(p.x, p.y);
                }
            }
            set_hover(hwnd, k);
            if let Some(k) = k {
                track(hwnd, !matches!(k, Hot::Part(_)));
            }
            Some(LRESULT(0))
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let k = client_at();
            with(|s| s.pressed = k);
            invalidate_caption(hwnd);
            Some(LRESULT(0))
        }
        WM_LBUTTONUP => {
            let k = client_at();
            let was = with(|s| s.pressed.take()).flatten();
            invalidate_caption(hwnd);
            if let (Some(Hot::Part(p)), true) = (was, was == k) {
                act(p);
            }
            Some(LRESULT(0))
        }
        WM_RBUTTONDOWN => {
            let k = client_at();
            if k == Some(Hot::Part(Part::Audio)) {
                with(|s| s.r_pressed = k);
                return Some(LRESULT(0));
            }
            None
        }
        WM_RBUTTONUP => {
            let k = client_at();
            let was = with(|s| s.r_pressed.take()).flatten();
            if was == Some(Hot::Part(Part::Audio)) && k == was {
                toggle_audio_menu();
                return Some(LRESULT(0));
            }
            None
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            let k = cap_of(wp.0)?;
            with(|s| s.pressed = Some(k));
            invalidate_caption(hwnd);
            Some(LRESULT(0))
        }
        WM_NCLBUTTONUP => {
            let k = cap_of(wp.0)?;
            let was = with(|s| s.pressed.take()).flatten();
            invalidate_caption(hwnd);
            if was == Some(k) {
                let cmd = match k {
                    Hot::Min => SC_MINIMIZE,
                    Hot::Max if unsafe { IsZoomed(hwnd) }.as_bool() => SC_RESTORE,
                    Hot::Max => SC_MAXIMIZE,
                    _ => SC_CLOSE,
                };
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
                }
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}

struct Measured {
    badge_w: i32,
    end_w: i32,
    note_w: i32,
    tip_w: i32,
    key_w: i32,
    value_w: i32,
}

/// Measures with the controls' font: the badge, the disconnect button, the
/// released note, the tip (if one is due) and the numbers' widest key and value.
fn measure(px: &dyn Fn(i32) -> i32, m: &Metrics, look: &Look, tip_text: Option<&str>) -> Measured {
    let mut c = Canvas::offscreen(1, 1, rgb(FILL));
    let f = c.font(px(m.font), false);
    let tf = c.font(px(13), false);
    let key_w = look.rows.iter().map(|r| c.text_width(&r.0, tf)).max().unwrap_or(0);
    let value_w = look.rows.iter().map(|r| c.text_width(&r.1, tf)).max().unwrap_or(0);
    Measured {
        badge_w: c.text_width(&look.badge, f),
        end_w: px(m.min_end_w).max(c.text_width(disconnect_label(), f) + px(18)),
        note_w: c.text_width(released_note(), f),
        tip_w: tip_text.map_or(0, |t| c.text_width(t, tf)),
        key_w,
        value_w,
    }
}

fn due_tip(st: &State, look: &Look) -> Option<(Part, String)> {
    match st.hover {
        Some((Hot::Part(p), since))
            if since.elapsed() >= TIP_DELAY && !st.stats && !st.menu && !st.audio_menu && !st.monitor_menu =>
        {
            tip(p, look).map(|t| (p, t))
        }
        _ => None,
    }
}

fn panel_size(px: &dyn Fn(i32) -> i32, look: &Look, key_w: i32, value_w: i32) -> (i32, i32) {
    (px(STATS_W).max(key_w + value_w + px(28 + 24)), px(12) * 2 + px(ROW_H) * look.rows.len() as i32)
}

fn paint_panel(c: &Canvas, r: &RECT, px: &dyn Fn(i32) -> i32, f: HFONT, look: &Look, value_w: i32) {
    c.round(r, px(10), Some(rgb(FILL)), Some((rgb(EDGE), 1)));
    for (i, (k, v)) in look.rows.iter().enumerate() {
        let y = r.top + px(12) + px(ROW_H) * i as i32;
        let row = rect(r.left + px(14), y, r.right - px(14), y + px(ROW_H));
        c.text(&row, k, f, gdi::DIM, false);
        c.text(&rect(row.right - value_w - 2, y, row.right, y + px(ROW_H)), v, f, gdi::TEXT, false);
    }
}

struct Slider {
    id: SliderId,
    hit: RECT,
    track: RECT,
    value: RECT,
}

/// The 画面 or 声音 menu, laid out from (0, 0).
struct Menu {
    size: (i32, i32),
    labels: Vec<(&'static str, RECT)>,
    sliders: Vec<Slider>,
    chips: Vec<(Chip, String, RECT)>,
    line: i32,
    footer: (String, RECT),
}

fn mbps_text(kbps: u32) -> String {
    let m = kbps as f64 / 1000.0;
    if m < 10.0 { format!("{m:.1}") } else { format!("{m:.0}") }
}

/// The menu's last line: what the host streams now.
fn menu_footer() -> String {
    match quality::streaming() {
        None => tr("等对方发来画面…", "Waiting for remote display…").into(),
        Some(((w, h), s)) => {
            if is_en() {
                format!(
                    "Now {w}×{h} · {} fps · max {} Mbps{}",
                    s.fps,
                    mbps_text(s.max_kbps),
                    if s.yuv444 { " · Sharp text" } else { "" }
                )
            } else {
                format!(
                    "现在 {w}×{h} · {} 帧/秒 · 最高 {} Mbps{}",
                    s.fps,
                    mbps_text(s.max_kbps),
                    if s.yuv444 { " · 文字清晰" } else { "" }
                )
            }
        }
    }
}

fn menu_layout(px: &dyn Fn(i32) -> i32) -> Menu {
    let auto = tr("自动", "Auto");
    let mut rows: Vec<(&'static str, Vec<(Chip, String)>)> = vec![
        (
            tr("分辨率", "Resolution"),
            quality::RESOLUTIONS.iter().map(|&r| (Chip::Res(r), r.label().to_string())).collect(),
        ),
        (
            tr("帧率", "Frame rate"),
            quality::FRAME_RATES
                .iter()
                .map(|&v| (Chip::Fps(v), if v == 0 { auto.into() } else { v.to_string() }))
                .collect(),
        ),
        (
            tr("码率", "Bitrate"),
            quality::BITRATES
                .iter()
                .map(|&v| (Chip::Mbps(v), if v == 0 { auto.into() } else { format!("{v}M") }))
                .collect(),
        ),
    ];
    // Only when both computers can (YUV 4:4:4: HEVC on the graphics cards of both).
    if matches!(quality::streaming(), Some((_, s)) if s.can444) {
        rows.push((
            tr("文字", "Text"),
            vec![
                (Chip::Sharp(false), tr("标准", "Standard").into()),
                (Chip::Sharp(true), tr("清晰", "Sharp").into()),
            ],
        ));
    }
    // Only with a self-hosted relay to go through.
    if quality::line_offered() {
        rows.push((
            tr("线路", "Route"),
            vec![(Chip::RelayOnly(false), auto.into()), (Chip::RelayOnly(true), tr("只走中转", "Relay only").into())],
        ));
    }
    build_menu(px, Vec::new(), rows, menu_footer())
}

fn audio_menu_footer() -> String {
    let c = audio::config::choice();
    let host_muted = audio::config::host_muted();
    if !c.enabled {
        return if host_muted {
            tr("未传回本机 · 对方已静音", "Remote audio off · Host muted").into()
        } else {
            tr("未传回本机", "Remote audio off").into()
        };
    }
    let ch = if c.channels == 1 { tr("单声道", "Mono") } else { tr("立体声", "Stereo") };
    let rate_hz = audio::config::active_rate_hz();
    let rate_str = if rate_hz.is_multiple_of(1000) {
        format!("{} kHz", rate_hz / 1000)
    } else {
        format!("{:.1} kHz", rate_hz as f32 / 1000.0)
    };
    let q = if c.lossless { tr("无损 PCM", "Lossless PCM") } else { "Opus" };
    let mute = if host_muted { tr(" · 对方已静音", " · Host muted") } else { "" };
    format!("{q} · {ch} · {rate_str}{mute}")
}

fn audio_menu_layout(px: &dyn Fn(i32) -> i32) -> Menu {
    let sliders = vec![
        (SliderId::Viewer, tr("传回音量", "Volume")),
        (SliderId::Host, tr("对方扬声器", "Host speakers")),
    ];
    let rows = vec![
        (
            tr("音质", "Quality"),
            vec![
                (Chip::AudioLossless(false), tr("标准", "Standard").into()),
                (Chip::AudioLossless(true), tr("无损", "Lossless").into()),
            ],
        ),
        (
            tr("声道", "Channels"),
            vec![
                (Chip::AudioCh(2), tr("立体声", "Stereo").into()),
                (Chip::AudioCh(1), tr("单声道", "Mono").into()),
            ],
        ),
    ];
    build_menu(px, sliders, rows, audio_menu_footer())
}

fn build_menu(
    px: &dyn Fn(i32) -> i32,
    slider_specs: Vec<(SliderId, &'static str)>,
    rows: Vec<(&'static str, Vec<(Chip, String)>)>,
    footer_text: String,
) -> Menu {
    let mut c = Canvas::offscreen(1, 1, rgb(FILL));
    let f = c.font(px(13), false);
    let pad = px(14);
    let max_label_w = rows
        .iter()
        .map(|(l, _)| *l)
        .chain(slider_specs.iter().map(|(_, l)| *l))
        .map(|l| c.text_width(l, f))
        .max()
        .unwrap_or(0);
    let label_w = px(MENU_LABEL_W).max(max_label_w + px(14));
    let x0 = pad + label_w;
    let (mut labels, mut chips) = (Vec::new(), Vec::new());
    let mut y = px(8);
    let mut right = 0;
    let mut slider_ys = Vec::with_capacity(slider_specs.len());
    for (id, label) in slider_specs {
        let sy = y;
        labels.push((label, rect(pad, sy, x0, sy + px(MENU_ROW))));
        slider_ys.push((id, sy));
        y += px(MENU_ROW);
    }
    for (label, row) in rows {
        labels.push((label, rect(pad, y, x0, y + px(MENU_ROW))));
        let mut x = x0;
        let top = y + (px(MENU_ROW) - px(CHIP_H)) / 2;
        for (chip, text) in row {
            let w = c.text_width(&text, f) + px(20);
            chips.push((chip, text, rect(x, top, x + w, top + px(CHIP_H))));
            x += w + px(6);
        }
        right = right.max(x - px(6));
        y += px(MENU_ROW);
    }
    y += px(6);
    let line = y;
    y += px(6);
    let fw = c.text_width(&footer_text, f);
    let footer = (footer_text, rect(pad, y, pad + fw + 2, y + px(ROW_H)));
    y += px(ROW_H) + px(8);
    let val_w = c.text_width("100%", f) + px(4);
    let min_slider_right = if !slider_ys.is_empty() { x0 + px(120) + px(10) + val_w } else { 0 };
    let content_right = right.max(pad + fw + 2).max(min_slider_right);
    let sliders = slider_ys
        .into_iter()
        .map(|(id, sy)| {
            let cy = sy + px(MENU_ROW) / 2;
            let track_l = x0 + px(6);
            let track_r = (content_right - val_w - px(10)).max(track_l + px(40));
            let half_h = px(2).max(1);
            Slider {
                id,
                hit: rect(track_l - px(6), sy + px(3), track_r + px(6), sy + px(MENU_ROW) - px(3)),
                track: rect(track_l, cy - half_h, track_r, cy + half_h),
                value: rect(content_right - val_w, sy, content_right + 2, sy + px(MENU_ROW)),
            }
        })
        .collect();
    let w = content_right + pad;
    Menu { size: (w, y), labels, sliders, chips, line, footer }
}

/// Paints the menu at `at` (its top left in `c`); returns its chips and sliders there.
fn paint_menu(
    c: &Canvas,
    m: &Menu,
    at: POINT,
    px: &dyn Fn(i32) -> i32,
    f: HFONT,
    st: &State,
) -> (Vec<(Chip, RECT)>, Vec<(SliderId, SliderRects)>) {
    let (dx, dy) = (at.x, at.y);
    let r = rect(dx, dy, dx + m.size.0, dy + m.size.1);
    c.round(&r, px(10), Some(rgb(FILL)), Some((rgb(EDGE), 1)));
    for (label, lr) in &m.labels {
        c.text(&moved(lr, dx, dy), label, f, gdi::DIM, false);
    }
    let mut slider_hits = Vec::with_capacity(m.sliders.len());
    for s in &m.sliders {
        let vol = match s.id {
            SliderId::Viewer => audio::config::display_volume(),
            SliderId::Host => audio::config::display_host_volume(),
        };
        let hit = moved(&s.hit, dx, dy);
        let tr = moved(&s.track, dx, dy);
        let vr = moved(&s.value, dx, dy);
        let cy = (tr.top + tr.bottom) / 2;
        let fill_x = tr.left + ((tr.right - tr.left) * vol as i32 + 50) / 100;
        c.round(&tr, px(2), Some(rgb(theme::BUTTON_EDGE)), None);
        if fill_x > tr.left {
            c.round(&rect(tr.left, tr.top, fill_x, tr.bottom), px(2), Some(rgb(theme::ACCENT)), None);
        }
        let dragging = st.slider_drag == Some(s.id);
        let hovering = st.slider_hover == Some(s.id);
        let active = dragging || hovering;
        let knob_r = if active { px(7) } else { px(6) };
        let host_muted = s.id == SliderId::Host && vol == 0;
        let knob_fill = if dragging {
            rgb(theme::ACCENT_HOVER)
        } else if host_muted {
            rgb(AMBER)
        } else if vol > 0 || active {
            rgb(0xffffff)
        } else {
            gdi::DIM
        };
        c.circle(fill_x, cy, knob_r, Some(knob_fill), Some((rgb(FILL), 1)));
        let val_col = if host_muted {
            rgb(AMBER)
        } else if vol > 0 {
            gdi::TEXT
        } else {
            gdi::DIM
        };
        c.text(&vr, &format!("{vol}%"), f, val_col, false);
        slider_hits.push((s.id, SliderRects { hit, track: tr }));
    }
    let q_choice = quality::choice();
    let a_choice = audio::config::choice();
    let mut hits = Vec::new();
    for (chip, text, cr) in &m.chips {
        let cr = moved(cr, dx, dy);
        let on = chip.on(&q_choice, &a_choice);
        let hot = st.chip_hover == Some(*chip);
        let down = hot && st.chip_pressed == Some(*chip);
        let fill = match (on, hot, down) {
            (true, _, true) => theme::ACCENT_PRESSED,
            (true, true, _) => theme::ACCENT_HOVER,
            (true, false, _) => theme::ACCENT,
            (false, true, false) => theme::BUTTON_HOVER,
            _ => theme::BUTTON,
        };
        c.round(&cr, px(6), Some(rgb(fill)), if on { None } else { Some((rgb(theme::BUTTON_EDGE), 1)) });
        c.text(&cr, text, f, if on { rgb(0xffffff) } else { gdi::TEXT }, true);
        hits.push((*chip, cr));
    }
    c.fill(&rect(dx + px(14), dy + m.line, dx + m.size.0 - px(14), dy + m.line + 1), rgb(EDGE));
    c.text(&moved(&m.footer.1, dx, dy), &m.footer.0, f, gdi::DIM, false);
    (hits, slider_hits)
}

const VD_BORDER: u32 = 0x404246; // rgba(255,255,255,.09) over RAISED (#2d2f34)
const VD_SEP: u32 = 0x3a3c40;    // rgba(255,255,255,.06) over RAISED
const VD_FAINT: u32 = 0x6b6f77;
const VD_LINK: u32 = 0x8db6f0;
const VD_RADIO_OFF: u32 = 0x6b6f78;
const VD_ROW_HOVER: u32 = 0x3d3e43; // rgba(255,255,255,.075) over RAISED
const VD_CHIP_BG: u32 = 0x3a3b40;   // rgba(255,255,255,.06) over RAISED
const VD_CHIP_HOVER: u32 = 0x424448; // rgba(255,255,255,.10) over RAISED
const VD_INPUT_BG: u32 = 0x35373c;   // rgba(255,255,255,.04) over RAISED
const VD_INPUT_FOCUS_BG: u32 = 0x383a3f; // rgba(255,255,255,.055) over RAISED
const VD_INPUT_EDGE: u32 = 0x3a3c41; // rgba(255,255,255,.063) over RAISED
const VD_GHOST_HOVER: u32 = 0x3b3d42; // rgba(255,255,255,.068) over RAISED
const VD_DANGER_BG: u32 = 0x4a3538;  // rgba(229,83,75,.16) over RAISED
const VD_DANGER_HOVER: u32 = 0x5d393a; // rgba(229,83,75,.26) over RAISED
const VD_DANGER_DOWN: u32 = 0x432f32;
const VD_TAG_HOST_BG: u32 = 0x303d53;
const VD_TAG_TEMP_BG: u32 = 0x3e3c57;
const VD_TAG_TEMP_FG: u32 = 0xc3b6ff;
const VD_TAG_AUTO_BG: u32 = 0x304438;
const VD_TAG_AUTO_FG: u32 = 0x8fe39c;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MonFont {
    Regular,
    Bold,
    Small,
    Tiny,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnStyle {
    Row,
    Chip,
    Ghost,
    Primary,
    Danger,
}

enum MonElem {
    Fill { r: RECT, radius: i32, fill: Option<u32>, outline: Option<(u32, i32)> },
    Radio { cx: i32, cy: i32, r: i32, active: bool },
    PlusIcon { cx: i32, cy: i32, half: i32, color: u32 },
    Line { l: i32, r: i32, y: i32 },
    Text { r: RECT, text: String, color: u32, center: bool, font: MonFont },
    Button {
        r: RECT,
        radius: i32,
        text: String,
        action: MonAction,
        style: BtnStyle,
        active: bool,
        disabled: bool,
        font: MonFont,
    },
    Input { r: RECT, text: String, field: CreateField },
}

struct MonLayout {
    size: (i32, i32),
    radius: i32,
    elems: Vec<MonElem>,
}

fn sync_mon_pref(st: &mut State) {
    let Some(dev) = quality::current_device_id() else { return };
    if st.mon_synced_dev == dev {
        return;
    }
    st.mon_synced_dev = dev.clone();
    let pref = quality::vdisp_pref(&dev);
    st.mon_preset = if pref.auto_mode { MonPreset::Follow } else { MonPreset::Custom };
    st.mon_w_buf = pref.custom_w.to_string();
    st.mon_h_buf = pref.custom_h.to_string();
    st.mon_hz_buf = pref.custom_hz.to_string();
}

fn validate_mon_draft(st: &State) -> Option<String> {
    if st.mon_preset == MonPreset::Follow {
        return None;
    }
    let w = st.mon_w_buf.trim().parse::<u16>().ok();
    let h = st.mon_h_buf.trim().parse::<u16>().ok();
    let hz = st.mon_hz_buf.trim().parse::<u16>().ok();
    let res_ok = matches!((w, h), (Some(w), Some(h)) if {
        let (long, short) = if w >= h { (w, h) } else { (h, w) };
        (MIN_LONG_SIDE..=MAX_LONG_SIDE).contains(&long) && (MIN_SHORT_SIDE..=MAX_SHORT_SIDE).contains(&short)
    });
    if !res_ok {
        return Some(
            tr(
                "分辨率范围：1280×720 到 3840×2160（横竖都可以）",
                "Resolution: 1280×720 to 3840×2160 (landscape or portrait)",
            )
            .into(),
        );
    }
    if !matches!(hz, Some(v) if (MIN_HZ..=MAX_HZ).contains(&v)) {
        return Some(tr("刷新率范围：60 到 240 Hz", "Refresh rate: 60 to 240 Hz").into());
    }
    None
}

fn append_vd_create_panel(
    c: &Canvas,
    f_sm: HFONT,
    f_xs: HFONT,
    px: &dyn Fn(i32) -> i32,
    st: &State,
    w: i32,
    pad_x: i32,
    y: &mut i32,
    cancel_action: MonAction,
    elems: &mut Vec<MonElem>,
) {
    let row_l = pad_x + px(6);
    let lb_w = px(50);
    let lb_r = row_l + lb_w;
    let val_l = lb_r + px(6);
    let val_r = w - pad_x - px(6);
    let ch = px(26);

    // Row 1: 规格 (自动 + 分辨率·刷新率 | 自定义)
    *y += px(4);
    elems.push(MonElem::Text {
        r: rect(row_l, *y, lb_r, *y + ch),
        text: tr("规格", "Spec").into(),
        color: theme::DIM,
        center: false,
        font: MonFont::Small,
    });
    let follow = quality::follow_vdisplay_spec();
    let auto_lbl = tr("自动", "Auto");
    let auto_spec = format!("{}×{} · {}Hz", follow.width, follow.height, follow.hz);
    let auto_lbl_w = c.text_width(auto_lbl, f_sm);
    let auto_spec_w = c.text_width(&auto_spec, f_xs);
    let auto_w = px(9) + auto_lbl_w + px(5) + auto_spec_w + px(9);
    let follow_on = st.mon_preset == MonPreset::Follow;
    elems.push(MonElem::Button {
        r: rect(val_l, *y, val_l + auto_w, *y + ch),
        radius: px(6),
        text: String::new(),
        action: MonAction::SetPreset(MonPreset::Follow),
        style: BtnStyle::Chip,
        active: follow_on,
        disabled: false,
        font: MonFont::Small,
    });
    elems.push(MonElem::Text {
        r: rect(val_l + px(9), *y, val_l + px(9) + auto_lbl_w + 2, *y + ch),
        text: auto_lbl.into(),
        color: if follow_on { 0xffffff } else { theme::TEXT },
        center: false,
        font: MonFont::Small,
    });
    elems.push(MonElem::Text {
        r: rect(val_l + px(9) + auto_lbl_w + px(5), *y, val_l + auto_w - px(6), *y + ch),
        text: auto_spec,
        color: if follow_on { 0xc8dcfa } else { 0xb3b5ba },
        center: false,
        font: MonFont::Tiny,
    });

    let cust_lbl = tr("自定义", "Custom");
    let cust_w = c.text_width(cust_lbl, f_sm) + px(18);
    let cx = val_l + auto_w + px(4);
    elems.push(MonElem::Button {
        r: rect(cx, *y, cx + cust_w, *y + ch),
        radius: px(6),
        text: cust_lbl.into(),
        action: MonAction::SetPreset(MonPreset::Custom),
        style: BtnStyle::Chip,
        active: !follow_on,
        disabled: false,
        font: MonFont::Small,
    });
    *y += ch + px(4);

    if !follow_on {
        let cur_w = st.mon_w_buf.trim().parse::<u16>().ok();
        let cur_h = st.mon_h_buf.trim().parse::<u16>().ok();
        let cur_hz = st.mon_hz_buf.trim().parse::<u16>().ok();

        // Row 2: 分辨率 presets
        *y += px(4);
        elems.push(MonElem::Text {
            r: rect(row_l, *y, lb_r, *y + ch),
            text: tr("分辨率", "Size").into(),
            color: theme::DIM,
            center: false,
            font: MonFont::Small,
        });
        let res_presets: [(u16, u16); 5] = [
            (1280, 720),
            (1920, 1080),
            (2560, 1440),
            (2560, 1600),
            (3840, 2160),
        ];
        let mut rx = val_l;
        for (pw, ph) in res_presets {
            let lbl = format!("{pw}×{ph}");
            let cw = c.text_width(&lbl, f_sm) + px(18);
            if rx > val_l && rx + cw > val_r {
                rx = val_l;
                *y += ch + px(4);
            }
            elems.push(MonElem::Button {
                r: rect(rx, *y, rx + cw, *y + ch),
                radius: px(6),
                text: lbl,
                action: MonAction::PickRes(pw, ph),
                style: BtnStyle::Chip,
                active: cur_w == Some(pw) && cur_h == Some(ph),
                disabled: false,
                font: MonFont::Small,
            });
            rx += cw + px(4);
        }
        *y += ch + px(4);

        // Row 3: [W] × [H]
        *y += px(4);
        let nw = px(62);
        let xw = px(18);
        elems.push(MonElem::Input {
            r: rect(val_l, *y, val_l + nw, *y + ch),
            text: st.mon_w_buf.clone(),
            field: CreateField::Width,
        });
        elems.push(MonElem::Text {
            r: rect(val_l + nw, *y, val_l + nw + xw, *y + ch),
            text: "×".into(),
            color: theme::DIM,
            center: true,
            font: MonFont::Small,
        });
        elems.push(MonElem::Input {
            r: rect(val_l + nw + xw, *y, val_l + nw * 2 + xw, *y + ch),
            text: st.mon_h_buf.clone(),
            field: CreateField::Height,
        });
        *y += ch + px(4);

        // Row 4: 刷新率 presets
        *y += px(4);
        elems.push(MonElem::Text {
            r: rect(row_l, *y, lb_r, *y + ch),
            text: tr("刷新率", "Refresh").into(),
            color: theme::DIM,
            center: false,
            font: MonFont::Small,
        });
        let hz_presets: [u16; 5] = [60, 120, 144, 165, 240];
        let mut hx = val_l;
        for hz in hz_presets {
            let lbl = hz.to_string();
            let cw = c.text_width(&lbl, f_sm) + px(18);
            if hx > val_l && hx + cw > val_r {
                hx = val_l;
                *y += ch + px(4);
            }
            elems.push(MonElem::Button {
                r: rect(hx, *y, hx + cw, *y + ch),
                radius: px(6),
                text: lbl,
                action: MonAction::PickHz(hz),
                style: BtnStyle::Chip,
                active: cur_hz == Some(hz),
                disabled: false,
                font: MonFont::Small,
            });
            hx += cw + px(4);
        }
        *y += ch + px(4);

        // Row 5: [Hz] Hz
        *y += px(4);
        elems.push(MonElem::Input {
            r: rect(val_l, *y, val_l + nw, *y + ch),
            text: st.mon_hz_buf.clone(),
            field: CreateField::Hz,
        });
        elems.push(MonElem::Text {
            r: rect(val_l + nw + px(6), *y, val_l + nw + px(28), *y + ch),
            text: "Hz".into(),
            color: theme::DIM,
            center: false,
            font: MonFont::Small,
        });
        *y += ch + px(4);

        // Row 6: live validation error
        if let Some(err) = validate_mon_draft(st) {
            elems.push(MonElem::Text {
                r: rect(val_l, *y, val_r, *y + px(16)),
                text: err,
                color: DANGER,
                center: false,
                font: MonFont::Tiny,
            });
        }
        *y += px(16);
    }

    // Bottom button row (.vd-btns)
    let form_err = validate_mon_draft(st);
    *y += px(8);
    let bh = px(28);
    let cancel_txt = tr("取消", "Cancel");
    let create_txt = tr("创建", "Create");
    let cancel_w = c.text_width(cancel_txt, f_sm) + px(22);
    let create_w = c.text_width(create_txt, f_sm) + px(24);
    let foot_r = val_r - cancel_w - px(8) - create_w - px(8);
    elems.push(MonElem::Text {
        r: rect(row_l, *y, foot_r, *y + bh),
        text: tr("断开 2 分钟后删除", "Removed 2 min after disconnect").into(),
        color: theme::DIM,
        center: false,
        font: MonFont::Tiny,
    });
    elems.push(MonElem::Button {
        r: rect(val_r - create_w - px(8) - cancel_w, *y, val_r - create_w - px(8), *y + bh),
        radius: px(6),
        text: cancel_txt.into(),
        action: cancel_action,
        style: BtnStyle::Ghost,
        active: false,
        disabled: false,
        font: MonFont::Small,
    });
    elems.push(MonElem::Button {
        r: rect(val_r - create_w, *y, val_r, *y + bh),
        radius: px(6),
        text: create_txt.into(),
        action: MonAction::CreateSubmit,
        style: BtnStyle::Primary,
        active: false,
        disabled: form_err.is_some(),
        font: MonFont::Small,
    });
    *y += bh + px(2);
}

fn monitor_menu_layout(px: &dyn Fn(i32) -> i32, st: &State, look: &Look) -> MonLayout {
    let mut c = Canvas::offscreen(1, 1, rgb(theme::RAISED));
    let f = c.font(px(13), false);
    let f_sm = c.font(px(12), false);
    let f_xs = c.font(px(11), false);
    let pad = px(6);
    let close_txt = tr("关闭", "Close");
    let close_w = c.text_width(close_txt, f_xs) + px(16);

    struct RowInfo {
        idx: usize,
        name: String,
        tag: Option<(&'static str, u32, u32)>,
        spec: String,
        is_virtual: bool,
    }

    let mut rows: Vec<RowInfo> = Vec::new();
    let mut phys_n = 0usize;
    let mut virt_n = 0usize;
    let mut need_w = px(370);
    for (idx, mon) in look.monitor_list.iter().enumerate() {
        let (name, tag) = if mon.is_virtual {
            virt_n += 1;
            let name = if is_en() {
                format!("Virtual {virt_n}")
            } else {
                format!("虚拟屏 {virt_n}")
            };
            let tag = match mon.kind {
                VDISP_KIND_AUTO => (tr("自动", "Auto"), VD_TAG_AUTO_BG, VD_TAG_AUTO_FG),
                VDISP_KIND_PERSISTENT => (tr("常驻", "Pinned"), VD_TAG_HOST_BG, VD_LINK),
                _ => (tr("临时", "Temp"), VD_TAG_TEMP_BG, VD_TAG_TEMP_FG),
            };
            (name, Some(tag))
        } else {
            phys_n += 1;
            let name = if phys_n == 1 {
                tr("主屏 1", "Primary 1").into()
            } else if is_en() {
                format!("Display {phys_n}")
            } else {
                format!("屏幕 {phys_n}")
            };
            (name, None)
        };
        let spec = format!("{}×{} · {}Hz", mon.width, mon.height, mon.hz);
        let tag_w = tag.map_or(0, |(t, _, _)| px(6) + c.text_width(t, f_xs) + px(12));
        let close_need = if mon.is_virtual && look.input { px(10) + close_w } else { 0 };
        let row_need = pad * 2
            + px(10)
            + px(13)
            + px(10)
            + c.text_width(&name, f)
            + tag_w
            + px(16)
            + c.text_width(&spec, f_sm)
            + close_need
            + px(8);
        need_w = need_w.max(row_need);
        rows.push(RowInfo { idx, name, tag, spec, is_virtual: mon.is_virtual });
    }
    let w = need_w.min(px(440));
    let mut elems = Vec::new();
    let mut y = pad;

    if let Some(err) = &look.vdisplay_error {
        let bh = px(26);
        let dismiss_w = px(22);
        elems.push(MonElem::Fill {
            r: rect(pad + px(4), y, w - pad - px(4), y + bh),
            radius: px(6),
            fill: Some(0x3a2022),
            outline: Some((RED, 1)),
        });
        elems.push(MonElem::Text {
            r: rect(pad + px(12), y, w - pad - dismiss_w - px(6), y + bh),
            text: err.clone(),
            color: DANGER,
            center: false,
            font: MonFont::Small,
        });
        elems.push(MonElem::Button {
            r: rect(w - pad - dismiss_w - px(4), y + px(2), w - pad - px(6), y + bh - px(2)),
            radius: px(4),
            text: "×".into(),
            action: MonAction::DismissErr,
            style: BtnStyle::Danger,
            active: false,
            disabled: false,
            font: MonFont::Small,
        });
        y += bh + px(6);
    }

    let virt_count = look.monitor_list.iter().filter(|m| m.is_virtual).count();

    if st.mon_view == MonView::Create {
        match look.vdriver_status {
            VDRIVER_INSTALLED if look.input => {
                // Header: ‹  新建虚拟屏
                let mh_h = px(26);
                let back_w = px(22);
                elems.push(MonElem::Button {
                    r: rect(pad + px(6), y + px(2), pad + px(6) + back_w, y + mh_h - px(2)),
                    radius: px(4),
                    text: String::new(),
                    action: MonAction::BackToList,
                    style: BtnStyle::Row,
                    active: false,
                    disabled: false,
                    font: MonFont::Bold,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(6), y + px(1), pad + px(6) + back_w, y + mh_h - px(3)),
                    text: "‹".into(),
                    color: theme::TEXT,
                    center: true,
                    font: MonFont::Bold,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(6) + back_w + px(4), y, w - pad - px(8), y + mh_h),
                    text: tr("新建虚拟屏", "New virtual display").into(),
                    color: VD_FAINT,
                    center: false,
                    font: MonFont::Small,
                });
                y += mh_h + px(2);
                append_vd_create_panel(&c, f_sm, f_xs, px, st, w, pad, &mut y, MonAction::BackToList, &mut elems);
            }
            VDRIVER_INSTALLING => {
                let mh_h = px(26);
                elems.push(MonElem::Text {
                    r: rect(pad + px(8), y, w - pad - px(8), y + mh_h),
                    text: tr("新建虚拟屏", "New virtual display").into(),
                    color: VD_FAINT,
                    center: false,
                    font: MonFont::Small,
                });
                y += mh_h + px(4);
                elems.push(MonElem::Text {
                    r: rect(pad + px(10), y, w - pad - px(10), y + px(22)),
                    text: tr("正在远程安装虚拟屏驱动…", "Installing virtual display driver…").into(),
                    color: theme::TEXT,
                    center: false,
                    font: MonFont::Regular,
                });
                y += px(24);
                elems.push(MonElem::Text {
                    r: rect(pad + px(10), y, w - pad - px(10), y + px(18)),
                    text: tr("对方电脑上不会弹窗", "No prompt on remote PC").into(),
                    color: VD_FAINT,
                    center: false,
                    font: MonFont::Tiny,
                });
                y += px(24);
            }
            _ => {
                // nodriver or failed
                let mh_h = px(26);
                let back_w = px(22);
                elems.push(MonElem::Button {
                    r: rect(pad + px(6), y + px(2), pad + px(6) + back_w, y + mh_h - px(2)),
                    radius: px(4),
                    text: String::new(),
                    action: MonAction::BackToList,
                    style: BtnStyle::Row,
                    active: false,
                    disabled: false,
                    font: MonFont::Bold,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(6), y + px(1), pad + px(6) + back_w, y + mh_h - px(3)),
                    text: "‹".into(),
                    color: theme::TEXT,
                    center: true,
                    font: MonFont::Bold,
                });
                elems.push(MonElem::Text {
                    r: rect(pad + px(6) + back_w + px(4), y, w - pad - px(8), y + mh_h),
                    text: tr("新建虚拟屏", "New virtual display").into(),
                    color: VD_FAINT,
                    center: false,
                    font: MonFont::Small,
                });
                y += mh_h + px(4);
                let hint = if look.vdriver_status == VDRIVER_FAILED && !look.vdriver_error.is_empty() {
                    look.vdriver_error.clone()
                } else if look.vdriver_status == VDRIVER_FAILED {
                    tr("虚拟屏驱动安装失败", "Virtual display driver install failed").into()
                } else {
                    tr("对方未安装虚拟屏驱动", "Virtual display driver not installed").into()
                };
                elems.push(MonElem::Text {
                    r: rect(pad + px(10), y, w - pad - px(10), y + px(22)),
                    text: hint,
                    color: if look.vdriver_status == VDRIVER_FAILED { DANGER } else { theme::TEXT },
                    center: false,
                    font: MonFont::Regular,
                });
                y += px(28);
                let btxt = if look.vdriver_status == VDRIVER_FAILED {
                    tr("重试安装", "Retry install")
                } else {
                    tr("远程安装", "Install driver")
                };
                let bw = c.text_width(btxt, f_sm) + px(24);
                let bh = px(28);
                elems.push(MonElem::Text {
                    r: rect(pad + px(10), y, w - pad - bw - px(16), y + bh),
                    text: tr("安装后即可新建虚拟屏", "Install to add virtual displays").into(),
                    color: theme::DIM,
                    center: false,
                    font: MonFont::Tiny,
                });
                if look.input {
                    elems.push(MonElem::Button {
                        r: rect(w - pad - px(6) - bw, y, w - pad - px(6), y + bh),
                        radius: px(6),
                        text: btxt.into(),
                        action: MonAction::InstallDriver,
                        style: BtnStyle::Primary,
                        active: false,
                        disabled: false,
                        font: MonFont::Small,
                    });
                }
                y += bh + px(4);
            }
        }
        return MonLayout { size: (w, y + pad), radius: px(8), elems };
    }

    // List view
    let mh_h = px(26);
    elems.push(MonElem::Text {
        r: rect(pad + px(8), y, w - pad - px(8), y + mh_h),
        text: tr("显示器", "Displays").into(),
        color: VD_FAINT,
        center: false,
        font: MonFont::Small,
    });
    y += mh_h;

    if rows.is_empty() {
        elems.push(MonElem::Text {
            r: rect(pad + px(10), y, w - pad - px(10), y + px(28)),
            text: tr("当前没有可用屏幕", "No displays available").into(),
            color: theme::DIM,
            center: false,
            font: MonFont::Regular,
        });
        y += px(30);
    } else {
        for row in rows {
            let rh = px(34);
            let active = row.idx == look.monitor_idx;
            elems.push(MonElem::Button {
                r: rect(pad, y, w - pad, y + rh),
                radius: px(5),
                text: String::new(),
                action: MonAction::SelectMonitor(row.idx),
                style: BtnStyle::Row,
                active: false,
                disabled: false,
                font: MonFont::Regular,
            });
            let radio_cx = pad + px(10) + px(6);
            let radio_cy = y + rh / 2;
            elems.push(MonElem::Radio { cx: radio_cx, cy: radio_cy, r: px(6), active });

            let name_l = pad + px(10) + px(13) + px(10);
            let name_w = c.text_width(&row.name, f);
            elems.push(MonElem::Text {
                r: rect(name_l, y, name_l + name_w + 2, y + rh),
                text: row.name,
                color: theme::TEXT,
                center: false,
                font: MonFont::Regular,
            });
            if let Some((tag_txt, tag_bg, tag_fg)) = row.tag {
                let tw = c.text_width(tag_txt, f_xs) + px(12);
                let th = px(18);
                let tl = name_l + name_w + px(6);
                let tt = y + (rh - th) / 2;
                elems.push(MonElem::Fill {
                    r: rect(tl, tt, tl + tw, tt + th),
                    radius: px(4),
                    fill: Some(tag_bg),
                    outline: None,
                });
                elems.push(MonElem::Text {
                    r: rect(tl, tt, tl + tw, tt + th),
                    text: tag_txt.into(),
                    color: tag_fg,
                    center: true,
                    font: MonFont::Tiny,
                });
            }

            let right_edge = if row.is_virtual && look.input {
                let ch = px(22);
                let cl = w - pad - px(8) - close_w;
                let ct = y + (rh - ch) / 2;
                let id = look.monitor_list[row.idx].id.clone();
                elems.push(MonElem::Button {
                    r: rect(cl, ct, cl + close_w, ct + ch),
                    radius: px(6),
                    text: close_txt.into(),
                    action: MonAction::CloseVirtual(id),
                    style: BtnStyle::Danger,
                    active: false,
                    disabled: false,
                    font: MonFont::Tiny,
                });
                cl - px(10)
            } else {
                w - pad - px(8)
            };
            let spec_w = c.text_width(&row.spec, f_sm);
            elems.push(MonElem::Text {
                r: rect(right_edge - spec_w - 2, y, right_edge, y + rh),
                text: row.spec,
                color: theme::DIM,
                center: false,
                font: MonFont::Small,
            });
            y += rh;
        }
    }

    y += px(4);
    elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
    y += px(5);

    // + 新建虚拟屏 row
    let add_h = px(34);
    let full = virt_count >= MAX_VIRTUAL_DISPLAYS;
    let can_add = look.input && !full;
    let add_txt = tr("新建虚拟屏", "New virtual display");
    let add_col = if can_add { VD_LINK } else { VD_FAINT };
    elems.push(MonElem::Button {
        r: rect(pad, y, w - pad, y + add_h),
        radius: px(5),
        text: String::new(),
        action: MonAction::OpenCreate,
        style: BtnStyle::Row,
        active: false,
        disabled: !can_add,
        font: MonFont::Regular,
    });
    elems.push(MonElem::PlusIcon {
        cx: pad + px(10) + px(6),
        cy: y + add_h / 2,
        half: px(5),
        color: add_col,
    });
    let add_l = pad + px(10) + px(13) + px(10);
    let aux_txt = if !look.input {
        Some(tr("仅观看模式", "View-only"))
    } else if full {
        Some(tr("最多 4 块虚拟屏", "Max 4 virtual displays"))
    } else {
        None
    };
    let aux_w = aux_txt.map_or(0, |t| c.text_width(t, f_xs) + px(12));
    elems.push(MonElem::Text {
        r: rect(add_l, y, w - pad - px(8) - aux_w, y + add_h),
        text: add_txt.into(),
        color: add_col,
        center: false,
        font: MonFont::Regular,
    });
    if let Some(aux) = aux_txt {
        let tw = c.text_width(aux, f_xs);
        elems.push(MonElem::Text {
            r: rect(w - pad - px(8) - tw - 2, y, w - pad - px(8), y + add_h),
            text: aux.into(),
            color: VD_FAINT,
            center: false,
            font: MonFont::Tiny,
        });
    }
    y += add_h;

    // Footer shortcut hint (.ft)
    let ft_txt = tr("Ctrl+Alt+Shift+→ 切到下一块", "Ctrl+Alt+Shift+→ Next display");
    elems.push(MonElem::Text {
        r: rect(pad + px(10), y + px(2), w - pad - px(10), y + px(20)),
        text: ft_txt.into(),
        color: VD_FAINT,
        center: false,
        font: MonFont::Tiny,
    });
    y += px(22);

    MonLayout { size: (w, y + pad), radius: px(8), elems }
}

fn no_display_card_layout(px: &dyn Fn(i32) -> i32, st: &State, look: &Look) -> MonLayout {
    let mut c = Canvas::offscreen(1, 1, rgb(theme::RAISED));
    let f_sm = c.font(px(12), false);
    let f_xs = c.font(px(11), false);
    let f_bold = c.font(px(14), true);

    if look.vdriver_status == VDRIVER_INSTALLED && look.input && st.no_disp_create_open {
        let w = px(430);
        let pad_x = px(14);
        let mut elems = Vec::new();
        let mut y = px(16);
        elems.push(MonElem::Text {
            r: rect(pad_x + px(6), y, w - pad_x - px(6), y + px(22)),
            text: tr("对方没有显示器，新建一块虚拟屏", "Remote PC has no display — create one").into(),
            color: theme::TEXT,
            center: false,
            font: MonFont::Bold,
        });
        y += px(28);
        if let Some(err) = &look.vdisplay_error {
            elems.push(MonElem::Text {
                r: rect(pad_x + px(6), y, w - pad_x - px(6), y + px(18)),
                text: err.clone(),
                color: DANGER,
                center: false,
                font: MonFont::Tiny,
            });
            y += px(20);
        }
        append_vd_create_panel(
            &c,
            f_sm,
            f_xs,
            px,
            st,
            w,
            pad_x,
            &mut y,
            MonAction::CancelNoDisplayCreate,
            &mut elems,
        );
        return MonLayout { size: (w, y + px(12)), radius: px(10), elems };
    }

    // Centered hint card (.vd-card.hint)
    let w = px(340);
    let pad = px(20);
    let mut elems = Vec::new();
    let mut y = pad;

    let (title, sub, btn): (&str, &str, Option<(&str, MonAction)>) = match look.vdriver_status {
        VDRIVER_INSTALLED if look.input => (
            tr("对方没有可用显示器", "No display available on remote PC"),
            tr("新建一块虚拟屏即可远程查看", "Create a virtual display to continue"),
            Some((tr("新建虚拟屏", "New virtual display"), MonAction::OpenNoDisplayCreate)),
        ),
        VDRIVER_NOT_INSTALLED if look.input => (
            tr("对方没有可用显示器", "No display available on remote PC"),
            tr("安装虚拟屏驱动后即可远程查看", "Install the virtual display driver to continue"),
            Some((tr("远程安装", "Install driver"), MonAction::InstallDriver)),
        ),
        VDRIVER_FAILED if look.input => (
            tr("虚拟屏驱动安装失败", "Virtual display driver install failed"),
            if look.vdriver_error.is_empty() {
                tr("请重试安装虚拟屏驱动", "Please retry installing the driver")
            } else {
                look.vdriver_error.as_str()
            },
            Some((tr("重试安装", "Retry install"), MonAction::InstallDriver)),
        ),
        VDRIVER_INSTALLING => (
            tr("正在远程安装虚拟屏驱动…", "Installing virtual display driver…"),
            tr("对方电脑上不会弹窗", "No prompt on remote PC"),
            None,
        ),
        _ => (
            tr("对方没有可用显示器", "No display available on remote PC"),
            tr("仅观看模式下无法创建虚拟屏", "Read-only mode: cannot create a virtual display"),
            None,
        ),
    };

    elems.push(MonElem::Text {
        r: rect(pad, y, w - pad, y + px(22)),
        text: title.into(),
        color: theme::TEXT,
        center: true,
        font: MonFont::Bold,
    });
    y += px(26);
    elems.push(MonElem::Text {
        r: rect(pad, y, w - pad, y + px(18)),
        text: sub.into(),
        color: if look.vdriver_status == VDRIVER_FAILED { DANGER } else { theme::DIM },
        center: true,
        font: MonFont::Small,
    });
    y += px(22);

    if let Some(err) = &look.vdisplay_error {
        elems.push(MonElem::Text {
            r: rect(pad, y, w - pad, y + px(18)),
            text: err.clone(),
            color: DANGER,
            center: true,
            font: MonFont::Tiny,
        });
        y += px(20);
    }

    if let Some((btxt, action)) = btn {
        y += px(10);
        let bh = px(32);
        let is_add = matches!(action, MonAction::OpenNoDisplayCreate);
        let plus_space = if is_add { px(18) } else { 0 };
        let bw = (c.text_width(btxt, f_bold) + px(26) + plus_space).min(w - pad * 2);
        let bl = (w - bw) / 2;
        elems.push(MonElem::Button {
            r: rect(bl, y, bl + bw, y + bh),
            radius: px(6),
            text: if is_add { String::new() } else { btxt.into() },
            action,
            style: BtnStyle::Primary,
            active: false,
            disabled: false,
            font: MonFont::Regular,
        });
        if is_add {
            elems.push(MonElem::PlusIcon {
                cx: bl + px(16),
                cy: y + bh / 2,
                half: px(4),
                color: 0xffffff,
            });
            elems.push(MonElem::Text {
                r: rect(bl + px(24), y, bl + bw - px(8), y + bh),
                text: btxt.into(),
                color: 0xffffff,
                center: false,
                font: MonFont::Regular,
            });
        }
        y += bh;
    }

    MonLayout { size: (w, y + pad), radius: px(10), elems }
}

fn paint_mon_layout(
    c: &mut Canvas,
    m: &MonLayout,
    at: POINT,
    px: &dyn Fn(i32) -> i32,
    f: HFONT,
    f_sm: HFONT,
    st: &State,
    hits_out: &mut Vec<(MonAction, RECT)>,
) {
    let f_bold = c.font(px(14), true);
    let f_xs = c.font(px(11), false);
    let pick_font = |mf: MonFont| match mf {
        MonFont::Regular => f,
        MonFont::Bold => f_bold,
        MonFont::Small => f_sm,
        MonFont::Tiny => f_xs,
    };
    let (dx, dy) = (at.x, at.y);
    let r = rect(dx, dy, dx + m.size.0, dy + m.size.1);
    c.round(&r, m.radius, Some(rgb(theme::RAISED)), Some((rgb(VD_BORDER), 1)));
    for elem in &m.elems {
        match elem {
            MonElem::Fill { r: er, radius, fill, outline } => {
                c.round(&moved(er, dx, dy), *radius, fill.map(rgb), outline.map(|(col, w)| (rgb(col), w)));
            }
            MonElem::Radio { cx, cy, r: cr, active } => {
                let ring = if *active { theme::ACCENT } else { VD_RADIO_OFF };
                c.circle(dx + cx, dy + cy, *cr, None, Some((rgb(ring), px(2).max(1))));
                if *active {
                    c.circle(dx + cx, dy + cy, px(2).max(2), Some(rgb(theme::ACCENT)), None);
                }
            }
            MonElem::PlusIcon { cx, cy, half, color } => {
                let (x, y, h) = ((dx + cx) as f32, (dy + cy) as f32, *half as f32);
                let sw = (px(16) as f32 / 16.0) * 1.6;
                c.lines(&[(x - h, y), (x + h, y)], sw, rgb(*color));
                c.lines(&[(x, y - h), (x, y + h)], sw, rgb(*color));
            }
            MonElem::Line { l, r: lr, y } => {
                c.fill(&rect(dx + l, dy + y, dx + lr, dy + y + 1), rgb(VD_SEP));
            }
            MonElem::Text { r: tr_, text, color, center, font } => {
                c.text(&moved(tr_, dx, dy), text, pick_font(*font), rgb(*color), *center);
            }
            MonElem::Button { r: br, radius, text, action, style, active, disabled, font } => {
                let dr = moved(br, dx, dy);
                let idx = hits_out.len();
                let hot = !*disabled && st.mon_hover == Some(idx);
                let down = hot && st.mon_pressed == Some(idx);
                let (fill, text_col): (Option<u32>, u32) = match style {
                    BtnStyle::Row => (if hot { Some(VD_ROW_HOVER) } else { None }, theme::TEXT),
                    BtnStyle::Chip => {
                        let bg = match (*active, hot, down) {
                            (true, _, true) => theme::ACCENT_PRESSED,
                            (true, true, _) => theme::ACCENT_HOVER,
                            (true, false, _) => theme::ACCENT,
                            (false, true, _) => VD_CHIP_HOVER,
                            (false, false, _) => VD_CHIP_BG,
                        };
                        (Some(bg), if *active { 0xffffff } else { theme::TEXT })
                    }
                    BtnStyle::Ghost => {
                        let bg = if hot { Some(VD_GHOST_HOVER) } else { None };
                        let tc = if hot { theme::TEXT } else { theme::DIM };
                        (bg, tc)
                    }
                    BtnStyle::Primary => {
                        if *disabled {
                            (Some(mix(theme::RAISED, theme::ACCENT, 0.40)), mix(theme::RAISED, 0xffffff, 0.40))
                        } else {
                            let bg = match (hot, down) {
                                (_, true) => theme::ACCENT_PRESSED,
                                (true, false) => theme::ACCENT_HOVER,
                                _ => theme::ACCENT,
                            };
                            (Some(bg), 0xffffff)
                        }
                    }
                    BtnStyle::Danger => {
                        let bg = match (hot, down) {
                            (_, true) => VD_DANGER_DOWN,
                            (true, false) => VD_DANGER_HOVER,
                            _ => VD_DANGER_BG,
                        };
                        (Some(bg), DANGER)
                    }
                };
                if fill.is_some() {
                    c.round(&dr, *radius, fill.map(rgb), None);
                }
                if !text.is_empty() {
                    c.text(&dr, text, pick_font(*font), rgb(text_col), true);
                }
                if !*disabled {
                    hits_out.push((action.clone(), dr));
                }
            }
            MonElem::Input { r: ir, text, field } => {
                let dr = moved(ir, dx, dy);
                let focused = st.mon_field == Some(*field);
                let bg = if focused { VD_INPUT_FOCUS_BG } else { VD_INPUT_BG };
                let outline = if focused { (theme::ACCENT, 1) } else { (VD_INPUT_EDGE, 1) };
                if focused {
                    c.round(
                        &rect(dr.left - 2, dr.top - 2, dr.right + 2, dr.bottom + 2),
                        px(8),
                        None,
                        Some((rgb(mix(theme::RAISED, theme::ACCENT, 0.25)), 2)),
                    );
                }
                c.round(&dr, px(6), Some(rgb(bg)), Some((rgb(outline.0), outline.1)));
                let shown = if focused { format!("{text}|") } else { text.clone() };
                c.text(&dr, &shown, f_sm, rgb(theme::TEXT), true);
                hits_out.push((MonAction::FocusField(*field), dr));
            }
        }
    }
}

fn submit_mon_create(st: &mut State) {
    if validate_mon_draft(st).is_some() {
        return;
    }
    let follow = quality::follow_vdisplay_spec();
    let follow_controller = st.mon_preset == MonPreset::Follow;
    let is_no_display = window::no_display();
    let (w, h, hz) = if follow_controller {
        (follow.width, follow.height, follow.hz)
    } else {
        let Ok(pw) = st.mon_w_buf.trim().parse::<u16>() else { return };
        let Ok(ph) = st.mon_h_buf.trim().parse::<u16>() else { return };
        let Ok(phz) = st.mon_hz_buf.trim().parse::<u16>() else { return };
        (pw & !1, ph & !1, phz)
    };
    st.mon_field = None;
    st.monitor_menu = false;
    st.mon_view = MonView::List;
    st.no_disp_create_open = false;
    if let Some(dev) = quality::current_device_id() {
        quality::save_vdisp_pref(&dev, |p| {
            p.auto_mode = follow_controller;
            if is_no_display {
                p.has_auto = true;
            }
            if !follow_controller {
                p.custom_w = w;
                p.custom_h = h;
                p.custom_hz = hz;
            }
        });
    }
    window::clear_vdisplay_error();
    window::send_ctrl(Msg::VirtualDisplayCreate {
        width: w,
        height: h,
        hz,
        dpi_percent: follow.dpi_percent,
        auto: is_no_display,
    });
}

fn run_mon_action(st: &mut State, action: MonAction) {
    match action {
        MonAction::SelectMonitor(idx) => {
            window::select_monitor_index(idx);
            st.monitor_menu = false;
            st.mon_view = MonView::List;
            st.mon_field = None;
        }
        MonAction::CloseVirtual(id) => {
            window::clear_vdisplay_error();
            window::send_ctrl(Msg::VirtualDisplayClose { id });
        }
        MonAction::OpenCreate => {
            st.mon_view = MonView::Create;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::BackToList => {
            st.mon_view = MonView::List;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::SetPreset(p) => {
            st.mon_preset = p;
            if p == MonPreset::Follow {
                st.mon_field = None;
            }
        }
        MonAction::PickRes(w, h) => {
            st.mon_w_buf = w.to_string();
            st.mon_h_buf = h.to_string();
        }
        MonAction::PickHz(hz) => {
            st.mon_hz_buf = hz.to_string();
        }
        MonAction::FocusField(f) => {
            st.mon_field = Some(f);
        }
        MonAction::CreateSubmit => {
            submit_mon_create(st);
        }
        MonAction::InstallDriver => {
            window::clear_vdisplay_error();
            window::send_ctrl(Msg::VirtualDisplayDriverInstall);
        }
        MonAction::DismissErr => {
            window::clear_vdisplay_error();
        }
        MonAction::OpenNoDisplayCreate => {
            st.no_disp_create_open = true;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
        MonAction::CancelNoDisplayCreate => {
            st.no_disp_create_open = false;
            st.mon_field = None;
            st.mon_hover = None;
            st.mon_pressed = None;
        }
    }
}

fn paint_tip(c: &Canvas, r: &RECT, px: &dyn Fn(i32) -> i32, f: HFONT, text: &str) {
    c.round(r, px(6), Some(rgb(theme::RAISED)), Some((rgb(EDGE), 1)));
    c.text(r, text, f, gdi::TEXT, true);
}

fn shape(r: &RECT, radius: i32) -> ([f32; 4], f32) {
    ([r.left, r.top, r.right, r.bottom].map(|v| v as f32), radius as f32)
}

fn present(c: &Canvas, hwnd: HWND, at: POINT, shapes: &[([f32; 4], f32)]) {
    c.present_layered(hwnd, at.x, at.y, |x, y| {
        let mut a = 0.0f32;
        for (s, rr) in shapes {
            let v = coverage(*s, *rr, x, y);
            a = a + v * (1.0 - a);
        }
        a
    });
}

fn owner_geom(owner: HWND) -> (i32, i32, i32, i32) {
    let (origin, client_w) = owner_top(owner);
    let dpi = gdi::scale(owner)(96);
    (origin.x, origin.y, client_w, dpi)
}

fn draw(hwnd: HWND, st: &mut State) {
    sync_mon_pref(st);
    let look = look();
    if st.stats && look.rows.is_empty() {
        st.stats = false;
    }
    if look.full != st.full {
        st.full = look.full;
        st.collapsed_drawn = false;
        st.hover = None;
        st.pressed = None;
        st.r_pressed = None;
        if look.full {
            let now = Instant::now();
            st.started = now;
            st.last_near = now;
            st.open = true;
            st.t = 1.0;
        }
    }
    if look.full {
        let is_collapsed = st.t == 0.0
            && !look.hold
            && !look.released
            && !look.no_display
            && !st.menu
            && !st.audio_menu
            && !st.monitor_menu
            && !st.stats
            && st.hover.is_none();
        let geom = owner_geom(st.owner);
        if is_collapsed && st.collapsed_drawn && st.collapsed_geom == geom {
            return;
        }
        draw_bar(hwnd, st, &look);
        if is_collapsed {
            st.collapsed_drawn = true;
            st.collapsed_geom = geom;
        } else {
            st.collapsed_drawn = false;
        }
        if (look.hold || look.released || look.no_display) && !st.open {
            st.open = true;
            start_animation(hwnd, st);
        }
    } else {
        st.collapsed_drawn = false;
        draw_popups(hwnd, st, &look);
    }
}

fn show(hwnd: HWND, on: bool) {
    unsafe {
        if IsWindowVisible(hwnd).as_bool() != on {
            let _ = ShowWindow(hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}

fn work_area(owner: HWND) -> RECT {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let ok = unsafe { GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool();
    if ok {
        mi.rcWork
    } else {
        let mut r = RECT::default();
        unsafe {
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut RECT as *mut _), Default::default());
        }
        r
    }
}

fn clamp_rect(r: RECT, bounds: &RECT, pad: i32) -> RECT {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let min_x = bounds.left + pad;
    let max_x = (bounds.right - pad - w).max(min_x);
    let min_y = bounds.top + pad;
    let max_y = (bounds.bottom - pad - h).max(min_y);
    let x = r.left.clamp(min_x, max_x);
    let y = r.top.clamp(min_y, max_y);
    rect(x, y, x + w, y + h)
}

/// In a window: the numbers under the badge, a tip under a title bar button.
fn draw_popups(hwnd: HWND, st: &mut State, look: &Look) {
    let px = gdi::scale(st.owner);
    let tip_due = due_tip(st, look);
    let m = measure(&px, &IN_CAPTION, look, tip_due.as_ref().map(|t| t.1.as_str()));
    let (tip_w, key_w, value_w) = (m.tip_w, m.key_w, m.value_w);
    let owner = st.owner;
    let work = work_area(owner);
    let screen = |r: &RECT| {
        let mut p = POINT { x: r.left, y: r.top };
        unsafe {
            let _ = ClientToScreen(owner, &mut p);
        }
        rect(p.x, p.y, p.x + r.right - r.left, p.y + r.bottom - r.top)
    };
    let find = |k: Hot| st.caption.iter().find(|(h, _)| *h == k).map(|(_, r)| screen(r));
    let panel = match find(Hot::Part(Part::Badge)) {
        Some(b) if st.stats && !look.rows.is_empty() => {
            let (w, h) = panel_size(&px, look, key_w, value_w);
            let top = b.bottom + px(6);
            Some(clamp_rect(rect(b.left - px(6), top, b.left - px(6) + w, top + h), &work, px(6)))
        }
        _ => None,
    };
    let menu = if st.menu {
        find(Hot::Part(Part::Quality)).map(|b| (b, menu_layout(&px)))
    } else if st.audio_menu {
        find(Hot::Part(Part::Audio)).map(|b| (b, audio_menu_layout(&px)))
    } else {
        None
    };
    let menu = menu.map(|(b, m)| {
        let (w, h) = m.size;
        // Under the button, kept inside the session window where it can be, then clamped to monitor work area.
        let (origin, client_w) = owner_top(owner);
        let l = (b.left - px(6)).min(origin.x + client_w - w - px(6)).max(origin.x + px(6));
        let r = clamp_rect(rect(l, b.bottom + px(6), l + w, b.bottom + px(6) + h), &work, px(6));
        (r, m)
    });
    let mon_menu = if st.monitor_menu {
        find(Hot::Part(Part::Monitor)).map(|b| {
            let m = monitor_menu_layout(&px, st, look);
            let (w, h) = m.size;
            let (origin, client_w) = owner_top(owner);
            let l = (b.left - px(6)).min(origin.x + client_w - w - px(6)).max(origin.x + px(6));
            let r = clamp_rect(rect(l, b.bottom + px(6), l + w, b.bottom + px(6) + h), &work, px(6));
            (r, m)
        })
    } else {
        None
    };
    let no_disp_card = if look.no_display {
        let mut p = POINT::default();
        let mut cr = RECT::default();
        unsafe {
            let _ = ClientToScreen(owner, &mut p);
            let _ = GetClientRect(owner, &mut cr);
        }
        let card = no_display_card_layout(&px, st, look);
        let (cw, ch) = card.size;
        let cap_h = px(CAPTION);
        let cx = p.x + ((cr.right - cw) / 2).max(0);
        let cy = p.y + cap_h + (((cr.bottom - cap_h) - ch) / 2).max(px(24));
        let r = clamp_rect(rect(cx, cy, cx + cw, cy + ch), &work, px(6));
        Some((r, card))
    } else {
        None
    };
    let tip = tip_due.and_then(|(p, text)| {
        let r = find(Hot::Part(p))?;
        let w = tip_w + px(16);
        let l = (r.left + r.right) / 2 - w / 2;
        let tr = clamp_rect(rect(l, r.bottom + px(6), l + w, r.bottom + px(6) + px(24)), &work, px(6));
        Some((tr, text))
    });
    st.tip_shown = tip.is_some();
    st.parts.clear();
    st.panel = None;
    st.chips.clear();
    st.sliders.clear();
    st.mon_hits.clear();
    let boxes: Vec<RECT> = panel
        .iter()
        .copied()
        .chain(menu.iter().map(|m| m.0))
        .chain(mon_menu.iter().map(|m| m.0))
        .chain(no_disp_card.iter().map(|m| m.0))
        .chain(tip.iter().map(|t| t.0))
        .collect();
    if boxes.is_empty() {
        show(hwnd, false);
        return;
    }
    let area = boxes.iter().skip(1).fold(boxes[0], |a, b| rect(a.left.min(b.left), a.top.min(b.top), a.right.max(b.right), a.bottom.max(b.bottom)));
    let at = POINT { x: area.left - 1, y: area.top - 1 };
    let mut c = Canvas::offscreen(area.right - area.left + 2, area.bottom - area.top + 2, rgb(FILL));
    let f = c.font(px(13), false);
    let f_sm = c.font(px(12), false);
    let mut shapes = Vec::new();
    if let Some(p) = panel {
        let r = moved(&p, -at.x, -at.y);
        paint_panel(&c, &r, &px, f, look, value_w);
        shapes.push(shape(&r, px(10)));
    }
    if let Some((r, m)) = &menu {
        let r = moved(r, -at.x, -at.y);
        let (chips, sliders) = paint_menu(&c, m, POINT { x: r.left, y: r.top }, &px, f, st);
        st.chips = chips;
        st.sliders = sliders;
        shapes.push(shape(&r, px(10)));
    }
    if let Some((r, m)) = &no_disp_card {
        let r = moved(r, -at.x, -at.y);
        let mut hits = std::mem::take(&mut st.mon_hits);
        paint_mon_layout(&mut c, m, POINT { x: r.left, y: r.top }, &px, f, f_sm, st, &mut hits);
        st.mon_hits = hits;
        shapes.push(shape(&r, m.radius));
    }
    if let Some((r, m)) = &mon_menu {
        let r = moved(r, -at.x, -at.y);
        let mut hits = std::mem::take(&mut st.mon_hits);
        paint_mon_layout(&mut c, m, POINT { x: r.left, y: r.top }, &px, f, f_sm, st, &mut hits);
        st.mon_hits = hits;
        shapes.push(shape(&r, m.radius));
    }
    if let Some((t, text)) = &tip {
        let r = moved(t, -at.x, -at.y);
        paint_tip(&c, &r, &px, f, text);
        shapes.push(shape(&r, px(6)));
    }
    present(&c, hwnd, at, &shapes);
    st.origin = at;
    show(hwnd, true);
}

/// Full screen: the bar at the top edge, with the numbers or a tip under it.
fn draw_bar(hwnd: HWND, st: &mut State, look: &Look) {
    let px = gdi::scale(st.owner);
    let pf = |v: f32| v * px(96) as f32 / 96.0;
    let tip_due = due_tip(st, look);
    let m = measure(&px, &IN_BAR, look, tip_due.as_ref().map(|t| t.1.as_str()));
    let (badge_w, end_w, note_w, tip_w, key_w, value_w) = (m.badge_w, m.end_w, m.note_w, m.tip_w, m.key_w, m.value_w);
    st.tip_shown = tip_due.is_some();

    let h = px(BAR_H);
    let mut lay = layout(&px, &IN_BAR, h, px(6), badge_w, end_w, note_w, look);
    let bar_w = lay.right + if lay.note.is_some() { px(12) } else { px(6) };
    let menu = if st.menu {
        Some(menu_layout(&px))
    } else if st.audio_menu {
        Some(audio_menu_layout(&px))
    } else {
        None
    };
    let mon_menu = if st.monitor_menu {
        Some(monitor_menu_layout(&px, st, look))
    } else {
        None
    };
    let no_disp_card = if look.no_display && !st.monitor_menu {
        Some(no_display_card_layout(&px, st, look))
    } else {
        None
    };
    let show_stats = st.stats && !look.rows.is_empty();
    let (panel_w, panel_h) = if let Some(m) = &menu {
        m.size
    } else if let Some(m) = &mon_menu {
        m.size
    } else if let Some(m) = &no_disp_card {
        m.size
    } else if show_stats {
        panel_size(&px, look, key_w, value_w)
    } else {
        (0, 0)
    };
    let has_panel = show_stats || st.menu || st.audio_menu || st.monitor_menu || no_disp_card.is_some();
    let panel_h = if has_panel { panel_h } else { 0 };
    let win_w = bar_w.max(panel_w).max(tip_w + px(40)) + 2;
    let win_h = h + px(8) + panel_h.max(px(30)) + 2;
    let left = (win_w - bar_w) / 2;
    lay.shift(left);

    let off = ((1.0 - eased(st.t)) * (h - px(HANDLE)) as f32).round() as i32;
    let mut c = Canvas::offscreen(win_w, win_h, rgb(FILL));
    let f = c.font(px(IN_BAR.font), false);
    let f_sm = c.font(px(12), false);
    let r = px(RADIUS);
    let bar = rect(left, -off - r, left + bar_w, h - off);
    c.round(&bar, r, Some(rgb(FILL)), Some((rgb(EDGE), 1)));
    // A grip on the edge that is left when the bar is up.
    let grip = 1.0 - eased(st.t);
    if grip > 0.01 {
        let gy = (h - off - px(2)) as f32;
        let cx = (left + bar_w / 2) as f32;
        c.lines(&[(cx - pf(14.0), gy), (cx + pf(14.0), gy)], pf(1.5), rgb(mix(FILL, theme::DIM, grip)));
    }
    let paint = Paint {
        px: &px,
        pf: &pf,
        font: f,
        hover: st.hover.map(|h| h.0),
        pressed: st.pressed,
        stats: st.stats,
        menu: st.menu,
        audio_menu: st.audio_menu,
        monitor_menu: st.monitor_menu,
        live: st.t > 0.9,
    };
    paint_parts(&c, &lay, -off, h, &IN_BAR, look, &paint);

    let mut shapes = vec![shape(&bar, r)];
    let mut panel = None;
    st.chips.clear();
    st.sliders.clear();
    st.mon_hits.clear();
    if has_panel && st.t > 0.0 {
        let pl = (win_w - panel_w) / 2;
        let pt = h - off + px(8);
        let pr = rect(pl, pt, pl + panel_w, pt + panel_h);
        let mut panel_r = px(10);
        if let Some(m) = &menu {
            let (chips, sliders) = paint_menu(&c, m, POINT { x: pl, y: pt }, &px, f, st);
            st.chips = chips;
            st.sliders = sliders;
        } else if let Some(m) = mon_menu.as_ref().or(no_disp_card.as_ref()) {
            let mut hits = std::mem::take(&mut st.mon_hits);
            paint_mon_layout(&mut c, m, POINT { x: pl, y: pt }, &px, f, f_sm, st, &mut hits);
            st.mon_hits = hits;
            panel_r = m.radius;
        } else {
            paint_panel(&c, &pr, &px, f, look, value_w);
        }
        shapes.push(shape(&pr, panel_r));
        panel = Some(pr);
    }
    if let Some((p, text)) = &tip_due
        && let Some((_, br)) = lay.parts.iter().find(|(q, _)| q == p)
    {
        let tw = tip_w + px(16);
        let tl = ((br.left + br.right) / 2 - tw / 2).clamp(1, win_w - tw - 1);
        let tt = h - off + px(6);
        let tr = rect(tl, tt, tl + tw, tt + px(24));
        paint_tip(&c, &tr, &px, f, text);
        shapes.push(shape(&tr, px(6)));
    }

    let (origin, client_w) = owner_top(st.owner);
    let pos = POINT { x: origin.x + (client_w - win_w) / 2, y: origin.y };
    present(&c, hwnd, pos, &shapes);
    st.parts = lay.parts.iter().map(|(p, r)| (*p, moved(r, 0, -off))).collect();
    st.bar = rect(left, 0, left + bar_w, h - off);
    st.panel = panel;
    st.origin = pos;
    show(hwnd, true);
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = ((a >> s & 0xff) as f32, (b >> s & 0xff) as f32);
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// The session window's client area: its top left on the screen, and width.
fn owner_top(owner: HWND) -> (POINT, i32) {
    let mut p = POINT::default();
    let mut c = RECT::default();
    unsafe {
        let _ = ClientToScreen(owner, &mut p);
        let _ = GetClientRect(owner, &mut c);
    }
    (p, c.right)
}

/// Icons on a 16 × 16 grid, centred in `r`.
fn icon(c: &Canvas, part: Part, r: &RECT, pf: &dyn Fn(f32) -> f32, color: COLORREF, look: &Look) {
    let s = pf(16.0) / 16.0;
    let (ox, oy) = ((r.left + r.right) as f32 / 2.0 - 8.0 * s, (r.top + r.bottom) as f32 / 2.0 - 8.0 * s);
    let p = |x: f32, y: f32| (ox + x * s, oy + y * s);
    let w = pf(1.5);
    let line = |pts: &[(f32, f32)]| c.lines(&pts.iter().map(|&(x, y)| p(x, y)).collect::<Vec<_>>(), w, color);
    let frame = |l: f32, t: f32, rr: f32, b: f32| line(&[(l, t), (rr, t), (rr, b), (l, b), (l, t)]);
    match part {
        Part::Monitor => {
            frame(1.8, 2.8, 14.2, 10.8);
            line(&[(8.0, 10.8), (8.0, 13.5)]);
            line(&[(5.5, 13.5), (10.5, 13.5)]);
        }
        Part::Cad => {
            frame(1.5, 4.0, 14.5, 12.0);
            line(&[(4.0, 8.0), (4.1, 8.0)]);
            line(&[(6.5, 8.0), (6.6, 8.0)]);
            line(&[(9.0, 8.0), (12.0, 8.0)]);
        }
        Part::Quality => {
            // Three sliders.
            for (y, k) in [(4.0, 10.5), (8.0, 5.0), (12.0, 9.0)] {
                line(&[(1.5, y), (k - 1.8, y)]);
                line(&[(k + 1.8, y), (14.5, y)]);
                frame(k - 1.8, y - 1.8, k + 1.8, y + 1.8);
            }
        }
        Part::Audio => {
            line(&[(2.2, 6.2), (4.6, 6.2), (8.0, 3.2), (8.0, 12.8), (4.6, 9.8), (2.2, 9.8), (2.2, 6.2)]);
            if look.audio_enabled {
                line(&[(10.2, 5.8), (11.2, 8.0), (10.2, 10.2)]);
                line(&[(12.2, 3.8), (13.8, 8.0), (12.2, 12.2)]);
            } else {
                line(&[(10.2, 6.0), (13.8, 10.0)]);
                line(&[(13.8, 6.0), (10.2, 10.0)]);
            }
            if look.audio_mute_host {
                let (dx, dy) = p(13.8, 2.2);
                let dr = pf(2.4).round().max(2.0) as i32;
                c.circle(dx.round() as i32, dy.round() as i32, dr, Some(rgb(AMBER)), Some((rgb(FILL), 1)));
            }
        }
        Part::AudioMenu => {
            line(&[(5.0, 6.5), (8.0, 9.8), (11.0, 6.5)]);
        }
        Part::Terminal => {
            frame(1.5, 2.5, 14.5, 13.5);
            line(&[(4.0, 6.0), (6.5, 8.0), (4.0, 10.0)]);
            line(&[(8.0, 10.5), (11.5, 10.5)]);
        }
        Part::Full if look.full => {
            line(&[(6.0, 2.5), (6.0, 6.0), (2.5, 6.0)]);
            line(&[(10.0, 2.5), (10.0, 6.0), (13.5, 6.0)]);
            line(&[(13.5, 10.0), (10.0, 10.0), (10.0, 13.5)]);
            line(&[(2.5, 10.0), (6.0, 10.0), (6.0, 13.5)]);
        }
        Part::Full => {
            line(&[(2.5, 6.0), (2.5, 2.5), (6.0, 2.5)]);
            line(&[(10.0, 2.5), (13.5, 2.5), (13.5, 6.0)]);
            line(&[(13.5, 10.0), (13.5, 13.5), (10.0, 13.5)]);
            line(&[(6.0, 13.5), (2.5, 13.5), (2.5, 10.0)]);
        }
        _ => {}
    }
}

fn start_animation(hwnd: HWND, st: &mut State) {
    st.last_frame = Instant::now();
    unsafe {
        SetTimer(Some(hwnd), TIMER_ANIMATE, 15, None);
    }
}

/// Full screen: the pointer at the top edge above the bar, or on the bar
/// (or the numbers) while it is down.
fn near(hwnd: HWND, st: &State) -> bool {
    let px = gdi::scale(st.owner);
    let mut p = POINT::default();
    unsafe {
        if GetCursorPos(&mut p).is_err() {
            return false;
        }
        let under = WindowFromPoint(p);
        if under != st.owner && under != hwnd && under != window::picture() {
            return false;
        }
    }
    let (x, y) = (p.x - st.origin.x, p.y - st.origin.y);
    let (l, r) = (st.bar.left, st.bar.right);
    let at_edge = y >= 0 && y < px(6) && x >= l - px(40) && x < r + px(40);
    let on_bar = st.t > 0.5 && x >= l && x < r && y < st.bar.bottom + px(6);
    let on_panel = st.panel.is_some_and(|pr| gdi::inside(&pr, x, y));
    at_edge || on_bar || on_panel
}

fn watch(hwnd: HWND, st: &mut State) {
    if st.full {
        let now = Instant::now();
        if near(hwnd, st) {
            st.last_near = now;
        }
        let look = look();
        let open = look.hold
            || look.released
            || look.no_display
            || st.stats
            || st.menu
            || st.audio_menu
            || st.monitor_menu
            || st.slider_drag.is_some()
            || now - st.started < FIRST_SHOW
            || now - st.last_near < LINGER;
        if open != st.open {
            st.open = open;
            if !open {
                st.hover = None;
                st.pressed = None;
                st.r_pressed = None;
            }
            start_animation(hwnd, st);
        }
    }
    let tip_due = st.hover.is_some_and(|(k, since)| matches!(k, Hot::Part(p) if has_tip(p)) && since.elapsed() >= TIP_DELAY);
    if tip_due && !st.tip_shown && !st.stats && !st.menu && !st.audio_menu && !st.monitor_menu {
        draw(hwnd, st);
    }
}

fn animate(hwnd: HWND, st: &mut State) {
    let now = Instant::now();
    let dt = (now - st.last_frame).as_secs_f32().min(0.05);
    st.last_frame = now;
    let target = if st.open { 1.0 } else { 0.0 };
    let step = dt / SLIDE;
    st.t = if st.t < target { (st.t + step).min(target) } else { (st.t - step).max(target) };
    draw(hwnd, st);
    if st.t == target {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_ANIMATE);
        }
    }
}

/// The full-screen bar's control at a point in this window.
fn part_at(st: &State, lp: LPARAM) -> Option<Part> {
    let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
    if !st.full || st.t < 0.9 {
        return None;
    }
    st.parts.iter().find(|(_, r)| gdi::inside(r, x, y)).map(|(p, _)| *p)
}

/// The 画面 menu's chip at a point in this window.
fn chip_at(st: &State, lp: LPARAM) -> Option<Chip> {
    let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
    st.chips.iter().find(|(_, r)| gdi::inside(r, x, y)).map(|(c, _)| *c)
}

fn slider_at(st: &State, lp: LPARAM) -> Option<(SliderId, RECT)> {
    let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
    st.sliders
        .iter()
        .find(|(_, sr)| gdi::inside(&sr.hit, x, y))
        .map(|(id, sr)| (*id, sr.track))
}

fn slider_track(st: &State, id: SliderId) -> Option<RECT> {
    st.sliders.iter().find(|(sid, _)| *sid == id).map(|(_, sr)| sr.track)
}

fn apply_slider_live(id: SliderId, vol: u8) {
    match id {
        SliderId::Viewer => audio::config::set_volume_live(vol),
        SliderId::Host => audio::config::set_host_volume_live(vol),
    }
}

fn commit_slider(id: SliderId) {
    match id {
        SliderId::Viewer => audio::config::commit_volume(),
        SliderId::Host => audio::config::commit_host_volume(),
    }
}

fn slider_vol(track: &RECT, x: i32) -> u8 {
    let w = (track.right - track.left).max(1);
    let t = (x - track.left).clamp(0, w);
    ((t * 100 + w / 2) / w) as u8
}

fn mon_hit_at(st: &State, lp: LPARAM) -> Option<usize> {
    let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
    st.mon_hits.iter().rposition(|(_, r)| gdi::inside(r, x, y))
}

fn toggle_audio_menu() {
    with(|s| {
        s.audio_menu = !s.audio_menu;
        s.stats = false;
        s.menu = false;
        s.monitor_menu = false;
        s.mon_view = MonView::List;
        s.mon_field = None;
        s.chip_hover = None;
        s.sliders.clear();
        s.slider_hover = None;
        s.slider_drag = None;
    });
    changed();
}

fn act(part: Part) {
    match part {
        Part::Badge => {
            let has_rows = !look().rows.is_empty();
            with(|s| {
                s.stats = if s.stats { false } else { has_rows };
                s.menu = false;
                s.audio_menu = false;
                s.monitor_menu = false;
                s.mon_view = MonView::List;
                s.mon_field = None;
                s.sliders.clear();
                s.slider_hover = None;
                s.slider_drag = None;
            });
            changed();
        }
        Part::Quality => {
            with(|s| {
                s.menu = !s.menu;
                s.stats = false;
                s.audio_menu = false;
                s.monitor_menu = false;
                s.mon_view = MonView::List;
                s.mon_field = None;
                s.chip_hover = None;
                s.sliders.clear();
                s.slider_hover = None;
                s.slider_drag = None;
            });
            changed();
        }
        Part::Audio => audio::config::toggle_enabled(),
        Part::AudioMenu => toggle_audio_menu(),
        Part::Monitor => {
            with(|s| {
                s.monitor_menu = !s.monitor_menu;
                s.mon_view = MonView::List;
                s.stats = false;
                s.menu = false;
                s.audio_menu = false;
                s.mon_field = None;
                s.mon_hover = None;
                s.mon_pressed = None;
                s.chip_hover = None;
                s.sliders.clear();
                s.slider_hover = None;
                s.slider_drag = None;
            });
            changed();
        }
        Part::Cad => window::send_sas(),
        Part::Terminal => crate::term::open_for_session(),
        Part::Full => window::toggle_fullscreen(),
        Part::Disconnect => window::disconnect(),
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER => {
                with(|s| match wp.0 {
                    TIMER_ANIMATE => animate(hwnd, s),
                    TIMER_WATCH => watch(hwnd, s),
                    _ => {}
                });
                LRESULT(0)
            }
            WM_APP_UPDATE => {
                changed();
                LRESULT(0)
            }
            WM_APP_FOLLOW => {
                with(|s| {
                    s.collapsed_drawn = false;
                    draw(hwnd, s);
                });
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR => {
                let hand = with(|s| {
                    (s.hover.is_some() && s.full)
                        || s.chip_hover.is_some()
                        || s.mon_hover.is_some()
                        || s.slider_hover.is_some()
                        || s.slider_drag.is_some()
                })
                .unwrap_or(false);
                if let Ok(c) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                    SetCursor(Some(c));
                }
                LRESULT(1)
            }
            WM_MOUSEMOVE => {
                let dragging_vol = with(|s| {
                    if let Some(id) = s.slider_drag
                        && let Some(track) = slider_track(s, id)
                    {
                        let x = (lp.0 & 0xffff) as i16 as i32;
                        return Some((id, slider_vol(&track, x)));
                    }
                    let on = part_at(s, lp).map(Hot::Part);
                    let chip = chip_at(s, lp);
                    let mon_h = mon_hit_at(s, lp);
                    let s_hover = slider_at(s, lp).map(|(id, _)| id);
                    let mut again = chip != s.chip_hover || mon_h != s.mon_hover || s_hover != s.slider_hover;
                    s.chip_hover = chip;
                    s.chip_pressed = s.chip_pressed.filter(|c| Some(*c) == chip);
                    s.mon_hover = mon_h;
                    s.mon_pressed = s.mon_pressed.filter(|i| Some(*i) == mon_h);
                    s.slider_hover = s_hover;
                    if s.full {
                        s.r_pressed = s.r_pressed.filter(|p| Some(*p) == on);
                        if on != s.hover.map(|h| h.0) {
                            s.hover = on.map(|p| (p, Instant::now()));
                            s.pressed = s.pressed.filter(|p| Some(*p) == on);
                            again = true;
                        }
                    }
                    if again {
                        draw(hwnd, s);
                    }
                    None
                })
                .flatten();
                if let Some((id, vol)) = dragging_vol {
                    apply_slider_live(id, vol);
                    redraw(hwnd);
                }
                track(hwnd, false);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with(|s| {
                    if s.slider_drag.is_some() {
                        return;
                    }
                    if s.full && (s.hover.is_some() || s.pressed.is_some() || s.r_pressed.is_some())
                        || s.chip_hover.is_some()
                        || s.mon_hover.is_some()
                        || s.slider_hover.is_some()
                    {
                        if s.full {
                            s.hover = None;
                            s.pressed = None;
                            s.r_pressed = None;
                        }
                        s.chip_hover = None;
                        s.chip_pressed = None;
                        s.mon_hover = None;
                        s.mon_pressed = None;
                        s.slider_hover = None;
                        draw(hwnd, s);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let start_vol = with(|s| {
                    if let Some((id, track)) = slider_at(s, lp) {
                        s.slider_drag = Some(id);
                        s.slider_hover = Some(id);
                        s.pressed = None;
                        s.chip_pressed = None;
                        s.mon_pressed = None;
                        let x = (lp.0 & 0xffff) as i16 as i32;
                        return Some((id, slider_vol(&track, x)));
                    }
                    s.pressed = part_at(s, lp).map(Hot::Part);
                    s.chip_pressed = chip_at(s, lp);
                    s.mon_pressed = mon_hit_at(s, lp);
                    draw(hwnd, s);
                    None
                })
                .flatten();
                if let Some((id, vol)) = start_vol {
                    SetCapture(hwnd);
                    apply_slider_live(id, vol);
                    redraw(hwnd);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let drag_end = with(|s| {
                    let id = s.slider_drag.take()?;
                    s.slider_hover = slider_at(s, lp).map(|(hid, _)| hid);
                    let x = (lp.0 & 0xffff) as i16 as i32;
                    let vol = slider_track(s, id).map(|track| slider_vol(&track, x));
                    Some((id, vol))
                })
                .flatten();
                if let Some((id, vol_opt)) = drag_end {
                    if GetCapture() == hwnd {
                        let _ = ReleaseCapture();
                    }
                    if let Some(vol) = vol_opt {
                        apply_slider_live(id, vol);
                    }
                    commit_slider(id);
                    changed();
                    return LRESULT(0);
                }
                let hit = with(|s| {
                    let was = s.pressed.take();
                    let hit = was.filter(|p| part_at(s, lp).map(Hot::Part) == Some(*p));
                    let chip = s.chip_pressed.take().filter(|c| chip_at(s, lp) == Some(*c));
                    let mon = s
                        .mon_pressed
                        .take()
                        .filter(|i| mon_hit_at(s, lp) == Some(*i))
                        .and_then(|i| s.mon_hits.get(i).map(|(a, _)| a.clone()));
                    if let Some(action) = mon {
                        run_mon_action(s, action);
                    }
                    draw(hwnd, s);
                    (hit, chip)
                });
                if let Some((hit, chip)) = hit {
                    if let Some(c) = chip {
                        c.choose();
                        changed();
                    }
                    if let Some(Hot::Part(p)) = hit {
                        act(p);
                    }
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                let was_drag = with(|s| s.slider_drag.take()).flatten();
                if let Some(id) = was_drag {
                    commit_slider(id);
                    changed();
                }
                LRESULT(0)
            }
            WM_RBUTTONDOWN => {
                with(|s| {
                    s.r_pressed = part_at(s, lp).map(Hot::Part);
                });
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                let hit = with(|s| {
                    let was = s.r_pressed.take();
                    was.filter(|p| part_at(s, lp).map(Hot::Part) == Some(*p))
                })
                .flatten();
                if hit == Some(Hot::Part(Part::Audio)) {
                    toggle_audio_menu();
                }
                LRESULT(0)
            }
            WM_NCDESTROY => {
                TOOLBAR.store(0, Ordering::Relaxed);
                STATE.set(None);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> State {
        let now = Instant::now();
        State {
            owner: HWND::default(),
            full: false,
            started: now,
            t: 1.0,
            open: true,
            last_frame: now,
            last_near: now,
            stats: false,
            menu: false,
            audio_menu: false,
            monitor_menu: true,
            mon_view: MonView::List,
            no_disp_create_open: false,
            mon_preset: MonPreset::Custom,
            mon_w_buf: "1920".into(),
            mon_h_buf: "1080".into(),
            mon_hz_buf: "60".into(),
            mon_field: None,
            mon_synced_dev: String::new(),
            mon_hits: Vec::new(),
            mon_hover: None,
            mon_pressed: None,
            chips: Vec::new(),
            chip_hover: None,
            chip_pressed: None,
            sliders: Vec::new(),
            slider_hover: None,
            slider_drag: None,
            hover: None,
            pressed: None,
            r_pressed: None,
            tip_shown: false,
            caption: Vec::new(),
            parts: Vec::new(),
            bar: RECT::default(),
            panel: None,
            origin: POINT::default(),
            collapsed_drawn: false,
            collapsed_geom: (0, 0, 0, 0),
        }
    }

    fn test_look() -> Look {
        Look {
            tone: Tone::Good,
            badge: "局域网直连 · 3 ms".into(),
            rows: Vec::new(),
            hold: false,
            input: true,
            released: false,
            full: false,
            monitor_idx: 0,
            monitor_list: vec![
                MonitorDesc {
                    name: "DISPLAY1".into(),
                    id: "phys-1".into(),
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    primary: true,
                    rotation: 0,
                    hz: 60,
                    is_virtual: false,
                    kind: 0,
                    slot: 0,
                },
                MonitorDesc {
                    name: "DISPLAY2".into(),
                    id: "virt-1".into(),
                    x: 1920,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    primary: false,
                    rotation: 0,
                    hz: 60,
                    is_virtual: true,
                    kind: crate::proto::VDISP_KIND_TEMP,
                    slot: 1,
                },
                MonitorDesc {
                    name: "DISPLAY3".into(),
                    id: "virt-2".into(),
                    x: 3840,
                    y: 0,
                    width: 2560,
                    height: 1440,
                    primary: false,
                    rotation: 0,
                    hz: 144,
                    is_virtual: true,
                    kind: crate::proto::VDISP_KIND_PERSISTENT,
                    slot: 2,
                },
            ],
            vdriver_status: crate::proto::VDRIVER_INSTALLED,
            vdriver_error: String::new(),
            vdisplay_error: None,
            no_display: false,
            audio_enabled: true,
            audio_mute_host: false,
        }
    }

    fn paint_hits(layout: &MonLayout, st: &State) -> Vec<(MonAction, RECT)> {
        let px = |v: i32| v;
        let mut c = Canvas::offscreen(layout.size.0 + 16, layout.size.1 + 16, rgb(theme::RAISED));
        let f = c.font(13, false);
        let f_sm = c.font(12, false);
        let mut hits = Vec::new();
        paint_mon_layout(&mut c, layout, POINT { x: 8, y: 8 }, &px, f, f_sm, st, &mut hits);
        hits
    }

    #[test]
    fn mon_hit_prefers_close_over_row() {
        let mut st = test_state();
        let look = test_look();
        let px = |v: i32| v;
        let layout = monitor_menu_layout(&px, &st, &look);
        let hits = paint_hits(&layout, &st);
        let close_rect = hits
            .iter()
            .find_map(|(a, r)| matches!(a, MonAction::CloseVirtual(id) if id == "virt-1").then_some(*r))
            .expect("close button hit rect");
        st.mon_hits = hits;
        let cx = (close_rect.left + close_rect.right) / 2;
        let cy = (close_rect.top + close_rect.bottom) / 2;
        let lp = LPARAM(((cy & 0xffff) << 16) as isize | (cx & 0xffff) as isize);
        let idx = mon_hit_at(&st, lp).expect("hit");
        assert!(matches!(st.mon_hits[idx].0, MonAction::CloseVirtual(ref id) if id == "virt-1"));
    }

    #[test]
    fn validate_mon_draft_accepts_portrait_and_rejects_out_of_range() {
        let mut st = test_state();
        assert!(validate_mon_draft(&st).is_none());
        st.mon_w_buf = "1080".into();
        st.mon_h_buf = "1920".into();
        st.mon_hz_buf = "120".into();
        assert!(validate_mon_draft(&st).is_none());
        st.mon_w_buf = "900".into();
        st.mon_h_buf = "720".into();
        assert!(validate_mon_draft(&st).is_some());
        st.mon_w_buf = "1920".into();
        st.mon_h_buf = "1080".into();
        st.mon_hz_buf = "300".into();
        assert!(validate_mon_draft(&st).is_some());
    }

    #[test]
    fn audio_menu_sliders_hit_test() {
        let mut st = test_state();
        let px = |v: i32| v;
        let menu = audio_menu_layout(&px);
        assert_eq!(menu.sliders.len(), 2);
        assert_eq!(menu.sliders[0].id, SliderId::Viewer);
        assert_eq!(menu.sliders[1].id, SliderId::Host);
        assert_eq!(menu.chips.len(), 4);

        let mut c = Canvas::offscreen(menu.size.0 + 16, menu.size.1 + 16, rgb(FILL));
        let f = c.font(13, false);
        let (_chips, sliders) = paint_menu(&c, &menu, POINT { x: 8, y: 8 }, &px, f, &st);
        assert_eq!(sliders.len(), 2);
        st.sliders = sliders;

        for (expected_id, sr) in &st.sliders {
            let cx = (sr.track.left + sr.track.right) / 2;
            let cy = (sr.hit.top + sr.hit.bottom) / 2;
            let lp = LPARAM(((cy & 0xffff) << 16) as isize | (cx & 0xffff) as isize);
            let (hit_id, hit_track) = slider_at(&st, lp).expect("slider hit");
            assert_eq!(hit_id, *expected_id);
            assert_eq!(hit_track.left, sr.track.left);
            assert_eq!(hit_track.right, sr.track.right);
            assert_eq!(slider_vol(&hit_track, hit_track.left), 0);
            assert_eq!(slider_vol(&hit_track, hit_track.right), 100);
        }
    }
}
